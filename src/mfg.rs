//! Optional MFG-Unlocker companion for native DLSS Frame Generation on RTX 30.
//!
//! MFG-Unlocker's native path is an in-process set of Streamline and NGX hooks, not a
//! standalone NGX provider. It must be loaded after `sl.interposer.dll` and before `slInit`
//! so its `slInit` and `vkCreateDevice` hooks cover the host's full startup. The host stays
//! the only Vulkan Loader proxy and keeps calling Streamline normally.
//!
//! The companion is accepted only at the exact overlay-free integration copy pinned for this
//! build (version and SHA-256). Its exported status query can prove that the module owns the
//! backend; it cannot prove that DLSSG was created or that extra frames were presented.
//! Those facts come from
//! Streamline: `slIsFeatureSupported`/`slDLSSGGetState` for readiness and repeated
//! `frames_presented` reports during fixed 2x operation for the runtime probe.
use super::*;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};

/// A first integration keeps the MFG-Unlocker route at its fixed 2x setting. The higher
/// multipliers need their own validation of ring capacity, pacing and frame quality.
pub const MAX_MULTIPLIER: u32 = 2;
/// `MFGUnlocker.integration.dll` produced by `tools/prepare-mfg-unlocker.ps1`. The official
/// v1.7.3 DLL has the same file version and export, but its overlay bypasses this proxy's
/// Vulkan device/present wrappers, so checking the version alone would accept a broken mix.
const COMPANION_SHA256: &str = "2f87c1375727596305553451dc8822a59594e47a723a97f6d7bfd734ea903ad0";

const STATE_DISABLED: u32 = 0;
const STATE_ABSENT: u32 = 1;
const STATE_REJECTED: u32 = 2;
const STATE_ACTIVE: u32 = 3;
const STATE_FAILED: u32 = 4;
const PROBE_TIMEOUT_MS: u64 = 10_000;

static STATE: AtomicU32 = AtomicU32::new(STATE_DISABLED);
static MODULE: AtomicUsize = AtomicUsize::new(0);
static RUNTIME_BLOCKED: AtomicBool = AtomicBool::new(false);
static VERIFIED: AtomicBool = AtomicBool::new(false);
/// Start of the current verification window, or 0 when no window is open.
static PROBE_START_MS: AtomicU64 = AtomicU64::new(0);
static PROBE_EXPECTED: AtomicU32 = AtomicU32::new(0);
static PROBE_LAST_PRESENTED: AtomicU32 = AtomicU32::new(0);
static PROBE_GOOD_SAMPLES: AtomicU32 = AtomicU32::new(0);
/// Time the game actually owned the foreground while the probe was open. Streamline pauses
/// DLSS-G when its window is not focused, so wall-clock time spent in another application
/// is not evidence of a failed generator.
static PROBE_FOCUSED_MS: AtomicU64 = AtomicU64::new(0);
static PROBE_LAST_FOCUSED_TICK_MS: AtomicU64 = AtomicU64::new(0);

fn supported_version(v: Option<(u32, u32, u32, u32)>) -> bool {
    matches!(v, Some((1, 7, 3, _)))
}

fn now_ms() -> u64 {
    ms_since_start().min(u64::MAX as u128) as u64
}

fn sha256_file(path: &Path) -> Option<[u8; 32]> {
    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptOpenAlgorithmProvider(
            algorithm: *mut *mut c_void,
            id: *const u16,
            implementation: *const u16,
            flags: u32,
        ) -> i32;
        fn BCryptHash(
            algorithm: *mut c_void,
            secret: *const u8,
            secret_len: u32,
            input: *const u8,
            input_len: u32,
            output: *mut u8,
            output_len: u32,
        ) -> i32;
        fn BCryptCloseAlgorithmProvider(algorithm: *mut c_void, flags: u32) -> i32;
    }
    let data = std::fs::read(path).ok()?;
    let input_len = u32::try_from(data.len()).ok()?;
    let mut provider: *mut c_void = std::ptr::null_mut();
    // BCRYPT_SHA256_ALGORITHM is the UTF-16 literal "SHA256".
    let name: [u16; 7] = [
        b'S' as u16, b'H' as u16, b'A' as u16, b'2' as u16, b'5' as u16, b'6' as u16, 0,
    ];
    // SAFETY: all pointers are valid for these calls; provider is closed on every success path.
    let status = unsafe { BCryptOpenAlgorithmProvider(&mut provider, name.as_ptr(), std::ptr::null(), 0) };
    if status < 0 || provider.is_null() {
        return None;
    }
    let mut digest = [0u8; 32];
    // SAFETY: input and output buffers remain valid for the call; SHA256 has a 32-byte digest.
    let status = unsafe {
        BCryptHash(
            provider,
            std::ptr::null(),
            0,
            data.as_ptr(),
            input_len,
            digest.as_mut_ptr(),
            digest.len() as u32,
        )
    };
    // SAFETY: provider came from BCryptOpenAlgorithmProvider and has not been closed yet.
    unsafe {
        BCryptCloseAlgorithmProvider(provider, 0);
    }
    (status >= 0).then_some(digest)
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        text.push(DIGITS[(byte >> 4) as usize] as char);
        text.push(DIGITS[(byte & 15) as usize] as char);
    }
    text
}

fn fail(message: &str) {
    STATE.store(STATE_FAILED, SeqCst);
    log(&format!("MFG: {message}"));
}

/// Human-readable state for logs and the graphics menu description.
pub fn status() -> &'static str {
    match STATE.load(Acquire) {
        STATE_DISABLED => "off by configuration",
        STATE_ABSENT => "MFGUnlocker.dll not present",
        STATE_REJECTED => "companion rejected",
        STATE_ACTIVE if VERIFIED.load(Acquire) => "loaded; extra presented frames observed",
        STATE_ACTIVE => "loaded; waiting for runtime verification",
        STATE_FAILED if RUNTIME_BLOCKED.load(Acquire) => {
            "disabled after runtime verification failed"
        }
        STATE_FAILED => "failed to initialise",
        _ => "unknown",
    }
}

/// Loaded and confirmed as the owner of MFG-Unlocker's backend.
pub fn active() -> bool {
    STATE.load(Acquire) == STATE_ACTIVE
}

/// The companion failed after Streamline had accepted a DLSSG request. Keep DLSS FG off
/// for this session instead of retrying an unverified generator on every menu frame.
pub fn runtime_blocked() -> bool {
    RUNTIME_BLOCKED.load(Acquire)
}

pub fn runtime_verified() -> bool {
    VERIFIED.load(Acquire)
}

pub fn module() -> usize {
    MODULE.load(Acquire)
}

/// Load MFGUnlocker.dll from the mod folder. Called between loading `sl.interposer.dll`
/// and `slInit`; a missing or rejected companion leaves the stock host path intact.
pub fn prepare(fg: &Path, enabled: bool) -> bool {
    if !enabled {
        STATE.store(STATE_DISABLED, Release);
        log("MFG: companion disabled by configuration or dlssg=0");
        return false;
    }
    let path = fg.join("MFGUnlocker.dll");
    if !path.is_file() {
        STATE.store(STATE_ABSENT, Release);
        log(&format!(
            "MFG: {} not present -> stock Streamline / DLSS support only",
            path.display()
        ));
        return false;
    }
    let version = dlss::file_version(&path);
    log(&format!(
        "MFG: companion {} version {}",
        path.display(),
        version
            .map(|v| format!("{}.{}.{}.{}", v.0, v.1, v.2, v.3))
            .unwrap_or_else(|| "unknown".into())
    ));
    if !supported_version(version) {
        STATE.store(STATE_REJECTED, Release);
        log("MFG: companion version is not the validated 1.7.3 series -> not loaded");
        return false;
    }
    let digest = sha256_file(&path);
    let got = digest.as_ref().map(|hash| hex(hash));
    if got.as_deref() != Some(COMPANION_SHA256) {
        STATE.store(STATE_REJECTED, Release);
        log(&format!(
            "MFG: companion SHA-256 {} is not the pinned overlay-free integration copy ({COMPANION_SHA256}) -> not loaded; use the MFGUnlocker.dll packaged by this mod",
            got.as_deref().unwrap_or("unavailable")
        ));
        return false;
    }
    log(&format!("MFG: companion SHA-256 verified ({COMPANION_SHA256})"));
    // SAFETY: absolute NUL-terminated path; loading runs the companion's DllMain and its
    // own lifetime pin. The handle is kept for the session and never freed by this module.
    let module = unsafe { LoadLibraryW(wide(&path).as_ptr()) };
    if module.is_null() {
        let error = std::io::Error::last_os_error();
        fail(&format!(
            "LoadLibrary failed for {}: {error}",
            path.display()
        ));
        return false;
    }
    MODULE.store(module as usize, Release);
    let query = proc(module, "MfgUnlockSingleModuleQuery");
    if query == 0 {
        fail("loaded DLL does not export MfgUnlockSingleModuleQuery; backend ownership is not proven");
        return false;
    }
    // Version 1 of the public status structure is 64 bytes. Only backendOwner and
    // duplicateSuppressed are used here; overlay counters are diagnostics, not readiness.
    let mut raw = [0u32; 16];
    raw[0] = (raw.len() * std::mem::size_of::<u32>()) as u32;
    type QueryFn = unsafe extern "system" fn(*mut u32) -> i32;
    // SAFETY: the function is exported by the loaded companion; `raw` is a writable
    // 64-byte buffer whose requested size matches the v1 contract.
    let queried = unsafe { std::mem::transmute::<usize, QueryFn>(query)(raw.as_mut_ptr()) };
    if queried == 0 {
        fail("MfgUnlockSingleModuleQuery rejected its v1 status request");
        return false;
    }
    let backend_owner = raw[2];
    let duplicate = raw[3];
    log(&format!(
        "MFG: status query ok: version={} backendOwner={} duplicateSuppressed={} dxgiHooked={} vulkanHooked={} module={:#x}",
        raw[1], backend_owner, duplicate, raw[4], raw[5], module as usize
    ));
    if backend_owner != 1 || duplicate != 0 {
        fail("backend is not owned by this copy (duplicate or suppressed initialisation) -> companion unavailable");
        return false;
    }
    STATE.store(STATE_ACTIVE, Release);
    log("MFG: companion accepted before slInit; RTX 30 native DLSS FG is experimental and limited to fixed 2x");
    true
}

/// slInit failed after the companion loaded. Keep the stock fallback and make the log clear.
pub fn streamline_failed() {
    if active() {
        fail("slInit failed after loading the companion -> stock Streamline fallback");
    }
}

/// Streamline accepted our fixed 2x DLSSG options. Start waiting for evidence that the
/// presentation path actually reports at least two frames for each game frame.
pub fn options_accepted(generated_frames: u32) {
    if !active() || runtime_verified() {
        return;
    }
    let expected = generated_frames.saturating_add(1).max(2);
    PROBE_EXPECTED.store(expected, Relaxed);
    if PROBE_START_MS
        .compare_exchange(0, now_ms().max(1), AcqRel, Acquire)
        .is_ok()
    {
        PROBE_LAST_PRESENTED.store(0, Relaxed);
        PROBE_GOOD_SAMPLES.store(0, Relaxed);
        PROBE_FOCUSED_MS.store(0, Relaxed);
        PROBE_LAST_FOCUSED_TICK_MS.store(0, Relaxed);
        log(&format!(
            "MFG: Streamline accepted DLSSG options ({}x); waiting for repeated reports of {}+ presented frames per game frame for up to {} ms of in-focus game time",
            expected,
            expected,
            PROBE_TIMEOUT_MS
        ));
    }
}

/// DLSSG was switched off before the probe completed. The next user request gets a fresh
/// window instead of inheriting time spent off.
pub fn options_off() {
    if active() && !runtime_verified() && PROBE_START_MS.swap(0, AcqRel) != 0 {
        PROBE_LAST_FOCUSED_TICK_MS.store(0, Relaxed);
        log("MFG: runtime verification window reset because frame generation went off");
    }
}

/// Advance the probe's in-focus clock. Called once per game present. When the game loses
/// focus, Streamline reports `DLSS-G disabled: window not focused`; freeze the clock and
/// discard that interval instead of turning a user's Alt-Tab into a failed generator.
pub fn probe_tick(focused: bool) {
    if !active() || runtime_verified() || PROBE_START_MS.load(Acquire) == 0 {
        PROBE_LAST_FOCUSED_TICK_MS.store(0, Relaxed);
        return;
    }
    if !focused {
        PROBE_LAST_FOCUSED_TICK_MS.store(0, Relaxed);
        return;
    }
    let now = now_ms();
    let last = PROBE_LAST_FOCUSED_TICK_MS.swap(now, AcqRel);
    if last != 0 {
        PROBE_FOCUSED_MS.fetch_add(now.saturating_sub(last), Relaxed);
    }
}

/// Record one `frames_presented` sample. `expected` is generated frames + the real frame.
/// A positive but smaller value is not proof of generated frames; retain it for timeout
/// diagnostics and keep waiting. Two good samples avoid treating one accumulated startup
/// report as steady extra output.
pub fn observe_presented(reported: u32, expected: u32) {
    if !active()
        || runtime_verified()
        || PROBE_START_MS.load(Acquire) == 0
        || PROBE_LAST_FOCUSED_TICK_MS.load(Acquire) == 0
    {
        return;
    }
    PROBE_LAST_PRESENTED.store(reported, Relaxed);
    if reported < expected.max(2) {
        return;
    }
    let good = PROBE_GOOD_SAMPLES.fetch_add(1, AcqRel).saturating_add(1);
    if good >= 2 && !VERIFIED.swap(true, AcqRel) {
        log(&format!(
            "MFG: runtime evidence observed: Streamline reported {reported} presented frames for one game frame on two samples; fixed 2x is active"
        ));
    }
}

pub fn probe_expired() -> bool {
    if !active() || runtime_verified() {
        return false;
    }
    PROBE_START_MS.load(Acquire) != 0 && PROBE_FOCUSED_MS.load(Acquire) >= PROBE_TIMEOUT_MS
}

/// The companion loaded and accepted options, but the presentation evidence never met
/// the fixed 2x threshold. Fail closed for this process.
pub fn fail_runtime() {
    let last = PROBE_LAST_PRESENTED.load(Relaxed);
    let expected = PROBE_EXPECTED.load(Relaxed);
    let good = PROBE_GOOD_SAMPLES.load(Relaxed);
    let focused_ms = PROBE_FOCUSED_MS.load(Relaxed);
    STATE.store(STATE_FAILED, Release);
    RUNTIME_BLOCKED.store(true, Release);
    PROBE_START_MS.store(0, Release);
    log(&format!(
        "MFG: runtime verification failed after {focused_ms} ms of focused game time: last frames_presented={last}, expected at least {expected}, good samples={good}; DLSS FG disabled for this session"
    ));
}

#[cfg(test)]
mod tests {
    use super::supported_version;

    #[test]
    fn accepts_only_the_pinned_series() {
        assert!(supported_version(Some((1, 7, 3, 5))));
        assert!(!supported_version(Some((1, 7, 2, 5))));
        assert!(!supported_version(Some((1, 7, 4, 0))));
        assert!(!supported_version(None));
    }

    #[test]
    fn hex_encodes_the_pinned_hash() {
        assert_eq!(super::hex(&[0x00, 0x2f, 0x87, 0xff]), "002f87ff");
        assert_eq!(super::COMPANION_SHA256.len(), 64);
    }
}
