<#
  Pure functions behind scripts\perf-sample.ps1 (tested by scripts\perf-lib.tests.ps1, which
  `cargo test -p kaava-supervisor --test perf_sample_script` runs).

  A process table row: Pid, ParentPid, Name, Created (UTC ticks, or $null if unknown), Cpu (kernel +
  user time, 100 ns ticks), WorkingSet and Private (bytes).

  Groups:
    UI             the app's own processes (Kaava: kaava-desktop and its WebView2 msedgewebview2
                   processes; VS Code: every Code.exe, its extension hosts, language servers and
                   other helpers; Windows Terminal: WindowsTerminal.exe)
    Supervisor     kaava-supervisor.exe
    Console hosts  conhost.exe / OpenConsole.exe hosting the sessions
    Programs       what runs in the sessions (shells, claude, kaava-loadgen) and their children
#>

$script:ConsoleHosts = @('conhost.exe', 'OpenConsole.exe')

function Get-AppRootNames([string]$App) {
  switch ($App) {
    'kaava' { @('kaava-desktop.exe') }
    'vscode' { @('Code.exe') }
    'wt' { @('WindowsTerminal.exe') }
    default { throw "unknown app $App" }
  }
}

function Test-IsConsoleHost([string]$Name) {
  foreach ($h in $script:ConsoleHosts) { if ($Name -ieq $h) { return $true } }
  return $false
}

<#
  Assigns each process of the app's tree to a group. Returns a hashtable pid -> group.

  The tree is walked from the roots by parent pid. A parent pid is only a number: once a parent has
  exited, its pid can be reused, and the processes it started then look like children of the new
  owner. So a process counts as a child only if it was created no earlier than its parent; one whose
  creation time (or whose parent's) is unknown is not followed.

  $RootPids: the app's processes to start from (default: every process with the app's exe name).
  $SupervisorPids: the supervisors to count (kaava only; default: every kaava-supervisor.exe). One
  not in the list is left out with its sessions (another state directory's).
#>
function Get-ProcessGroups {
  param(
    [Parameter(Mandatory)][object[]]$Table,
    [Parameter(Mandatory)][ValidateSet('kaava', 'vscode', 'wt')][string]$App,
    [int[]]$RootPids = @(),
    [int[]]$SupervisorPids = @()
  )
  $byPid = @{}
  $children = @{}
  foreach ($p in $Table) {
    $byPid[[int]$p.Pid] = $p
    $pp = [int]$p.ParentPid
    if (-not $children.ContainsKey($pp)) { $children[$pp] = [System.Collections.Generic.List[object]]::new() }
    $children[$pp].Add($p)
  }
  $rootNames = Get-AppRootNames $App
  # The supervisors counted: those given, else every one running (kaava only).
  $supervisors = @(if ($App -ne 'kaava') { } elseif ($SupervisorPids.Count -gt 0) { $SupervisorPids } else {
      $Table | Where-Object { $_.Name -ieq 'kaava-supervisor.exe' } | ForEach-Object { [int]$_.Pid } })
  # Children that are really children (see above).
  $kids = {
    param($parent)
    $list = $children[[int]$parent.Pid]
    if ($null -eq $list -or $null -eq $parent.Created) { return }
    foreach ($c in $list) {
      if ($c.Pid -ne $parent.Pid -and $null -ne $c.Created -and $c.Created -ge $parent.Created) { $c }
    }
  }
  $groups = @{}
  $queue = [System.Collections.Generic.Queue[object]]::new()
  $roots = if ($RootPids.Count -gt 0) {
    $RootPids | ForEach-Object { $byPid[$_] } | Where-Object { $null -ne $_ }
  } else {
    $Table | Where-Object { $rootNames -contains $_.Name }
  }
  foreach ($s in $supervisors) { if ($byPid.ContainsKey($s)) { $queue.Enqueue(@($byPid[$s], 'Supervisor')) } }
  foreach ($r in $roots) { $queue.Enqueue(@($r, 'UI')) }
  while ($queue.Count -gt 0) {
    $item = $queue.Dequeue()
    $p = $item[0]
    $group = $item[1]
    if ($groups.ContainsKey([int]$p.Pid)) { continue }
    $groups[[int]$p.Pid] = $group
    $myKids = @(& $kids $p)
    # A pty owner (the supervisor, VS Code's pty host, Windows Terminal) starts each session's
    # console host and program side by side; its other children are its own helpers.
    $ptyOwner = $group -eq 'Supervisor' -or @($myKids | Where-Object { Test-IsConsoleHost $_.Name }).Count -gt 0
    foreach ($c in $myKids) {
      $cg = if (Test-IsConsoleHost $c.Name) {
        'Console hosts'
      } elseif ($group -eq 'Console hosts' -or $group -eq 'Programs') {
        'Programs'
      } elseif ($c.Name -ieq 'kaava-supervisor.exe') {
        if ($supervisors -contains [int]$c.Pid) { 'Supervisor' } else { $null }
      } elseif ($ptyOwner -and -not ($rootNames -contains $c.Name)) {
        'Programs'
      } else {
        'UI'
      }
      if ($null -ne $cg) { $queue.Enqueue(@($c, $cg)) }
    }
  }
  return $groups
}

<#
  CPU used by each counted process between two snapshots, in 100 ns ticks. A process is the same
  in both only if its pid and creation time match (a reused pid is a new process). One that started
  during the window used all of its CPU time in it. One that exited during the window is reported
  with Cpu $null: its last CPU time is unknown.
#>
function Get-CpuRows {
  param(
    [Parameter(Mandatory)][object[]]$Before,
    [Parameter(Mandatory)][object[]]$After,
    [Parameter(Mandatory)][hashtable]$GroupsBefore,
    [Parameter(Mandatory)][hashtable]$GroupsAfter
  )
  $key = { param($p) '{0}@{1}' -f $p.Pid, $p.Created }
  $old = @{}
  foreach ($p in $Before) { if ($GroupsBefore.ContainsKey([int]$p.Pid)) { $old[(& $key $p)] = $p } }
  $seen = @{}
  foreach ($p in $After) {
    if (-not $GroupsAfter.ContainsKey([int]$p.Pid)) { continue }
    $k = & $key $p
    $seen[$k] = $true
    $was = $old[$k]
    [pscustomobject]@{
      Pid        = [int]$p.Pid
      Name       = $p.Name
      Group      = $GroupsAfter[[int]$p.Pid]
      Cpu        = if ($null -ne $was) { [int64]$p.Cpu - [int64]$was.Cpu } else { [int64]$p.Cpu }
      New        = $null -eq $was
      Exited     = $false
      WorkingSet = [int64]$p.WorkingSet
      Private    = [int64]$p.Private
    }
  }
  foreach ($k in $old.Keys) {
    if ($seen.ContainsKey($k)) { continue }
    $p = $old[$k]
    [pscustomobject]@{
      Pid = [int]$p.Pid; Name = $p.Name; Group = $GroupsBefore[[int]$p.Pid]; Cpu = $null
      New = $false; Exited = $true; WorkingSet = [int64]0; Private = [int64]0
    }
  }
}

<# Per-group totals: processes, CPU % of one core over $Seconds, working set and private bytes. #>
function Get-GroupTotals {
  param([Parameter(Mandatory)][AllowEmptyCollection()][object[]]$Rows, [Parameter(Mandatory)][double]$Seconds)
  foreach ($g in @('UI', 'Supervisor', 'Console hosts', 'Programs')) {
    $in = @($Rows | Where-Object { $_.Group -eq $g })
    $live = @($in | Where-Object { -not $_.Exited })
    $cpu = ($live | Measure-Object Cpu -Sum).Sum
    [pscustomobject]@{
      Group      = $g
      Processes  = $live.Count
      Exited     = $in.Count - $live.Count
      CpuPct     = if ($null -eq $cpu) { 0.0 } else { [double]$cpu / 1e7 / $Seconds * 100 }
      WorkingSet = [int64](($live | Measure-Object WorkingSet -Sum).Sum)
      Private    = [int64](($live | Measure-Object Private -Sum).Sum)
    }
  }
}

<#
  The plan's budgets ("Performance principles") that one sample can check, for Kaava:
    - Kaava overhead (UI + WebView2 + supervisor) <= 10 % of one core (needs the UI running);
    - supervisor memory <= 50 MiB + 4 MiB scrollback per session (private bytes);
    - with -Baseline (the same sampler with 1 hidden busy session): going to this run's sessions
      adds <= 3 percentage points of UI CPU.
  Returns rows: Gate, Value, Limit, Result (PASS / FAIL / N/A).
#>
function Get-KaavaGates {
  param(
    [Parameter(Mandatory)][object[]]$Totals,
    [Parameter(Mandatory)][int]$Sessions,
    [object]$BaselineUiCpu = $null
  )
  $t = @{}
  foreach ($x in $Totals) { $t[$x.Group] = $x }
  $ui = $t['UI']
  $sup = $t['Supervisor']
  $overhead = $ui.CpuPct + $sup.CpuPct
  [pscustomobject]@{
    Gate = 'Kaava overhead CPU (UI + supervisor), % of one core'
    Value = [math]::Round($overhead, 2); Limit = 10
    Result = if ($ui.Processes -eq 0) { 'N/A (UI not running)' } elseif ($overhead -le 10) { 'PASS' } else { 'FAIL' }
  }
  $memLimit = 50MB + 4MB * $Sessions
  [pscustomobject]@{
    Gate = "Supervisor private bytes, MiB (50 + 4 x $Sessions sessions)"
    Value = [math]::Round($sup.Private / 1MB, 1); Limit = $memLimit / 1MB
    Result = if ($sup.Processes -eq 0) { 'N/A (no supervisor)' } elseif ($sup.Private -le $memLimit) { 'PASS' } else { 'FAIL' }
  }
  if ($null -ne $BaselineUiCpu) {
    $delta = $ui.CpuPct - [double]$BaselineUiCpu
    [pscustomobject]@{
      Gate = 'UI CPU added over the baseline run, percentage points'
      Value = [math]::Round($delta, 2); Limit = 3
      Result = if ($ui.Processes -eq 0) { 'N/A (UI not running)' } elseif ($delta -le 3) { 'PASS' } else { 'FAIL' }
    }
  }
}
