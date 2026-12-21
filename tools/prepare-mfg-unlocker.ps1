# Builds the integration copy of MFG-Unlocker from the pinned official v1.7.3 DLL.
# The official overlay hooks a proxy's resolver and returns raw Vulkan device functions to
# the game, bypassing ens-fg's wrappers. MFG-Unlocker's native RTX 30 backend does not need
# that overlay. This derivative only changes OverlayAllowed() (at RVA 0x101F48) to return
# false. The official source and downloaded DLL are not modified; the output is a new file.
param(
    [string]$Source = (Join-Path (Split-Path $PSScriptRoot -Parent) "third_party\MFGUnlocker.dll"),
    [string]$Output = (Join-Path (Split-Path $PSScriptRoot -Parent) "third_party\MFGUnlocker.integration.dll")
)
$ErrorActionPreference = "Stop"
$officialSha256 = "ae31d1d40ad47c017e7a61c94b40ee828475ebc544bf4a84711c70b7fa46db7c"
$integrationSha256 = "2f87c1375727596305553451dc8822a59594e47a723a97f6d7bfd734ea903ad0"
function Get-Sha256([string]$Path) {
    (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant()
}
if (-not (Test-Path -LiteralPath $Source)) { throw "missing source $Source (run tools\fetch-third-party.ps1)" }
$sourceHash = Get-Sha256 $Source
if ($sourceHash -ne $officialSha256) {
    throw "MFGUnlocker.dll is not the pinned official v1.7.3 binary (got $sourceHash)"
}
$bytes = [IO.File]::ReadAllBytes($Source)
# Image base 0x180000000, OverlayAllowed at 0x180101F48; .text raw offset is 0x400 for RVA 0x1000.
$offset = 0x101348
$before = [byte[]](0x40, 0x53, 0x48, 0x83, 0xEC, 0x20) # push rbx; sub rsp,20h; push rsi...
for ($i = 0; $i -lt $before.Length; $i++) {
    if ($bytes[$offset + $i] -ne $before[$i]) { throw "official DLL does not match the pinned bytes at OverlayAllowed()" }
}
# xor eax,eax; ret: OverlayAllowed() always returns false. Remaining bytes are unreachable.
$bytes[$offset] = 0x31
$bytes[$offset + 1] = 0xC0
$bytes[$offset + 2] = 0xC3
$tmp = "$Output.tmp-$PID"
try {
    [IO.File]::WriteAllBytes($tmp, $bytes)
    $got = Get-Sha256 $tmp
    if ($got -ne $integrationSha256) { throw "integration copy has unexpected SHA-256 ($got)" }
    Move-Item -LiteralPath $tmp -Destination $Output -Force
    Write-Host "MFG-Unlocker integration copy verified: $Output ($integrationSha256)"
} finally {
    if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Force }
}
