<#
.SYNOPSIS
  The UI perf harness of docs/plans/2026-11-24-kaava-look.md (gates K1-K9): builds the desktop
  with the scratch identifier, runs it over a scratch supervisor with a load, drives it over CDP
  (apps\desktop\scripts\ui-perf.mjs) and samples it with perf-sample.ps1.

.DESCRIPTION
  Never touches the user's own Kaava: every build goes to the scratch target
  ($env:TEMP\kaava-look-target) with the identifier ai.kaava.desktop.g7test, and the binaries are
  copied out of it ($env:TEMP\kaava-look\bin-<label>). Every run has its own KAAVA_STATE_DIR and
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
    typical  K9: 8 claude-like, the UI's memory
    echo     K8's echo latency: kaava-echo-bench --scenario flood (its idle case, then under the load; no UI)
    bundle   K7: the bin's built asset sizes (once per bin, not per round)
  Every UI case also counts the DOM outside #panes (K6). Sessions are 160x45 and the window its
  default 1280x820, tab 1 shown.

  The measured window stays out of the user's way: it is moved right of every monitor as soon as
  it exists (restored, never activated), the foreground is handed back if the launch took it (the
  total is printed at the end), and Chromium's occlusion tracking is off so the page stays
  visible and draws. "Focused" is CDP focus emulation. A run whose page is hidden at its start or
  end fails instead of counting.

.EXAMPLE
  .\scripts\ui-perf.ps1 -BuildOnly -Label baseline-12cd364
  .\scripts\ui-perf.ps1 -BuildOnly -Label baseline-12cd364 -Source <a worktree of 12cd364>
  .\scripts\ui-perf.ps1 -Case g7,idle,whole -Rounds 4
  .\scripts\ui-perf.ps1 -Case whole -Rounds 4 -Bin $env:TEMP\kaava-look\bin-baseline-12cd364, $env:TEMP\kaava-look\bin-abc1234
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
  [switch]$LayoutAtStart
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$driver = Join-Path $repo 'apps\desktop\scripts\ui-perf.mjs'
if (-not $Source) { $Source = $repo }
$desktopDir = Join-Path $Source 'apps\desktop'
$scratch = Join-Path $env:TEMP 'kaava-look'
# Cargo where rustup puts it, if it is not on PATH.
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { $env:PATH = (Join-Path $env:USERPROFILE '.cargo\bin') + ';' + $env:PATH }
# `-File` hands a comma list over as one string.
$Case = @($Case | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
$Bin = @($Bin | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
foreach ($c in $Case) { if (@('g7', 'idle', 'whole', 'typical', 'echo', 'bundle') -notcontains $c) { throw "unknown case $c" } }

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
  $env:CARGO_TARGET_DIR = Join-Path $env:TEMP 'kaava-look-target'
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
  $target = Join-Path $env:TEMP 'kaava-look-target'
  foreach ($f in 'kaava-desktop.exe', 'kaava-supervisor.exe', 'conpty.dll', 'OpenConsole.exe') {
    Copy-Item -LiteralPath (Join-Path $target "release\$f") -Destination $dest -Force
  }
  foreach ($f in 'kaava-echo-bench.exe', 'kaava-loadgen.exe') {
    Copy-Item -LiteralPath (Join-Path $target "release-supervisor\$f") -Destination $dest -Force
  }
  # The bin's bundle, as built (K7).
  node $driver bundle (Join-Path $desktopDir 'dist') --out (Join-Path $dest 'bundle.json') --bin $Label | Out-Null
  (git -C $Source rev-parse HEAD).Trim() | Set-Content -LiteralPath (Join-Path $dest 'commit.txt') -Encoding ascii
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
[DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(System.IntPtr h);
[DllImport("user32.dll")] public static extern bool IsIconic(System.IntPtr h);
[DllImport("user32.dll")] public static extern bool ShowWindow(System.IntPtr h, int n);
[DllImport("user32.dll")] public static extern bool SetWindowPos(System.IntPtr h, System.IntPtr after, int x, int y, int cx, int cy, uint flags);
[DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr h, out RECT r);
[DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
[DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(System.IntPtr c);
'@
# Physical pixels, as the window itself uses (per-monitor aware v2).
[void][UiPerf.User32]::SetProcessDpiAwarenessContext([IntPtr]::new(-4))

<#
  The measured window is never where the user can see or type into it: the user works in other
  windows on this PC. As soon as it exists it is moved right of every monitor (same size, not
  activated, never minimized: a minimized page is hidden, and Kaava pauses the tab shown). If the
  launch made it the foreground window (Windows allows that when the user has been idle a while),
  the foreground goes back to the window that had it. Chromium's occlusion tracking is off
  (WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS below), so the page stays visible and draws there.
  Returns how long the window was the foreground window, in ms (0 when it never was).
#>
function Move-WindowAway($p, [IntPtr]$previous) {
  $t = [Diagnostics.Stopwatch]::StartNew()
  do { Start-Sleep -Milliseconds 20; $p.Refresh() } while ($p.MainWindowHandle -eq [IntPtr]::Zero -and $t.Elapsed.TotalSeconds -lt 20)
  $h = $p.MainWindowHandle
  if ($h -eq [IntPtr]::Zero) { throw 'the desktop window never appeared' }
  $x = [UiPerf.User32]::GetSystemMetrics(76) + [UiPerf.User32]::GetSystemMetrics(78) + 400 # right of the virtual screen
  # SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE
  [void][UiPerf.User32]::SetWindowPos($h, [IntPtr]::Zero, $x, 0, 0, 0, 0x0001 -bor 0x0004 -bor 0x0010)
  $frontMs = 0
  if ([UiPerf.User32]::GetForegroundWindow() -eq $h) {
    $frontMs = [int]$t.Elapsed.TotalMilliseconds
    if ($previous -ne [IntPtr]::Zero) { [void][UiPerf.User32]::SetForegroundWindow($previous) }
  }
  return $frontMs
}

# Keeps the window off screen and restored for $seconds (tao or WebView2 may move or show it again
# while it starts); never activates it.
function Wait-Away($p, [int]$seconds) {
  for ($i = 0; $i -lt $seconds; $i++) {
    Start-Sleep -Seconds 1
    $h = $p.MainWindowHandle
    $r = New-Object UiPerf.User32+RECT
    [void][UiPerf.User32]::GetWindowRect($h, [ref]$r)
    $x = [UiPerf.User32]::GetSystemMetrics(76) + [UiPerf.User32]::GetSystemMetrics(78) + 400
    if ([UiPerf.User32]::IsIconic($h) -or $r.L -lt $x) {
      if ([UiPerf.User32]::IsIconic($h)) { [void][UiPerf.User32]::ShowWindow($h, 4) } # SW_SHOWNOACTIVATE: restored where it was (off screen), not activated
      [void][UiPerf.User32]::SetWindowPos($h, [IntPtr]::Zero, $x, 0, 0, 0, 0x0001 -bor 0x0004 -bor 0x0010)
      "  the window came back on screen or minimized after $i s: moved away again"
    }
  }
}

$loads = @{
  g7      = @{ Spec = 'claude-like:8,flood,fill10000,quiet4m'; Sessions = 11; Wait = 8 }
  idle    = @{ Spec = 'idle:9'; Sessions = 9; Wait = 3 }
  whole   = @{ Spec = 'claude-like:8,flood'; Sessions = 9; Wait = 3 }
  typical = @{ Spec = 'claude-like:8'; Sessions = 8; Wait = 3 }
}

function Start-ScratchSupervisor([string]$binDir, [string]$state) {
  $env:KAAVA_STATE_DIR = $state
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

function Invoke-UiRun([string]$binDir, [string]$label, [string]$kase, [int]$round) {
  $name = "run-$kase-$label-r$round"
  $run = Join-Path $Out $name
  New-Item -ItemType Directory -Force (Join-Path $run 'state'), (Join-Path $run 'wv2') | Out-Null
  $state = Join-Path $run 'state'
  $L = $loads[$kase]
  $sup = $null; $p = $null
  # Native programs' stderr is not an error here: exit codes are checked.
  $ErrorActionPreference = 'Continue'
  $errFile = Join-Path $run 'driver.err'
  try {
    $sup = Start-ScratchSupervisor $binDir $state
    $ids = node $driver load $state $binDir $L.Spec '160x45' $run
    if ($LASTEXITCODE -ne 0) { throw "the load failed" }
    "  load $($L.Spec): $ids"
    Start-Sleep -Seconds $L.Wait
    $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $run 'wv2'
    # Chromium hides a page whose window other windows cover (native window occlusion), and Kaava
    # then pauses the tab shown, as when minimized. The window is kept off screen (Move-WindowAway),
    # so occlusion is turned off: the page stays visible.
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$Port --disable-features=CalculateNativeWinOcclusion"
    $previous = [UiPerf.User32]::GetForegroundWindow()
    $p = Start-Process -FilePath (Join-Path $binDir 'kaava-desktop.exe') -PassThru
    Remove-Item Env:WEBVIEW2_USER_DATA_FOLDER, Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
    $frontMs = Move-WindowAway $p $previous
    $script:FrontMs += $frontMs
    if ($frontMs -gt 0) { "  the launch took the foreground for $frontMs ms; handed back" }
    Wait-Away $p $Settle
    $fg = [UiPerf.User32]::GetForegroundWindow() -eq $p.MainWindowHandle
    "  desktop pid $($p.Id) (window in front: $fg, off screen), supervisor pid $($sup.Id)"
    $order = if ($round % 2 -eq 1) { 'A' } else { 'B' }
    $secs = if ($kase -eq 'idle') { $IdleSeconds } else { $Seconds }
    $layoutArgs = if ($Layout) { @('--layout', $Layout) + $(if ($LayoutAtStart) { @('--layout-reload', '1') } else { @() }) } else { @() }
    $measures = node $driver drive $kase (Join-Path $Out "$name.json") --port $Port --state $state --desktop $p.Id --sessions $L.Sessions --order $order --seconds $secs --bin $label --round $round --repo $repo --front $fg @layoutArgs 2>$errFile
    if ($LASTEXITCODE -ne 0) { throw "the driver failed: $(Get-Content $errFile -Raw)" }
    "  $measures"
  } finally {
    if ($p) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; $p.WaitForExit(10000) | Out-Null }
    Start-Sleep -Seconds 2
    Stop-ScratchSupervisor $binDir $state $sup
  }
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
    & (Join-Path $binDir 'kaava-echo-bench.exe') --scenario flood --state-dir $state *> $text
    $m = node $driver echo $text --out (Join-Path $Out "$name.json") --bin $label --round $round
    "  $m"
  } finally {
    Stop-ScratchSupervisor $binDir $state $sup
  }
}

$script:FrontMs = 0
$labels = @{}
foreach ($b in $Bin) { $labels[$b] = ((Split-Path -Leaf $b) -replace '^bin-', '') + $(if ($Layout) { "@$Layout" + $(if ($LayoutAtStart) { '-start' } else { '' }) } else { '' }) }
if ($Case -contains 'bundle') {
  foreach ($b in $Bin) {
    $src = Join-Path $b 'bundle.json'
    if (Test-Path $src) { Copy-Item $src (Join-Path $Out "run-bundle-$($labels[$b])-r1.json"); "bundle $($labels[$b]): " + (Get-Content $src -Raw | ConvertFrom-Json).measures }
    else { "bundle $($labels[$b]): no bundle.json in $b" }
  }
}
for ($r = 1; $r -le $Rounds; $r++) {
  $bins = if ($r % 2 -eq 1) { $Bin } else { @($Bin[($Bin.Count - 1)..0]) }
  foreach ($kase in $Case) {
    if ($kase -eq 'bundle') { continue }
    foreach ($b in $bins) {
      "round $r, $kase, $($labels[$b])"
      try {
        if ($kase -eq 'echo') { Invoke-EchoRun $b $labels[$b] $r } else { Invoke-UiRun $b $labels[$b] $kase $r }
      } catch {
        "  FAILED: $($_.Exception.Message)"
      }
    }
  }
}
"the measured window was the foreground window for $script:FrontMs ms in all (launches that took it, before it was handed back)"
node $driver summary $Out
