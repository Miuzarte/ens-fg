# MFG-Unlocker integration

DLSS Frame Generation (2x - 6x) on RTX 20 / 30 and 3x - 6x on RTX 40, through
[MFG-Unlocker](https://github.com/dashdogy/MFG-Unlocker) 1.8.1. Experimental and off by default: the
player switches it on with *DLSS FG Unlocker (Experimental)* in the graphics menu
(`mfg_unlocker=1`). It can only be loaded at start-up, so a change needs a restart.

## Which cards

`src/gpu.rs` asks NVAPI for the architecture of every NVIDIA card before Streamline starts.

| Cards in the PC | Menu switch | DLSS FG with the switch on |
|---|---|---|
| RTX 50 or newer (also next to an older card) | hidden, DLL never loaded | what Streamline reports |
| RTX 40 | shown | what Streamline reports, up to 6x (2x with the switch off) |
| RTX 20 / 30 | shown | what Streamline reports, up to 6x (none with the switch off) |
| GTX, AMD, Intel | hidden, DLL never loaded | none (FSR FG only) |

Once the game has created its Vulkan device, that device is matched to one of these cards. If
the game runs on another card than the RTX 20 / 30 / 40, the limits and checks below do not apply.

DLSS Preset Auto is K on RTX 20 / 30, with and without the companion.

## Loading

```text
enshrouded.exe -> vulkan-1.dll (this mod)
    1. load sl.interposer.dll
    2. load MFGUnlocker.dll    (switch on, RTX 20 / 30 / 40 only)
    3. slInit
```

MFG-Unlocker hooks `slInit` and the interposer's `vkCreateDevice`, so it has to be in between.
Loading the DLL starts it; `MfgUnlockSingleModuleQuery` then tells whether it owns its backend.
This mod stays the only Vulkan proxy and calls Streamline as usual.

The packaged DLL is a copy with the overlay switched off (three bytes, see
[`third_party/MFG-Unlocker-PATCH.md`](../third_party/MFG-Unlocker-PATCH.md)). With the overlay on,
its resolver hooks hand raw Vulkan functions to the game and bypass this mod's wrappers.

MFG-Unlocker 1.8 added a "scene feed", which gives games without DLSS FG their own frame generation
and names Enshrouded as an example. It stays off here: it refuses to start when `sl.interposer.dll`
is already loaded (`InputModuleLoaded` in its `scene_feed/live.cpp`), and its Vulkan wrappers are part
of the overlay that is switched off.

The companion raises the maximum while NGX starts, which can be after the first
capability query. The mod therefore asks Streamline again every 300 frames up to frame 6000.

## When something fails

| Case | Result |
|---|---|
| DLL missing | no menu switch, runs without it |
| other version or SHA-256, or MFG-Unlocker already installed on its own | our copy is not loaded; the row says so |
| load or status query fails | not used; Streamline runs as usual |
| session ended within 15 s of start-up with it loaded (`mfg=1` in the crash guard file) | the switch is turned off |
| game died while DLSS FG was being switched on (`ens-fg.unlocker-check` left behind) | the switch is turned off |
| no generated frames within 10 s of focused play above 2x | limited to 2x for the session |
| the same at 2x, RTX 20 / 30 | DLSS FG off for the session |

The runtime check needs 10 game frames for which Streamline reports the expected number of
presented frames. Time without focus does not count, because Streamline pauses DLSS FG then.

## Logs

`ens-fg.log`: lines starting with `GPU:` (cards found, card used by the game) and `MFG:` (loading,
status query, runtime check). MFG-Unlocker writes its log, status and
settings into the folder `MFG-Unlocker` next to `enshrouded.exe`.

## Tested

By the contributor, with the first version of this integration (MFG-Unlocker 1.7.3, before the rules above):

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

On an RTX 5080: the self-test confirms that the DLL is not loaded. The packaged 1.8.1 copy was also
loaded in a small test program after `sl.interposer.dll`: it starts, owns its backend and hooks no
Vulkan function.

Not tested: 1.8.1 and the menu switch on RTX 20 / 30 / 40, 3x and higher on these cards, any RTX 20 card.
