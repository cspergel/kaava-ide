<#
  Tests for scripts\perf-lib.ps1. Plain PowerShell (no Pester), exits 1 on the first failure.
  Run: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\perf-lib.tests.ps1
  (or `cargo test -p kaava-supervisor --test perf_sample_script`).
#>
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'perf-lib.ps1')

$script:failed = 0
function Assert-Equal($Actual, $Expected, [string]$What) {
  $a = ($Actual | ForEach-Object { "$_" }) -join ','
  $e = ($Expected | ForEach-Object { "$_" }) -join ','
  if ($a -ne $e) {
    Write-Host "FAIL: $What`n  expected: $e`n  actual:   $a"
    $script:failed++
  } else {
    Write-Host "ok: $What"
  }
}

function P($procId, $ppid, $name, $created, $cpu = 0, $ws = 0, $priv = 0) {
  [pscustomobject]@{ Pid = $procId; ParentPid = $ppid; Name = $name; Created = $created; Cpu = $cpu; WorkingSet = $ws; Private = $priv }
}

# Group membership as sorted "pid=group" strings.
function Show($groups) { $groups.Keys | Sort-Object | ForEach-Object { "$_=$($groups[$_])" } }

# --- Kaava ---------------------------------------------------------------------------------------
$kaava = @(
  (P 4 0 'System' 10),
  (P 100 4 'kaava-desktop.exe' 1000),
  (P 110 100 'msedgewebview2.exe' 1100),
  (P 111 110 'msedgewebview2.exe' 1110),       # renderer, a grandchild
  (P 300 100 'notepad.exe' 500),               # pid 100's earlier owner started it: pid reuse
  (P 301 300 'notepad.exe' 600),               # ... and its child
  (P 400 100 'kaava-supervisor.exe' 1200),
  (P 401 400 'conhost.exe' 1300),
  (P 402 400 'pwsh.exe' 1300),                 # same tick as its parent's other child: counted
  (P 403 402 'kaava-loadgen.exe' 1400),
  (P 404 403 'conhost.exe' 1401),              # a console host deeper down still counts as host
  (P 500 400 'calc.exe' 900),                  # older than the supervisor: pid reuse
  (P 501 400 'mystery.exe' $null),             # creation time unknown: not followed
  (P 600 4 'kaava-supervisor.exe' 700),        # another state dir's supervisor
  (P 601 600 'pwsh.exe' 800),
  (P 700 4 'msedgewebview2.exe' 1500)          # another app's WebView2: not ours
)
Assert-Equal (Show (Get-ProcessGroups -Table $kaava -App kaava -SupervisorPids 400)) @(
  '100=UI', '110=UI', '111=UI', '400=Supervisor', '401=Console hosts', '402=Programs', '403=Programs', '404=Console hosts'
) 'kaava: UI with WebView2, one supervisor, its sessions; pid reuse and other trees left out'

Assert-Equal (Show (Get-ProcessGroups -Table $kaava -App kaava)) @(
  '100=UI', '110=UI', '111=UI', '400=Supervisor', '401=Console hosts', '402=Programs', '403=Programs', '404=Console hosts',
  '600=Supervisor', '601=Programs'
) 'kaava: without -SupervisorPids every supervisor counts'

# The supervisor outlives the UI that started it; the relaunched UI is not its parent.
$relaunched = @(
  (P 400 77 'kaava-supervisor.exe' 1200),      # parent 77 has exited
  (P 401 400 'conhost.exe' 1300),
  (P 402 400 'claude.exe' 1300),
  (P 77 4 'kaava-desktop.exe' 2000),           # a new process reusing pid 77: not the parent
  (P 78 77 'msedgewebview2.exe' 2100)
)
Assert-Equal (Show (Get-ProcessGroups -Table $relaunched -App kaava -SupervisorPids 400)) @(
  '77=UI', '78=UI', '400=Supervisor', '401=Console hosts', '402=Programs'
) 'kaava: relaunched UI and surviving supervisor are both found, and the reused pid is not a parent'

# --- VS Code -------------------------------------------------------------------------------------
$vscode = @(
  (P 10 4 'Code.exe' 100),
  (P 11 10 'Code.exe' 110),                    # pty host
  (P 12 10 'Code.exe' 120),                    # extension host
  (P 13 12 'rust-analyzer.exe' 130),           # language server: VS Code's own overhead
  (P 14 11 'conhost.exe' 140),
  (P 15 11 'pwsh.exe' 141),
  (P 16 15 'node.exe' 150),
  (P 17 12 'git.exe' 160),
  (P 18 11 'Code.exe' 170),                    # a Code.exe helper under the pty host stays UI
  (P 19 11 'conhost.exe' 50)                   # pid reuse under the pty host
)
Assert-Equal (Show (Get-ProcessGroups -Table $vscode -App vscode)) @(
  '10=UI', '11=UI', '12=UI', '13=UI', '14=Console hosts', '15=Programs', '16=Programs', '17=UI', '18=UI'
) 'vscode: terminals under the pty host are sessions, extension helpers are UI'

# --- Windows Terminal ----------------------------------------------------------------------------
$wt = @(
  (P 20 4 'WindowsTerminal.exe' 100),
  (P 21 20 'OpenConsole.exe' 110),
  (P 22 20 'pwsh.exe' 111),
  (P 23 21 'cmd.exe' 120),
  (P 24 4 'pwsh.exe' 90)                       # started elsewhere (default-terminal handoff)
)
Assert-Equal (Show (Get-ProcessGroups -Table $wt -App wt)) @(
  '20=UI', '21=Console hosts', '22=Programs', '23=Programs'
) 'wt: OpenConsole is the console host, shells are programs'

# --- CPU deltas ----------------------------------------------------------------------------------
$before = @(
  (P 100 4 'kaava-desktop.exe' 1000 5000000),
  (P 400 100 'kaava-supervisor.exe' 1200 1000000),
  (P 402 400 'pwsh.exe' 1300 7000000),
  (P 403 400 'old.exe' 1300 100)               # exits during the window
)
$after = @(
  (P 100 4 'kaava-desktop.exe' 1000 15000000 1000 2000),
  (P 400 100 'kaava-supervisor.exe' 1200 3000000 30 40),
  (P 402 400 'pwsh.exe' 9999 2500000 5 6),     # pid 402 reused by a new process
  (P 405 400 'kaava-loadgen.exe' 1500 400000 7 8)
)
$gb = Get-ProcessGroups -Table $before -App kaava
$ga = Get-ProcessGroups -Table $after -App kaava
$rows = @(Get-CpuRows -Before $before -After $after -GroupsBefore $gb -GroupsAfter $ga | Sort-Object Pid, Exited)
Assert-Equal ($rows | ForEach-Object { "$($_.Pid):$($_.Cpu):$($_.New):$($_.Exited)" }) @(
  '100:10000000:False:False', '400:2000000:False:False', '402:2500000:True:False', '402::False:True', '403::False:True', '405:400000:True:False'
) 'cpu: deltas for the same process, whole CPU time for new ones (a reused pid is new), unknown for exited'

$totals = @(Get-GroupTotals -Rows $rows -Seconds 2)
Assert-Equal ($totals | ForEach-Object { '{0}:{1}:{2}:{3:N1}:{4}:{5}' -f $_.Group, $_.Processes, $_.Exited, $_.CpuPct, $_.WorkingSet, $_.Private }) @(
  'UI:1:0:50.0:1000:2000', 'Supervisor:1:0:10.0:30:40', 'Console hosts:0:0:0.0:0:0', 'Programs:2:2:14.5:12:14'
) 'totals: % of one core from the CPU delta over the wall time; working set and private bytes kept apart'

# --- Gates ---------------------------------------------------------------------------------------
function T($g, $n, $cpu, $priv) { [pscustomobject]@{ Group = $g; Processes = $n; Exited = 0; CpuPct = $cpu; WorkingSet = 0; Private = $priv } }
$at = @((T 'UI' 3 7.5 0), (T 'Supervisor' 1 2.5 (86MB)), (T 'Console hosts' 9 0 0), (T 'Programs' 9 0 0))
Assert-Equal (Get-KaavaGates -Totals $at -Sessions 9 -BaselineUiCpu 4.5 | ForEach-Object { "$($_.Value)/$($_.Limit)/$($_.Result)" }) @(
  '10/10/PASS', '86/86/PASS', '3/3/PASS'
) 'gates: each limit is inclusive'
$over = @((T 'UI' 3 7.6 0), (T 'Supervisor' 1 2.5 (86MB + 1)), (T 'Console hosts' 9 0 0), (T 'Programs' 9 0 0))
Assert-Equal (Get-KaavaGates -Totals $over -Sessions 9 -BaselineUiCpu 4.5 | ForEach-Object { $_.Result }) @(
  'FAIL', 'FAIL', 'FAIL'
) 'gates: just over each limit fails'
$noUi = @((T 'UI' 0 0 0), (T 'Supervisor' 1 0.2 (20MB)), (T 'Console hosts' 1 0 0), (T 'Programs' 1 0 0))
Assert-Equal (Get-KaavaGates -Totals $noUi -Sessions 1 | ForEach-Object { $_.Result }) @(
  'N/A (UI not running)', 'PASS'
) 'gates: UI gates are not evaluated without the UI'

# --- The measure lock (scripts\measure-lock.ps1, which ui-perf.ps1 takes) ------------------------
. (Join-Path $PSScriptRoot 'measure-lock.ps1')
$lockPath = Join-Path ([IO.Path]::GetTempPath()) ("perf-lib-test-lock-$PID-" + [guid]::NewGuid().ToString('N') + '.lock')
function Test-Throws([scriptblock]$Block) { try { & $Block | Out-Null; '' } catch { "$($_.Exception.Message)" } }
try {
  $held = Enter-MeasureLock $lockPath 'a test series'
  Assert-Equal ((Get-Content -LiteralPath $lockPath -Raw) -match "(?m)^pid=$PID`r?$") $true 'lock: names its owner'
  Assert-Equal ((Read-MeasureLock $lockPath) -match 'what=a test series') $true 'lock: readable while held'
  $second = Test-Throws { Enter-MeasureLock $lockPath 'another' }
  Assert-Equal ($second -match 'is held \(pid=') $true "lock: a second taker fails, naming the holder ($second)"
  Exit-MeasureLock $held $lockPath
  Assert-Equal (Test-Path -LiteralPath $lockPath) $false 'lock: released and its file deleted'

  # A file left by an owner that has gone (no process has its pid): taken over.
  $gone = Start-Process -FilePath 'cmd.exe' -ArgumentList '/c', 'exit 0' -WindowStyle Hidden -PassThru
  $gone.WaitForExit()
  [IO.File]::WriteAllText($lockPath, "pid=$($gone.Id)`nby=a crashed run`n")
  $taken = Enter-MeasureLock $lockPath 'after a crash'
  Assert-Equal ((Read-MeasureLock $lockPath) -match "pid=$PID") $true 'lock: a dead owner''s file is taken over'
  Exit-MeasureLock $taken $lockPath

  # A file whose owner still runs (this test's own parent shell stands in), or one with no pid= line
  # (taken by hand): held.
  $parent = (Get-CimInstance Win32_Process -Filter "ProcessId=$PID").ParentProcessId
  [IO.File]::WriteAllText($lockPath, "pid=$parent`nby=someone`n")
  Assert-Equal ((Test-Throws { Enter-MeasureLock $lockPath 'x' }) -match "names process $parent, which is still running") $true 'lock: a live owner''s file is held'
  [IO.File]::WriteAllText($lockPath, "taken by hand for the quiet round`n")
  Assert-Equal ((Test-Throws { Enter-MeasureLock $lockPath 'x' }) -match 'taken by hand') $true 'lock: a hand-made lock is held'
  Assert-Equal (Get-Content -LiteralPath $lockPath -Raw).Trim() 'taken by hand for the quiet round' 'lock: a held file is left as it was'
} finally {
  Remove-Item -LiteralPath $lockPath -Force -ErrorAction SilentlyContinue
}

if ($script:failed -gt 0) { Write-Host "$script:failed test(s) failed"; exit 1 }
Write-Host 'all perf-lib tests passed'
exit 0
