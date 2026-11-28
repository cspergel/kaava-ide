<#
  The measure lock: one measuring series (or harness build) at a time on this PC, so two never
  spoil each other's runs. scripts\ui-perf.ps1 takes it for its whole run; tested by
  scripts\perf-lib.tests.ps1.

  The lock is a file (by default %TEMP%\kaava-measure.lock) held open for writing by its owner,
  others allowed to read it, so a second owner's open fails with a sharing violation at once.
  It names its owner (pid=, by=, what=, since=). A file that is there but not held open is
  someone's who took the lock by hand, or an owner that died: when the process it names is still
  running (or it names none) the lock is held; when that process has gone, the lock is taken over.
  Its owner deletes the file when done.
#>

# Returns the lock's text, one line, or '' (read while it is held: the owner allows readers).
function Read-MeasureLock([string]$Path) {
  try {
    $fs = [IO.File]::Open($Path, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::ReadWrite)
    try { $r = New-Object IO.StreamReader($fs); return ($r.ReadToEnd().Trim() -replace "`r?`n", '; ') } finally { $fs.Dispose() }
  } catch { return '' }
}

# Whether $e (an error record or exception) is a sharing violation: the file is held open.
function Test-SharingViolation($e) {
  $x = if ($e -is [Management.Automation.ErrorRecord]) { $e.Exception } else { $e }
  while ($x) {
    if ($x -is [IO.IOException] -and -not ($x -is [IO.FileNotFoundException]) -and -not ($x -is [IO.DirectoryNotFoundException])) { return $true }
    $x = $x.InnerException
  }
  return $false
}

# Takes the lock at $Path for $What (a line saying what runs), or throws, saying who holds it.
# Returns the open stream: hold it until Exit-MeasureLock.
function Enter-MeasureLock([string]$Path, [string]$What) {
  try {
    $fs = [IO.File]::Open($Path, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::Read)
  } catch {
    if (-not (Test-SharingViolation $_)) { throw }
    $holder = Read-MeasureLock $Path
    throw "the measure lock $Path is held$(if ($holder) { " ($holder)" }): another measuring series or build is running. Wait for it to end, then run again."
  }
  $old = ''
  try {
    $buf = New-Object byte[] ([int][Math]::Min($fs.Length, 4096))
    $n = $fs.Read($buf, 0, $buf.Length)
    $old = [Text.Encoding]::UTF8.GetString($buf, 0, $n).Trim()
  } catch { $old = '' }
  if ($old) {
    $owner = if ($old -match '(?m)^pid=(\d+)') { [int]$Matches[1] } else { 0 }
    $alive = $owner -gt 0 -and $owner -ne $PID -and $null -ne (Get-Process -Id $owner -ErrorAction SilentlyContinue)
    if ($owner -eq 0 -or $alive) {
      $fs.Dispose()
      $who = $old -replace "`r?`n", '; '
      $why = if ($alive) { "it names process $owner, which is still running" } else { 'it was taken by hand (no pid= line); delete it if no series is running' }
      throw "the measure lock $Path is held ($who): $why. Wait for it to end, then run again."
    }
  }
  $fs.SetLength(0)
  $text = "pid=$PID`nby=scripts\ui-perf.ps1`nwhat=$What`nsince=$((Get-Date).ToString('o'))`n"
  $bytes = [Text.Encoding]::UTF8.GetBytes($text)
  $fs.Write($bytes, 0, $bytes.Length)
  $fs.Flush()
  return $fs
}

# Releases the lock taken by Enter-MeasureLock: the stream closed, the file deleted.
function Exit-MeasureLock($Lock, [string]$Path) {
  if ($Lock) {
    $Lock.Dispose()
    Remove-Item -LiteralPath $Path -Force -ErrorAction SilentlyContinue
  }
}
