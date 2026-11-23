<#
.SYNOPSIS
  Samples CPU and memory of Kaava, VS Code or Windows Terminal, split into the app's own overhead
  and the workload it hosts (Task 12).

.DESCRIPTION
  Groups (see scripts\perf-lib.ps1): UI (kaava-desktop + its WebView2 processes; every Code.exe
  with its extension hosts and helpers; WindowsTerminal.exe), Supervisor (kaava-supervisor.exe),
  Console hosts (conhost.exe / OpenConsole.exe of the sessions) and Programs (shells, claude,
  kaava-loadgen and their children). Processes are found by walking the process tree from the app's
  processes by parent pid; a child counts only if it was created after its parent (pid reuse).

  CPU is the change in each process's kernel + user time between the first and the last snapshot,
  divided by the wall time between them: % of one core (100 = one core busy). Memory is taken at
  every snapshot (-Interval): working set and private bytes, at the end and the most seen.
  Snapshots are one Win32_Process query each (CPU, memory, parent and creation time together).

  For Kaava it also checks the plan's budgets that one sample can check (supervisor memory, and
  with the UI running, Kaava overhead CPU; with -Baseline, the UI CPU added over a baseline run).

.EXAMPLE
  .\scripts\perf-sample.ps1 -App kaava -Seconds 30
  .\scripts\perf-sample.ps1 -App kaava -Seconds 30 -OutJson one-hidden.json
  .\scripts\perf-sample.ps1 -App kaava -Seconds 30 -Baseline one-hidden.json
  .\scripts\perf-sample.ps1 -App vscode -Seconds 30
  .\scripts\perf-sample.ps1 -App wt -Seconds 30
#>
param(
  [Parameter(Mandatory)][ValidateSet('kaava', 'vscode', 'wt')][string]$App,
  [ValidateRange(1, 86400)][int]$Seconds = 30,
  [ValidateRange(1, 3600)][int]$Interval = 5,
  # Kaava: the supervisor whose endpoint file is in this state directory (default: KAAVA_STATE_DIR,
  # else %LOCALAPPDATA%\Kaava). If there is none, every kaava-supervisor.exe counts.
  [string]$StateDir,
  # Kaava: the UI processes to count (default: every kaava-desktop.exe).
  [int[]]$DesktopPid = @(),
  [string]$OutJson,
  [string]$Baseline,
  [int]$Top = 12
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'perf-lib.ps1')

function Get-Snapshot {
  $sw = [Diagnostics.Stopwatch]::StartNew()
  $rows = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name, CreationDate, KernelModeTime, UserModeTime, WorkingSetSize, PrivatePageCount |
    ForEach-Object {
      [pscustomobject]@{
        Pid        = [int]$_.ProcessId
        ParentPid  = [int]$_.ParentProcessId
        Name       = [string]$_.Name
        Created    = if ($null -ne $_.CreationDate) { $_.CreationDate.ToUniversalTime().Ticks } else { $null }
        Cpu        = [int64]$_.KernelModeTime + [int64]$_.UserModeTime
        WorkingSet = [int64]$_.WorkingSetSize
        Private    = [int64]$_.PrivatePageCount
      }
    }
  $sw.Stop()
  [pscustomobject]@{ Rows = @($rows); QueryMs = $sw.Elapsed.TotalMilliseconds }
}

$clock = [Diagnostics.Stopwatch]::StartNew()
function Get-TimedSnapshot {
  $start = $clock.Elapsed.TotalSeconds
  $s = Get-Snapshot
  # The query takes ~0.1-0.3 s; its midpoint is when the snapshot was taken.
  $s | Add-Member -NotePropertyName At -NotePropertyValue (($start + $clock.Elapsed.TotalSeconds) / 2) -PassThru
}

# Which supervisor (Kaava).
$supervisorPids = @()
$supervisorNote = ''
$first = Get-TimedSnapshot
if ($App -eq 'kaava') {
  if (-not $StateDir) { $StateDir = if ($env:KAAVA_STATE_DIR) { $env:KAAVA_STATE_DIR } else { Join-Path $env:LOCALAPPDATA 'Kaava' } }
  $epPath = Join-Path $StateDir 'supervisor.json'
  if (Test-Path -LiteralPath $epPath) {
    $ep = Get-Content -LiteralPath $epPath -Raw | ConvertFrom-Json
    $proc = $first.Rows | Where-Object { $_.Pid -eq [int]$ep.pid -and $_.Name -ieq 'kaava-supervisor.exe' }
    # The endpoint's `started` is FILETIME (100 ns); Win32_Process keeps microseconds.
    $started = if ($proc -and $null -ne $proc.Created) { ([datetime]::new([int64]$proc.Created, 'Utc')).ToFileTimeUtc() } else { $null }
    if ($null -ne $started -and [math]::Abs([int64]$started - [int64]$ep.started) -lt 10) {
      $supervisorPids = @([int]$ep.pid)
      $supervisorNote = "supervisor pid $($ep.pid) from $epPath"
    } else {
      $supervisorNote = "the endpoint in $epPath names no running supervisor; counting every kaava-supervisor.exe"
    }
  } else {
    $supervisorNote = "no endpoint file in $StateDir; counting every kaava-supervisor.exe"
  }
}

$snaps = [System.Collections.Generic.List[object]]::new()
$snaps.Add($first)
$groupsOf = {
  param($rows)
  Get-ProcessGroups -Table $rows -App $App -RootPids $DesktopPid -SupervisorPids $supervisorPids
}
if ((& $groupsOf $first.Rows).Count -eq 0) { throw "No $App processes are running." }
while ($clock.Elapsed.TotalSeconds -lt $first.At + $Seconds) {
  $next = [math]::Min($first.At + $Seconds, $snaps[$snaps.Count - 1].At + $Interval)
  $wait = $next - $clock.Elapsed.TotalSeconds
  if ($wait -gt 0) { Start-Sleep -Milliseconds ([int]($wait * 1000)) }
  $snaps.Add((Get-TimedSnapshot))
}
$last = $snaps[$snaps.Count - 1]
$window = $last.At - $first.At

$groupsFirst = & $groupsOf $first.Rows
$groupsLast = & $groupsOf $last.Rows
$rows = @(Get-CpuRows -Before $first.Rows -After $last.Rows -GroupsBefore $groupsFirst -GroupsAfter $groupsLast)
$totals = @(Get-GroupTotals -Rows $rows -Seconds $window)

# Memory at every snapshot: the most each group used at once.
$peak = @{}
foreach ($s in $snaps) {
  $g = & $groupsOf $s.Rows
  $r = @(Get-CpuRows -Before $s.Rows -After $s.Rows -GroupsBefore $g -GroupsAfter $g)
  foreach ($t in Get-GroupTotals -Rows $r -Seconds 1) {
    $p = $peak[$t.Group]
    if ($null -eq $p) { $peak[$t.Group] = $p = @{ WorkingSet = [int64]0; Private = [int64]0 } }
    $p.WorkingSet = [math]::Max([int64]$p.WorkingSet, [int64]$t.WorkingSet)
    $p.Private = [math]::Max([int64]$p.Private, [int64]$t.Private)
  }
}

$mib = { param($b) [math]::Round($b / 1MB, 1) }
$cores = [Environment]::ProcessorCount
"$App over $([math]::Round($window, 1)) s, $($snaps.Count) snapshots (CPU: % of one core, $cores logical cores; memory MiB)"
if ($supervisorNote) { "  $supervisorNote" }
$totals | ForEach-Object {
  [pscustomobject]@{
    Group              = $_.Group
    Procs              = $_.Processes
    'CPU %'            = [math]::Round($_.CpuPct, 2)
    'Working set'      = & $mib $_.WorkingSet
    'WS max'           = & $mib $peak[$_.Group].WorkingSet
    'Private'          = & $mib $_.Private
    'Private max'      = & $mib $peak[$_.Group].Private
  }
} | Format-Table -AutoSize | Out-String -Width 200

$t = @{}
foreach ($x in $totals) { $t[$x.Group] = $x }
$overheadGroups = if ($App -eq 'kaava') { @('UI', 'Supervisor') } else { @('UI') }
$oh = $totals | Where-Object { $overheadGroups -contains $_.Group }
"App overhead ($($overheadGroups -join ' + ')): CPU {0:N2} % of one core, working set {1} MiB, private {2} MiB" -f `
  ($oh | Measure-Object CpuPct -Sum).Sum, (& $mib ($oh | Measure-Object WorkingSet -Sum).Sum), (& $mib ($oh | Measure-Object Private -Sum).Sum)
$wl = $totals | Where-Object { $overheadGroups -notcontains $_.Group }
"Workload (Console hosts + Programs): CPU {0:N2} % of one core, working set {1} MiB, private {2} MiB" -f `
  ($wl | Measure-Object CpuPct -Sum).Sum, (& $mib ($wl | Measure-Object WorkingSet -Sum).Sum), (& $mib ($wl | Measure-Object Private -Sum).Sum)

$exited = @($rows | Where-Object Exited)
$born = @($rows | Where-Object { $_.New -and -not $_.Exited })
if ($exited.Count -gt 0) { "Note: $($exited.Count) counted process(es) exited during the window; their CPU after the first snapshot is not counted." }
if ($born.Count -gt 0) { "Note: $($born.Count) process(es) started during the window; all of their CPU time is counted." }
$queryMs = ($snaps | Measure-Object QueryMs -Average).Average
"Sampler: one Win32_Process query per snapshot, {0:N0} ms each (its CPU is in WmiPrvSE, not in any group)." -f $queryMs
# Process CPU times advance in scheduler ticks (15.625 ms by default), so each process's figure is
# good to about one tick over the window.
"Resolution: about {0:N2} % of one core per process over this window (one 15.6 ms CPU-time tick)." -f (1.5625 / $window)

''
"Top processes by CPU:"
$rows | Where-Object { -not $_.Exited } | Sort-Object Cpu -Descending | Select-Object -First $Top Group, Name, Pid,
  @{ n = 'CPU %'; e = { [math]::Round($_.Cpu / 1e7 / $window * 100, 2) } },
  @{ n = 'WS MiB'; e = { & $mib $_.WorkingSet } }, @{ n = 'Private MiB'; e = { & $mib $_.Private } } | Format-Table -AutoSize | Out-String -Width 200

$supervisorSessions = 0
$gates = @()
if ($App -eq 'kaava') {
  # Sessions: what each counted supervisor runs directly, console hosts aside.
  $sups = @($groupsLast.Keys | Where-Object { $groupsLast[$_] -eq 'Supervisor' })
  $supervisorSessions = @($last.Rows | Where-Object { $sups -contains $_.ParentPid -and $groupsLast.ContainsKey($_.Pid) -and $groupsLast[$_.Pid] -eq 'Programs' }).Count
  $baseUi = $null
  if ($Baseline) {
    $b = Get-Content -LiteralPath $Baseline -Raw | ConvertFrom-Json
    $baseUi = [double]$b.uiCpuPct
    "Baseline: $Baseline (UI CPU $([math]::Round($baseUi, 2)) %, $($b.sessions) sessions)"
  }
  "Gates (the plan's proposed budgets; $supervisorSessions sessions under the supervisor):"
  $gates = @(Get-KaavaGates -Totals $totals -Sessions $supervisorSessions -BaselineUiCpu $baseUi)
  $gates | Format-Table -AutoSize | Out-String -Width 200
}

if ($OutJson) {
  [pscustomobject]@{
    app = $App; seconds = $window; snapshots = $snaps.Count; sessions = $supervisorSessions
    uiCpuPct = $t['UI'].CpuPct
    groups = $totals | ForEach-Object {
      [pscustomobject]@{
        group = $_.Group; processes = $_.Processes; cpuPct = $_.CpuPct; workingSet = $_.WorkingSet; private = $_.Private
        workingSetMax = $peak[$_.Group].WorkingSet; privateMax = $peak[$_.Group].Private
      }
    }
    gates = $gates
  } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $OutJson -Encoding utf8
  "Wrote $OutJson"
}
