# MFG-Unlocker integration

DLSS Frame Generation on RTX 20 / 30 and 3x - 6x on RTX 40, through
[MFG-Unlocker](https://github.com/dashdogy/MFG-Unlocker) 1.7.3. Experimental.

## Which cards

`src/gpu.rs` asks NVAPI for the architecture of every NVIDIA card before Streamline starts.

| Cards in the PC | MFGUnlocker.dll | DLSS FG offered |
|---|---|---|
| RTX 50 or newer (also next to an older card) | not loaded | what Streamline reports |
| RTX 40 | loaded | what Streamline reports, up to 6x |
| RTX 20 / 30 | loaded | 2x |
| GTX, AMD, Intel | not loaded | none (FSR FG only) |

Once the game has created its Vulkan device, that device is matched to one of these cards. If
the game runs on another card than the RTX 20 / 30 / 40, the limits and checks below do not apply.

DLSS Preset Auto is K on RTX 20 / 30, with and without the companion.

## Loading

```text
enshrouded.exe -> vulkan-1.dll (this mod)
    1. load sl.interposer.dll
    2. load MFGUnlocker.dll    (RTX 20 / 30 / 40 only)
    3. slInit
```

MFG-Unlocker hooks `slInit` and the interposer's `vkCreateDevice`, so it has to be in between.
Loading the DLL starts it; `MfgUnlockSingleModuleQuery` then tells whether it owns its backend.
This mod stays the only Vulkan proxy and calls Streamline as usual.

The packaged DLL is a copy with the overlay switched off (three bytes, see
[`third_party/MFG-Unlocker-PATCH.md`](../third_party/MFG-Unlocker-PATCH.md)). With the overlay on,
its resolver hooks hand raw Vulkan functions to the game and bypass this mod's wrappers.

RTX 40: the companion raises the maximum while NGX starts, which can be after the first
capability query. The mod therefore asks Streamline again every 300 frames up to frame 6000.

## When something fails

| Case | Result |
|---|---|
| DLL missing, `mfg_unlocker=0` or `dlssg=0` | runs without it |
| other version or SHA-256, or MFG-Unlocker already installed on its own | our copy is not loaded |
| load or status query fails | not used; Streamline runs as usual |
| session ended early with it loaded | next start runs without it (`mfg=1` in the crash guard file) |
| no generated frames within 10 s of focused play, RTX 20 / 30 | DLSS FG off for the session; the ini is not changed |
| the same on RTX 40 above 2x | limited to 2x for the session |

The runtime check needs 10 game frames for which Streamline reports the expected number of
presented frames. Time without focus does not count, because Streamline pauses DLSS FG then.

## Logs

`ens-fg.log`: lines starting with `GPU:` (cards found, card used by the game) and `MFG:` (loading,
status query, runtime check). MFG-Unlocker writes `RTXMFG-*.log` and
`RTXMFG-Universal.status.json` next to `enshrouded.exe`.

## Tested

By the contributor, with the first version of this integration (before the per-card rules above):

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

On an RTX 5080: the self-test confirms that the DLL is not loaded.

Not tested: the per-card version on RTX 20 / 30 / 40, 3x and higher on RTX 40, any RTX 20 card.
