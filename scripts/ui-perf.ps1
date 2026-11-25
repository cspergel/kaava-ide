<#
.SYNOPSIS
  The UI perf harness of docs/plans/2026-11-24-kaava-look.md (gates K1-K9): builds the desktop
  with the scratch identifier, runs it over a scratch supervisor with a load, drives it over CDP
  (apps\desktop\scripts\ui-perf.mjs) and samples it with perf-sample.ps1.

.DESCRIPTION
  Never touches the user's own Kaava: every build goes to the scratch target
  ($env:TEMP\<Scratch>-target; -Scratch is kaava-look by default) with the identifier
  ai.kaava.desktop.g7test, and the binaries are copied out of it ($env:TEMP\<Scratch>\bin-<label>).
  Every run has its own KAAVA_STATE_DIR and
  WebView2 profile under -Out, and only the processes the run started are stopped.

  Cases (each run once per round; with several -Bin, the bins alternate round by round, the order
  flipping every round, as the platform-optimization work did):
    g7       K3 (and K4 once projects exist): 11 sessions (8 claude-like, a flood, a 10 000-line
             history, a quiet 4 MiB Claude-like capture), each case's kaava:switch; click order A
             on odd rounds, B on even ones
    idle     K2: 9 shells at their prompt; the UI's CPU focused (CDP focus emulation) and then
             unfocused, and over 10 s of each: animation frames asked for, style recalcs, layouts,
             task time, kaava:fit and kaava:render marks
    whole    K1, K8's supervisor share: the agents-all-day load (8 claude-like + 1 flood)
    signals  K1 under live signals: the same load with the 8 sessions started as Claude
             sessions, run by a stand-in (kaava-loadgen copied as claude-signals.exe, under
             KAAVA_CLAUDE_PATH in the scratch supervisor's environment): Claude-like output with
             Claude Code's title and cursor signals, so the UI shows them Working and retitles
             each about once a second. K1 counts both cases
    splitc   the split gate (Task 15): whole's load with two claude-like sessions side by side
    splitf   the same with a claude-like session and the flood side by side; each records the UI's
             CPU (to compare with whole's, the same sessions with one tab shown) and the show of
             the tab put into the second pane (kaava:switch)
    floodone splitf's one-tab case: the same load with the flood tab shown alone
    split3c  the multi-pane layouts: whole's load with three claude-like sessions in One + two
    split3f  the same with two claude-like sessions and the flood (the flood in the last pane)
    split4c  whole's load with four claude-like sessions in the grid
    split4f  the same with three claude-like sessions and the flood; each as splitc and splitf
             (the UI's CPU, and the slowest show of the panes resumed, kaava:switch)
    projects K4: 8 sessions in 4 folders (alpha, beta: a flood first and a claude-like; gamma,
             delta: two claude-like); project rows clicked in turn (ui-perf-lib K4_ORDER), each
             switch's kaava:project, floodToFlood, floodToClaude, claudeToFlood
    storm    K5: 20 Claude sessions in 10 folders, each changing state 10 times a second
             (kaava-loadgen copied as claude-storm.exe, under KAAVA_CLAUDE_PATH); over 20 s: the
             chrome's publishes and fits, the state changes the tabs showed, the UI's CPU
    stormheld the same with each state held 332 ms (claude-storm-held.exe), past the supervisor's
             300 ms settle, so the changes reach the UI (about 3 a second per session)
    stormq   K5's comparison: the same 20 sessions' output with no signals (claude-like in shells)
    typical  K9: 8 claude-like, the UI's memory
    echo     K8's echo latency: kaava-echo-bench --scenario flood (its idle case, then under the load; no UI)
    bundle   K7: the bin's built asset sizes (once per bin, not per round)
    startup  Phase 1's E4: from the desktop's launch to its kaava:first-output mark (the first output
             a shown tab drew), over one shell; with -StartupState, the scratch state folder starts
             as a copy of that folder (a prepared state.db: Task 8's restore20)
    idlewake Phase 1's E2: idle's 9 shells; the scratch supervisor's context switches a second over
             -IdleWakeSeconds, from Windows' own per-thread counters (Thread\Context Switches/sec,
             read raw, with Thread\ID Thread and ID Process: only this run's supervisor)
  Every UI case also counts the DOM outside #panes (K6). Sessions are 160x45 and the window its
  default 1280x820, tab 1 shown.

  The measured window stays out of the user's way: it is moved right of every monitor as soon as
  it exists (restored, never activated), and Chromium's occlusion tracking is off so the page
  stays visible and draws. "Focused" is CDP focus emulation. A run whose page is hidden at its
  start or end fails instead of counting.

  The foreground guard watches every UI run from the launch to the stop: every -GuardMs it hands
  the foreground back if the measured window has it, and logs the time it held it
  (<run>.guard.tsv, .guard.json; the summary prints every run's). A run that held it for more than
  -MaxFrontMs in all fails, and two such runs stop the harness. The driver starts only once the
  user has been idle -UserIdleSeconds; input while it measures makes the run a retry. Neither kind
  is counted in the medians.

.EXAMPLE
  .\scripts\ui-perf.ps1 -BuildOnly -Label baseline-12cd364
  .\scripts\ui-perf.ps1 -BuildOnly -Label baseline-12cd364 -Source <a worktree of 12cd364>
  .\scripts\ui-perf.ps1 -Case g7,idle,whole -Rounds 4
  .\scripts\ui-perf.ps1 -Case whole -Rounds 4 -Bin $env:TEMP\kaava-look\bin-baseline-12cd364, $env:TEMP\kaava-look\bin-abc1234
  .\scripts\ui-perf.ps1 -Scratch kaava-p1 -BuildOnly -Label baseline-9d5847a
  .\scripts\ui-perf.ps1 -Scratch kaava-p1 -Case whole,signals,idle,idlewake,startup,g7,echo,bundle -Rounds 4
#>
param(
  [string[]]$Case = @('g7', 'idle', 'whole'),
  [ValidateRange(1, 50)][int]$Rounds = 4,
  # Built bins (from an earlier -BuildOnly). None: build this tree first.
  [string[]]$Bin = @(),
  [switch]$BuildOnly,
  # The bin's label when building (default: the short commit, with -dirty for local changes).
  [string]$Label = '',
  # The tree to build (default: this repo), for example a worktree of the baseline commit.
  [string]$Source = '',
  [string]$Out = '',
  [int]$Port = 9333,
  [int]$Settle = 25,
  # perf-sample's window for whole and typical, and for each half of idle.
  [int]$Seconds = 60,
  [int]$IdleSeconds = 30,
  # The layout preset to measure in (Task 8's switcher: focus or agents); results are labelled
  # <bin>@<layout>. A build without the switcher is measured as it is (the full-width app).
  [ValidateSet('', 'focus', 'agents')][string]$Layout = '',
  # With -Layout: reload the page once the preset is set, so the run starts in it (as with the
  # preset stored), instead of measuring the first shows right after a switch.
  [switch]$LayoutAtStart,
  # The foreground guard (see New-Guard): how often it polls while a run is live, in ms; the most
  # the measured window may hold the foreground in one run before the run fails.
  [ValidateRange(10, 1000)][int]$GuardMs = 50,
  [int]$MaxFrontMs = 200,
  # Measure only while the user is away: the driver starts once there has been no input for this
  # long, waiting at most -UserWaitSeconds; a run with input while it measured is retried up to
  # -Retries times, then skipped. Skipped and retried runs are recorded, never counted.
  [int]$UserIdleSeconds = 10,
  [int]$UserWaitSeconds = 300,
  [int]$Retries = 2,
  # The load generator and echo bench of this bin for every bin (default: each bin's own), so that
  # every bin gets exactly the same load, a mode an older bin's tools lack included.
  [string]$ToolBin = '',
  # The Claude-like sessions of every load: claude-like (spinner redraws), or claude-signals (the
  # same plus Claude Code's signals: a spinner title about once a second, the cursor hidden around
  # each frame; kaava-loadgen of Task 13 on). The echo bench's loads follow it.
  [ValidateSet('claude-like', 'claude-signals')][string]$ClaudeMode = 'claude-like',
  # shots: what the supervisor runs as Claude (KAAVA_CLAUDE_PATH in the scratch supervisor's own
  # environment; a replayer of the Task 3 recordings), the folders the sessions run in, in turn
  # (`;`-separated: projects), and where the screenshots go.
  [string]$ClaudePath = '',
  [string]$Cwds = '',
  [string]$Shots = '',
  # whole, signals, typical: save the page's JavaScript CPU profile over each sample (<run>.cpuprofile).
  [switch]$Profile,
  # The harness's scratch folder under %TEMP% (bins, runs) and, with -target, its cargo target:
  # each piece of work its own, so two never build into or measure from the same one.
  [string]$Scratch = 'kaava-look',
  # startup: the scratch state folder starts as a copy of this one (a prepared state.db).
  [string]$StartupState = '',
  # idlewake: how long the supervisor's context switches are counted, and how often sampled.
  [int]$IdleWakeSeconds = 60,
  [int]$IdleWakeEvery = 5
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$driver = Join-Path $repo 'apps\desktop\scripts\ui-perf.mjs'
$node = (Get-Command node -CommandType Application | Select-Object -First 1).Source
if (-not $Source) { $Source = $repo }
$desktopDir = Join-Path $Source 'apps\desktop'
# The target first: PowerShell's names ignore case, so the next line replaces $Scratch itself.
$targetDir = Join-Path $env:TEMP "$Scratch-target"
$scratch = Join-Path $env:TEMP $Scratch
# Cargo where rustup puts it, if it is not on PATH.
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { $env:PATH = (Join-Path $env:USERPROFILE '.cargo\bin') + ';' + $env:PATH }
# `-File` hands a comma list over as one string.
$Case = @($Case | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
$Bin = @($Bin | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
foreach ($c in $Case) { if (@('g7', 'idle', 'whole', 'signals', 'splitc', 'splitf', 'split3c', 'split3f', 'split4c', 'split4f', 'floodone', 'projects', 'storm', 'stormheld', 'stormq', 'typical', 'echo', 'bundle', 'shots', 'startup', 'idlewake') -notcontains $c) { throw "unknown case $c" } }

function Build-Bin {
  if (-not $Label) {
    $sha = (git -C $Source rev-parse --short HEAD).Trim()
    git -C $Source diff --ignore-cr-at-eol --quiet HEAD -- apps crates Cargo.toml Cargo.lock
    $changed = $LASTEXITCODE -ne 0
    $untracked = @(git -C $Source ls-files --others --exclude-standard -- apps crates)
    $script:Label = $sha + $(if ($changed -or $untracked.Count -gt 0) { '-dirty' } else { '' })
  }
  $dest = Join-Path $scratch "bin-$Label"
  New-Item -ItemType Directory -Force $dest, (Join-Path $scratch 'buildstate') | Out-Null
  # A config file, not inline JSON: Windows PowerShell drops the quotes of a native argument.
  $config = Join-Path $scratch 'g7test.conf.json'
  '{ "identifier": "ai.kaava.desktop.g7test" }' | Set-Content -LiteralPath $config -Encoding ascii
  $saved = @{ CARGO_TARGET_DIR = $env:CARGO_TARGET_DIR; KAAVA_STATE_DIR = $env:KAAVA_STATE_DIR }
  $env:CARGO_TARGET_DIR = $targetDir
  $env:KAAVA_STATE_DIR = Join-Path $scratch 'buildstate'
  Push-Location $desktopDir
  try {
    $log = Join-Path $scratch "build-$Label.log"
    Write-Host "building $Label into $env:CARGO_TARGET_DIR (log $log)"
    # Through cmd: Windows PowerShell turns a native program's stderr into errors, which stop the script.
    cmd /c "pnpm tauri build --no-bundle --config `"$config`" > `"$log`" 2>&1"
    if ($LASTEXITCODE -ne 0) { Get-Content $log -Tail 30 | Write-Host; throw "the build failed (log $log)" }
    # The bench and the load generator, with the supervisor's own profile.
    cmd /c "cargo build --profile release-supervisor -p kaava-supervisor --bin kaava-echo-bench --bin kaava-loadgen >> `"$log`" 2>&1"
    if ($LASTEXITCODE -ne 0) { Get-Content $log -Tail 30 | Write-Host; throw "the tools build failed (log $log)" }
  } finally {
    Pop-Location
    foreach ($k in $saved.Keys) { if ($null -eq $saved[$k]) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue } else { Set-Item "Env:$k" $saved[$k] } }
  }
  $target = $targetDir
  foreach ($f in 'kaava-desktop.exe', 'kaava-supervisor.exe', 'conpty.dll', 'OpenConsole.exe') {
    Copy-Item -LiteralPath (Join-Path $target "release\$f") -Destination $dest -Force
  }
  foreach ($f in 'kaava-echo-bench.exe', 'kaava-loadgen.exe') {
    Copy-Item -LiteralPath (Join-Path $target "release-supervisor\$f") -Destination $dest -Force
  }
  # The bin's bundle, as built (K7).
  node $driver bundle (Join-Path $desktopDir 'dist') --out (Join-Path $dest 'bundle.json') --bin $Label | Out-Null
  # A tree that is not a git checkout (an exported commit) says what it is in BASELINE.txt.
  $commit = cmd /c "git -C `"$Source`" rev-parse HEAD 2>nul"
  if (-not $commit -and (Test-Path (Join-Path $Source 'BASELINE.txt'))) { $commit = Get-Content -LiteralPath (Join-Path $Source 'BASELINE.txt') -Raw }
  "$commit".Trim() | Set-Content -LiteralPath (Join-Path $dest 'commit.txt') -Encoding ascii
  # git's failure on an exported tree is expected: it must not become the script's exit code.
  $global:LASTEXITCODE = 0
  Write-Host "built $dest"
  return $dest
}

if ($Bin.Count -eq 0) { $Bin = @(Build-Bin | Select-Object -Last 1) }
if ($BuildOnly) { return }
if (-not $Out) { $Out = Join-Path $scratch ("perf-" + (Get-Date -Format 'yyyyMMdd-HHmmss')) }
New-Item -ItemType Directory -Force $Out | Out-Null
"results in $Out"

Add-Type -Namespace UiPerf -Name User32 -ErrorAction SilentlyContinue -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
[StructLayout(LayoutKind.Sequential)] public struct LASTINPUTINFO { public uint cbSize; public uint dwTime; }
[DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(System.IntPtr h);
[DllImport("user32.dll")] public static extern bool IsIconic(System.IntPtr h);
[DllImport("user32.dll")] public static extern bool IsWindow(System.IntPtr h);
[DllImport("user32.dll")] public static extern bool ShowWindow(System.IntPtr h, int n);
[DllImport("user32.dll")] public static extern bool SetWindowPos(System.IntPtr h, System.IntPtr after, int x, int y, int cx, int cy, uint flags);
[DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr h, out RECT r);
[DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
[DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(System.IntPtr c);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(System.IntPtr h, out uint pid);
[DllImport("user32.dll")] public static extern bool AttachThreadInput(uint a, uint b, bool attach);
[DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LASTINPUTINFO i);
[DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();

/// The process that owns the foreground window (0 when there is none), and that window.
public static uint ForegroundPid(out System.IntPtr h) {
  h = GetForegroundWindow();
  uint pid = 0;
  if (h != System.IntPtr.Zero) GetWindowThreadProcessId(h, out pid);
  return pid;
}

/// The tick (GetTickCount, ms) of the user's last input anywhere in the session.
public static uint LastInputTick() {
  LASTINPUTINFO i = new LASTINPUTINFO();
  i.cbSize = (uint)Marshal.SizeOf(typeof(LASTINPUTINFO));
  GetLastInputInfo(ref i);
  return i.dwTime;
}

/// How long ago that was, in ms.
public static uint IdleMs() { return unchecked((uint)System.Environment.TickCount - LastInputTick()); }

[DllImport("user32.dll")] public static extern bool BringWindowToTop(System.IntPtr h);
[DllImport("user32.dll")] public static extern void SwitchToThisWindow(System.IntPtr h, bool altTab);

static bool Away(uint ourPid) { System.IntPtr h; return ForegroundPid(out h) != ourPid; }

/// Takes the foreground away from the measured window (`ours`, of process `ourPid`) and gives it
/// to `to`, the window the user had. Never sends input. Windows may refuse a background process's
/// SetForegroundWindow, so each step is tried only while the measured window still has it:
///   1 SetForegroundWindow(to); 2 the same with this thread attached to the foreground thread's
///   input; 3 SwitchToThisWindow(to); 4 last resort: minimize the measured window (Windows then
///   activates the next window) and restore it at once without activating it (its page is hidden
///   for that moment, so that run is spoiled; it fails on its foreground time anyway).
/// Returns the step after which the measured window no longer had the foreground, or -1.
public static int HandBack(System.IntPtr to, System.IntPtr ours, uint ourPid) {
  bool target = to != System.IntPtr.Zero && IsWindow(to);
  if (target) {
    SetForegroundWindow(to);
    if (Away(ourPid)) return 1;
    uint ignored;
    uint fgThread = GetWindowThreadProcessId(GetForegroundWindow(), out ignored);
    uint me = GetCurrentThreadId();
    bool attached = fgThread != 0 && fgThread != me && AttachThreadInput(me, fgThread, true);
    try { SetForegroundWindow(to); BringWindowToTop(to); } finally { if (attached) AttachThreadInput(me, fgThread, false); }
    if (Away(ourPid)) return 2;
    SwitchToThisWindow(to, true);
    System.Threading.Thread.Sleep(5);
    if (Away(ourPid)) return 3;
  }
  if (ours != System.IntPtr.Zero && IsWindow(ours)) {
    ShowWindow(ours, 6); // SW_MINIMIZE: deactivates it, the next window is activated
    ShowWindow(ours, 4); // SW_SHOWNOACTIVATE: restored where it was (off screen), not activated
    if (Away(ourPid)) return 4;
  }
  return -1;
}
'@
# Physical pixels, as the window itself uses (per-monitor aware v2).
[void][UiPerf.User32]::SetProcessDpiAwarenessContext([IntPtr]::new(-4))

<#
  The foreground guard. The measured window is never where the user can see or type into it: the
  user works in other windows on this PC.
  - As soon as the window exists it is moved right of every monitor (same size, not activated,
    never minimized: a minimized page is hidden, and Kaava pauses the tab shown); once a second it
    is put back there if tao or WebView2 moved it, restored without activation if minimized.
  - Every -GuardMs (50 ms) while the run is live (launch, settle, the wait for the user, the
    driver, the stop), if the measured window (any window of the desktop process) is the
    foreground window, the foreground goes straight back to the window the user had last (the one
    in front before the launch, or since), and the result is checked at once.
  - Each poll is logged (t, phase, in front, the last-input tick) to <run>.guard.tsv; ui-perf-lib
    guardRun turns the log into the time the window held the foreground (an upper bound) and the
    run's verdict: more than -MaxFrontMs in all fails the run.
  Chromium's occlusion tracking is off (WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS below), so the page
  stays visible and draws off screen.
#>
function New-Guard($p) {
  [pscustomobject]@{
    P = $p; Pid = [uint32]$p.Id; Handle = [IntPtr]::Zero
    Clock = [Diagnostics.Stopwatch]::StartNew(); AwayAt = -1e9
    Samples = [Collections.Generic.List[string]]::new()
    # How many hand-backs worked at each step of HandBack (1-4), and how many did not (-1).
    Steps = @{ 1 = 0; 2 = 0; 3 = 0; 4 = 0; -1 = 0 }
  }
}

# The window the user had last: any foreground window that is not one of the harness's desktop
# processes, kept across runs (so a run that starts while the previous run's window was briefly in
# front still knows where to give the foreground back).
$script:UserWindow = [IntPtr]::Zero
$script:OurPids = [Collections.Generic.HashSet[uint32]]::new()
function Update-UserWindow {
  $fg = [IntPtr]::Zero
  $fpid = [UiPerf.User32]::ForegroundPid([ref]$fg)
  if ($fg -ne [IntPtr]::Zero -and $fpid -ne 0 -and -not $script:OurPids.Contains($fpid)) { $script:UserWindow = $fg }
}

function Get-AwayX { [UiPerf.User32]::GetSystemMetrics(76) + [UiPerf.User32]::GetSystemMetrics(78) + 400 } # right of the virtual screen

function Add-GuardSample($g, [string]$phase, [bool]$front) {
  $g.Samples.Add(('{0:F1}' -f $g.Clock.Elapsed.TotalMilliseconds) + "`t$phase`t$([int]$front)`t$([UiPerf.User32]::LastInputTick())")
}

# One poll: hand the foreground back if the measured window has it, log, keep the window away.
function Step-Guard($g, [string]$phase) {
  $fg = [IntPtr]::Zero
  $front = [UiPerf.User32]::ForegroundPid([ref]$fg) -eq $g.Pid
  Add-GuardSample $g $phase $front
  if ($front) {
    $step = [UiPerf.User32]::HandBack($script:UserWindow, $fg, $g.Pid)
    $g.Steps[$step]++
    $fg2 = [IntPtr]::Zero
    Add-GuardSample $g $phase ([UiPerf.User32]::ForegroundPid([ref]$fg2) -eq $g.Pid)
  } else {
    Update-UserWindow
  }
  if ($g.Handle -eq [IntPtr]::Zero) {
    $g.P.Refresh()
    if ($g.P.MainWindowHandle -ne [IntPtr]::Zero) {
      $g.Handle = $g.P.MainWindowHandle
      # SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE
      [void][UiPerf.User32]::SetWindowPos($g.Handle, [IntPtr]::Zero, (Get-AwayX), 0, 0, 0, 0x0001 -bor 0x0004 -bor 0x0010)
      $g.AwayAt = $g.Clock.Elapsed.TotalMilliseconds
    }
  } elseif ($g.Clock.Elapsed.TotalMilliseconds - $g.AwayAt -ge 1000) {
    $g.AwayAt = $g.Clock.Elapsed.TotalMilliseconds
    $r = New-Object UiPerf.User32+RECT
    [void][UiPerf.User32]::GetWindowRect($g.Handle, [ref]$r)
    $x = Get-AwayX
    $iconic = [UiPerf.User32]::IsIconic($g.Handle)
    if ($iconic -or $r.L -lt $x) {
      if ($iconic) { [void][UiPerf.User32]::ShowWindow($g.Handle, 4) } # SW_SHOWNOACTIVATE: restored where it was (off screen), not activated
      [void][UiPerf.User32]::SetWindowPos($g.Handle, [IntPtr]::Zero, $x, 0, 0, 0, 0x0001 -bor 0x0004 -bor 0x0010)
      "  the window came back on screen or minimized at $([int]($g.AwayAt / 1000)) s: moved away again"
    }
  }
}

# Polls until $until returns true or $ms have passed (when $ms > 0).
function Watch-Guard($g, [string]$phase, [int]$ms, [scriptblock]$until) {
  $t = [Diagnostics.Stopwatch]::StartNew()
  while ($true) {
    Step-Guard $g $phase
    if ($until -and (& $until)) { return }
    if ($ms -gt 0 -and $t.Elapsed.TotalMilliseconds -ge $ms) { return }
    Start-Sleep -Milliseconds $GuardMs
  }
}

function Get-ToolDir([string]$binDir) { if ($ToolBin) { $ToolBin } else { $binDir } }

$loads = @{
  g7      = @{ Spec = 'claude-like:8,flood,fill10000,quiet4m'; Sessions = 11; Wait = 8 }
  idle    = @{ Spec = 'idle:9'; Sessions = 9; Wait = 3 }
  whole   = @{ Spec = 'claude-like:8,flood'; Sessions = 9; Wait = 3 }
  # The 8 as Claude sessions (the stand-in below), then the flood.
  signals = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 3 }
  typical = @{ Spec = 'claude-like:8'; Sessions = 8; Wait = 3 }
  # The split gate (plan Task 15): whole's load, two panes on screen (two claude-like; one and the flood).
  splitc  = @{ Spec = 'claude-like:8,flood'; Sessions = 9; Wait = 3 }
  splitf  = @{ Spec = 'claude-like:8,flood'; Sessions = 9; Wait = 3 }
  # The multi-pane layouts: three and four panes on screen, claude-like only or with the flood.
  split3c = @{ Spec = 'claude-like:8,flood'; Sessions = 9; Wait = 3 }
  split3f = @{ Spec = 'claude-like:8,flood'; Sessions = 9; Wait = 3 }
  split4c = @{ Spec = 'claude-like:8,flood'; Sessions = 9; Wait = 3 }
  split4f = @{ Spec = 'claude-like:8,flood'; Sessions = 9; Wait = 3 }
  # splitf's one-tab case: the same load with the flood shown alone.
  floodone = @{ Spec = 'claude-like:8,flood'; Sessions = 9; Wait = 3 }
  # K4: the sessions go to the folders in turn (ui-perf-lib K4_LOAD).
  projects = @{ Spec = 'flood,flood,claude-like:6'; Sessions = 8; Wait = 3; Folders = @('alpha', 'beta', 'gamma', 'delta') }
  # K5: 20 sessions in 10 folders (ui-perf-lib K5_FOLDERS), Claude sessions run by the storm stand-in, or shells.
  storm     = @{ Spec = 'claude-session:20'; Sessions = 20; Wait = 3; Folders = @(1..10 | ForEach-Object { 'p{0:D2}' -f $_ }); StandIn = 'claude-storm'; Seconds = 20 }
  stormheld = @{ Spec = 'claude-session:20'; Sessions = 20; Wait = 3; Folders = @(1..10 | ForEach-Object { 'p{0:D2}' -f $_ }); StandIn = 'claude-storm-held'; Seconds = 20 }
  stormq    = @{ Spec = 'claude-like:20'; Sessions = 20; Wait = 3; Folders = @(1..10 | ForEach-Object { 'p{0:D2}' -f $_ }); Seconds = 20 }
  # A shell, then two Claude sessions (the replayer under -ClaudePath), in the folders of -Cwds.
  shots   = @{ Spec = 'idle,claude-session:2'; Sessions = 3; Wait = 3 }
  # Phase 1: one shell, the launch timed to its first output; idle's shells, the supervisor's wakeups.
  startup  = @{ Spec = 'idle'; Sessions = 1; Wait = 3 }
  idlewake = @{ Spec = 'idle:9'; Sessions = 9; Wait = 3 }
}

# The context switches so far of each thread of the supervisor `$supPid` (thread id -> raw count),
# from Windows' own Thread counters: the same data as Get-Counter
# '\Thread(kaava-supervisor*)\Context Switches/sec', read raw. Only that process's threads, by
# ID Process: the user's own supervisor has the same name.
function Get-SupervisorSwitches([int]$supPid) {
  $data = (New-Object Diagnostics.PerformanceCounterCategory 'Thread').ReadCategory()
  $cs = $data['Context Switches/sec']; $tid = $data['ID Thread']; $owner = $data['ID Process']
  $out = @{}
  foreach ($name in @($cs.Keys)) {
    if (-not "$name".StartsWith('kaava-supervisor')) { continue }
    if ($owner[$name].RawValue -ne $supPid) { continue }
    $out["$($tid[$name].RawValue)"] = $cs[$name].RawValue
  }
  return $out
}

# The signals case's Claude: kaava-loadgen of the tool bin copied as claude-signals.exe, which
# then runs that mode when the supervisor starts it with no arguments (kaava-loadgen `stand_in_args`).
function Get-SignalsStandIn([string]$binDir, [string]$mode = 'claude-signals') {
  $dir = Join-Path $Out 'standin'
  New-Item -ItemType Directory -Force $dir | Out-Null
  $exe = Join-Path $dir "$mode.exe"
  Copy-Item -LiteralPath (Join-Path (Get-ToolDir $binDir) 'kaava-loadgen.exe') -Destination $exe -Force
  return $exe
}

function Start-ScratchSupervisor([string]$binDir, [string]$state, [string]$claude = $ClaudePath) {
  $env:KAAVA_STATE_DIR = $state
  if ($claude) { $env:KAAVA_CLAUDE_PATH = $claude }
  $sup = Start-Process -FilePath (Join-Path $binDir 'kaava-supervisor.exe') -ArgumentList 'run' -PassThru -WindowStyle Hidden
  $t = [Diagnostics.Stopwatch]::StartNew()
  while (-not (Test-Path (Join-Path $state 'supervisor.json')) -and $t.Elapsed.TotalSeconds -lt 20) { Start-Sleep -Milliseconds 100 }
  if (-not (Test-Path (Join-Path $state 'supervisor.json'))) { throw "the scratch supervisor did not start ($state)" }
  Start-Sleep -Milliseconds 500
  return $sup
}

function Stop-ScratchSupervisor([string]$binDir, [string]$state, $sup) {
  $env:KAAVA_STATE_DIR = $state
  # It reports on stderr, which Windows PowerShell would turn into a stopping error.
  cmd /c "`"$(Join-Path $binDir 'kaava-supervisor.exe')`" stop >nul 2>&1"
  if ($sup -and -not $sup.WaitForExit(30000)) { Stop-Process -Id $sup.Id -Force -ErrorAction SilentlyContinue }
  Remove-Item Env:KAAVA_STATE_DIR -ErrorAction SilentlyContinue
}

# A native command line for CreateProcess: each argument quoted (Windows PowerShell's Start-Process
# joins an argument array with spaces and no quotes).
function Join-Args([string[]]$a) { ($a | ForEach-Object { '"' + ($_ -replace '"', '\"') + '"' }) -join ' ' }

# One UI run, watched by the guard throughout. Returns the guard's verdict line (ui-perf.mjs guard).
function Invoke-UiRun([string]$binDir, [string]$label, [string]$kase, [int]$round, [int]$attempt) {
  $name = "run-$kase-$label-r$round" + $(if ($attempt -gt 1) { "-a$attempt" } else { '' })
  $run = Join-Path $Out $name
  New-Item -ItemType Directory -Force (Join-Path $run 'state'), (Join-Path $run 'wv2') | Out-Null
  $state = Join-Path $run 'state'
  if ($kase -eq 'startup' -and $StartupState) { Copy-Item -Path (Join-Path $StartupState '*') -Destination $state -Recurse -Force }
  $L = $loads[$kase]
  $sup = $null; $p = $null; $g = $null
  # Native programs' stderr is not an error here: exit codes are checked.
  $ErrorActionPreference = 'Continue'
  $errFile = Join-Path $run 'driver.err'
  $outFile = Join-Path $run 'driver.out'
  try {
    $claude = if ($kase -eq 'signals') { Get-SignalsStandIn $binDir } elseif ($L.StandIn) { Get-SignalsStandIn $binDir $L.StandIn } else { $ClaudePath }
    $sup = Start-ScratchSupervisor $binDir $state $claude
    $spec = $L.Spec -replace 'claude-like', $ClaudeMode
    if ($Cwds) { $env:UI_PERF_CWDS = $Cwds }
    if ($L.Folders) {
      # The case's own project folders, made fresh in the run's directory.
      $folders = @($L.Folders | ForEach-Object { Join-Path $run "p\$_" })
      New-Item -ItemType Directory -Force $folders | Out-Null
      $env:UI_PERF_CWDS = $folders -join ';'
    }
    $ids = node $driver load $state (Get-ToolDir $binDir) $spec '160x45' $run
    Remove-Item Env:UI_PERF_CWDS, Env:KAAVA_CLAUDE_PATH -ErrorAction SilentlyContinue
    if ($LASTEXITCODE -ne 0) { throw "the load failed" }
    "  load $($spec): $ids"
    Start-Sleep -Seconds $L.Wait
    $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $run 'wv2'
    # Chromium hides a page whose window other windows cover (native window occlusion), and Kaava
    # then pauses the tab shown, as when minimized. The window is kept off screen, so occlusion is
    # turned off: the page stays visible.
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$Port --disable-features=CalculateNativeWinOcclusion"
    Update-UserWindow
    # The startup case's reference: the wall clock just before the launch (ui-perf-lib startupMs).
    $launchedAt = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $p = Start-Process -FilePath (Join-Path $binDir 'kaava-desktop.exe') -PassThru
    [void]$script:OurPids.Add([uint32]$p.Id)
    $g = New-Guard $p
    Remove-Item Env:WEBVIEW2_USER_DATA_FOLDER, Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
    Watch-Guard $g 'launch' 20000 { $g.Handle -ne [IntPtr]::Zero }
    if ($g.Handle -eq [IntPtr]::Zero) { throw 'the desktop window never appeared' }
    Watch-Guard $g 'settle' ($Settle * 1000) $null
    # Measure only while the user is away: wait until there has been no input for -UserIdleSeconds
    # (ui-perf-lib idleGate), at most -UserWaitSeconds, else the run is skipped (and retried).
    $waited = [Diagnostics.Stopwatch]::StartNew()
    $gate = 'wait'
    while ($true) {
      $idle = [UiPerf.User32]::IdleMs()
      $gate = if ($idle -ge $UserIdleSeconds * 1000) { 'go' } elseif ($waited.Elapsed.TotalMilliseconds -ge $UserWaitSeconds * 1000) { 'skip' } else { 'wait' }
      if ($gate -ne 'wait') { break }
      Watch-Guard $g 'wait' 1000 $null
    }
    if ($waited.Elapsed.TotalSeconds -ge 1) { "  waited $([int]$waited.Elapsed.TotalSeconds) s for the user to be idle $UserIdleSeconds s: $gate" }
    if ($gate -eq 'go' -and $kase -eq 'idlewake') {
      # No driver: the page is left alone while the supervisor's threads are counted.
      $samples = Join-Path $run 'switches.jsonl'
      $clock = [Diagnostics.Stopwatch]::StartNew()
      $lines = [Collections.Generic.List[string]]::new()
      while ($true) {
        $lines.Add((@{ t = $clock.Elapsed.TotalSeconds; threads = (Get-SupervisorSwitches $sup.Id) } | ConvertTo-Json -Compress))
        if ($clock.Elapsed.TotalSeconds -ge $IdleWakeSeconds) { break }
        Watch-Guard $g 'drive' ($IdleWakeEvery * 1000) $null
      }
      [IO.File]::WriteAllLines($samples, $lines)
      "  " + (node $driver switches $samples --out (Join-Path $Out "$name.json") --bin $label --round $round)
    } elseif ($gate -eq 'go') {
      $fg = [IntPtr]::Zero
      $inFront = [UiPerf.User32]::ForegroundPid([ref]$fg) -eq $g.Pid
      "  desktop pid $($p.Id) (window in front: $inFront, off screen), supervisor pid $($sup.Id)"
      $order = if ($round % 2 -eq 1) { 'A' } else { 'B' }
      $secs = if ($kase -eq 'idle') { $IdleSeconds } elseif ($L.Seconds) { $L.Seconds } else { $Seconds }
      $layoutArgs = if ($Layout) { @('--layout', $Layout) + $(if ($LayoutAtStart) { @('--layout-reload', '1') } else { @() }) } else { @() }
      if ($Profile -and @('whole', 'signals', 'splitc', 'splitf', 'split3c', 'split3f', 'split4c', 'split4f', 'floodone', 'typical', 'storm', 'stormheld', 'stormq') -contains $kase) { $layoutArgs += @('--profile', (Join-Path $Out "$name.cpuprofile")) }
      if ($kase -eq 'shots') { $layoutArgs += @('--shots', $(if ($Shots) { $Shots } else { Join-Path $run 'shots' }), '--shots-queue', '1', '--shots-look', '1') }
      $argv = @($driver, 'drive', $kase, (Join-Path $Out "$name.json"), '--port', "$Port", '--state', $state, '--desktop', "$($p.Id)", '--sessions', "$($L.Sessions)", '--order', $order, '--seconds', "$secs", '--bin', $label, '--round', "$round", '--repo', $repo, '--front', "$inFront", '--launched-at', "$launchedAt") + $layoutArgs
      # The driver runs beside the guard, which keeps polling until it exits.
      $dp = Start-Process -FilePath $node -ArgumentList (Join-Args $argv) -NoNewWindow -PassThru -RedirectStandardOutput $outFile -RedirectStandardError $errFile
      $null = $dp.Handle # without this, Windows PowerShell loses the exit code
      Watch-Guard $g 'drive' 0 { $dp.HasExited }
      $dp.WaitForExit()
      if ($dp.ExitCode -ne 0) { "  the driver failed: $(Get-Content $errFile -Raw)" }
      else { "  $(Get-Content $outFile -Raw)".TrimEnd() }
    }
  } finally {
    if ($p) {
      if ($g) { Step-Guard $g 'stop' }
      Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; $p.WaitForExit(10000) | Out-Null
      if ($g) { Step-Guard $g 'stop' }
    }
    Start-Sleep -Seconds 2
    Stop-ScratchSupervisor $binDir $state $sup
  }
  if (-not $g) { return $null }
  $tsv = Join-Path $Out "$name.guard.tsv"
  [IO.File]::WriteAllLines($tsv, $g.Samples)
  $taken = ($g.Steps.Values | Measure-Object -Sum).Sum
  if ($taken -gt 0) { "  the window was found in front $taken time(s); taken back by SetForegroundWindow $($g.Steps[1]), with attached input $($g.Steps[2]), SwitchToThisWindow $($g.Steps[3]), minimize and restore $($g.Steps[4]); not at all $($g.Steps[-1])" }
  $verdictLine = node $driver guard $tsv --out (Join-Path $Out "$name.guard.json") --run (Join-Path $Out "$name.json") --max-front-ms $MaxFrontMs --attempt $attempt --retries $Retries
  "  guard: $verdictLine"
  return $verdictLine
}

function Invoke-EchoRun([string]$binDir, [string]$label, [int]$round) {
  $name = "run-echo-$label-r$round"
  $state = Join-Path (Join-Path $Out $name) 'state'
  New-Item -ItemType Directory -Force $state | Out-Null
  $ErrorActionPreference = 'Continue'
  $text = Join-Path $Out "$name.txt"
  $sup = $null
  try {
    $sup = Start-ScratchSupervisor $binDir $state
    # The flood scenario measures the idle case first, then under the load.
    $tools = Get-ToolDir $binDir
    $modeArgs = if ($ClaudeMode -ne 'claude-like') { @('--claude-mode', $ClaudeMode) } else { @() }
    & (Join-Path $tools 'kaava-echo-bench.exe') --scenario flood --state-dir $state --loadgen (Join-Path $tools 'kaava-loadgen.exe') @modeArgs *> $text
    $m = node $driver echo $text --out (Join-Path $Out "$name.json") --bin $label --round $round
    "  $m"
  } finally {
    Stop-ScratchSupervisor $binDir $state $sup
  }
}

$labels = @{}
foreach ($b in $Bin) { $labels[$b] = ((Split-Path -Leaf $b) -replace '^bin-', '') + $(if ($Layout) { "@$Layout" + $(if ($LayoutAtStart) { '-start' } else { '' }) } else { '' }) }
if ($Case -contains 'bundle') {
  foreach ($b in $Bin) {
    $src = Join-Path $b 'bundle.json'
    if (Test-Path $src) { Copy-Item $src (Join-Path $Out "run-bundle-$($labels[$b])-r1.json"); "bundle $($labels[$b]): " + (Get-Content $src -Raw | ConvertFrom-Json).measures }
    else { "bundle $($labels[$b]): no bundle.json in $b" }
  }
}
$failedForeground = 0
for ($r = 1; $r -le $Rounds; $r++) {
  $bins = if ($r % 2 -eq 1) { $Bin } else { @($Bin[($Bin.Count - 1)..0]) }
  foreach ($kase in $Case) {
    if ($kase -eq 'bundle') { continue }
    foreach ($b in $bins) {
      # A run the user interrupted (input while it measured) is retried, up to -Retries times, then
      # skipped (ui-perf-lib guardNext); every attempt keeps its files, and only an ok one counts.
      for ($attempt = 1; ; $attempt++) {
        "round $r, $kase, $($labels[$b])" + $(if ($attempt -gt 1) { ", attempt $attempt" } else { '' })
        $next = 'count'
        try {
          if ($kase -eq 'echo') { Invoke-EchoRun $b $labels[$b] $r }
          else {
            $verdictLine = $null
            Invoke-UiRun $b $labels[$b] $kase $r $attempt | ForEach-Object { if ("$_".StartsWith('{"verdict"')) { $verdictLine = "$_" } else { $_ } }
            if ($verdictLine) { $next = ($verdictLine | ConvertFrom-Json).next }
          }
        } catch {
          "  FAILED: $($_.Exception.Message)"
        }
        if ($next -eq 'fail') { $failedForeground++; "  FAILED: the measured window held the foreground for more than $MaxFrontMs ms; not counted" }
        if ($next -eq 'skip') { "  SKIPPED: the user was active through $attempt attempt(s); not counted" }
        if ($next -ne 'retry') { break }
        "  the user was active: not counted, retrying"
      }
      if ($failedForeground -ge 2) { throw "two runs held the foreground for more than $MaxFrontMs ms: stopping, so no window of the harness keeps taking the user's place" }
    }
  }
}
node $driver summary $Out
