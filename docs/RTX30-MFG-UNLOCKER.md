# Experimental RTX 30 DLSS FG through MFG-Unlocker

Version 1.2.3 adds an optional native DLSS Frame Generation path for RTX 30 cards. It was
validated in Enshrouded on an RTX 3060 Ti (driver 32.0.16.2147 / NVIDIA 621.47). FSR FG is
unchanged.

`vulkan-1.dll` remains the only Vulkan Loader proxy. OptiScaler is not used.

## Architecture

```text
Enshrouded.exe
  -> Mods\EnshroudedFrameGen\vulkan-1.dll (this mod)
       1. load sl.interposer.dll
       2. load MFGUnlocker.dll
       3. call slInit
  -> Streamline DLSS-G path
  -> MFG-Unlocker native Streamline / NGX hooks
  -> NVIDIA nvngx_dlssg.dll, translated in memory from SM89 to SM86
  -> RTX 30
```

MFG-Unlocker v1.7.3 is one DLL with several routes. The provider it registers inside
OptiScaler runs XeMFG, not NVIDIA DLSS FG. The RTX 30 native path used here is its
standalone set of Streamline and NGX hooks. It has no separate provider initialisation
export: loading the DLL runs `DllMain`, which owns the backend.

The load position is deliberate. `MfgUnlockCoreEntry` installs its `slInit` and interposer
`vkCreateDevice` hooks synchronously when the interposer is already mapped. The companion
must be loaded after `sl.interposer.dll` and before this proxy calls `slInit`.

This mod's Streamline calls, input tags, depth / motion-vector tracking, HUD inputs and
swap-chain management remain in use. MFG-Unlocker operates below Streamline's DLSSG
interface; it does not receive private pointers from this proxy.

## Why the companion is a prepared copy

The official MFG-Unlocker DLL includes a menu and graphics overlay for game executables and
statically linked Streamline hosts. In this proxy design the overlay rejected
`vulkan-1.dll` as a host (`interposer-entry host=rejected caller=slInit`). Its resolver
hooks then returned raw Vulkan device entry points to the game, bypassing ens-fg's
`vkCreateDevice`, `vkGetDeviceProcAddr`, present and swap-chain wrappers. Streamline created
no usable frame-generation inputs and MFG-Unlocker stayed at `route=pending`.

The RTX 30 backend does not need the overlay. `tools/prepare-mfg-unlocker.ps1` therefore:

1. Verifies the downloaded official v1.7.3 DLL (`ae31d1d4...46db7c`).
2. Checks the pinned bytes at `single_module::OverlayAllowed()` (RVA `0x101F48`, file offset
   `0x101348`).
3. Writes a new copy with `40 53 48` replaced by `31 C0 C3` (`xor eax,eax; ret`), so that
   the overlay returns false immediately.
4. Verifies the resulting `MFGUnlocker.integration.dll`
   (`2f87c137...03ad0`). The package names this file `MFGUnlocker.dll`.

No other behaviour is modified. The official file stays untouched in `third_party`; the
exact patch and hashes are recorded in [the patch note](../third_party/MFG-Unlocker-PATCH.md).
MFG-Unlocker's own menu, overlay and "DLSSG" debug HUD are consequently not available. The
game's settings menu owned by ens-fg and its optional F9 FPS overlay remain available.

## Pinned versions

| Component | Version | Evidence |
|---|---|---|
| ens-fg baseline | 1.2.2, commit `a429e3b` | upstream checkout before this change |
| Streamline | 2.14.16 | `third_party/README.md`, `SL_SDK_VERSION` in `src/lib.rs` |
| DLSS-G provider | 310.9.16 | NVIDIA DLSS SDK v310.9.16 in `third_party/README.md` |
| MFG-Unlocker | 1.7.3, file version 1.7.3.5 | official release; integration copy pinned above |

MFG-Unlocker's wrapper analysis covers Streamline 2.14 wrappers, including 2.14.16. Its
provider policy includes 310.9.16. Other versions are rejected by `src/mfg.rs`.

Before `LoadLibrary`, the runtime also hashes `MFGUnlocker.dll` and accepts only the prepared
copy's SHA-256 (`2f87c137...03ad0`). The unmodified official v1.7.3 DLL has the same file
version and export but is rejected with both hashes in `ens-fg.log`; replacing the packaged
copy with the official original therefore falls back to the stock path instead of breaking
the proxy's routing.

At runtime MFG-Unlocker selected NVIDIA's signed 310.9.16 provider from the NGX cache rather
than the copy in the mod folder. Both are listed in the logs. MFG-Unlocker accepts only its
listed signed provider builds; `RTXMFG-*.log` records the actual path.

## Configuration

`ens-fg.ini` in the mod folder:

| Key | Default | Meaning |
|---|---|---|
| `mfg_unlocker=1` | on | Load the companion when `dlssg=1` and the pinned DLL exists |
| `mfg_unlocker=0` | off when set | Never load it; use the stock Streamline capability path |
| `fg_backend=0` | Off | Frame Generation starts off until selected in the graphics menu |
| `fg_mode=2` | 2x | MFG-Unlocker routes are capped at fixed 2x regardless of a saved higher value |
| `dlss_preset=0` | Auto | With the companion active Auto selects K for RTX 20/30 |
| `dlss_preset_menu=1` | shown | The DLSS Preset row can still be changed; `0` leaves DLSS untouched |

No settings file is bundled. On first start ens-fg creates `ens-fg.ini` with its normal
defaults: `fsr=1`, `overlay=0`, `verbose=0`, `dlss_preset=0`, `dlss_preset_menu=1` and
`mfg_unlocker=1`. An existing settings file is kept; the new `mfg_unlocker` key is appended
with its default when missing.

The game normally selects preset M on this DLSS SDK when left to its own default. ens-fg's
existing preset hook sets the NGX hint so that `Auto` means K on RTX 20/30, M on RTX 40+.
The MFG path reports DLSS-G capability on RTX 30, so `gpu_class()` in `src/dlss.rs` treats
the companion route as RTX 20/30 rather than mistaking it for RTX 40. MFG-Unlocker's own SR
override stays at `game/driver`; its log reports `gameHint=K` on the DLSS SR Create.

No OptiScaler option is needed. Do not install MFG-Unlocker under `winmm.dll`, `version.dll`
or another proxy name beside this one. Do not rename the packaged companion.

## Runtime verification

The companion's exported `MfgUnlockSingleModuleQuery` uses the 64-byte v1 structure.
`backendOwner=1` and `duplicateSuppressed=0` prove that the backend claims ownership. Its
overlay counters are not treated as DLSSG readiness.

Streamline supplies the feature evidence:

1. `slIsFeatureSupported(DLSS-G, ...)` returns `0`.
2. `slDLSSGGetState` reports `max=5`; this build caps the total multiplier at 2, which is one
   generated frame per real frame.
3. `slDLSSGSetOptions(mode=ON, generated frames 1)` returns `0`.
4. While DLSS FG is on, the probe reads `slDLSSGGetState` once per game frame. After two
   samples with `frames_presented >= 2`, the session is marked runtime verified and the menu
   entry changes from `DLSS FG (experimental, 2x)` to `DLSS FG`.
5. A value of 1 is not treated as proof of a generated frame. Streamline pauses DLSSG when
   the game window loses focus (`DLSS-G disabled: window not focused`), so the probe counts
   only time the game owns the foreground. Switching away pauses verification; switching
   back resumes it. After 10 seconds of focused game time without two good samples, DLSS FG
   is turned off for the session.

Useful lines in `ens-fg.log` from the validated run:

```text
MFG: companion ... version 1.7.3.5
MFG: status query ok: version=1 backendOwner=1 duplicateSuppressed=0 ...
MFG: companion accepted before slInit; RTX 30 native DLSS FG is experimental and limited to fixed 2x
slInit -> 0 (0 = eOk), features=[1000, 3, 4]
FG: slIsFeatureSupported(DLSS-G, physical device ...) -> 0 (0 = supported)
FG: capabilities: numFramesToGenerateMax=5 -> multipliers up to 6x (rc 0), ...
FG: MFG-Unlocker RTX 30 route is active: multiplier capped at 2x ...
FG: slDLSSGSetOptions(mode=ON, generated frames 1) -> 0 at frame ...
MFG: Streamline accepted DLSSG options (2x); waiting for repeated reports of 2+ ... for up to 10000 ms of in-focus game time
MFG: runtime evidence observed: Streamline reported 2 presented frames for one game frame on two samples; fixed 2x is active
DLSS PRESET: DLSS created with preset Auto = K
```

The companion's `RTXMFG-*.log` supplies its own evidence: RTX 3060 Ti / SM86 verification,
wrapper layout recognition, signed provider selection, `Ampere startup complete`, and
`Ampere FG Create accepted (Vulkan): generatedCapacity=5 presentationBuffers=6 mode=MFG`.
In the validated session its `ngxEvaluate` counter rose from 0 to 675 within seconds and
later reached 1821 with feature generation staying on. RTXMFG state also reported
`route=external ready=1`.

## Failure behaviour

- Missing companion, `mfg_unlocker=0` or `dlssg=0`: stock path, no companion loaded.
- A DLL outside the 1.7.3 series: rejected before `LoadLibrary`.
- The official unmodified v1.7.3 DLL, or any other file with a different SHA-256: rejected
  before `LoadLibrary`. Only the overlay-free integration copy is accepted.
- Load failure, missing status export, failed query, duplicate / suppressed backend: the
  companion is not accepted; the stock path remains. A DLL that ran `DllMain` is not unloaded.
- `slInit` failure after loading: stock fallback.
- Streamline still reports unsupported: option stays locked.
- Accepted options but no focused-time evidence within 10 seconds: DLSS FG is turned off for
  the session and the menu row stays locked until the next game start.

## Validation performed

- `cargo test --lib` passes. The packaged build, extracted ZIP and pinned runtime hashes were
  checked after packaging.
- In-game on RTX 3060 Ti: Streamline reported DLSS-G supported (`slIsFeatureSupported -> 0`,
  `numFramesToGenerateMax=5`). Selecting the experimental option created the MFG RTX 30
  Vulkan feature, and Streamline reported two presented frames for a game frame on two
  samples. MFG-Unlocker's evaluate counter rose continuously. The feature stayed active
  while the game was focused.
- Switching to another window paused generation; switching back resumed it without
  resetting the probe or locking the feature.
- With DLSS Preset Auto, the game log reported `DLSS created with preset Auto = K` and
  MFG-Unlocker's SR Create recorded `gameHint=K`. DLSS Frame Generation remained active.
- Missing companion and `mfg_unlocker=0` fallback passed the independent host self-test.
- Runtime hash verification accepted the pinned integration copy and rejected the official
  v1.7.3 DLL before loading it; the rejected case kept the stock path working.

Not validated: 3x/4x or higher, RTX 20 cards, other drivers/providers, and game builds other
than the installed one. The MFG overlay is not included in the prepared copy; compatibility
with other third-party overlays was not validated separately.

## First test checklist

1. Close Enshrouded. Extract the manual ZIP into the game folder. Do not also copy the
   official unmodified MFGUnlocker.dll or any `winmm.dll`/`version.dll` from an older test.
2. Start the game with DLSS Super Resolution selected and Frame Generation Off. Confirm
   native DLSS SR works and the Auto preset resolves to K on RTX 20/30.
3. Open Settings > Graphics. Frame Generation should list Off and
   `DLSS FG (experimental, 2x)` when Streamline reports support. The mode list shows only 2x.
4. Select the experimental option, return to gameplay and keep the game focused. After a
   few frames the menu label changes to `DLSS FG` and `ens-fg.log` records runtime evidence.
5. Test turning FG off and on, changing resolution, fullscreen/windowed, Alt-Tab and HDR.
   Only after 2x is stable should a later build expose 3x or 4x.
6. If the option locks itself, keep `Mods\EnshroudedFrameGen\ens-fg.log`, `sl.log` and the
   game-folder `RTXMFG-*.log` / `RTXMFG-Universal.status.json` for diagnosis.
