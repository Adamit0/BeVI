# BeVI Build

A compatibility layer that runs an Xbox Series title natively on Windows from
files the user supplies, tuned for **NVIDIA GeForce cards** (RTX 50 laptops
included). The goal: the world at 30 frames a second without giving up the
picture. It is not there yet.

**This repository contains no game files, code or assets.** You need your own
copy of the game. It is not affiliated with or endorsed by the game's developer
or publisher.

## Where it stands (2026-11-29)

Tested on one machine: Windows 11, Intel Core Ultra 7, 32 GB of DDR5, RTX 5070 Ti
Laptop (12 GB), the game on an external USB SSD, the Series X profile.

| | |
|---|---|
| Menus, videos, loading screens | 30 fps |
| The world (first mission), `-Nvidia` | about 50-130 ms a frame (8-20 fps), depending on the scene and on how much memory is left |
| The card's own time per frame in the world | about 56 ms with `-Render1080p`, 27 ms with `-RenderHeight 720` |
| Loading into the world | about 50 s, much less on later runs with `-ReadCache` |
| Memory | 32 GB works; with less free RAM long frames come after a few minutes |

What is known to be wrong:

- Textures of what just came into view appear late while the title streams.
- The first run with a new driver or a new build stutters while the driver makes
  pipelines (`victory warm` makes them ahead).
- Rooms with little direct light are darker without `-RayTracing` (the stand-in for
  its indirect light sees only what is on screen: no sky through a window behind the
  camera); night rooms stay nearly black.
- Memory: the world takes 25-26 GB of the PC's memory; with 32 GB little is left
  and the title waits on the disk more (textures late, loading mid-scene).
- Some faces in cutscenes (the woman with sunglasses) look speckled.
- Mouths and brows do not move (eyes do): the face rigs' deformation stays at rest
  ([docs/findings.md](docs/findings.md)).
- Two of the console's ways to make pipelines from compiled programs (device
  methods 0x1c8 and 0x218) are not done; the title draws without them by
  another way. 0x218 can be tried with `VICTORY_NATIVE_COMPUTE=1`, but the
  world comes out grey with it.

## How to run it

You need Windows 10/11 x64, a CPU with AVX2, a Direct3D 12 GPU with shader
model 6.6 and mesh shaders, Rust (the toolchain is pinned), the MSVC build
tools, and your own dump of the title.

```powershell
git clone https://github.com/PainDe0Mie/BeVI
cd BeVI
copy victory.example.toml victory.toml      # then set your paths, outside this folder
cargo build --locked --profile diag -p victory --features diagnostics
scripts\play.ps1 -Exe <path of your copy's executable> -Nvidia -ReadCache local
```

`scripts\play.ps1` options:

| Option | What it does |
|---|---|
| `-Nvidia` | The settings for GeForce cards: the faster ways (textures sent ahead included), the driver's background shader work off, title buffer copies on the card, and `-Render1080p` |
| `-Render1080p` | The output at 2560x1440 and the scene drawn at 1920x1080, scaled up by the title's own temporal pass: the card works 40-45 ms a frame instead of 53 |
| `-RenderHeight 720`, `900` or `1080` | As `-Render1080p`, the scene drawn at 1280x720 or 1600x900: the card works about half as long as at 1080p, the picture is softer. The frame is then held by the CPU side, not the card. `1080` is the same as `-Render1080p` |
| `-Dlss quality` (or `balanced`, `performance`, `ultraperformance`, `dlaa`) | DLSS in place of the title's FidelityFX upscaling, the scene at that mode's scale in a 1440p output. Experimental, untested on hardware in BeVI; `-Render1080p`/`-RenderHeight` stay set as the fallback if DLSS does not start. See [docs/dlss.md](docs/dlss.md) |
| `-FrameGen` | DLSS Frame Generation (2x) on the present; needs `-Dlss`, the line of submissions (`VICTORY_THIN` or `VICTORY_ASYNC_SUBMIT`, which `-Safe` does not set), an RTX 40 or later, and hardware-accelerated GPU scheduling |
| `-Streamline <folder>` | The folder with `sl.interposer.dll` and NVIDIA's DLSS DLLs (`VICTORY_STREAMLINE_DIR`) |
| `-ReadCache local` | Keeps what the title streams from its archives in `victory-read-cache` in your local app data (the system disk): the world comes about 80 s sooner, and later runs stream less from a slow or USB disk. `game` puts it in the game's folder (only useful if that disk is fast), `<folder>` where you want, `off` turns it off. `VICTORY_READ_CACHE_GB` bounds it (32 GB by default) |
| `-Safe` | Without the newest, faster ways: try it first when something is wrong |
| `-RayTracing` | The title's ray-traced indirect light: lit interiors, less than half the speed (3.5 fps against 8-9 in one run) |
| `-More @{...}` | Any other `VICTORY_...` setting |

On a laptop with two GPUs the title runs on the one Windows ranks fastest (the
RTX, not the integrated one).

Before the first run, ahead of time (both can be stopped and go on later):

```powershell
target\diag\victory.exe shaders <the shader archives>   # every shader translated, minutes
target\diag\victory.exe warm --used                     # pipelines earlier runs drew with, for a new driver or build
```

Commands, debugging switches and the base project's own description:
[docs/README-fxceless.md](docs/README-fxceless.md). Every `VICTORY_...` switch is
described in a comment where it is read.

## What is different here

The reasons and the measurements are in [docs/findings.md](docs/findings.md).

- **NVIDIA first**: the title runs on the discrete GPU of hybrid laptops, and the
  settings that broke the picture on GeForce are left out by `-Nvidia`.
- **A persistent read cache** for the title's streamed archives
  (`VICTORY_READ_CACHE`): on a slow or USB disk the reads that the title asks again
  and again (more than 80% of them in the world) come from a faster disk instead. Each
  streaming worker reads it through a handle of its own (one shared handle let one
  read through at a time), and the workers run below the title's threads.
- **A 1440p output drawn at 1080p** by the title's own upscaler.
- **List calls are written down, not carried out, on the title's threads**
  (`VICTORY_THIN`), and submissions are prepared by threads of ours and joined.
- **The card waits, not the preparing thread**: a submission whose descriptor
  records are still being copied goes to the queue at once, behind a wait of the
  card for them (`VICTORY_HEAP_WAIT_CARD`, 2026-11-29): 4-8 ms off a world frame.
- **Textures streaming in do not hold up the other recording threads**: a texture's
  staging buffer is made and zeroed outside the lock of the table of them
  (`VICTORY_STAGING_OUTSIDE`, 2026-11-29); recording threads waited up to 74 ms behind it.
- **Recording threads share fewer contended locks**: each remembers the loose windows and
  descriptor views it found, and table slots take a COM hold only when their resource
  changes (`VICTORY_QUICK_LOOSE`, `VICTORY_QUICK_VIEWS`, `VICTORY_KEEP_REF`, 2026-11-29).
- **Fewer command lists held for nothing**: a list of the threads that translate the
  title's calls takes a host list only when its recording begins, not right after its
  submission (`VICTORY_BACK_HOSTS_LATE`, 2026-11-29). That is about 350 fewer host
  lists, 0.5 GB less heap and 0.9 GB less private memory in the world. A list's prelude
  (the transitions run before it) records into the list's own allocator
  (`VICTORY_PRELUDE_SHARED`): 0.7 GB less of the driver's heap. A list that ran goes
  back to the idle ones after 8 settled flights instead of 64, and what it named is still
  kept the 64 (`VICTORY_LIST_LAG`): 650 fewer host lists, 0.6 GB less heap and about
  1 GB less private memory. A title list closed with nothing recorded in it gets no host
  list (`VICTORY_THIN_EMPTY`): 420 fewer host lists, 0.2 GB less heap.
- Copies of title memory read outside buffers (windows) are cut on a 1 MiB grid, and a
  root view's window starts at the view (`VICTORY_WINDOW_KB`, `VICTORY_WINDOW_TAILS`):
  0.6 GB less of host copies, 0.95 GB less memory shared with the card.
- **Card copies**: only the changed ones are looked at; descriptor slots come back
  when the lists that used them have run.
- **No stall every few seconds**: the memory figures and the log lines are put
  together and written by threads of their own, not by the thread that shows
  frames (it lost 34-57 ms there every 5 s).
- **64-lane compute programs on 32-lane cards**: the console runs compute in
  waves of 64, GeForce cards in waves of 32. Programs that need the whole wave
  (ballots, first-lane reads, shared memory between lanes) are split in two
  halves that meet at group barriers, including groups of several waves; all
  eight such programs of the first mission now run (water, lit faces, and since
  2026-11-28 the mip chain of see-through surfaces, `2da4beb386509b77`, whose
  sampler is built past a branch that skips when no lane is left). Only the
  ray-tracing structure builder is still dropped, on purpose.
- **Frame record and replay** with per-pass times ([docs/replay.md](docs/replay.md)).
- **The title's view heap fits NVIDIA's cap**: `-Nvidia` changes one constant of the
  title's at load (`VICTORY_TITLE_PATCH`), the blocks of views it hands out each frame,
  216 to 92, so its 1,245,184 views become 737,280 under the 1,000,000 an NVIDIA heap
  holds (2026-11-30).
- **Constant buffer views off 256 bytes** in the title's heap get copies of their own
  instead of null views (`VICTORY_CONSTANT_MIRRORS_MB`, 2026-11-30).

## Credits

This is a tree of other people's work with more on top. The history is kept, and
commits taken from elsewhere name the commit and its author.

- **VIctory** by Marvisak and its contributors: the loader, the runtime services,
  the Direct3D 12 back end and the shader recompiler.
- **fxceless/victory-fork** and the people whose pull requests it carries.
- **avatarmanz/VIctory-7900XTX**: the speed work this build started from.
- **DexNom**: ray tracing fixes, sparse textures, the 1440p output.
- **readmet3xt-lab** of [trustno1-coder/VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA):
  the DLSS and Streamline work this build follows.
- **Belobug**: the ambient light idea, pipeline workers, renderer ports.
- **myokex**, **Spexivus**, **joroyt**, **tightfall**, **Joshua Odom**,
  **Geckomacabre**, **cxy0072019-sketch**, **romainhedouin**, **FQY55kai**.
- Changes made with [Claude Code](https://claude.com/claude-code).

## License

GPL-3.0-or-later. See [LICENSE](LICENSE); the one file that is not covered is
named in [docs/asset-policy.md](docs/asset-policy.md).
