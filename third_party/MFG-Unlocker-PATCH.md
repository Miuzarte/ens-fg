# MFG-Unlocker integration copy

DLSS FG on RTX 20 / 30 and 3x - 6x on RTX 40 use the official MFG-Unlocker v1.7.3 binary from:

https://github.com/dashdogy/MFG-Unlocker/releases/download/v1.7.3/MFGUnlocker-v1.7.3.zip

The fetched file `MFGUnlocker.dll` is the unmodified official binary:

- SHA-256: `ae31d1d40ad47c017e7a61c94b40ee828475ebc544bf4a84711c70b7fa46db7c`
- file version: 1.7.3.5

The release zip is pinned separately in `tools/fetch-third-party.ps1` to
`004a22747fd00aa0ea906b5d9a6f2f7ef35578631b7f3849da73cba811cd1222`.

## Why the integration copy is modified

MFG-Unlocker's optional overlay assumes the game executable or a statically imported
Streamline host. ens-fg is a separate `vulkan-1.dll` proxy, so the overlay rejects it as a
host and its resolver hooks return raw device functions to the game. That bypasses ens-fg's
device and swap-chain wrappers. It also conflicts with RTX 30's native DLSS-G path when the
proxy and MFG-Unlocker are both loaded.

The native backend does not need MFG-Unlocker's overlay, menu or XeMFG frontend. The
integration copy disables only `single_module::OverlayAllowed()` (RVA `0x101F48`, file offset
`0x101348` in this pinned binary):

```text
before: 40 53 48 83 EC 20 32 DB ...   (push rbx; sub rsp,20h; ...)
after:  31 C0 C3 ...                   (xor eax,eax; ret)
```

`tools/prepare-mfg-unlocker.ps1` checks the official hash and the original instruction
bytes, applies those three bytes to a new file `MFGUnlocker.integration.dll`, and verifies
the result:

- SHA-256: `2f87c1375727596305553451dc8822a59594e47a723a97f6d7bfd734ea903ad0`

The packaged file is named `MFGUnlocker.dll` so the application can load it. No other
behaviour is changed. MFG-Unlocker is MIT-licensed; its licence and third-party notice are
included in `licenses`. The patch is specific to the pinned binary and fails closed if the
official bytes differ.

At startup `src/mfg.rs` computes the SHA-256 of the companion before `LoadLibrary` and
accepts only `2f87c137...03ad0`. The official original (`ae31d1d4...46db7c`) is rejected
even though its file version and export table are identical.
