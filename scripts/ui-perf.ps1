<#
.SYNOPSIS
  The UI perf harness of docs/plans/2026-11-24-kaava-look.md (gates K1-K9): builds the desktop
  with the scratch identifier, runs it over a scratch supervisor with a load, drives it over CDP
  (apps\desktop\scripts\ui-perf.mjs) and samples it with perf-sample.ps1.

.DESCRIPTION
  Never touches the user's own Kaava: every build goes to the scratch target
  ($env:TEMP\<Scratch>-target; -Scratch is kaava-look by default) with the identifier -Identifier
  (ai.kaava.desktop.perftest by default: the harness's own, so a run's desktop is never taken for
  another Kaava by the single-instance plugin, which focuses the first window of an identifier and
  exits the second), and the binaries are copied out of it ($env:TEMP\<Scratch>\bin-<label>).
  The user's hands-on test copy is built with -Identifier ai.kaava.desktop.g7test, its own.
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
    spy      the Spy's A1: signals' load with each Claude stand-in (kaava-loadgen copied as
             claude-transcripts.exe) also writing what a working Claude Code writes: its pid file in a
             scratch Claude folder (KAAVA_CLAUDE_CONFIG_DIR, named to the stand-in by a sidecar), a
             tool call every 2 s, a 300 KB api-request-blob line every 10 s, two subagents, and the
             plugin's noise; the supervisor links and spies on every one. Each stand-in edits files of
             its own (made-up paths), so no collision banner is up: A1 is the Spy's cost alone
    collide  the radar's X1 (its plan's Task 0): spy's load with the stand-ins' edits real, in 2 git
             worktrees of a scratch repository (4 sessions each, the flood's in the first), the first
             -Collide stand-ins editing one shared pool of 50 files (kaava-loadgen claude-transcripts
             --collide N, through the stand-in's <exe>.args), the others files of their own, and R2's
             build storm in the first worktree. Collision banners are up, and static once every pool
             file is dirty and touched
    edits    X1's comparison: collide's load with --collide 0 (the same edits, git and build storm,
             no file shared: no banner). X1 is collide against edits on one bin
    usage    the forecaster's U1: spy's load with a usage record on every assistant line, 5 in each
             plugin-noise file, and 2 other terminals' transcripts (--usage); Claude's projects
             folder made before the supervisor starts, so its watch is on
    review   the review plan's V1: spy's load in collide's 2 worktrees (each stand-in on files of its
             own, --collide 0) with a turn ending every 60 s (--turn-every 60), so timelines take
             their turn-end frames
    radarlag the radar's X3: edits' load (no banner), and 5 probes: the harness has one stand-in edit
             a new file of its worktree (written), then another; from the second's Edit line to the
             tabs saying Collision (a frame after), then from the file's delete (clean) to their not
             saying it
    reviewlag the review plan's V6 (light): review's load; each of 5 probes waits for a card that
             offers its review (a turn ended), clicks it, and times from the click to the review's
             sections drawn (the first: its chunk loaded; a card seen before: cached)
    buildmap the controller plan's C6 and C7: one shell in a project whose docs\BUILD-PLAN.json has 4
             phases of 10 tasks; from the plan chip's click to the 40 cards drawn (the first open,
             its chunk loaded, and again), the sheet's DOM; then 5 saves of the file, each flipping
             one task's state, to that card's words changing
    usagelag the forecaster's U7: spy's load (no usage of its own) with Claude's projects folder, and
             5 probes each: a usage line in a linked tab's transcript, then in another terminal's;
             from the line to the usage meter's words changing (a frame after)
    statuslag the forecaster's U7, its status-line half: usagelag's load; 5 probes each run the bin's
             kaava-statusline.exe as Claude Code would (its status-line JSON on stdin, made up, the
             5-hour window at a new percent; --dir the scratch state's samples folder); from the
             command's start to the usage meter's words changing (a frame after)
    runidle  the controller plan's C13: 8 Claude stand-ins at their prompt (claude-transcripts
             --idle-after 5: one short turn, then nothing on screen or disk) in one project folder,
             and a playbook run waiting at its step 1 there (the run stand-in: ui-perf.mjs run, a
             run_check and a run_start, nothing ever sent or typed), its strip shown. The driver
             first (the strip there; 10 s unfocused: frames asked for, recalcs, layouts, fits,
             renders), then the supervisor's switches as idlewake counts them, and its git spawns
    spyrun   the controller plan's C14: spy's load in two project folders (runp, other; tab 1 in
             runp) with a run active in other, so its strip is hidden; spyrunstrip the run in runp,
             its strip shown; spyrunoff no run (their comparison). Each measured as spy
    reviewcard the review plan's V1 with a card open: review's load, the first card that offers its
             review opened before the sample and kept open and live through it
    reviewscrub the review plan's V7: review's load, a card's review opened and its timeline strip
             scrubbed (End, then 20 arrow keys): from each keydown to the popover's step and frame
             shown, and the supervisor's git spawns over the scrub
    reviewbig the review plan's V6 at its own fixture: a shell (tab 1, shown) and one stand-in whose
             transcript is 64 MiB (--prefill-mib 64) at its prompt (--idle-after 60), both in the large
             repository with 200 dirty files (scripts\repo-safety\review_load.py, built once and kept,
             about 50 000 files): the stand-in's turn ends in a tab not shown, so it is Done and its
             card offers its review; 5 probes: the card clicked, to its shell and to its sections
             drawn, cold then cached, with each probe's git spawns
    idlebanner the radar's X2: 8 stand-ins in collide's 2 worktrees, sharing the pool, at their prompt
             once their first pass and 10 s of edits are done (--collide -Collide --idle-after 10, no
             build storm): banners up and nothing changing. As runidle: the driver (a banner drawn;
             10 s unfocused), then the switches and git spawns
    peekgrid the Spy plan's A8, its grid: whole's load with the preview grid on (Previews: 3 tiles);
             the UI's CPU over the sample (against whole's: at most +0.5), each tile's frames a second
             over 10 s after it, then 10 s with the grid closed (0 frames)
    plantimeline the controller plan's C17: one shell in a repository whose docs\BUILD-PLAN.json has
             50 git versions (scripts\repo-safety\plan_load.py, fresh each run); from the plan
             chip's click to the timeline strip drawn with them (cold, then 4 cached opens); a scrub
             (End, then 20 arrow keys) to each point's board drawn, its git spawns, the strip's slots
    cosidle  the Chief of Staff plan's CS5: 3 Claude stand-ins at their prompt (claude-transcripts
             --idle-after 5) in one project whose docs\BUILD-PLAN.md is a v2 plan of 12 tickets owned
             by 3 leads, none reporting (ui-perf.mjs cosfolder: the goal's folder, no report file).
             The Build Map opened on its chip shows the Graph view (CS8: its kaava:cosgraph first
             render); the page left unfocused 10 s (0 frames wanted), then the supervisor's switches
             as idlewake counts them (Wake CS5: 0 cos wakeups)
    cmidle   the change-requests plan's CM5: cosidle's load with a change applied (ui-perf.mjs cosfolder
             --changes 1: mockups\ with its index, shots\, the goal's changes\C1.md and spec-revs\),
             nothing changing; the Graph view open, the page 10 s unfocused, then the supervisor's
             switches (Wake CM5: 0 cos wakeups with the four more folders watched)
    acpidle  the ACP plan's AA2: a shell shown and 8 fake ACP agents at Idle (kaava-test-fake-acp, built
             with the supervisor's profile and copied into the bin, run as acp:opencode through
             KAAVA_ACP_OPENCODE_PATH; ui-perf.mjs acp starts one per folder, script initialize and
             session/new, then nothing); the page 10 s unfocused, then the switches (Wake AA2)
    cosrun   CS6: cosidle's load with the 3 stand-in leads appending a report line a minute
             (ui-perf.mjs cosleads, beside the run: no Claude); the UI's and the supervisor's CPU with
             the Graph view shown, then with the board closed (CS8: its re-renders)
    cosbase  CS6's baseline: cosrun's load and driver with no lead reporting (no cosleads), so cosrun
             against cosbase is the leads' cost alone, the board's close and the pane's return in both
    cos60    CS8 at its own size: cosrun's load with a plan of 60 tickets (cosfolder --tickets 60)
             and the leads reporting every 10 s; the Graph view's first render, then over -Seconds
             each re-render's ms, and the graph's DOM
    coslag   CS9: one stand-in (a turn ending every 12 s, --turn-every 12) in the Chief of Staff
             project, the Graph view open. 5 probes of a report line the driver appends to a lead's
             report file, to the board changed; then Mission Control's Chief of Staff... sheet, the
             stand-in picked as the lead and Fill the composer clicked (nothing sent or typed), and 5
             probes of a kaava-questions reply the driver appends to its transcript while it works,
             from its turn end to the questions panel showing that round
    smart4   Smart mode's SM1: 3 stand-in leads (claude-transcripts --subagents 4: 4 background
             subagents each, one call a second among them) in the Chief of Staff project, each lead
             reporting a line a minute that names its spawns (cosleads --spawns 4); the Graph view
             shown, the UI's and the supervisor's CPU, the supervisor's messages to the page a second,
             then its switches (Wake SM1)
    smart40  the same with 40 subagents a lead (--subagents 40, --spawns 40): SM1 is smart40 against
             smart4 on one bin
  The cases with git spawns (reviewscrub, reviewbig, idlebanner, runidle, plantimeline) run their
  scratch supervisor with KAAVA_GIT_STATS=1: a `git spawn <ms> <call>` line on its stderr for each.

    splitc  the split gate (Task 15): whole's load with two claude-like sessions side by side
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
    echopeek the Spy's A8 and A9: echo's run with a Peek at 4 fps on the flood tab (--peek): the frames
             a second each peek received, and (the scratch supervisor run with KAAVA_PEEK_STATS=1)
             how long each frame held the session lock, from its stderr
    bundle   K7: the bin's built asset sizes (once per bin, not per round)
    startup  Phase 1's E4: from the desktop's launch to its kaava:first-output mark (the first output
             a shown tab drew), over one shell; with -StartupState, the scratch state folder starts
             as a copy of that folder (a prepared state.db: Task 8's restore20)
    binders  the binders plan's W1: signals' load (8 Claude stand-ins, the flood) in the folders of
             6 binders, two of 3 roots, one root a repository with 4 linked worktrees (a fixture of
             scripts\repo-safety\binders_load.py, the harness's sandboxed git, made fresh each run);
             the binders saved before the desktop starts (an older supervisor refuses them: the
             same load, one project per folder), the shown binder switched every 10 s
    idlewake Phase 1's E2: idle's 9 shells; the scratch supervisor's context switches a second over
             -IdleWakeSeconds, from Windows' own per-thread counters (Thread\Context Switches/sec,
             read raw, with Thread\ID Thread and ID Process: only this run's supervisor), in all
             and per thread name (GetThreadDescription; an unnamed thread by its start, ?module+0x..)
  Every run's WebView2 profile is new, but its GPU caches (the shaders and pipelines compiled) are
  carried over from the bin's previous run (-GpuCache warm, the default; see Copy-GpuCache), as in
  a profile that has run Kaava before; -GpuCache cold measures a new profile's first launch.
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

  The measure lock: the harness takes %TEMP%\kaava-measure.lock (-LockPath; scripts\measure-lock.ps1)
  before it builds or measures anything and holds it to the end, so no two series (or a build and
  a series) run at once. A lock that is held, or a lock file whose owner is still running or that
  someone made by hand, stops the harness at once, saying who holds it.

  -ProfiledPair (exactly two -Bin): every UI run also samples the CPU time of each thread of its own
  processes (the scratch supervisor, the desktop, and its WebView2 processes by their profile
  folder: the browser, GPU (CrGpuMain, VizCompositorThread), renderer and utility processes) every
  -ThreadEvery s while its driver runs, from Windows' Thread counters read raw (<run>.threads.jsonl;
  thread names from GetThreadDescription), and adds T.<process>/<thread> and T.<process> (% of
  one core) to the run; -Trace is on too. The summary gives each a median per bin, so a gap between
  the two bins (the review plan's V1 UI +0.51) shows in the thread that holds it.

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
  # -BuildOnly: the app identifier the bin is built with (its WebView2 profile and single-instance
  # key). The harness's bins use their own; the user's hands-on copy is built with g7test.
  [ValidatePattern('^ai\.kaava\.desktop\.[a-z0-9]+$')][string]$Identifier = 'ai.kaava.desktop.perftest',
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
  # The same cases: a CDP trace of the page for 5 s after each sample (<run>.trace.json: style,
  # layout, paint and their invalidations, the compositor's and GPU's work), and its running animations.
  [switch]$Trace,
  # The harness's scratch folder under %TEMP% (bins, runs) and, with -target, its cargo target:
  # each piece of work its own, so two never build into or measure from the same one.
  [string]$Scratch = 'kaava-look',
  # The scratch supervisor's restore mode, set before the load (empty: its default, Tabs and screens).
  [ValidateSet('', 'nothing', 'tabs', 'tabs_and_screens')][string]$RestoreMode = '',
  # Measure a first launch: the first-run tour left open. By default every run marks the tour seen
  # (tour_seen) before the load, so the head and an older bin without a tour are measured alike.
  [switch]$FirstLaunch,
  # The WebView2 profile's GPU caches (Copy-GpuCache): warm, as a profile that has run Kaava before
  # (each bin's runs carry them over; its first run in a series without them is a warm-up, not
  # counted); cold, a new profile's first launch (every pipeline compiled in the run).
  [ValidateSet('warm', 'cold')][string]$GpuCache = 'warm',
  # startup: the scratch state folder starts as a copy of this one (a prepared state.db).
  [string]$StartupState = '',
  # idlewake: how long the supervisor's context switches are counted, and how often sampled.
  [int]$IdleWakeSeconds = 60,
  [int]$IdleWakeEvery = 5,
  # collide: how many of the 8 stand-ins share the pool of files (edits: 0).
  [ValidateRange(0, 8)][int]$Collide = 8,
  # The measure lock (scripts\measure-lock.ps1), held from the start to the end.
  [string]$LockPath = '',
  # A profiled pair (exactly two -Bin): each UI run's per-thread CPU of its own processes, the
  # WebView2 GPU and compositor threads included, sampled every -ThreadEvery s; and -Trace.
  [switch]$ProfiledPair,
  [ValidateRange(1, 60)][int]$ThreadEvery = 5,
  # Every case's scratch supervisor with KAAVA_GIT_STATS=1 (its git spawns on its stderr, by call),
  # not only the cases that count them: X1's collide against edits, the repo hub's statuses per run.
  [switch]$GitStats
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
foreach ($c in $Case) { if (@('g7', 'idle', 'whole', 'signals', 'spy', 'collide', 'edits', 'usage', 'review', 'radarlag', 'usagelag', 'reviewlag', 'buildmap', 'statuslag', 'runidle', 'spyrun', 'spyrunstrip', 'spyrunoff', 'reviewcard', 'reviewscrub', 'reviewbig', 'idlebanner', 'peekgrid', 'plantimeline', 'echopeek', 'splitc', 'splitf', 'split3c', 'split3f', 'split4c', 'split4f', 'floodone', 'projects', 'storm', 'stormheld', 'stormq', 'typical', 'echo', 'bundle', 'shots', 'startup', 'idlewake', 'binders', 'cosidle', 'cmidle', 'acpidle', 'cosrun', 'cosbase', 'cos60', 'coslag', 'smart4', 'smart40') -notcontains $c) { throw "unknown case $c" } }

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
  $config = Join-Path $scratch "$Identifier.conf.json"
  "{ `"identifier`": `"$Identifier`" }" | Set-Content -LiteralPath $config -Encoding ascii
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
  # The quota forecaster's status-line command, next to the supervisor (where its snippet points);
  # prepare-supervisor builds it with the supervisor's profile. An older tree has none.
  $statusline = Join-Path $target 'release-supervisor\kaava-statusline.exe'
  if (Test-Path -LiteralPath $statusline) { Copy-Item -LiteralPath $statusline -Destination $dest -Force }
  # The phone companion's bridge, which the supervisor starts from beside its own exe while Phone
  # is on (without it, Phone pauses with "could not start"); built the same way. An older tree has none.
  $bridge = Join-Path $target 'release-supervisor\kaava-bridge.exe'
  if (Test-Path -LiteralPath $bridge) { Copy-Item -LiteralPath $bridge -Destination $dest -Force }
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

if ($ProfiledPair -and $Bin.Count -ne 2) { throw '-ProfiledPair measures a pair: give exactly two -Bin (built with -BuildOnly)' }
if ($ProfiledPair) { $Trace = [switch]$true }

# The measure lock, before anything is built or measured: held to the end of the script (the
# finally at its foot), so no other series or build runs alongside this one.
. (Join-Path $PSScriptRoot 'measure-lock.ps1')
if (-not $LockPath) { $LockPath = Join-Path $env:TEMP 'kaava-measure.lock' }
$script:MeasureLock = Enter-MeasureLock $LockPath ("cases $($Case -join ','); " + $(if ($BuildOnly) { 'building' } else { "$Rounds rounds" }))
# Not indented: the rest of the script, to its finally, which releases the lock.
try {
if ($Bin.Count -eq 0) { $Bin = @(Build-Bin | Select-Object -Last 1) }
if ($BuildOnly) { return }
if (-not $Out) { $Out = Join-Path $scratch ("perf-" + (Get-Date -Format 'yyyyMMdd-HHmmss')) }
New-Item -ItemType Directory -Force $Out | Out-Null
"results in $Out"

Add-Type -Namespace UiPerf -Name User32 -ErrorAction SilentlyContinue -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
[StructLayout(LayoutKind.Sequential)] public struct LASTINPUTINFO { public uint cbSize; public uint dwTime; }
[DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool IsIconic(System.IntPtr h);
[DllImport("user32.dll")] public static extern bool IsWindow(System.IntPtr h);
[DllImport("user32.dll")] static extern bool ShowWindow(System.IntPtr h, int n);
[DllImport("user32.dll")] static extern bool SetWindowPos(System.IntPtr h, System.IntPtr after, int x, int y, int cx, int cy, uint flags);
[DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")] static extern System.IntPtr GetWindowLongPtr(System.IntPtr h, int i);
[DllImport("user32.dll", EntryPoint = "SetWindowLongPtrW")] static extern System.IntPtr SetWindowLongPtr(System.IntPtr h, int i, System.IntPtr v);
[DllImport("user32.dll")] static extern bool IsWindowVisible(System.IntPtr h);
[DllImport("user32.dll")] static extern System.IntPtr MonitorFromRect(ref RECT r, uint flags);
[DllImport("user32.dll")] static extern bool GetLayeredWindowAttributes(System.IntPtr h, out uint key, out byte alpha, out uint flags);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(System.IntPtr h, System.Text.StringBuilder s, int n);
public delegate bool EnumWindowsProc(System.IntPtr h, System.IntPtr l);
[DllImport("user32.dll")] static extern bool EnumWindows(EnumWindowsProc f, System.IntPtr l);
[DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr h, out RECT r);
[DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
[DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(System.IntPtr c);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(System.IntPtr h, out uint pid);
[DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LASTINPUTINFO i);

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

/// Whether window `h` belongs to process `pid` (the desktop this run started).
public static bool OwnedBy(System.IntPtr h, uint pid) {
  if (h == System.IntPtr.Zero || !IsWindow(h)) return false;
  uint owner;
  GetWindowThreadProcessId(h, out owner);
  return owner == pid;
}

static bool Away(uint ourPid) { System.IntPtr h; return ForegroundPid(out h) != ourPid; }

/// Takes the foreground away from the measured window `ours` (of process `ourPid`, the desktop
/// this run started) by deactivating that window itself, and nothing else: it is hidden (a hidden
/// window cannot stay the active one; a minimized one can, when no other window takes over) and at
/// once shown again without being activated. Its page is hidden for that moment, so that run is
/// spoiled (it fails on its foreground time anyway). It never activates, raises or focuses any
/// other window, never attaches to another thread's input, and does nothing to a window that is
/// not the run's own. Returns 1 when the measured window no longer has the foreground, or -1 (the
/// guard then stops the run's desktop).
public static int Deactivate(System.IntPtr ours, uint ourPid) {
  if (!OwnedBy(ours, ourPid)) return -1;
  bool wasShown = IsWindowVisible(ours);
  ShowWindow(ours, 0); // SW_HIDE: no longer active
  if (wasShown) ShowWindow(ours, 4); // SW_SHOWNOACTIVATE: shown where it was (off screen), not activated; a hidden one stays hidden
  return Away(ourPid) ? 1 : -1;
}

const int GWL_EXSTYLE = -20;
const long WS_EX_TOOLWINDOW = 0x80, WS_EX_APPWINDOW = 0x40000, WS_EX_NOACTIVATE = 0x08000000;

/// Makes the run's own window `ours` a tool window that is not activated: no taskbar button, no
/// Alt+Tab entry (WS_EX_TOOLWINDOW, not WS_EX_APPWINDOW), and not made the foreground window when
/// shown or clicked (WS_EX_NOACTIVATE), so the user cannot click or switch to it and Kaava's own
/// first show does not take the foreground. A window not shown yet (Kaava builds its window hidden and
/// shows it once placed) takes it at once; a visible one keeps its taskbar button until it is
/// shown again, so it is hidden and shown without activation (its page is hidden for that moment,
/// in the launch phase, long before anything is measured). A hidden window is never shown.
/// Returns whether it changed the window.
public static bool MakeToolWindow(System.IntPtr ours, uint ourPid) {
  if (!OwnedBy(ours, ourPid)) return false;
  long ex = GetWindowLongPtr(ours, GWL_EXSTYLE).ToInt64();
  long want = (ex | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) & ~WS_EX_APPWINDOW;
  if (want == ex) return false;
  SetWindowLongPtr(ours, GWL_EXSTYLE, new System.IntPtr(want));
  if (IsWindowVisible(ours)) {
    ShowWindow(ours, 0); // SW_HIDE
    ShowWindow(ours, 4); // SW_SHOWNOACTIVATE
  }
  return true;
}

static readonly System.Collections.Generic.HashSet<long> tamed = new System.Collections.Generic.HashSet<long>();

/// Every top-level window of process `ourPid` not seen before, hidden ones included: made a tool
/// window and moved to (x, y), so that when Kaava shows its window (built hidden, shown once
/// placed) it never appears on a monitor or in the taskbar. Only windows of `ourPid` are listed
/// (OwnedBy is checked again by each helper). Returns how many it took.
public static int TameNew(uint ourPid, int x, int y) {
  var mine = new System.Collections.Generic.List<System.IntPtr>();
  EnumWindows(delegate (System.IntPtr h, System.IntPtr l) {
    uint owner;
    GetWindowThreadProcessId(h, out owner);
    if (owner == ourPid && !tamed.Contains(h.ToInt64())) mine.Add(h);
    return true;
  }, System.IntPtr.Zero);
  foreach (var h in mine) {
    if (!OwnedBy(h, ourPid)) continue;
    MoveAway(h, ourPid, x, y);
    MakeToolWindow(h, ourPid);
    tamed.Add(h.ToInt64());
  }
  return mine.Count;
}

/// Whether the run's own window `ours` is a tool window without the app-window style.
public static bool IsToolWindow(System.IntPtr ours, uint ourPid) {
  if (!OwnedBy(ours, ourPid)) return false;
  long ex = GetWindowLongPtr(ours, GWL_EXSTYLE).ToInt64();
  return (ex & WS_EX_TOOLWINDOW) != 0 && (ex & WS_EX_NOACTIVATE) != 0 && (ex & WS_EX_APPWINDOW) == 0;
}

/// Moves the run's own window `ours` to (x, y) without sizing, raising or activating it; a
/// minimized one is first restored without activation. Nothing for any other window.
public static bool MoveAway(System.IntPtr ours, uint ourPid, int x, int y) {
  if (!OwnedBy(ours, ourPid)) return false;
  if (IsIconic(ours)) ShowWindow(ours, 4); // SW_SHOWNOACTIVATE
  return SetWindowPos(ours, System.IntPtr.Zero, x, y, 0, 0, 0x0001 | 0x0004 | 0x0010); // SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE
}

/// Whether any visible top-level window of process `pid` overlaps a monitor (a window the user
/// could see or click), read-only.
/// What window `h` is, read-only, for the log when one of the run's windows is found in front:
/// its handle and class, whether it is the run's main window `main`, shown or hidden, its extended
/// style (WS_EX_NOACTIVATE 0x08000000, WS_EX_TOOLWINDOW 0x80, WS_EX_APPWINDOW 0x40000) and its rectangle.
public static string Describe(System.IntPtr h, System.IntPtr main) {
  var cls = new System.Text.StringBuilder(256);
  GetClassName(h, cls, cls.Capacity);
  RECT r;
  GetWindowRect(h, out r);
  return string.Format("window 0x{0:x} class {1} ({2}), {3}, ex-style 0x{4:x}, at {5},{6} {7}x{8}", h.ToInt64(), cls,
    h == main ? "the main window" : "not the main window", IsWindowVisible(h) ? "shown" : "hidden",
    GetWindowLongPtr(h, GWL_EXSTYLE).ToInt64(), r.L, r.T, r.R - r.L, r.B - r.T);
}

const long WS_EX_LAYERED = 0x80000;

/// The first visible top-level window of process `pid` that is on a monitor, or zero (read-only).
/// A layered window whose attributes were never set is never drawn (Windows shows a layered window
/// only once SetLayeredWindowAttributes or UpdateLayeredWindow has been called for it): the
/// single-instance plugin's 18x18 helper window, WS_VISIBLE and WS_EX_LAYERED at 0,0, is one, and is
/// not counted. (GetLayeredWindowAttributes also fails for a window drawn with UpdateLayeredWindow;
/// no window of Kaava's is.)
public static System.IntPtr WindowOnAMonitor(uint pid) {
  System.IntPtr seen = System.IntPtr.Zero;
  EnumWindows(delegate (System.IntPtr h, System.IntPtr l) {
    uint owner;
    GetWindowThreadProcessId(h, out owner);
    if (owner != pid || !IsWindowVisible(h)) return true;
    uint key, flags; byte alpha;
    if ((GetWindowLongPtr(h, GWL_EXSTYLE).ToInt64() & WS_EX_LAYERED) != 0 && !GetLayeredWindowAttributes(h, out key, out alpha, out flags)) return true;
    RECT r;
    GetWindowRect(h, out r);
    if (r.R <= r.L || r.B <= r.T) return true;
    if (MonitorFromRect(ref r, 0) != System.IntPtr.Zero) { seen = h; return false; } // MONITOR_DEFAULTTONULL
    return true;
  }, System.IntPtr.Zero);
  return seen;
}

public static bool OnAMonitor(uint pid) { return WindowOnAMonitor(pid) != System.IntPtr.Zero; }
'@
# idlewake: a supervisor thread's name, read-only. The name it was given (std::thread::Builder::name
# sets the thread's description), else where it started: `?<module>+0x<offset>` (an unnamed Rust
# thread starts in kaava-supervisor.exe, a Windows pool thread in ntdll.dll), else empty.
Add-Type -Namespace UiPerf -Name Threads -ErrorAction SilentlyContinue -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] struct MBI { public System.IntPtr BaseAddress, AllocationBase; public uint AllocationProtect; public System.IntPtr RegionSize; public uint State, Protect, Type; }
[DllImport("kernel32.dll")] static extern System.IntPtr OpenThread(uint access, bool inherit, uint tid);
[DllImport("kernel32.dll")] static extern bool CloseHandle(System.IntPtr h);
[DllImport("kernel32.dll")] static extern int GetThreadDescription(System.IntPtr h, out System.IntPtr desc);
[DllImport("kernel32.dll")] static extern System.IntPtr LocalFree(System.IntPtr p);
[DllImport("kernel32.dll")] static extern System.IntPtr VirtualQueryEx(System.IntPtr proc, System.IntPtr addr, out MBI info, System.IntPtr len);
[DllImport("ntdll.dll")] static extern int NtQueryInformationThread(System.IntPtr h, int cls, out System.IntPtr info, int len, System.IntPtr retLen);
[DllImport("psapi.dll", CharSet = CharSet.Unicode)] static extern uint GetMappedFileNameW(System.IntPtr proc, System.IntPtr addr, System.Text.StringBuilder name, uint size);
public static string Name(uint tid, System.IntPtr proc) {
  // THREAD_QUERY_LIMITED_INFORMATION for the description; THREAD_QUERY_INFORMATION for the start.
  System.IntPtr h = OpenThread(0x0800 | 0x0040, false, tid);
  if (h == System.IntPtr.Zero) h = OpenThread(0x0800, false, tid);
  if (h == System.IntPtr.Zero) return "";
  try {
    System.IntPtr d;
    if (GetThreadDescription(h, out d) >= 0 && d != System.IntPtr.Zero) {
      string s = Marshal.PtrToStringUni(d); LocalFree(d);
      if (!string.IsNullOrEmpty(s)) return s;
    }
    System.IntPtr start;
    // ThreadQuerySetWin32StartAddress
    if (NtQueryInformationThread(h, 9, out start, System.IntPtr.Size, System.IntPtr.Zero) != 0 || start == System.IntPtr.Zero) return "";
    var file = new System.Text.StringBuilder(1024);
    MBI m;
    if (proc == System.IntPtr.Zero || GetMappedFileNameW(proc, start, file, 1024) == 0 || VirtualQueryEx(proc, start, out m, (System.IntPtr)Marshal.SizeOf(typeof(MBI))) == System.IntPtr.Zero) return "?0x" + start.ToString("x");
    return "?" + System.IO.Path.GetFileName(file.ToString()) + "+0x" + (start.ToInt64() - m.AllocationBase.ToInt64()).ToString("x");
  } finally { CloseHandle(h); }
}
'@
# Physical pixels, as the window itself uses (per-monitor aware v2).
[void][UiPerf.User32]::SetProcessDpiAwarenessContext([IntPtr]::new(-4))

<#
  The foreground guard. The measured window is never where the user can see or type into it: the
  user works in other windows on this PC.
  - The guard acts only on the run's own window: every call that changes a window checks first
    that the window belongs to the desktop process this run started (OwnedBy). It never activates,
    raises or focuses any other window, and never attaches to another thread's input.
  - As soon as the window exists it is made a tool window (no taskbar button, no Alt+Tab entry,
    so it cannot be clicked or switched to) and moved past the right edge of the virtual screen
    (every monitor: SM_XVIRTUALSCREEN + SM_CXVIRTUALSCREEN), same size, not activated, never left
    minimized (a minimized page is hidden, and Kaava pauses the tab shown). Once a second both are
    checked again, and the window put back if tao or WebView2 moved it or a monitor was added.
  - Every -GuardMs (50 ms) while the run is live (launch, settle, the wait for the user, the
    driver, the stop), if the run's window is the foreground window it is deactivated itself
    (minimized and restored without activation; Windows picks the next window), and the result is
    checked at once.
  - Each poll is logged (t, phase, in front, the last-input tick, on a monitor: whether any visible
    window of the desktop overlaps a monitor) to <run>.guard.tsv; ui-perf-lib guardRun turns the
    log into the time the window held the foreground and the time it was on a monitor (upper
    bounds) and the run's verdict: more than -MaxFrontMs in front fails the run.
  Chromium's occlusion tracking is off (WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS below), so the page
  stays visible and draws off screen.
#>
function New-Guard($p) {
  [pscustomobject]@{
    P = $p; Pid = [uint32]$p.Id; Handle = [IntPtr]::Zero
    Clock = [Diagnostics.Stopwatch]::StartNew(); AwayAt = -1e9
    Samples = [Collections.Generic.List[string]]::new()
    # How many times the measured window was deactivated (1), and how many times that did not take it out of the front (-1).
    Steps = @{ 1 = 0; -1 = 0 }
    # The guard stopped the desktop: it could not be taken out of the front.
    Killed = $false
    # The window is gone (its desktop exited, or the handle is no longer the run's): no more checks of it.
    Gone = $false
    # One of the run's windows was on a monitor at the last sample (the log names each new one).
    WasShown = $false
  }
}

# The desktop processes the harness started (every run's), so a window of an earlier run is known.
$script:OurPids = [Collections.Generic.HashSet[uint32]]::new()

# Past the right edge of the virtual screen (all monitors): SM_XVIRTUALSCREEN + SM_CXVIRTUALSCREEN;
# its top, SM_YVIRTUALSCREEN. Read each time, so a monitor added during a run is passed too.
function Get-AwayX { [UiPerf.User32]::GetSystemMetrics(76) + [UiPerf.User32]::GetSystemMetrics(78) + 400 }
function Get-AwayY { [UiPerf.User32]::GetSystemMetrics(77) }

function Add-GuardSample($g, [string]$phase, [bool]$front) {
  $on = [UiPerf.User32]::WindowOnAMonitor($g.Pid)
  $shown = $on -ne [IntPtr]::Zero
  # Each time one of the run's windows comes onto a monitor, the log says which (read-only).
  if ($shown -and -not $g.WasShown) { "  on a monitor at $([int]($g.Clock.Elapsed.TotalMilliseconds)) ms ($phase): $([UiPerf.User32]::Describe($on, $g.Handle))" }
  $g.WasShown = $shown
  $g.Samples.Add(('{0:F1}' -f $g.Clock.Elapsed.TotalMilliseconds) + "`t$phase`t$([int]$front)`t$([UiPerf.User32]::LastInputTick())`t$([int]$shown)")
}

# One poll: hand the foreground back if the measured window has it, log, keep the window away.
function Step-Guard($g, [string]$phase) {
  $fg = [IntPtr]::Zero
  $front = [UiPerf.User32]::ForegroundPid([ref]$fg) -eq $g.Pid
  Add-GuardSample $g $phase $front
  # Every new window of the run's desktop, hidden ones too (before Kaava shows its window), off
  # every monitor and out of the taskbar.
  [void][UiPerf.User32]::TameNew($g.Pid, (Get-AwayX), (Get-AwayY))
  if ($front) {
    "  in front at $([int]($g.Clock.Elapsed.TotalMilliseconds)) ms ($phase): $([UiPerf.User32]::Describe($fg, $g.Handle))"
    $step = [UiPerf.User32]::Deactivate($fg, $g.Pid)
    $g.Steps[$step]++
    $fg2 = [IntPtr]::Zero
    $still = [UiPerf.User32]::ForegroundPid([ref]$fg2) -eq $g.Pid
    Add-GuardSample $g $phase $still
    if ($still) {
      # It could not be deactivated: the run's own desktop is stopped at once (by its PID), so it
      # can never keep the foreground; the run fails on its foreground time.
      "  the window could not be deactivated at $([int]($g.Clock.Elapsed.TotalMilliseconds)) ms: stopping the run's desktop (pid $($g.Pid))"
      Stop-Process -Id $g.Pid -Force -ErrorAction SilentlyContinue
      $g.Killed = $true
      Add-GuardSample $g $phase ([UiPerf.User32]::ForegroundPid([ref]$fg2) -eq $g.Pid)
    }
  }
  if ($g.Handle -eq [IntPtr]::Zero) {
    $g.P.Refresh()
    if ($g.P.MainWindowHandle -ne [IntPtr]::Zero) {
      $g.Handle = $g.P.MainWindowHandle
      [void][UiPerf.User32]::MoveAway($g.Handle, $g.Pid, (Get-AwayX), (Get-AwayY))
      [void][UiPerf.User32]::MakeToolWindow($g.Handle, $g.Pid)
      $g.AwayAt = $g.Clock.Elapsed.TotalMilliseconds
    }
  } elseif (-not $g.Gone -and $g.Clock.Elapsed.TotalMilliseconds - $g.AwayAt -ge 1000) {
    $g.AwayAt = $g.Clock.Elapsed.TotalMilliseconds
    if ($g.P.HasExited -or -not [UiPerf.User32]::OwnedBy($g.Handle, $g.Pid)) {
      $g.Gone = $true
      "  the window is gone at $([int]($g.AwayAt / 1000)) s (its desktop exited): no more checks of it"
    } else {
      $r = New-Object UiPerf.User32+RECT
      [void][UiPerf.User32]::GetWindowRect($g.Handle, [ref]$r)
      $x = Get-AwayX
      if ([UiPerf.User32]::IsIconic($g.Handle) -or $r.L -lt $x) {
        [void][UiPerf.User32]::MoveAway($g.Handle, $g.Pid, $x, (Get-AwayY))
        "  the window came back on screen or minimized at $([int]($g.AwayAt / 1000)) s: moved away again"
      }
      if ([UiPerf.User32]::MakeToolWindow($g.Handle, $g.Pid)) { "  the window had lost its tool-window style at $([int]($g.AwayAt / 1000)) s: made a tool window again" }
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
  # The Spy's A1: signals' load, each Claude stand-in also writing a Claude Code's files.
  spy     = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 5; StandIn = 'claude-transcripts'; ClaudeDir = $true }
  # The radar's X1 and its comparison: spy's load, the edits real, in 2 worktrees of a scratch
  # repository (New-CollideRepo), -Collide stand-ins (none for edits) on one shared pool.
  collide = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; Worktrees = $true; StandInArgs = "--collide $Collide" }
  edits   = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; Worktrees = $true; StandInArgs = '--collide 0' }
  # The forecaster's U1: spy's load with usage records, Claude's projects folder there from the start.
  usage   = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 5; StandIn = 'claude-transcripts'; ClaudeDir = $true; Projects = $true; StandInArgs = '--usage' }
  # The review plan's V1: spy's load in 2 worktrees, a turn ending every 60 s.
  review  = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; Worktrees = $true; StandInArgs = '--collide 0 --turn-every 60' }
  # The latency probes (X3, U7): the driver writes into the stand-ins' transcripts (-ClaudeDir).
  radarlag = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; Worktrees = $true; StandInArgs = '--collide 0' }
  reviewlag = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; Worktrees = $true; StandInArgs = '--collide 0 --turn-every 60' }
  # C6, C7: the plan file written into the project's folder before the load (ui-perf.mjs plan).
  buildmap = @{ Spec = 'idle'; Sessions = 1; Wait = 3; Folders = @('plan'); Plan = $true }
  usagelag = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 5; StandIn = 'claude-transcripts'; ClaudeDir = $true; Projects = $true }
  # U7's status-line half: usagelag's load; the driver runs the bin's kaava-statusline.exe.
  statuslag = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 5; StandIn = 'claude-transcripts'; ClaudeDir = $true; Projects = $true }
  # C13: 8 stand-ins at their prompt in one project, a run waiting there (Run: the folder of
  # Folders it is started in); Wake: the driver, then the supervisor's switches under that gate.
  # AA2: 8 fake ACP agents at Idle (kaava-test-fake-acp as acp:opencode, KAAVA_ACP_OPENCODE_PATH in the
  # scratch supervisor's environment; ui-perf.mjs acp starts one per folder), a shell shown; the UI's
  # 10 s unfocused, then the supervisor's switches (Wake AA2).
  acpidle  = @{ Spec = 'idle'; Sessions = 1; Wait = 3; Folders = @('acp1', 'acp2', 'acp3', 'acp4', 'acp5', 'acp6', 'acp7', 'acp8'); Acp = $true; Wake = 'AA2' }
  runidle  = @{ Spec = 'claude-session:8'; Sessions = 8; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; StandInArgs = '--idle-after 5'; Folders = @('runp'); Run = 'runp'; Wake = 'C13'; GitStats = $true }
  # C14: spy's load in two projects (tab 1 in runp), a run in the project not shown, the shown one, or none.
  spyrun   = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 5; StandIn = 'claude-transcripts'; ClaudeDir = $true; Folders = @('runp', 'other'); Run = 'other' }
  spyrunstrip = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 5; StandIn = 'claude-transcripts'; ClaudeDir = $true; Folders = @('runp', 'other'); Run = 'runp' }
  spyrunoff = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 5; StandIn = 'claude-transcripts'; ClaudeDir = $true; Folders = @('runp', 'other') }
  # V1 with a card open, and V7's scrub: review's load.
  reviewcard = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; Worktrees = $true; StandInArgs = '--collide 0 --turn-every 60' }
  reviewscrub = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; Worktrees = $true; StandInArgs = '--collide 0 --turn-every 60'; GitStats = $true }
  # V6's own fixture: a shell shown (tab 1) and one stand-in, its transcript 64 MiB, at its prompt in
  # review_load.py's large repository: its turn ends in a tab not shown, so it is Done (reviewable).
  # Its one turn lasts 60 s, so it ends after the desktop is up (the load's wait, the launch and the
  # 25 s settle: about 40 s): a turn that ends before any client watches leaves the tab Idle, not Done.
  reviewbig = @{ Spec = 'idle,claude-session:1'; Sessions = 2; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; StandInArgs = '--prefill-mib 64 --idle-after 60'; Large = $true; GitStats = $true }
  # X2: collide's stand-ins (no flood), at their prompt once their edits are done, banners up.
  idlebanner = @{ Spec = 'claude-session:8'; Sessions = 8; Wait = 15; StandIn = 'claude-transcripts'; ClaudeDir = $true; Worktrees = $true; StandInArgs = "--collide $Collide --idle-after 10"; Wake = 'X2'; GitStats = $true }
  # A8's grid: whole's load, the preview grid on.
  peekgrid = @{ Spec = 'claude-like:8,flood'; Sessions = 9; Wait = 3 }
  # C17: one shell in plan_load.py's repository (50 versions of docs\BUILD-PLAN.json).
  plantimeline = @{ Spec = 'idle'; Sessions = 1; Wait = 3; PlanRepo = $true; GitStats = $true }
  # CS5, CS6: 3 stand-ins at their prompt in one project with the Chief of Staff's v2 plan and goal
  # folder (Cos: ui-perf.mjs cosfolder); cosrun's stand-in leads append a line every CosLeads s.
  cosidle  = @{ Spec = 'claude-session:3'; Sessions = 3; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; StandInArgs = '--idle-after 5'; Folders = @('cosp'); Cos = $true; Wake = 'CS5' }
  # CM5: cosidle's load with a change applied (cosfolder --changes 1: mockups\, shots\, the goal's
  # changes\ and spec-revs\, the cos watch's four more folders), nothing changing; the switches after.
  cmidle   = @{ Spec = 'claude-session:3'; Sessions = 3; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; StandInArgs = '--idle-after 5'; Folders = @('cosp'); Cos = $true; CosChanges = $true; Wake = 'CM5' }
  cosrun   = @{ Spec = 'claude-session:3'; Sessions = 3; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; StandInArgs = '--idle-after 5'; Folders = @('cosp'); Cos = $true; CosLeads = 60 }
  # CS6's baseline: cosrun's load with no lead reporting.
  cosbase  = @{ Spec = 'claude-session:3'; Sessions = 3; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; StandInArgs = '--idle-after 5'; Folders = @('cosp'); Cos = $true }
  # CS8 at 60 tickets (CosTickets: cosfolder's and cosleads' --tickets), the leads reporting every 10 s.
  cos60    = @{ Spec = 'claude-session:3'; Sessions = 3; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; StandInArgs = '--idle-after 5'; Folders = @('cosp'); Cos = $true; CosTickets = 60; CosLeads = 10 }
  # CS9: one stand-in whose turns end every 12 s (the questions panel's lead); the driver writes the probes.
  coslag   = @{ Spec = 'claude-session:1'; Sessions = 1; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; StandInArgs = '--turn-every 12'; Folders = @('cosp'); Cos = $true }
  # SM1: 3 stand-in leads with 4 or 40 subagents each (one call a second among them), each lead's lines
  # naming its spawns (CosSpawns: cosleads --spawns); the switches after the driver (Wake SM1).
  smart4   = @{ Spec = 'claude-session:3'; Sessions = 3; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; StandInArgs = '--subagents 4'; Folders = @('cosp'); Cos = $true; CosLeads = 60; CosSpawns = 4; Wake = 'SM1' }
  smart40  = @{ Spec = 'claude-session:3'; Sessions = 3; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; StandInArgs = '--subagents 40'; Folders = @('cosp'); Cos = $true; CosLeads = 60; CosSpawns = 40; Wake = 'SM1' }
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
  # The binders plan's W1: signals' load in W1_LOAD's folders (ui-perf-lib), its binders saved.
  binders  = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 3; StandIn = 'claude-signals'; Binders = $true; Seconds = 60 }
}

# The context switches so far of each thread of the supervisor `$supPid` (thread id -> raw count),
# from Windows' own Thread counters: the same data as Get-Counter
# '\Thread(kaava-supervisor*)\Context Switches/sec', read raw. Only that process's threads, by
# ID Process: the user's own supervisor has the same name. With each thread's name (thread id ->
# UiPerf.Threads::Name), so ui-perf-lib switchRate reports the switches per thread.
function Get-SupervisorSwitches($sup) {
  $data = (New-Object Diagnostics.PerformanceCounterCategory 'Thread').ReadCategory()
  $cs = $data['Context Switches/sec']; $tid = $data['ID Thread']; $owner = $data['ID Process']
  $out = @{}; $names = @{}
  foreach ($name in @($cs.Keys)) {
    if (-not "$name".StartsWith('kaava-supervisor')) { continue }
    if ($owner[$name].RawValue -ne $sup.Id) { continue }
    $id = [uint32]$tid[$name].RawValue
    $out["$id"] = $cs[$name].RawValue
    $names["$id"] = [UiPerf.Threads]::Name($id, $sup.Handle)
  }
  return @{ threads = $out; names = $names }
}

# idlewake, and the idle cases after their driver (runidle: C13; idlebanner: X2): the scratch
# supervisor's context switches a second over -IdleWakeSeconds, sampled every -IdleWakeEvery s with
# the page left alone; `$merge`: added to the run the driver wrote (`$out`), under gate `$gate`.
# `$gitLog` (the supervisor's stderr, for a case with GitStats): its git spawns over the same window.
function Measure-Switches($sup, $g, [string]$run, [string]$out, [string]$label, [int]$round, [string]$gate, [string]$gitLog, [bool]$merge) {
  $samples = Join-Path $run 'switches.jsonl'
  $from = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  $clock = [Diagnostics.Stopwatch]::StartNew()
  $lines = [Collections.Generic.List[string]]::new()
  while ($true) {
    $now = $clock.Elapsed.TotalSeconds
    $seen = Get-SupervisorSwitches $sup
    $lines.Add((@{ t = $now; threads = $seen.threads; names = $seen.names } | ConvertTo-Json -Compress))
    if ($clock.Elapsed.TotalSeconds -ge $IdleWakeSeconds) { break }
    Watch-Guard $g 'drive' ($IdleWakeEvery * 1000) $null
  }
  $to = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  [IO.File]::WriteAllLines($samples, $lines)
  $more = @('--gate', $gate)
  if ($merge) { $more += @('--merge', '1') }
  if ($gitLog) { $more += @('--supervisor-log', $gitLog, '--from', "$from", '--to', "$to") }
  "  " + (node $driver switches $samples --out $out --bin $label --round $round @more)
}

# -ProfiledPair: one sample of the CPU time (Thread\% Processor Time, read raw: 100 ns ticks) of
# every thread of the run's own processes: its scratch supervisor, its desktop, and the WebView2
# processes whose command line names the run's profile folder ($tp.Wv2), each kind from its
# --type (ui-perf-lib webviewKind's rule). Appended to $tp.Lines as { t, threads, names }, keyed
# <pid>:<tid> and named <kind>/<thread name> (GetThreadDescription; else where it started). Read-only.
function Add-ThreadSample($tp, $sup, $p) {
  $kinds = @{ "$($sup.Id)" = 'supervisor'; "$($p.Id)" = 'desktop' }
  foreach ($w in @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { "$($_.CommandLine)".Contains($tp.Wv2) })) {
    $type = if ("$($w.CommandLine)" -match '--type=([\w-]+)') { $Matches[1] } else { 'browser' }
    $kinds["$($w.ProcessId)"] = switch ($type) { 'gpu-process' { 'gpu' } 'crashpad-handler' { 'crashpad' } default { $type } }
  }
  $data = (New-Object Diagnostics.PerformanceCounterCategory 'Thread').ReadCategory()
  $cpu = $data['% Processor Time']; $tid = $data['ID Thread']; $owner = $data['ID Process']
  $threads = @{}; $names = @{}
  foreach ($inst in @($cpu.Keys)) {
    $procId = "$($owner[$inst].RawValue)"
    if (-not $kinds.ContainsKey($procId)) { continue }
    $id = [uint32]$tid[$inst].RawValue
    $key = "${procId}:$id"
    $threads[$key] = $cpu[$inst].RawValue
    if (-not $tp.Names.ContainsKey($key)) {
      # The process object kept (its handle lives as long as it does), for an unnamed thread's start.
      if (-not $tp.Procs.ContainsKey($procId)) { $tp.Procs[$procId] = try { [Diagnostics.Process]::GetProcessById([int]$procId) } catch { $null } }
      $h = try { $tp.Procs[$procId].Handle } catch { [IntPtr]::Zero }
      $n = [UiPerf.Threads]::Name($id, $(if ($h) { $h } else { [IntPtr]::Zero }))
      $tp.Names[$key] = "$($kinds[$procId])/$(if ($n) { $n } else { "tid $id" })"
    }
    $names[$key] = $tp.Names[$key]
  }
  $tp.Lines.Add((@{ t = $tp.Clock.Elapsed.TotalSeconds; threads = $threads; names = $names } | ConvertTo-Json -Compress))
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

# collide, edits, review: a scratch repository in the run's folder, src\file_0..49.ts committed
# (the pool), target\ and node_modules\ ignored (R2's build storm writes there), and a second
# worktree of it on its own branch. Returns the two worktrees' folders. Its own identity and no
# hooks, through -c: nothing of the user's git config is written or needed.
function New-CollideRepo([string]$run) {
  $a = Join-Path $run 'repo'
  $b = Join-Path $run 'repo-wt-b'
  New-Item -ItemType Directory -Force (Join-Path $a 'src') | Out-Null
  foreach ($k in 0..49) { [IO.File]::WriteAllText((Join-Path $a "src\file_$k.ts"), "export const v$k = $k;`n") }
  [IO.File]::WriteAllText((Join-Path $a '.gitignore'), "target/`nnode_modules/`n")
  $git = 'git -c core.hooksPath=NUL -c core.autocrlf=false -c user.name=loadgen -c user.email=loadgen@example.invalid -c commit.gpgsign=false'
  cmd /c "($git -C `"$a`" init -q -b main && $git -C `"$a`" add -A && $git -C `"$a`" commit -q -m fixture && $git -C `"$a`" worktree add -q -b wt-b `"$b`") >nul 2>&1"
  if ($LASTEXITCODE -ne 0 -or -not (Test-Path (Join-Path $b 'src\file_49.ts'))) { throw "the scratch repository was not made ($a)" }
  return @($a, $b)
}

function Start-ScratchSupervisor([string]$binDir, [string]$state, [string]$claude = $ClaudePath) {
  $env:KAAVA_STATE_DIR = $state
  if ($claude) { $env:KAAVA_CLAUDE_PATH = $claude }
  # The run measures its own load, not the PC's: unless the case gives it a Claude folder of its
  # own, the supervisor gets an empty one (projects\ and sessions\ in it, as in a real one, so the
  # usage service and the Claude link watch their folders rather than poll for them), never the
  # user's ~\.claude, where every other Claude Code session's transcript writes
  # would wake it (the 4a11aae round's idlewake: the usage service and its watch; 2.5 to 6.7
  # switches a second with a few agents at work).
  $quiet = $null
  if (-not $env:KAAVA_CLAUDE_CONFIG_DIR) {
    $quiet = Join-Path (Split-Path -Parent $state) 'claude-quiet'
    New-Item -ItemType Directory -Force (Join-Path $quiet 'projects'), (Join-Path $quiet 'sessions') | Out-Null
    $env:KAAVA_CLAUDE_CONFIG_DIR = $quiet
  }
  # Its output in the state folder: its open line is E4's open, migrate and unwrap time.
  $sup = Start-Process -FilePath (Join-Path $binDir 'kaava-supervisor.exe') -ArgumentList 'run' -PassThru -WindowStyle Hidden -RedirectStandardError (Join-Path $state 'supervisor.err') -RedirectStandardOutput (Join-Path $state 'supervisor.out')
  if ($quiet) { Remove-Item Env:KAAVA_CLAUDE_CONFIG_DIR -ErrorAction SilentlyContinue }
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

<#
  The GPU caches of a WebView2 profile: the shaders and Graphite (Dawn) pipelines the GPU process
  compiled. Every run's profile is new, so with none of them the first draw of each kind of quad
  in a run compiles its pipeline (D3D FXC, about 15-30 ms each, on the GPU process's critical path):
  a split's first show paid for a dimmed pane's (an image drawn with opacity) and the typing pane's
  glow, and an open tour's callout (its rise is an opacity animation) had already paid for the
  first. A profile that has run Kaava before has them on disk and loads each in about 0.3 ms.
  -GpuCache warm (the default) measures that profile: each bin keeps the caches of its last run
  in <bin>\gpu-cache and its next run starts with them; a bin's first run in a series with none
  yet is a warm-up, not counted. -GpuCache cold measures a first launch on a new profile.
#>
$GpuCacheDirs = 'EBWebView\GPUPersistentCache', 'EBWebView\ShaderCache', 'EBWebView\Default\GPUCache', 'EBWebView\Default\DawnGraphiteCache', 'EBWebView\Default\DawnWebGPUCache'
# A bin folder's gpu-cache-mode.txt (warm or cold) overrides -GpuCache for that bin.
function Get-GpuCacheMode([string]$binDir) {
  $f = Join-Path $binDir 'gpu-cache-mode.txt'
  if (Test-Path -LiteralPath $f) { (Get-Content -LiteralPath $f -Raw).Trim() } else { $GpuCache }
}
function Copy-GpuCache([string]$from, [string]$to) {
  foreach ($c in $GpuCacheDirs) {
    $src = Join-Path $from $c
    if (-not (Test-Path -LiteralPath $src)) { continue }
    $dst = Join-Path $to $c
    try {
      if (Test-Path -LiteralPath $dst) { Remove-Item -LiteralPath $dst -Recurse -Force }
      New-Item -ItemType Directory -Force (Split-Path $dst) | Out-Null
      Copy-Item -LiteralPath $src -Destination $dst -Recurse -Force -ErrorAction Stop
    } catch { "  the GPU cache $c was not copied: $($_.Exception.Message)" }
  }
}

# One UI run, watched by the guard throughout. Returns the guard's verdict line (ui-perf.mjs guard).
function Invoke-UiRun([string]$binDir, [string]$label, [string]$kase, [int]$round, [int]$attempt) {
  $name = "run-$kase-$label-r$round" + $(if ($attempt -gt 1) { "-a$attempt" } else { '' })
  $run = Join-Path $Out $name
  New-Item -ItemType Directory -Force (Join-Path $run 'state'), (Join-Path $run 'wv2') | Out-Null
  $state = Join-Path $run 'state'
  if ($kase -eq 'startup' -and $StartupState) { Copy-Item -Path (Join-Path $StartupState '*') -Destination $state -Recurse -Force }
  $L = $loads[$kase]
  $sup = $null; $p = $null; $g = $null; $leads = $null
  # Native programs' stderr is not an error here: exit codes are checked.
  $ErrorActionPreference = 'Continue'
  $errFile = Join-Path $run 'driver.err'
  $outFile = Join-Path $run 'driver.out'
  try {
    $claude = if ($kase -eq 'signals') { Get-SignalsStandIn $binDir } elseif ($L.StandIn) { Get-SignalsStandIn $binDir $L.StandIn } else { $ClaudePath }
    if ($L.StandIn) {
      # The stand-in's options (kaava-loadgen reads <exe>.args when started bare): this case's, or
      # none (the stand-in copy is shared by the cases, so a case without them removes the file).
      $argsFile = "$claude.args"
      if ($L.StandInArgs) { [IO.File]::WriteAllText($argsFile, $L.StandInArgs) } elseif (Test-Path -LiteralPath $argsFile) { Remove-Item -LiteralPath $argsFile }
    }
    if ($L.ClaudeDir) {
      # The stand-in's Claude folder: a scratch one, the supervisor told by KAAVA_CLAUDE_CONFIG_DIR and
      # the stand-in by its sidecar (a session's environment is the user's own).
      $claudeDir = Join-Path $run 'claude'
      New-Item -ItemType Directory -Force $claudeDir | Out-Null
      [IO.File]::WriteAllText("$claude.claude-dir", $claudeDir)
      $env:KAAVA_CLAUDE_CONFIG_DIR = $claudeDir
      # usage: Claude's projects folder there from the start, as on a PC Claude Code has run on (the
      # usage service watches it only if it exists when the supervisor starts).
      if ($L.Projects) { New-Item -ItemType Directory -Force (Join-Path $claudeDir 'projects') | Out-Null }
      if (Test-Path (Join-Path $binDir 'spy-off.txt')) { $empty = Join-Path $run 'claude-empty'; New-Item -ItemType Directory -Force $empty | Out-Null; $env:KAAVA_CLAUDE_CONFIG_DIR = $empty }
    }
    # The cases that count git spawns: the scratch supervisor alone says each on its stderr.
    if ($L.GitStats -or $GitStats) { $env:KAAVA_GIT_STATS = '1' }
    # acpidle: the fake ACP agent beside the tools (built with: cargo build --profile release-supervisor
    # -p kaava-supervisor --bin kaava-test-fake-acp, copied into the bin), started as acp:opencode.
    if ($L.Acp) {
      $fakeAcp = Join-Path (Get-ToolDir $binDir) 'kaava-test-fake-acp.exe'
      if (-not (Test-Path -LiteralPath $fakeAcp)) { throw "acpidle needs $fakeAcp (cargo build --profile release-supervisor -p kaava-supervisor --bin kaava-test-fake-acp)" }
      $env:KAAVA_ACP_OPENCODE_PATH = $fakeAcp
    }
    $sup = Start-ScratchSupervisor $binDir $state $claude
    Remove-Item Env:KAAVA_CLAUDE_CONFIG_DIR, Env:KAAVA_GIT_STATS, Env:KAAVA_ACP_OPENCODE_PATH -ErrorAction SilentlyContinue
    $spec = $L.Spec -replace 'claude-like', $ClaudeMode
    if ($Cwds) { $env:UI_PERF_CWDS = $Cwds }
    if ($L.Binders) {
      # W1's fixture: a fresh one per run, in the repo-safety scratch root (its git is sandboxed).
      $fx = (python (Join-Path $repo 'scripts\repo-safety\binders_load.py') "w1-$name" | ConvertFrom-Json).root
      if (-not $fx) { throw 'the binders fixture was not made' }
      $lib = 'file:///' + ((Join-Path $repo 'apps/desktop/scripts/ui-perf-lib.mjs') -replace '\\', '/')
      $cwdList = node -e "import('$lib').then((l) => console.log(l.W1_LOAD.cwds.join(';')))"
      $env:UI_PERF_CWDS = ($cwdList -split ';' | ForEach-Object { Join-Path $fx $_ }) -join ';'
    }
    if ($L.Folders) {
      # The case's own project folders, made fresh in the run's directory.
      $folders = @($L.Folders | ForEach-Object { Join-Path $run "p\$_" })
      New-Item -ItemType Directory -Force $folders | Out-Null
      $env:UI_PERF_CWDS = $folders -join ';'
      if ($L.Plan) { $planFile = Join-Path $folders[0] 'docs\BUILD-PLAN.json'; node $driver plan $planFile | Out-Null }
      # The Chief of Staff cases: its v2 plan (cos60: of 60 tickets) and goal folder (no report file yet).
      $cosTickets = if ($L.CosTickets) { @('--tickets', "$($L.CosTickets)") } else { @() }
      if ($L.CosChanges) { $cosTickets += @('--changes', '1') }
      if ($L.Cos) { "  cos: " + (node $driver cosfolder $folders[0] @cosTickets) }
    }
    # collide, edits, review: the sessions in the scratch repository's 2 worktrees in turn (4 each).
    if ($L.Worktrees) { $env:UI_PERF_CWDS = (New-CollideRepo $run) -join ';' }
    # reviewbig: the large repository with its 200 dirty files (built once, kept; review_load.py).
    if ($L.Large) {
      $large = (python (Join-Path $repo 'scripts\repo-safety\review_load.py') | Select-Object -Last 1 | ConvertFrom-Json).root
      if (-not $large) { throw 'the large review fixture was not made' }
      $env:UI_PERF_CWDS = $large
    }
    # plantimeline: a fresh repository whose plan file has 50 git versions (plan_load.py).
    if ($L.PlanRepo) {
      $versions = Join-Path $run 'planversions'
      node $driver planversions $versions | Out-Null
      $tag = "c17-$name" -replace '[^A-Za-z0-9-]', '-'
      $planRepo = (python (Join-Path $repo 'scripts\repo-safety\plan_load.py') $tag $versions | ConvertFrom-Json).root
      if (-not $planRepo) { throw 'the plan timeline fixture was not made' }
      $env:UI_PERF_CWDS = $planRepo
    }
    # -RestoreMode: the scratch supervisor's restore mode before any session starts (Tabs: no screens
    # saved, to measure the saver's share). A bin without persistence ignores it.
    # A bin folder's restore-mode.txt overrides it for that bin (a copy of a bin in another mode).
    $mode = $RestoreMode; $modeFile = Join-Path $binDir 'restore-mode.txt'; if (Test-Path $modeFile) { $mode = (Get-Content -LiteralPath $modeFile -Raw).Trim() }
    if ($mode) { node $driver setting $state restore_mode $mode | Out-Null }
    # The tour seen, as after anyone's first launch (-FirstLaunch: left open). A supervisor without the
    # setting answers with an error, which the driver accepts.
    if (-not $FirstLaunch) { node $driver setting $state tour_seen 1 | Out-Null }
    if ($L.Binders) { "  " + (node $driver binders $state $fx) }
    $ids = node $driver load $state (Get-ToolDir $binDir) $spec '160x45' $run
    Remove-Item Env:UI_PERF_CWDS, Env:KAAVA_CLAUDE_PATH -ErrorAction SilentlyContinue
    if ($LASTEXITCODE -ne 0) { throw "the load failed" }
    "  load $($spec): $ids"
    # runidle, spyrun, spyrunstrip: the playbook run stand-in in its folder, once the load's tabs are
    # up (ui-perf.mjs run: a run_check and a run_start; nothing is sent or typed). A supervisor
    # without playbooks says so and the run goes on without one (an older bin's same load).
    # acpidle: one fake ACP agent per folder, started and at Idle (ui-perf.mjs acp), before the desktop.
    if ($L.Acp) {
      $acpLine = node $driver acp $state @($L.Folders | ForEach-Object { Join-Path $run "p\$_" })
      if ($LASTEXITCODE -ne 0) { throw "the fake ACP agents did not start: $acpLine" }
      "  acp: $acpLine"
    }
    if ($L.Run) {
      $runLine = node $driver run $state (Join-Path $run "p\$($L.Run)")
      if ($LASTEXITCODE -ne 0) { throw "the run stand-in did not start: $runLine" }
      "  run: $runLine"
    }
    Start-Sleep -Seconds $L.Wait
    $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $run 'wv2'
    # -GpuCache warm: the shaders and pipelines this bin's earlier runs compiled (Copy-GpuCache).
    if ((Get-GpuCacheMode $binDir) -eq 'warm') { Copy-GpuCache (Join-Path $binDir 'gpu-cache') $env:WEBVIEW2_USER_DATA_FOLDER }
    # Chromium hides a page whose window other windows cover (native window occlusion), and Kaava
    # then pauses the tab shown, as when minimized. The window is kept off screen, so occlusion is
    # turned off: the page stays visible.
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$Port --disable-features=CalculateNativeWinOcclusion"
    # The desktop builds its window already shown, not activated, not focusable, off the taskbar and
    # past every monitor (lib.rs HARNESS_WINDOW; a bin older than it ignores this and the guard does it).
    $env:KAAVA_HARNESS_WINDOW = "$(Get-AwayX),$(Get-AwayY)"
    # The startup case's reference: the wall clock just before the launch (ui-perf-lib startupMs).
    $launchedAt = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $p = Start-Process -FilePath (Join-Path $binDir 'kaava-desktop.exe') -PassThru
    [void]$script:OurPids.Add([uint32]$p.Id)
    $g = New-Guard $p
    Remove-Item Env:WEBVIEW2_USER_DATA_FOLDER, Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS, Env:KAAVA_HARNESS_WINDOW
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
      Measure-Switches $sup $g $run (Join-Path $Out "$name.json") $label $round 'E2' '' $false
    } elseif ($gate -eq 'go') {
      $fg = [IntPtr]::Zero
      $inFront = [UiPerf.User32]::ForegroundPid([ref]$fg) -eq $g.Pid
      "  desktop pid $($p.Id) (window in front: $inFront, off screen), supervisor pid $($sup.Id)"
      $order = if ($round % 2 -eq 1) { 'A' } else { 'B' }
      $secs = if ($kase -eq 'idle') { $IdleSeconds } elseif ($L.Seconds) { $L.Seconds } else { $Seconds }
      $layoutArgs = if ($Layout) { @('--layout', $Layout) + $(if ($LayoutAtStart) { @('--layout-reload', '1') } else { @() }) } else { @() }
      if ($Profile -and @('whole', 'signals', 'spy', 'collide', 'edits', 'usage', 'review', 'reviewcard', 'spyrun', 'spyrunstrip', 'spyrunoff', 'splitc', 'splitf', 'split3c', 'split3f', 'split4c', 'split4f', 'floodone', 'typical', 'storm', 'stormheld', 'stormq') -contains $kase) { $layoutArgs += @('--profile', (Join-Path $Out "$name.cpuprofile")) }
      if ($Trace -and @('whole', 'signals', 'spy', 'collide', 'edits', 'usage', 'review', 'reviewcard', 'spyrun', 'spyrunstrip', 'spyrunoff', 'peekgrid', 'splitc', 'splitf', 'split3c', 'split3f', 'split4c', 'split4f', 'floodone', 'typical', 'storm', 'stormheld', 'stormq') -contains $kase) { $layoutArgs += @('--trace', (Join-Path $Out "$name.trace.json")) }
      if ($kase -eq 'shots') { $layoutArgs += @('--shots', $(if ($Shots) { $Shots } else { Join-Path $run 'shots' }), '--shots-queue', '1', '--shots-look', '1') }
      $argv = @($driver, 'drive', $kase, (Join-Path $Out "$name.json"), '--port', "$Port", '--state', $state, '--desktop', "$($p.Id)", '--sessions', "$($L.Sessions)", '--order', $order, '--seconds', "$secs", '--bin', $label, '--round', "$round", '--repo', $repo, '--front', "$inFront", '--launched-at', "$launchedAt", '--gpu-cache', (Get-GpuCacheMode $binDir), '--bindir', $binDir) + $layoutArgs
      # The probes write into the stand-ins' Claude folder (the run's own scratch one).
      if ($L.ClaudeDir) { $argv += @('--claude-dir', $claudeDir) }
      if ($L.Plan) { $argv += @('--plan-file', $planFile) }
      # coslag: the project whose leads' report files the board probes append to.
      if ($L.Cos) { $argv += @('--cos-project', (Join-Path $run "p\$($L.Folders[0])")) }
      # -ProfiledPair: the run's threads sampled while the driver runs (Get-RunThreads).
      $tp = if ($ProfiledPair) { @{ Lines = [Collections.Generic.List[string]]::new(); Clock = [Diagnostics.Stopwatch]::StartNew(); Next = 0.0; Procs = @{}; Names = @{}; Wv2 = (Join-Path $run 'wv2') } } else { $null }
      # cosrun, cos60, smart4, smart40: the stand-in leads append their report lines beside the driver
      # (no Claude; no window); cos60's of its 60 tickets, the smart cases' naming their spawns.
      if ($L.CosLeads) {
        $leadsSecs = $secs + 120
        $leadsArgs = @($driver, 'cosleads', (Join-Path $run "p\$($L.Folders[0])"), '--seconds', "$leadsSecs", '--every', "$($L.CosLeads)")
        if ($L.CosTickets) { $leadsArgs += @('--tickets', "$($L.CosTickets)") }
        if ($L.CosSpawns) { $leadsArgs += @('--spawns', "$($L.CosSpawns)") }
        $leads = Start-Process -FilePath $node -ArgumentList (Join-Args $leadsArgs) -NoNewWindow -PassThru -RedirectStandardOutput (Join-Path $run 'cosleads.out') -RedirectStandardError (Join-Path $run 'cosleads.err')
        [void]$script:OurPids.Add([uint32]$leads.Id)
      }
      # The driver runs beside the guard, which keeps polling until it exits.
      $dp = Start-Process -FilePath $node -ArgumentList (Join-Args $argv) -NoNewWindow -PassThru -RedirectStandardOutput $outFile -RedirectStandardError $errFile
      $null = $dp.Handle # without this, Windows PowerShell loses the exit code
      Watch-Guard $g 'drive' 0 {
        if ($tp -and $tp.Clock.Elapsed.TotalSeconds -ge $tp.Next) { Add-ThreadSample $tp $sup $p; $tp.Next += $ThreadEvery }
        $dp.HasExited
      }
      $dp.WaitForExit()
      $driven = $dp.ExitCode -eq 0
      if (-not $driven) { "  the driver failed: $(Get-Content $errFile -Raw)" }
      else { "  $(Get-Content $outFile -Raw)".TrimEnd() }
      if ($driven -and $tp) {
        Add-ThreadSample $tp $sup $p
        $threads = Join-Path $Out "$name.threads.jsonl"
        [IO.File]::WriteAllLines($threads, $tp.Lines)
        "  threads: " + (node $driver threads $threads --merge (Join-Path $Out "$name.json"))
      }
      # runidle, idlebanner: once the driver has read the page, the page left alone while the
      # supervisor's threads are counted, added to the driver's run under the case's gate.
      if ($driven -and $L.Wake) { Measure-Switches $sup $g $run (Join-Path $Out "$name.json") $label $round $L.Wake $(if ($L.GitStats) { Join-Path $state 'supervisor.err' } else { '' }) $true }
    }
  } finally {
    if ($leads) { Stop-Process -Id $leads.Id -Force -ErrorAction SilentlyContinue; $leads = $null }
    if ($p) {
      if ($g) { Step-Guard $g 'stop' }
      Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; $p.WaitForExit(10000) | Out-Null
      if ($g) { Step-Guard $g 'stop' }
    }
    Start-Sleep -Seconds 2
    Stop-ScratchSupervisor $binDir $state $sup
    # plantimeline's repository is the run's own: removed once its supervisor has stopped.
    if ($L.PlanRepo -and $tag) { python (Join-Path $repo 'scripts\repo-safety\plan_load.py') $tag --remove | Out-Null }
    # What this run compiled is kept for the bin's next run, once its WebView2 processes (which
    # hold the cache files open) have gone after its desktop.
    if ((Get-GpuCacheMode $binDir) -eq 'warm' -and $p) {
      $wv2 = Join-Path $run 'wv2'
      for ($w = 0; $w -lt 40 -and @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { "$($_.CommandLine)".Contains($wv2) }).Count -gt 0; $w++) { Start-Sleep -Milliseconds 500 }
      Copy-GpuCache $wv2 (Join-Path $binDir 'gpu-cache')
    }
  }
  if (-not $g) { return $null }
  $tsv = Join-Path $Out "$name.guard.tsv"
  [IO.File]::WriteAllLines($tsv, $g.Samples)
  $taken = ($g.Steps.Values | Measure-Object -Sum).Sum
  if ($taken -gt 0) { "  the window was found in front $taken time(s); deactivated (hidden, shown without activating) $($g.Steps[1]); still in front after $($g.Steps[-1])" + $(if ($g.Killed) { '; the desktop was stopped' } else { '' }) }
  $verdictLine = node $driver guard $tsv --out (Join-Path $Out "$name.guard.json") --run (Join-Path $Out "$name.json") --max-front-ms $MaxFrontMs --attempt $attempt --retries $Retries
  "  guard: $verdictLine"
  return $verdictLine
}

function Invoke-EchoRun([string]$binDir, [string]$label, [int]$round, [string]$kase = 'echo') {
  $name = "run-$kase-$label-r$round"
  # echopeek: a Peek on the flood tab, and the supervisor's times under the lock on its stderr.
  $peek = $kase -eq 'echopeek'
  $state = Join-Path (Join-Path $Out $name) 'state'
  New-Item -ItemType Directory -Force $state | Out-Null
  $ErrorActionPreference = 'Continue'
  $text = Join-Path $Out "$name.txt"
  $sup = $null
  try {
    if ($peek) { $env:KAAVA_PEEK_STATS = '1' }
    $sup = Start-ScratchSupervisor $binDir $state
    Remove-Item Env:KAAVA_PEEK_STATS -ErrorAction SilentlyContinue
    # The flood scenario measures the idle case first, then under the load.
    $tools = Get-ToolDir $binDir
    $modeArgs = if ($ClaudeMode -ne 'claude-like') { @('--claude-mode', $ClaudeMode) } else { @() }
    if ($peek) { $modeArgs += @('--peek') }
    & (Join-Path $tools 'kaava-echo-bench.exe') --scenario flood --state-dir $state --loadgen (Join-Path $tools 'kaava-loadgen.exe') @modeArgs *> $text
  } finally {
    Stop-ScratchSupervisor $binDir $state $sup
  }
  # After the stop: the supervisor's stderr is whole (its peek line comes when the bench's connection closes).
  $m = node $driver echo $text --out (Join-Path $Out "$name.json") --bin $label --round $round --supervisor-log (Join-Path $state 'supervisor.err')
  "  $m"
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
      # -GpuCache warm: a bin with no GPU caches yet gets them from a warm-up run of this case, kept
      # under warmup\ and never counted.
      if ((Get-GpuCacheMode $b) -eq 'warm' -and $kase -ne 'echo' -and -not (Test-Path (Join-Path $b 'gpu-cache'))) {
        "round $r, $kase, $($labels[$b]): a warm-up run (no GPU caches yet for this bin), not counted"
        $counted = $Out; $Out = Join-Path $counted 'warmup'; New-Item -ItemType Directory -Force $Out | Out-Null
        try {
          Invoke-UiRun $b $labels[$b] $kase $r 1 | ForEach-Object { if ("$_".StartsWith('{"verdict"')) { if (("$_" | ConvertFrom-Json).next -eq 'fail') { $failedForeground++ } } else { $_ } }
        } catch { "  FAILED: $($_.Exception.Message)" } finally { $Out = $counted }
        if ($failedForeground -ge 2) { throw "two runs held the foreground for more than $MaxFrontMs ms: stopping, so no window of the harness keeps taking the user's place" }
      }
      # A run the user interrupted (input while it measured) is retried, up to -Retries times, then
      # skipped (ui-perf-lib guardNext); every attempt keeps its files, and only an ok one counts.
      for ($attempt = 1; ; $attempt++) {
        "round $r, $kase, $($labels[$b])" + $(if ($attempt -gt 1) { ", attempt $attempt" } else { '' })
        $next = 'count'
        try {
          if ($kase -eq 'echo' -or $kase -eq 'echopeek') { Invoke-EchoRun $b $labels[$b] $r $kase }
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
} finally {
  Exit-MeasureLock $script:MeasureLock $LockPath
}
