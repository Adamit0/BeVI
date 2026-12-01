# Starts the title with the settings this fork is played with (README.md, "How to run it").
#   scripts\play.ps1 -Exe <path of your own copy's executable>
# -Safe         without the newer, faster ways (the first thing to try when something is wrong)
# -Nvidia       for GeForce cards: the faster ways (textures sent ahead too since 2026-11-28:
#               in an A/B half as many blocks that blink or pop, frames the same), the driver's
#               background shader work off, and every title buffer copy on the card (RTX 5070 Ti laptop, 2026-11-26: 113 ms a frame against 127 with
#               -Safe, for 1.6 GB more memory); with -Safe as well, -Safe's settings; and
#               -Render1080p
# -Render1080p  the title's output at 2560x1440 instead of 3840x2160, its scene drawn at
#               1920x1080 and scaled up by its own temporal pass (DexNom's patch, the one
#               retail build): the card worked 40-45 ms a frame instead of 53. Undone with
#               -More @{VICTORY_RENDER_1080P='0'}; VICTORY_NATIVE_1440P='1' draws the scene at 1440p
# -RenderHeight 720, 900 or 1080: the scene drawn at 1280x720, 1600x900 or 1920x1080 instead
#               (output still 1440p): at 720p the card worked 27 ms a frame instead of 56 (2026-11-28),
#               a softer picture
# -Dlss         quality, balanced, performance, ultraperformance or dlaa: DLSS in place of the
#               title's FidelityFX upscaling, the scene at that mode's scale in a 1440p output
#               (VICTORY_DLSS=1, VICTORY_DLSS_MODE, VICTORY_NATIVE_1440P=1; experimental,
#               untested on hardware in BeVI, docs/dlss.md). With it, the DLSS mode sets the
#               scene's size; -Render1080p and -RenderHeight stay set for if DLSS does not start
# -FrameGen     DLSS Frame Generation (2x) on the present (VICTORY_FRAMEGEN=1): needs -Dlss,
#               an RTX 40 or later, and hardware-accelerated GPU scheduling, and the line of
#               submissions (VICTORY_THIN or VICTORY_ASYNC_SUBMIT, which -Safe does not set)
# -Streamline   the folder with sl.interposer.dll, its plugins and NVIDIA's DLSS DLLs
#               (VICTORY_STREAMLINE_DIR)
# -RayTracing   the title's own ray-traced indirect light: lit interiors, less than half the speed
# -Build        target\diag (the default, the build all measurements are of) or target\release
# -More         other settings: -More @{VICTORY_PANEL='1'}
# -Victory      the path of a victory.exe built elsewhere (cargo --target-dir)
# -ReadCache    keeps what the title streams from its archives in a cache folder on a faster
#               disk, so later runs read it from there: 'local' (victory-read-cache in your
#               local app data, on the system disk: best when the game is on a slow or USB disk),
#               'game' (victory-read-cache in the game's folder), a folder of your choice, or 'off'.
#               VICTORY_READ_CACHE_GB bounds it (32)
# Run it from a normal window, not as administrator: the driver then keeps its shader cache elsewhere.
param(
    [Parameter(Mandatory)][string]$Exe,
    [switch]$Safe,
    [switch]$Nvidia,
    [switch]$Render1080p,
    [ValidateSet(0, 720, 900, 1080)][int]$RenderHeight = 0,
    [ValidateSet('quality', 'balanced', 'performance', 'ultraperformance', 'dlaa')][string]$Dlss = '',
    [switch]$FrameGen,
    [string]$Streamline = '',
    [switch]$RayTracing,
    [ValidateSet('diag', 'release')][string]$Build = 'diag',
    [hashtable]$More = @{},
    [string]$Victory = '',
    [string]$ReadCache = ''
)
$settings = @{
    VICTORY_TEXTURE_NO_WAIT = '1'; VICTORY_RELAY = '2'; VICTORY_WIDE_BACK = '1'; VICTORY_CARD_REHASH_RUNS = '1'
    VICTORY_JOIN_COPIES = '1'; VICTORY_INDIRECT_WINDOW = '1'; VICTORY_RELAY_COPY = '1'; VICTORY_CARD_STEPS = '2'
    VICTORY_INDIRECT_BATCH = '2'; VICTORY_MAP_THREADS = '1'; VICTORY_TITLE_PRIORITIES = '0'; VICTORY_CARD_AWAKE = '1'
    VICTORY_SHOW_AFTER = '1'; VICTORY_AMBIENT = '2.5'; VICTORY_D3D12_DRED = 'light'
}
if ($Nvidia) {
    $settings.VICTORY_D3D12_BACKGROUND = '0'; $settings.VICTORY_CARD_BUFFERS_MIN_KB = '64'
    $settings.VICTORY_CARD_BUFFERS_MB = '1280'
    # Fewer transient view chunks in the title (216 -> 92), so its view heap fits the host's
    # 1,000,000-view cap: past it, the views a frame uses read null (docs/findings.md).
    $settings.VICTORY_TITLE_PATCH = '0x43a4864=d8:5c'
}
if ($Safe -or $Nvidia) {
    $settings.VICTORY_UNDER_WIDE = '0'; $settings.VICTORY_LAND_ECHO = '0'
}
if (-not $Safe) {
    $settings.VICTORY_THIN = '1'; $settings.VICTORY_JOIN_PARTS = '8'
    $settings.VICTORY_UPLOAD_AHEAD = '1'
}
if ($FrameGen -and -not $Dlss) {
    Write-Host "-FrameGen needs -Dlss (quality, balanced, performance, ultraperformance or dlaa)."; return
}
# Kept with -Dlss too: the fallback if DLSS does not start (run.rs ignores them and says so while an upscaler is active).
if ($Render1080p -or $Nvidia) { $settings.VICTORY_RENDER_1080P = '1' }
if ($RenderHeight) { $settings.VICTORY_RENDER_HEIGHT = "$RenderHeight" }
if ($Dlss) {
    $settings.VICTORY_DLSS = '1'; $settings.VICTORY_DLSS_MODE = $Dlss
    $settings.VICTORY_NATIVE_1440P = '1'
}
if ($FrameGen) { $settings.VICTORY_FRAMEGEN = '1' }
if ($Streamline) {
    if (-not (Test-Path $Streamline -PathType Container)) {
        Write-Host "No folder $Streamline (the folder with sl.interposer.dll)."; return
    }
    $settings.VICTORY_STREAMLINE_DIR = (Resolve-Path $Streamline).Path
}
if ($RayTracing) { $settings.VICTORY_BVH_BUILDER = '1' }
if ($ReadCache) {
    $settings.VICTORY_READ_CACHE = switch ($ReadCache) {
        'game' { '1' }
        'local' { Join-Path $env:LOCALAPPDATA 'victory-read-cache' }
        'off' { '0' }
        default { $ReadCache }
    }
}
foreach ($k in $More.Keys) { $settings[$k] = $More[$k] }
if ($FrameGen -and -not ($settings.VICTORY_THIN -eq '1' -or $settings.VICTORY_ASYNC_SUBMIT -eq '1')) {
    Write-Host "-FrameGen needs the line of submissions: -Safe sets neither VICTORY_THIN nor VICTORY_ASYNC_SUBMIT; set one with -More."
    return
}

$victory = if ($Victory) { $Victory } else { Join-Path $PSScriptRoot "..\target\$Build\victory.exe" }
if (-not (Test-Path $victory)) { Write-Host "No $victory. Build it first (README.md)."; return }
if (-not (Test-Path $Exe)) { Write-Host "No $Exe."; return }
# (Other settings left over in this window go; where your files are stays.)
$paths = 'VICTORY_CONFIG', 'VICTORY_GAME_DIR', 'VICTORY_CACHE_DIR', 'VICTORY_DATA_DIR', 'VICTORY_STREAMLINE_DIR', 'VICTORY_FSR_DIR'
Get-ChildItem Env:VICTORY_* | Where-Object { $_.Name -notin $paths } | ForEach-Object { Remove-Item "Env:$($_.Name)" }
foreach ($k in $settings.Keys) { Set-Item "Env:$k" $settings[$k] }
$Exe = (Resolve-Path $Exe).Path
Push-Location (Join-Path $PSScriptRoot '..')   # victory.toml is looked for here
try { & $victory run $Exe --execute } finally { Pop-Location }
