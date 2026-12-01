# Testing DLSS and Frame Generation on an RTX laptop

One tester, one RTX 5070 Ti laptop (possibly with two graphics cards: the
integrated one and the RTX). Experimental: keep the title and its game files,
the Streamline SDK, logs and screenshots outside the repository.

1. **Download Streamline.** From
   <https://github.com/NVIDIA-RTX/Streamline/releases> unpack a release (for
   example `streamline-sdk-v2.14.16.zip`) outside the repository, e.g. to
   `C:\dev\sdk\streamline-sdk-v2.14.16`. Use its `bin\x64` folder.
2. **Check the PC without the title.** In PowerShell:
   ```powershell
   $env:VICTORY_STREAMLINE_DIR = 'C:\dev\sdk\streamline-sdk-v2.14.16\bin\x64'
   target\diag\victory.exe upscaler-check --device
   ```
   Send every line it prints, including the adapter line (`host device on the
   high-performance GPU`, with `adapter=...`): with two graphics cards it says
   which one was used. It should say Streamline loaded, whether DLSS and frame
   generation are supported, that the device was handed over, and that DLSS ran
   on the GPU. If it stops at the folder or a signature, stop here.
3. **Baseline, DLSS off.** Load the same save and stand in the same spot:
   ```powershell
   scripts\play.ps1 -Exe <path of your executable> -Nvidia
   ```
   Note the frame time or fps for 30 s, then close the title.
4. **Quality.**
   ```powershell
   scripts\play.ps1 -Exe <path of your executable> -Nvidia -Dlss quality
   ```
   With `-Nvidia` and `-Dlss`, the run prints a `display ... is left out` line
   when DLSS is active; `VICTORY_RENDER_1080P`/`VICTORY_RENDER_HEIGHT` stay set
   as the fallback if it does not start. Compare with step 3 from the same spot.
5. **Performance.**
   ```powershell
   scripts\play.ps1 -Exe <path of your executable> -Nvidia -Dlss performance
   ```
   Same spot, same camera movement.
6. **Frame generation.** Needs an RTX 40 or later and hardware-accelerated GPU
   scheduling on:
   ```powershell
   scripts\play.ps1 -Exe <path of your executable> -Nvidia -Dlss quality -FrameGen
   ```
   Compare latency and frame pacing as well as the picture. Do not add `-Safe`:
   frame generation needs the line of submissions (`VICTORY_THIN` or
   `VICTORY_ASYNC_SUBMIT`), which `-Safe` does not set.

**What to look at.** Thin edges, foliage and distant geometry for shimmer;
fast camera pans and character silhouettes for ghosting or smearing; the HUD
and menu text for sharpness (the colour without the interface is copied and
tagged on Series X, so a HUD that warps with the scene is a failure to report,
see [dlss.md](dlss.md)); and the frame pacing, since frame generation holds a
frame back.

**Log lines to send.** From each run, copy the console output, in particular:

- the adapter line from step 2 (`host device on the high-performance GPU`,
  with `adapter=...`);
- `upscaling      DLSS ... frame generation ...` and the `display ... through
  the title's FidelityFX path` line;
- `Streamline: DLSS Super Resolution is supported on this GPU` and
  `Streamline loaded (manual hooking, no downloads)`;
- `Streamline: DLSS Super Resolution loaded streamline=... ngx=...`, `the
  direct queue was made through the device proxy`, `our swap chain is
  Streamline's proxy`;
- `FidelityFX: the title's import goes through ours`, `FidelityFX: the title
  made its upscaler`, `FidelityFX: the title's first upscale dispatch`;
- `DLSS: upscaling recorded in place of the title's FidelityFX`;
- the per-second `DLSS per frame: ...` and `DLSS Frame Generation: ...` lines;
- the `DLSS Frame Generation, colour without the interface, last ten lines: ...`
  line (about every ten seconds with frame generation on);
- every `FidelityFX: the title's own upscaling runs: <why>` and any
  `upscaling ... not patched in` line.

Do not put game files, logs or screenshots in the repository.

**How to go back.** Stop passing `-Dlss` and `-FrameGen`. `scripts\play.ps1`
clears the other leftover `VICTORY_*` settings in that window (it keeps the
path settings: `VICTORY_CONFIG`, `VICTORY_GAME_DIR`, `VICTORY_CACHE_DIR`,
`VICTORY_DATA_DIR`, `VICTORY_STREAMLINE_DIR` and `VICTORY_FSR_DIR`), so the
next run is the plain one from step 3. If you started `victory.exe` yourself,
remove `VICTORY_DLSS`, `VICTORY_DLSS_MODE`, `VICTORY_FRAMEGEN`,
`VICTORY_NATIVE_1440P`, `VICTORY_FSR_PATH`, `VICTORY_PC_FSR`,
`VICTORY_STREAMLINE_DIR` and `VICTORY_FSR_DIR` from the environment first.
