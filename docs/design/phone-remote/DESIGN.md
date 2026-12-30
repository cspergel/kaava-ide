# Kaava Remote: the design

Date: 2026-12-21. Branch: `phone-remote`. Status: design approved by the user; being built.

Kaava Remote is a web page on the user's iPhone that shows and controls the tabs running on their PC.
The iPhone is the main target. Android differences are in section 13.

- Prototype: `prototype/index.html` (one file, made-up data, no network).
- Pictures: `screenshots/`.
- It replaces one rule of `docs/plans/2026-11-27-phone-companion.md`: that the phone never types into a
  terminal (CP1, CP2, CP3). The other rules stand. Section 11 lists the conflicts found.

**How sure each statement is.** "Checked in code" means read in this repository, with file and line.
"Source" means a page listed in section 19. "Assumed" and "check on the iPhone" mean what they say.
Headless Chrome on Windows ran every test here. It can't show how iOS behaves.

---

## 1. Principles

1. **The question first.** Most visits are "something needs me". That path gets the fewest taps and the best place on the screen.
2. **Say which tab, everywhere you can type.** The text box names it. Each tab keeps its own draft.
3. **Nothing is sent unless it was seen.** An answer goes only if the screen still shows what the user read. Nothing waits in a queue.
4. **Looking at text never changes the PC.** Only the live Screen may resize a tab, and the PC takes the size back by being used.
5. **Know no program.** Every tab works through the same screen, keys and text box. Where Kaava knows more, it adds; where it doesn't, the plain way is still there.
6. **Say what is true.** "Showing 14:07", "It may have arrived", "Kaava can't tell these choices apart".

---

## 2. Main decisions

| Problem | Options weighed | Chosen | Why |
|---|---|---|---|
| **Reading a wide screen** | pan and zoom; wrap the grid on the phone; make the tab phone-sized; a separate chat view | **Two views: Read and Screen.** Read is text wrapped to the phone. Screen is the real grid | Panning 148 columns to read a sentence is slow. A chat view needs work for each program, and breaks (section 14, Omnara and Happy) |
| **Whose size** | always the PC's (agreed); always the phone's; the smallest client's (old tmux); whoever used it last (tmux `latest`) | **Automatic:** phone size while nobody is at the PC, else the PC's size | Section 5. This changes the agreed default |
| **Drawing the terminal** | xterm.js with raw output; Peek pictures; row updates from the supervisor | **Row updates** (`view`), drawn as page text | Section 10.2. Bounded data, native selection, VoiceOver can read it, no second terminal answering queries |
| **Typing** | keys go straight in; write then send; both | **Write then send.** Direct typing is a switch | Autocorrect, dictation and swipe typing work only in a real text box. Direct typing breaks composed input (Orca #24819) |
| **Answering** | parse each program's prompt; hold the request in a hook (M10); raw keys only; read numbered rows | **Read numbered rows, any program. If unsure, raw keys** | Section 7. Works for Claude and Codex today. M10 can replace the button's action later without changing the screen |
| **Key for a choice** | send the digit; send the letter; arrows then Enter | **Arrows, check the marked row, then Enter** | Users report that digits are sometimes ignored or typed into the prompt in Claude Code (#64629). Codex's letters can be remapped. Arrows and Enter are in both |
| **Moving between tabs** | swipe the screen; bottom tab strip; title | **Home, title sheet, swipe the title** | The screen needs sideways panning, and the left edge belongs to iOS |

---

## 3. Screens and states

### 3.1 Home

Top to bottom:

1. PC name and connection: "Studio PC", "Live".
2. **Needs you:** one box, longest wait first. Tab name, project, what it asks, how long.
3. **Finished, not seen yet:** Done and Failed tabs not opened since.
4. **Projects** in the PC's order. Under each: its missions, then "No mission". Each tab: state mark, name, program and state.
5. Fixed at the bottom, in thumb reach: **Answer the first of 2** (only when something asks) and **New tab**.

| State | What it shows |
|---|---|
| Loading | The last summary in grey with "showing 14:07". On the very first open: "Connecting to Studio PC…". Never a blank page |
| No tabs | "No tabs open on Studio PC." and New tab |
| Project with no tabs | Its row, "No tabs", and + |
| Not connected | "Disconnected since 14:07. Retrying." with **Connection help** Marks lose their colour, words stay |
| PC asleep | "PC asleep since 14:07. It can't be woken from here." |
| Remote off on the PC | "Kaava Remote is off on Studio PC. Turn it on in Kaava's Settings." |
| Phone removed | "This phone was removed on the PC." and **Pair again** |
| Versions differ | "Update Kaava on the PC" or "Reload the app" (existing `phone_refused`) |

Loading, first open, no tabs, off, removed and versions are specified here but are not in the prototype.

### 3.2 A tab

- **Header:** back (with the count of other tabs that need you), the tab's name, state and project, **Read | Screen**, and options.
- **Middle:** Read or Screen.
- **Bottom:** the key row, then the text box.

The view when opened depends on why you opened it:

| State | Opens on |
|---|---|
| Needs you | The question card, with the text before it above |
| Done | Read: the last answer |
| Working, Idle, shell | The view last used in that tab, else Screen |

| State | What it shows |
|---|---|
| Loading | The tab's last picture in grey if this session had one, else "Loading the screen…". Keys off |
| Not connected | The same strip as Home. The screen stays, without colour. Keys and Send off. The text box still works: "Your text is kept here. It is never sent by itself." |
| Flooding | "Printing fast. You see 2 pictures a second; the PC keeps every line." Ctrl C works as usual |
| Ended | "Ended at 13:15 with code 1. Its text stays until you close the tab." **Close tab…** and **Start again**. No keys |
| Supervisor error | "The PC refused this." and what to do. Never a silent failure |
| Selecting text | Updates stop. "Paused while you select" |
| Scrolled up | Stays where you are. **Latest** goes to the end |

### 3.3 Read

- **For Claude and Codex:** the last finished answer as real text: headings, lists, code. Above it, the prompt it answers. It says where it came from: "Claude's last answer · 13:51". While the next turn runs: "· working on the next one".
- **For everything else, and when there is no answer:** the screen's text, wrapped. It says so: "The screen's text, wrapped to this phone".
- **How rows become paragraphs:** the supervisor knows which rows the terminal itself wrapped. For text a program wrapped by hand, a row is joined to the next only if the next row's first word would not have fitted, the indent does not shrink, and neither row has drawn lines or a bullet.
- **How that fails:** two short code lines may join, and side-by-side panes or tables read badly. The fallback is one tap: Screen shows the real grid.

### 3.4 Other screens

- **Tabs sheet** (tap the title): every tab, those that need you first. **New tab** at the end.
- **New tab sheet:** project, then Shell, Claude or Codex. Starting a shell opens the keyboard in the same tap.
- **Options sheet:** size, text size, copy the last answer or the screen, close.
- **Close:** "Close Sync rewrite? **Claude is still running.** Closing ends it on the PC."
- **Links:** a tap shows the whole address first. For `localhost`: "This address is on the PC. It won't open on your phone."
- **Settings:** size rule, text size, alerts, PIN, unpair.
- **First run, PIN, lock screen:** sections 8 and 9.

---

## 4. Measurements

All in CSS px. Interface sizes grow with the iPhone's text size setting (section 12).

| Part | Size |
|---|---|
| Any target | at least 44 × 44, checked by script on every screen |
| Header | 52 high; 44 in landscape |
| Key row | 46 high; 8 keys that share the width with no dead space between them (46.9 wide at 375, 45 at 360) |
| Text box | 46 high, grows to 132 (6 lines), then scrolls. 88 while under 420 px is visible |
| Send | 54 × 46 |
| Choice button | at least 54 high, full width; 46 in landscape |
| Tab row | at least 60; 68 in Needs you |
| Body text 16; tab name on Home 17; secondary 14 | smallest interface text 12 (the count on Back) |
| Text box font | **16 or more, always:** iOS zooms the page into anything smaller |
| Grid font | 13 on 18 line; steps 11, 12, 13, 15, 17, 20. In the prototype: 49 columns at 390 wide, 47 at 375, 45 at 360, 96 in landscape; one or two fewer with the iPhone's own font (assumed) |
| Read font | 17 on 26 line; steps 15, 17, 19, 22, 25 |
| Colours | Kaava Midnight: surface `#0a0b10`, page `#05060a`, gold `#d6b25e`, Needs you `#ff9e5e`, Working `#5cb8f7`, Done `#34e39c`, Failed `#ff6b6b`, text `#ede6d6`. Read from `kaava-term/src/themes.rs` and `look.rs` |

**Fonts.** The phone uses its own system and monospace fonts. A character the font may draw at another
width gets a box of whole cells, so columns hold. If box-drawing characters look broken on the real iPhone, ship a small subset of Cascadia Mono.

**Safe areas.** Header, bottom bar and both sides use `env(safe-area-inset-*)` with `viewport-fit=cover`.
Landscape keeps text out from under the notch or Dynamic Island on either side.

**Gestures**

| Gesture | Does | Notes |
|---|---|---|
| Drag in Screen | scrolls; pans sideways when the grid is wider | native scrolling, native momentum |
| Swipe the title 60 px sideways | next or previous tab | starts at least 30 px from the edge |
| Swipe from the left edge | iOS's own Back, where iOS gives it | never needed: Back is always on screen |
| Press and hold text | native selection and Copy | updates stop meanwhile |
| Tap the terminal | nothing | so a stray tap can't type or open the keyboard |
| Pinch | changes the grid font by steps | not in the prototype |

---

## 5. Size: who decides

**The agreed default was "keep the PC's width". This design changes it to Automatic.**

Why. The user opens this when away from the PC, so nobody sees the PC's wide tab. At that moment the PC's
width protects nobody and makes the phone hard to use. The worry behind the old default was the PC showing a narrow tab. That is solved
another way: using the tab at the PC takes the size back at once.

Evidence from a close product (Orca's public issues):

- Someone who works mainly from the phone asked for phone size by default, because the desktop default had to be switched off in every session (#51887).
- **Take back** at the desk left tabs stuck at desktop width on the next visit, 8 of 14 in one case (#38121).
- Being asked on return whether to restore the desktop size is itself a complaint (#5628).

So: automatic, no question on return, and taking back never sticks.

**Rules**

1. Each tab has one size and one holder: the PC, or one phone.
2. **Automatic** fits a tab when its Screen is open on the phone and the PC has had no keyboard or mouse input for 5 minutes, or is locked. Otherwise the tab keeps the PC's size and **Fit phone** is one tap.
3. Read never resizes. A tab with an open question is never resized until it is answered.
4. The PC takes the size back with any key, click or scroll in that tab. The strip on the PC says: "Phone connected. This tab is 49 wide for it. Click or type here and it's yours again." No dialog.
5. After that the tab is ordinary again. The next visit follows the same rule. Nothing is remembered as "PC only".
6. **After a lost connection** the phone keeps the size for 2 minutes, so a tunnel or a locked screen doesn't redraw the tab twice. Then the supervisor restores the size the PC last asked for. Closing the app is the same case.
7. If the supervisor restarts, the PC's size applies.
8. Two phones: the last one to fit has it. The other shows that size and can pan.
9. The size is measured with the keyboard closed. Opening the keyboard covers rows; it does not resize the program. Turning the phone fits again after 500 ms.
10. The user can pick **PC width** or **Fit phone** instead of Automatic (**Auto** in Settings, under Terminal width).

**What it costs.** Output printed while a tab is narrow stays wrapped narrow in shells. Claude's classic
renderer redraws its history on each size change. Rules 3, 6 and 9 keep changes few. Measure the redraw on a long session before building.

---

## 6. Keyboard and input

### 6.1 The text box

- **Return** makes a new line. **Send** types the text and presses Enter. **Insert without Enter** is in More keys.
- Multi-line text goes as one bracketed paste, so a shell or an agent doesn't run it line by line. If the program has bracketed paste off, text with more than one line asks first: "This program runs each line as it arrives. Send 3 lines?" (Not in the prototype.)
- **An agent's box** is an ordinary one: capitals, corrections, dictation.
- **A shell's box** has `autocapitalize`, `autocorrect`, `autocomplete` and `spellcheck` off, and the monospace font.
- **Smart quotes and dashes.** iOS turns `"` into curly quotes and `--` into a dash. A page can't switch that off (source: Apple forum 778398). One typed character is changed back as it appears. Dictated text is not touched while it goes in, because changing the box can stop dictation; it is made plain on Send. Pasted text is never changed.
- Each tab keeps its draft in memory. Changing tabs never moves text. Drafts are not saved to storage (CP12).
- **Send is off while the tab asks something.** Text and Enter would pick the marked answer. The PC checks this again (`not_asking`, section 10.3).

### 6.2 Keys

Key row: **Ctrl C, Esc, Tab, ←, ↑, ↓, →, Enter.** Ctrl C is red and at the far end from Enter.

More keys: y, n, 1 to 4, Page up and down, Home, End, Backspace, Delete, Shift Tab, Ctrl D, Z, L, R, O,
**Insert without Enter**, **Type directly**.

- A key tap does not close the keyboard.
- **Ctrl C** goes at once and says where: "Ctrl+C sent to import". In a Claude or Codex tab, a second one within 3 seconds asks first, because it can make the program exit (Claude Code's docs say so).
- **Type directly** sends each finished character at once, for vim, less and filters. The box turns blue and says "Keys go straight to PowerShell". Text still being composed waits until it is finished.
- The supervisor encodes keys, not the phone. It knows the tab's cursor-key, kitty and paste modes at the moment of writing.

### 6.3 The iPhone's keyboard

| Fact | What the design does |
|---|---|
| The keyboard shrinks the *visual* viewport; the page doesn't change | The app's height and top follow `visualViewport`. Nothing uses `position: fixed; bottom: 0` |
| On iOS 26.0 `offsetTop` could stay wrong after the keyboard closed (source: Apple forum 800125). In a Home Screen app the height could stay short (source: dev.to, iOS 17 and 18) | Measure again at once, at 350 ms and at 600 ms after closing |
| `interactive-widget` was ignored before iOS 27.3 beta, and `resizes-content` still had faults there (source: WebKit 259770) | Set to `resizes-visual`, which matches what the app expects. Not relied on |
| The bar with ‹ › and Done above the keyboard can't be removed by a page (source: WebKit 155574 and others) | Counted as part of the keyboard. "Done" closes it, so the app has no hide key |
| `focus()` opens the keyboard only directly inside a tap | New shell focuses the box inside the tap. The app never tries to focus after a reply |
| Fonts under 16 px zoom the page | 16 px minimum in every field |

**Room left while typing** (keyboard heights with the bar are assumed: 380 at 390×844, 304 at 375×667, 391 at 430×932, 250 landscape):
with a two-line message, 390×844 shows 12 rows of terminal, 375×667 shows 8 and 430×932 shows 16.
In landscape the header and key row hide while typing, which leaves 3 to 4 rows. Landscape is for reading.

---

## 7. Answering a question

### 7.1 The path

1. The alert: "shop needs you". **Tap.**
2. The app opens on that tab. The card shows the program's own words and one button per choice. **Tap.**

Two taps. The card's text comes from the screen, unwrapped and wrapped again for the phone.

### 7.2 How the choices are read

Only when Kaava already says the tab needs you. The reader looks for:

- rows numbered 1, 2, 3… in one column, at most 9;
- exactly one of them marked with `❯ › > ▸ ➤ ●`;
- nothing but a few lines after them.

It knows no program and no wording. The text above the choices, up to a drawn line or a paragraph that
starts further left, is the question. Anything not taken into the card is shown just above it, so no text is lost.

**What happens on a tap**

1. The phone sends arrows to that row, with the rows it showed.
2. The PC writes them only if its screen still has those rows.
3. The new screen shows the row marked. The phone then sends Enter, with the same check.
4. If any check fails, nothing more is sent. The card shows the new question and says "The question changed. Read it again."

Buttons do nothing for the first 500 ms after a card appears or changes, so a tap meant for something else can't answer.

### 7.3 When it fails

| Failure | What the user gets |
|---|---|
| Choices without numbers, two marks, a list in an answer | No buttons. The screen's text, and ↑ ↓ Esc Enter: "Kaava can't tell these choices apart, so it shows no buttons for them." |
| Kaava doesn't know the tab is asking (any shell prompt such as `[y/N]`) | No card. y, n and Enter are in More keys, or type `y` and Send |
| A program's look changes | The same as the first row. It gets slower, not wrong |
| A long command | The card scrolls and says **More below**. In portrait the buttons come after the text, so a long command is scrolled past before it can be approved. In landscape the text is on the left, opened at the question's start |

The reader's rules are in the prototype (`readMenu`) and were run against Claude and Codex layouts at 48 to 200 columns, each choice marked in turn, plus six screens it must refuse. Those layouts were written by hand from how the programs look.
**Before building, record real prompts** from both programs, in both of Claude's renderers, and test against those.

### 7.4 Getting the alert sooner

Today "Needs you" is sent after 60 seconds (`notify/triggers.rs:30`). That suits someone at the desk.
Proposed: 5 seconds when the PC is idle by section 5's rule, 60 otherwise.
Omnara users complained of 80 alerts from auto-approved steps (#145); the settled-state rule already avoids that.

---

## 8. First run on an iPhone

**The app on the Home Screen has its own storage, separate from Safari** (source: WebKit 181849, "isolated entities without shared state").
So pairing in Safari and then installing means pairing twice. And web push works only in the installed app. The order is therefore install, pair, alerts.

| Step | PC (Settings, Kaava Remote) | iPhone |
|---|---|---|
| 0 | Turn on. Checks Tailscale and Serve (existing `phone_serve`) | Tailscale installed and connected |
| 1 | **QR 1: only the address.** "Scan with the iPhone's camera." | Safari opens the page: "Put Kaava on your Home Screen first". Share, Add to Home Screen, leave **Open as Web App** on, Add |
| 2 | Press **Next**. QR 2 and a 10-character code. The 2 minutes start now | Open Kaava from the Home Screen. Type the code, or **Scan the code** inside the app |
| 3 | Six digits. **Pair** or **Cancel** | The same six digits |
| 4 | "Paired" | "Get told when a tab needs you": **Turn on alerts**, then iOS asks once |
| 5 | Offers **Send test** | The test alert arrives |

**Changes needed.** Today one QR carries the secret, and the page pairs as soon as it opens (`apps/phone/src/channel/run.ts:148`).
On an iPhone that spends the code in Safari. Safari must not pair: it shows step 1 instead. The PC needs the two steps.

- Scan QR 2 inside the app, not with the Camera app: the Camera app opens Safari. The code can always be typed.
- Someone may still use it in Safari ("Use it here without alerts"). They then pair there, and again if they install later. The page says so.
- The manifest has only an SVG icon. Add a 180 px PNG `apple-touch-icon`; check the icon on the phone.

**Tailscale off** is the most common dead end: the installed app opens from its cache, so it can explain.
**Connection help** lists, in order: Tailscale is off on this phone; no internet; the PC is asleep or off; Remote was turned off. The app can't tell which one it is, and says "Check these in order".

---

## 9. Safety and wording

**What this gives away.** Typing into a shell is full control of the PC as the user. The old plan could say that a stolen phone does no lasting harm. That is no longer true, and the switch must say so.

> **Kaava Remote** (off)
> Lets your paired phones see every tab on this PC and type into it. Whoever holds an unlocked, paired phone can run commands here as you.
> Goes over your own Tailscale network, encrypted between this PC and the phone. Nothing is on the public internet.
> Turn off by itself: never / after 8 hours / after 24 hours

- **Off** means no listener, no process, nothing sent, as today (gate PH1).
- **On the PC:** "Phone connected" in the title bar while one is. Click it for the phone's name, since when, and **Disconnect**. Each tab a phone typed into says "Typed from phone, 14:09".
- **Record:** time, phone and tab for each thing typed, started or closed. Never the text.
- **Revoke** drops the connection within a second (built: PH7).
- **PIN:** optional, 6 digits, asked after the app has been closed for 5 minutes. The PC checks it. Until then the PC sends no tab content and takes no input. Five wrong tries lock that phone until allowed at the PC. First run offers it.
- **Lock screen:** "shop needs you", "shop: a tab finished", "homelab: a tab failed". Never a command, a tab name, a prompt or an answer.
- **Wrong tab:** the box and Send name the tab; each tab has its own draft; a tab opened less than 500 ms ago takes no Send.
- **Stale screen:** answers and Enter-after-text carry what was seen. Plain keys don't, since each is a small step the user watches.
- **On the phone's storage:** the key, the last summary (names, states, times) and settings. No screens, answers or drafts.
- **Tabs closed from the phone** ask once more, by name, and say if something is still running.

---

## 10. Protocol

Line numbers are for this branch at `a9d674f`.

### 10.1 Used as it is

| Message | Where | For |
|---|---|---|
| Pairing, Noise channel, device list, revoke | `kaava-bridge/src/{pair,noise,devices}.rs` | all of it |
| `hello_phone`, `welcome_phone`, `phone_refused`, `ping`, `pong`, `pc` | `kaava-ipc/src/bridge.rs:337` on | connect, keepalive, asleep |
| `act { id, based_on, msg }`, `rev` | `bridge.rs:357`, `:399` | close and start, on fresh state |
| `list`, `sessions`, `spawned`, `exited`, `watch_signals`, `signals` | `messages.rs:320`, `:354` | tabs and states |
| `watch_hooks`, `hook` (`turn`, `asks[].label`) | `messages.rs:399`; forwarded already, `relay.rs:99` on | "asks to run npm install" |
| `phone_push`, `trigger` | `phone_push.rs`, `messages.rs:790` | alerts |
| `phone_serve` | `phone_serve.rs` | step 0 |

### 10.2 New: the live view

Not `attach`. Reasons, checked in code:

- Every attached client answers the program's terminal queries (`session.rs:60`, "With several clients attached, each answers"). A phone would double the PC's replies. Alone, it would make the program wait for a phone's network.
- An attach replays up to 10,000 lines (`engine/cold.rs:25`). That is too much for mobile data at each reconnect.
- A flood would fill the link with output nobody can read.
- xterm.js's maintainers call its touch support "non-existent" (source: xterm.js #5377). It is desktop-first, and on this page would do little more than parse.

Peek already sends the visible screen as rows of styled runs, from the supervisor's own terminal (`supervisor/src/peek.rs:28`), without attaching. The view extends it.

| Message | Direction | Content |
|---|---|---|
| `view_open { session_id, lines }` | phone → | start; `lines` of history wanted (200) |
| `view { session_id, seq, full, cols, rows, holder, alt, mouse, cursor, styles, changed, scrolled, fast }` | → phone | changed rows only. Each row: index, runs, `wrapped`. `full` for the first and after a reconnect |
| `view_ack { session_id, seq }` | phone → | at most one unacknowledged `view`. The next is made from the newest screen, so a slow phone skips states and never falls behind |
| `view_history { session_id, before, count }` → `view_rows` | both | older rows, 200 at a time, on scrolling up |
| `view_close { session_id }` | phone → | also on hiding the app |

- **Rate:** first change at once, so typing echoes promptly; then at most 10 a second; 2 a second when only a spinner line changes or the tab floods (`fast: true`).
- One view per phone.
- **To measure:** reading the screen makes the supervisor finish parsing held output (`Engine::feed_deferred`). Peek does this 4 times a second today. Check the cost at 10.

### 10.3 New: input with a check

`remote_input { session_id, id, items, guard }` → `remote_input_ok { id }` or `remote_input_refused { id, reason }`.

- `items`: `text`, `paste { text, enter }`, `key { name }`, `wheel { lines }`. The supervisor encodes them for the tab's modes. An encoder in Rust exists in kaava-native (`kaava-term/src/keys.rs:246`, `:398`, `kitty.rs`); it must move to a shared crate.
- `guard.rows`: `[{ row, text }]`. Written only if the screen has exactly that text on those rows.
- `guard.not_asking`: refused while the tab needs you. The phone sets it on every Send.
- Reasons: `changed`, `asking`, `ended`, `off`, `locked`, `no_session`.
- Check and write happen in one hold of the sessions lock, as `type_checked` does (`session.rs:4526`). Plain `send_input` (`session.rs:4499`) has no check.
- It counts as the user's own typing (their draft), as `input` does.
- `ok` means written to the program's input. The phone shows "Sending… 1.2 s" until then. If the line drops first, the text goes back into the box with "It may have arrived". Ids are remembered for a minute, so the same id is never written twice.

### 10.4 New: size

| Message | Direction | Meaning |
|---|---|---|
| `size_take { session_id, cols, rows }` | phone → | hold the size |
| `size_release { session_id }` | phone →, PC → | the PC's size again. The PC sends it on a real key, click or scroll |
| `sized { session_id, cols, rows, holder }` | → all | every change |
| `pc_use { idle_since, locked }` | → phone | for Automatic, on change only |

- **`resize` changes meaning while a phone holds the size** (`server.rs:1428`, `session.rs:4801`): it is remembered as the PC's wish and not applied. Today the last `resize` simply wins, and no other client is told.
- kaava-native resizes to its own grid after every replay (`kaava-term/src/session.rs`, `output`). Without this rule it would take the size back by accident.
- **The PC can't be detected by `input`:** the desktop's automatic replies to queries are sent as `input` too (same function). Hence `size_release` from the PC.
- Idle time comes from Windows (`GetLastInputInfo`) in the supervisor, read only while a phone is connected. This is new code.

### 10.5 New: the rest

| Need | Change |
|---|---|
| Last answer | `last_answer { session_id }` → `{ text, at, prompt, source, cut }`. Sources: the hook feed's `AgentReport.result` (16 KB, `hook_scan.rs:23`; refused for the phone today, `bridge.rs:92`, `relay.rs:137`), else the end of Claude's transcript or Codex's rollout file. `Brief.last_reply` is cut at 500 characters, too short |
| Project, tab and mission names | The role may load only the `desktop` client's state (`bridge.rs:285`, `relay.rs:391`). The native app saves as `native`. Allow it, and send the phone only names, order, projects and missions. The saved layout also holds folders and conversation ids, which stay on the PC |
| Missions | `watch_missions` is refused (`bridge.rs:94`) and `mission` is not forwarded (`relay.rs:140`). Allow both |
| Close | `kill` (`bridge.rs:123`) allowed inside `act`, on fresh state |
| New tab | `start_session` starts only Claude, in a binder, 3 in 10 minutes (`phone_start.rs:43`). Add `kind: claude, codex, shell`, take the native app's projects, raise the limit to 20 an hour. Still ids only: never a path or a command |
| PIN | `unlock { pin }` → `unlocked` or `locked { tries }`. Only `ping` and `unlock` pass before it |
| Alerts sooner | `NEEDS_YOU_AFTER` (`triggers.rs:30`) by idle state, 5 or 60 s |
| Lock-screen words | Project only. Today it is project and tab number (`notify/words.rs`) |

### 10.6 Rules in the supervisor

- A new setting `phone_remote`, off by default, apart from `phone`. The supervisor checks it on every message. The read-only companion keeps working without it.
- A new rule, `Drive`, beside `Read`, `Act`, `Own` and `Refused` (`bridge.rs:70`), still an exhaustive match. It holds `view_*`, `remote_input`, `size_*`, `last_answer`, `kill`, start.
- `attach`, `input`, `resize`, `spawn` and `shutdown` stay **refused** for the bridge's role. The phone has its own checked messages instead, so a mistake in the bridge can't become unchecked typing.
- Everything goes through the channel as JSON, which it already carries. No binary frames are needed.
- `docs/ROADMAP.md` plans to fold the bridge into the supervisor. These messages and rules don't depend on which process it is.

### 10.7 Reconnecting

- On showing the app: throw away a socket that has not answered a ping, wait about 300 ms, connect, and retry after 1, 3 and 10 s. iOS stops sockets in the background and may report a dead one as open. A clock that jumped is treated as a wake too, since `visibilitychange` can be missed (source: agentboard's notes, seen only in a search summary).
- Meanwhile the last screen stays, marked stale. Then a `full` view replaces it.
- Orca users complain about exactly this wait over Tailscale (#13354). Target: under 1.5 s to a live screen.
- The draft, the focus and the open keyboard stay as they were.

---

## 11. Conflicts with earlier rules

| Earlier rule | Conflict | Proposal |
|---|---|---|
| Companion CP1 to CP3: no typing, no close | Replaced, as agreed | Only with `phone_remote` on |
| ROADMAP: mission titles and tab names "not on the phone or in notifications" | Home shows both | Allow on the phone inside the encrypted channel. Keep out of alerts |
| ROADMAP: "no prompt text on the phone" | Any live screen shows prompts | The same |
| Companion CP3: starts limited to Claude, 3 in 10 minutes | A shell from the phone | `phone_remote` covers it |
| Companion: a tap on a Claude alert may open Claude's Remote Control | The alert should open the question in Kaava | Keep "Open in Claude" out of this path |
| Companion §8 risk 5: a stolen phone can do nothing destructive | No longer true | The wording in section 9, and a PIN offered at first run |
| "Nothing that acts is queued" (CP7) | None: kept | Sozoro and Orca queue; Kaava doesn't |

---

## 12. Accessibility

- **State is never colour alone.** Each has its own shape and its word, the PC's own: needs you a ring with a dot, working a half disc, done a check, failed a diamond, idle a ring.
- **Contrast:** the lowest text contrast found by script is 6.9 to 1 (4.5 needed). Disabled controls are left out of that check.
- **Targets:** none under 44 px on any screen, at normal and at 1.35 text size.
- **Dynamic Type:** the app reads the size iOS gives `-apple-system-body` and scales the interface up to 1.35. Read goes further, to 25 px, and has its own A− and A+. Above 1.35 the key row would not fit.
- **VoiceOver:** every control has a name ("Send to Sync rewrite", "Control C, stop", "All tabs. 2 more need you"). Read is the view to use: real headings and lists. Screen is plain rows and is not announced as it changes. Only events are: a question, done, connection lost.
- **Reduced motion:** the only motion is the sheet's 180 ms rise. It is off with Reduce Motion.
- **Sheets** take the focus, hide what is behind them, and close with a button, the shade or Escape.
- **Voice Control and Switch Control:** no action needs a gesture. The title swipe has the title's sheet.

---

## 13. Android differences

- Alerts work in Chrome without installing, so first run may pair at once. Installing is offered later.
- The back gesture is the system's, from either edge. It closes an open sheet first, then goes Home.
- Chrome honours `interactive-widget=resizes-visual`, so the same viewport code applies.
- Gboard sends composed text with key code 229. The text box doesn't use key codes. Direct typing waits for the end of a composition, so swipe-typed words arrive whole.
- The camera may offer `BarcodeDetector`; the app's own decoder is the fallback already.
- A key tap can vibrate for 8 ms. iPhones ignore this.

---

## 14. What we learned from others

Interaction ideas only. No looks, words or assets taken. "Complaints" are single public reports unless said otherwise.

| App | Works well | Complaints | We take | We avoid | Source |
|---|---|---|---|---|---|
| **Sozoro** (runs its own sessions, draws a chat) | One queue for everything that waits on you; clear install by QR; Tailscale | Phone stops following a session continued on the PC (#25). A question with many options could not scroll to the last (#63). Long chats stutter (#80) | "Needs you" first on Home; one tap to answer | A card that can't scroll; sending queued messages on reconnect; owning the session, since Kaava's stay open on the PC | [site](https://sozoro.k9i.app/), [#25](https://github.com/K9i-0/sozoro/issues/25), [#63](https://github.com/K9i-0/sozoro/issues/63), [#80](https://github.com/K9i-0/sozoro/issues/80) |
| **Orca mobile** (terminal or chat over a desktop session: the closest match) | Fits the terminal to the phone; key row; chat is an optional view of the same session | Take back pins desktop width (#38121). Phone users want phone size by default (#51887). Cards hide options with no hint (#16930). Slow return over Tailscale (#13354). View jumps while reading (#50020). Direct typing loses Korean syllables (#24819) | Automatic size; text view beside the terminal; "More below"; staying put when scrolled up | Sticky modes; asking on return; typing while text is being composed | [docs](https://www.orca.dev/docs/mobile), [#38121](https://github.com/stablyai/orca/issues/38121), [#51887](https://github.com/stablyai/orca/issues/51887), [#16930](https://github.com/stablyai/orca/issues/16930), [#24819](https://github.com/stablyai/orca/issues/24819) |
| **Claude Remote Control** | Alerts; same conversation on both sides | Approving on the phone closes the prompt there, but the PC never gets it (#62553, and several like it) | Say "Answered" only when the PC's screen has moved on | An answer that looks done and isn't | [docs](https://code.claude.com/docs/en/remote-control), [#62553](https://github.com/anthropics/claude-code/issues/62553) |
| **Happy** | Popular and open; push for approvals | A choice question shown as raw JSON with only yes and no (#635). Codex approval can't be answered (#302) | Show the program's own words when unsure | A screen per tool, which fails on the next new tool | [#635](https://github.com/slopus/happy/issues/635), [#302](https://github.com/slopus/happy/issues/302) |
| **Omnara** (first version) | One-tap approvals | 80 alerts from auto-approved steps (#145). A search summary of its old README says wrapping Claude's CLI became unfeasible to maintain | Alert on settled states only | Depending on one program's exact screen | [#145](https://github.com/omnara-ai/omnara/issues/145) |
| **Codex in the ChatGPT app** | Approve and review from the phone through a relay | No solid complaints found. Windows hosts were still to come in the coverage read | Nothing new | Going through a third party | [OpenAI](https://openai.com/index/work-with-codex-from-anywhere/) |
| **Termius** | Key bar above the keyboard; pinch to size text; swipe down hides the keyboard | In a guide by a Claude Code user: long prompts are painful to type, scrolling inside tmux needs a workaround, code is too narrow | Key row; write then send | Hidden gestures such as double-tap for Tab | [docs](https://docs.termius.com/terminal/mobile-terminal), [guide](https://dev.to/shimo4228/running-claude-code-from-iphone-via-ssh-tmux-4c10) |
| **Blink** | Respected iOS terminal | Turning the iPad left the terminal uselessly small for months (#264) | Fit again once a turn settles | Trusting one resize event | [#264](https://github.com/blinksh/blink/issues/264) |
| **Terminal in general, with Claude** | | Swiping during a permission prompt changes the marked answer (#27995). Digits sometimes ignored (#64629) | Swipes never reach the program while it asks | Sending digits | [#27995](https://github.com/anthropics/claude-code/issues/27995), [#64629](https://github.com/anthropics/claude-code/issues/64629) |

**Which Sozoro patterns carry over.** Its queue of waiting sessions and approval cards do. Its chat history, message editing, rewind and Git screen don't: they need a program run by the app itself.

**A reflowed text view?** Yes: Read (section 3.3). It works for any program from the screen's text, and is better where the PC has the real answer.

---

## 15. Budgets and acceptance

### 15.1 Budgets (targets; none measured on a phone)

| What | Target |
|---|---|
| First load, compressed | 60 KB (43 KB today, `pnpm size`). No xterm.js |
| Open the installed app to a live screen | 1.5 s on Wi-Fi, 3 s on 4G |
| Key tap to echo | network round trip + 60 ms |
| Alert tap to a card that can be tapped | 2 s |
| Redraw of one update | 8 ms on an iPhone 12 (0.7 ms on this desktop, 221 rows) |
| Data, idle tab shown | one ping in 25 s |
| Data, agent working | about 1 KB/s, by arithmetic: 2 updates a second, 256-byte frames, and their acks |
| Data, flood | 32 KB/s at most, 2 pictures a second |
| App hidden | nothing sent; the PC holds no view |

### 15.2 Taps, measured by script in the prototype

All passed, with the same counts, at 375×667, 390×844, 430×932, 360×800, 844×390 and 667×375.

| Task | Taps |
|---|---|
| (a) From an alert, answer a permission prompt | **2** (alert, choice), any choice |
| (b) Read Claude's last long answer | **1** from Home |
| (c) Type two sentences to the right tab | **3** (tab, box, Send) |
| (d) Stop a runaway command | **2** (tab, Ctrl C) |
| (e) New shell in a project, run a command | **3** (+, Shell, Send) |
| (f) Connection drops while typing | **0** to recover; Send when ready |

With a PIN due, add 6. Typing itself is not counted.

### 15.3 Checks to pass when built

1. The six tasks, with these counts, on a real iPhone.
2. The question changes between reading and tapping: nothing is approved. Same for one answered at the PC a moment before.
3. Send while the tab starts asking: refused with `asking`. Nothing reaches the program.
4. Drop the network at each step of an answer and of a Send: no input arrives twice, none arrives later by itself, the text is back in the box.
5. Two clients attached, a phone viewing: the program gets each query's reply once.
6. Fit, then use the tab at the PC: PC size within 200 ms. Next visit fits again. Kill the phone's app: PC size within 2 minutes.
7. With a phone holding the size, kaava-native reconnecting does not change it.
8. A program printing 5 MB/s for a minute: Ctrl C works within a second; the phone gets at most 2 MB.
9. `phone_remote` off: every new message refused, nothing listening beyond today.
10. Each message kind sent before `unlock`: refused.
11. Recorded real prompts: every choice reads right or gives no buttons. None reads wrong.
12. Words in `"quotes"` and `--flags` typed on an iPhone reach a shell as typed.
13. VoiceOver alone can answer a question, read an answer and send a message.
14. The script checks (overflow, 44 px, contrast) stay clean at all sizes and at 1.35 text.

### 15.4 On the real iPhone, with this prototype (about 10 minutes)

Open the page in Safari. **Demo** is on Home and under ••• in a tab. Steps 1 to 7 need only Safari.

1. Open **Sync rewrite**, tap the box. Is the box just above the keyboard, with the last lines of the screen visible? Note about how many.
2. Tap **Done**. Does everything return to the bottom, with no gap or black band? Repeat 3 times.
3. In **PowerShell** type `echo "a" --b`. Do the quotes and dashes stay plain? Does typing go on normally?
4. In **Sync rewrite** dictate two sentences. Does all the text arrive, once? Then Send.
5. Home, **+** on shop, **Shell**. Does the keyboard open by itself?
6. Demo, **Lose it in 5 seconds**, and type meanwhile. Do the text and the keyboard stay?
7. In **Test triage** press and hold a word in Read, then in Screen. Do handles and Copy appear, and does the text hold still?
8. Swipe from the left edge inside a tab. What happens? (Any answer is fine except leaving the app.)
9. Turn the phone sideways and back, with the keyboard open and closed. Is anything under the notch or cut off?
10. Settings, Accessibility, Larger Text, two steps up; open the page again. Is the text larger and the key row whole?
11. Turn VoiceOver on, open **Checkout form**: can you hear the question and choose Yes?
12. Add it to the Home Screen and repeat 1, 2 and 8 there.

A page inside the Claude app's own viewer is not Safari. Use "Open in Safari".

These need the built app, not the prototype: pairing kept after install, the code scanner inside the installed app, alerts arriving, an alert opening the right tab with the app closed, reconnecting after 1 and 30 minutes in the pocket, the icon.

An alert's tap once failed to open the right page when the app was closed (WebKit 263687, iOS 17). Later comments say it works on iOS 26.0 and 27.0.1.
Until it is seen working, the design has a fallback: Home puts the waiting tab first, one more tap.

---

## 16. Scope

**v1**

- Home, tab, Read, Screen, question card, keys, text box, direct typing.
- Fit to phone: Automatic, PC, Phone, with take-back.
- New shell, Claude or Codex tab; close.
- Alerts; first run in the order above; PIN; auto-off; the PC's sign; revoke.
- All of section 10.

If v1 must be cut: Read for agents can ship later, with the wrapped screen text in its place; then the PIN; then direct typing.

**Later**

- The whole command from the hook feed on the card (`ask_detail`), and danger chips (ROADMAP slot-in).
- Answers through M10's held request, behind the same card.
- Face ID (WebAuthn) in place of the PIN.
- Older answers in Read; find in a tab; find a tab (from about 20 tabs).
- Holding an arrow to repeat it; own key rows; saved phrases.
- Taps passed to programs that use the mouse. v1 passes only scrolling, and never while a question is open.
- Several PCs; the companion's review cards and collisions inside this app; a relay.

**Dropped**

- xterm.js on the phone. A chat view built per program. Predicting echo before it arrives: a wrong guess in a password or a menu is worse than a short wait.
- Sending anything by itself after a reconnect.
- Buttons on the lock-screen alert that approve. A decision needs the question, and the lock screen must not show it.
- Waking the PC.

---

## 17. Decided by the user (2026-12-21)

1. **Automatic size** is the default (section 5).
2. **Tab and mission names** show on the phone, never in alerts. This replaces the roadmap's rule.
3. **The PIN** is offered during first run, with "Not now".
4. **"Needs you"** is sent after 5 seconds when the PC is idle, 60 otherwise.
5. **Turn off by itself:** never by default. It stays on until the user turns it off.

---

## 18. Weak points that remain

- **The title is out of thumb reach** on a large phone. Home's bottom button and the swipe help; reaching it one-handed is still a stretch.
- **Landscape typing** leaves 3 to 4 rows.
- **PC size on the phone** is still panning. It is the fallback for shared use, not a good way to work.
- **Full-screen programs** (Claude's fullscreen renderer, less, vim) scroll by asking the program, which also scrolls it on the PC. The prototype has no such program.
- **Choices without numbers** get arrows only: 3 to 5 taps.
- **Changing size at a long shell prompt** leaves scraps on that one line, on the PC too: the console and
  the terminal wrap it differently. The next prompt is right. Agents redraw themselves and show none.
- **Changing size** makes Claude's classic renderer redraw. How bad on a long session is unknown.

---

## 18a. Review notes (2026-12-21): settle before building

- (Settled: "Use the keys, or type an answer" opens the keys and the box; Insert without Enter, then Enter.)
  **Questions that want text.** Some choices take typed text ("tell Claude what to do differently",
  an "Other" row). Send is off while a tab asks, so today that is More keys, Insert without Enter,
  then Enter. Needed: a plain way to choose such a row and write its text.
- (Settled: rows with checkboxes get no buttons, only the text and the keys.)
  **Questions with several answers** (checkbox rows). A row's tap only ticks it. The card must not
  say "Answered" then; it needs the rows' ticks and the program's own submit row. Until the reader
  can tell these apart, show no buttons for them. Record real ones for the test set (7.3).
- **The published prototype runs inside a frame.** There the page can't see the iPhone's keyboard,
  safe areas or edge swipe as the real app will. Steps 1, 2, 5, 8, 9, 10 and 12 of section 15.4 need the
  page opened directly.
- **Tailscale is a new install** for a PC without it, and for the phone. First run step 0 must
  walk through it, not only check it.

---

## 18b. Built so far

| Piece | State |
|---|---|
| Typing with a check (10.3), the setting, the `Drive` rule (10.6), the bridge's part | **Built 2026-12-21**: `kaava-ipc/src/remote.rs`, `kaava-supervisor/src/remote.rs`, `SessionManager::remote_input`. Not yet: `wheel` items, the `locked` reason (PIN) |
| Live view (10.2) | **Built 2026-12-21**: `view.rs`. Rows are numbered for good, so history arrives by scrolling past, and there is no `view_history`: to see further back the phone opens the view again with more `lines` (up to 1000) |
| Size (10.4) | **Built 2026-12-21**: `size_take`, `size_release`, `sized` (in the tab's stream), `pc_use` (asked, not watched; idle time only, a locked PC is an idle one). The PC's side is kaava-native's |
| Last answer, names, missions, close, start, PIN, alert timing (10.5) | **Built 2026-12-21**: `desk.rs`. The desktop tells its names (`workspace`) instead of the phone reading its saved layout; each tab's state is the supervisor's own (`tab_state`), a Claude typed in a shell included. Alert words are unchanged ("shop · a tab needs you · Bash") |
| The phone page | **Built 2026-12-21**: `apps/phone/src/remote/`, checked whole by `apps/phone/e2e/remote.mjs` (real supervisor, bridge and encryption; Chrome, so nothing about iOS). The old companion's views are left in `src/`, unused |
| Reading a question (7.2) | **Checked on real ones 2026-12-21**: four screens of Claude Code 2.1.330 from the supervisor's recordings (`apps/phone/src/remote/recorded.json`). Two things the made-up ones hid were fixed: dashed lines round a command, and grey (not dimmed) words under a choice. Trusting a folder has no numbers, so it gets the keys. Codex's are still from its recorded words, not its bytes |
| Kaava's panel, pairing in two steps, the bridge in the installer | **Built 2026-12-21** in kaava-native, branch `phone-remote` (`remote.rs`, `tabs/remote_mux.rs`, `remote_ui.rs`), checked whole by its `run-m4.ps1 -Script rem`. "Phone connected" is in the status line. Not built: Disconnect (Remove, or turn off), "Typed from phone" on a tab, the record of what a phone did, Send test, turning off by itself (the user wants none) |
| On a real iPhone (15.4) | to do, with the user |

As built, `remote_input` differs in two small ways: refusals also say `lines` (more than one line into a
program without bracketed paste; sent again with `lines: true` after the user's yes) and `bad`; and keys
are plain terminal keys, which the console host turns into whatever the program asked for.

---

### 2026-12-22: a calmer page, after the first day on the user's iPhone ("it could be a cleaner interface")

Where this differs from sections 3, 4 and 6, this holds.

- **Colours:** the PC's default look (Graphite). Gold only on what acts; no outlines on switches, choices or keys.
- **Home:** each tab once: what needs an answer, then what finished, then the rest under its project on one 46 px line. A project where nothing works or has failed is folded to one line ("homelab, 4 tabs"); a tap opens it and the phone remembers. The connected state is a dot; anything else is the strip's words. The bottom bar is gone: a waiting tab's own row answers it, and + starts a tab.
- **Keys:** five (Ctrl C, Tab in a shell or Esc in an agent, up, down, Enter). The others are in More. An agent's Read view shows only the text box.
- **The question:** a command and the line under it are no longer joined: `readMenu` is given the screen's real width.
- **Updates itself:** the build stamps `sw.js`; the app asks for it each time it is brought back, and loads the new page once nothing would be lost (no text, question, sheet or pairing under way), at the same tab. `e2e/update.mjs` checks it with two real builds.

### 2026-12-22, second round: things told apart ("clean, easy to read and differentiate")

A look at other phone apps for coding agents (store pages and docs, none used by hand): Orbital marks each session working, waiting or done; Fleet Command keeps one ranked list of what needs you. Home had both already. What it lacked was telling things apart.

- Home: each project, and what finished, is a card. A project has its letter on its PC colour (the PC sent the colour all along); the same colour is a small square wherever a tab stands away from its project. A quiet tab shows what it runs instead of an empty circle; Working and Failed take their state's colour, always with the word.
- A finished tab says how its answer starts (`last_answer`, asked once a turn for unseen tabs only).
- Tabs of no mission come first, so "No mission" is not needed. The + beside each project is gone: the round one asks for the project.
- A question: what would be run or written has a box of its own (`partsOf`). Claude draws two dashed lines around exactly that; with none, a `$ ` or indented paragraph is taken. Only the look depends on it: every word is kept, and what the PC checks before an answer is unchanged. A file's `+` and `-` lines are green and red. The words before it stand next to the card, in the reading face.

### 2026-12-22, third round: Chat ("the way we do remote control from the claude app is nicer")

- **An agent's tab is its conversation**, from wherever it is opened; the terminal is one tap away, and picking it is remembered for that tab. A shell keeps its screen first. The two buttons say Chat (a shell: Text) and Terminal.
- **What is in it:** the user's messages (right, in a bubble), the agent's words (Markdown), and between two things it said one line for all it did ("Ran 2 commands, edited clock.ts", "1 failed"). A tap opens the calls, another a call's whole command or path. Never thinking, tool output, or a subagent's own conversation.
- **At its end while it works:** "Working", how long, and what it runs now. Send is Stop (Esc) while it works and the box is empty. A message sent shows at once, dimmer, until the agent takes it up.
- **A question** keeps its card, now over the conversation; the call it is about says "waiting for you".
- **How:** `talk` (feature `phone_talk`, rule Drive): the supervisor reads the agent's own transcript (`agents/talk.rs`), read-only, secrets masked, from a byte place, so what is already on the phone is never sent again. The phone asks every 1.5 s while the agent works, every 6 s otherwise, only for the open tab. It opens on the last 80 items; "Show earlier" asks for 600. A PC without the feature keeps the page's old Read view.

### 2026-12-22, fourth round: scrolling and the chat (`phone-scroll`)

The user, on their iPhone: the terminal does not scroll, only the chat; make the display better and more functional.

- **Why it did not scroll:** their Claude runs full screen (`"tui": "fullscreen"`), on the alternate screen, which has no history. Such a program has to be asked to scroll (sections 16 and 18 said so; it was never built, and no test had such a program).
- **Now:** a finger drawn up or down is told to the PC as `view_scroll { session_id, lines }` (feature `phone_scroll`): the wheel at the middle of the screen for a program that reads the mouse, arrows for one that takes them instead, nothing for any other, and nothing while a question is open. It glides on when let go. It also scrolls the program on the PC. With an older supervisor the page sends Page Up and Page Down, one for each half screen.
- **Notes between steps** (`noted`): newer Claude models write them as short `thinking` blocks, which the chat had left out. One over 700 bytes is taken for reasoning and is not sent.
- **The chat:** a copy button on every block of code and "Copy answer" under the last answer; code of up to three lines wraps; the time above a message after a pause of 15 minutes; one icon instead of the Chat / Terminal pair, which cut names short; a round arrow instead of "Latest", which hid text; a single running step is no longer told twice.
- **Codex typed in a shell** (the user: the chat works for Claude, "not codex"): one started with `codex resume` makes no new rollout, so it was never linked and had no chat; one started after a `cd` was looked for in the folder the tab opened in. The running Codex is now asked for its arguments, folder and start (`agents/codex/typed.rs`): `resume <id>` is that conversation, `--last` the folder's last written, the picker's the one written since. Two that fit are none. Not covered: `/resume` typed inside a running Codex. Tried read-only on the user's real Codex 0.180.
- **Codex is never fitted to the phone:** narrowing one garbled it (the user, 2026-12-22). `Client.fits`: no automatic size, no "Fit to phone". One started from the phone still begins at the phone's size.
- **"Paired, Connecting to the PC…":** has "Try again", and says to check Tailscale when the PC does not answer. A connection that does not open is given up after 8 s, not 15. Why the user's hung is not known: reopening the page helped.

### 2026-12-22, fifth round: inside a step (`phone-steps`)

The user agreed to all four; plain shells as blocks come after they have used these.

- **A step opens to what it printed or changed** (`talk_step`, feature `phone_steps`; `agents/step.rs`). Asked for when opened, never sent with the conversation, so a chat stays light. This changes the rule that tool output stays on the PC: it goes to a paired phone, for one call, on a tap. Secrets are masked before the text is cut (a cut secret would be missed), then at most 8 KB of output (a command's end, anything else's start) and 24 KB of changes.
- **An edit is its lines**, green and red with `+` and `-`, so colour is not the only sign. A failed edit shows its error and no change.
- **Tables are tables**, swiped sideways. Without its rule line it is no table and stays text.
- **Quick replies** under a finished answer, gone while anything is typed, asked or running. Yes and Continue send at once, and have Send's arrow and a fill; `/compact` and `/clear` are only written, since they change the conversation.
- **Codex tells a command twice:** the script it wrote, and what that really ran (`exec-…` items, with the exit code). The second replaces the first, so a helper script no longer reads "exec" and a failed command says so.

### 2026-12-23, sixth round: shells as commands (`phone-shells`)

The user: "why don't we just do the shells next", before trying the fifth round.

- **A shell is a list of cards**, one for each command: its line, how it went ("Failed · code 3 · 4 s"; nothing for one that ended well at once), what it printed with its colours, Copy, and Use again (which only writes the line in the box). Long output is folded to its end. Under them, the prompt as it stands, since the arrows and Tab change it.
- **Exact, not guessed:** from the marks PowerShell's prompt hook already sends the desktop (OSC 133, 633;E, 9;9). A shell without them (cmd, WSL, the hook turned off) keeps its terminal. One started from the phone gets the hook too (`programs::hook_shell`), from the file beside the supervisor; the desktop's `shellIntegration: false` is not known there.
- **How** (`shell_cmds.rs`, `shell_commands`, feature `phone_shells`, rule Drive): the supervisor keeps each command's own bytes (64 KB of each, 512 KB and 100 commands a shell, in memory only) and draws them when asked, in a terminal of their own. The tab's rows would not do: a resize or `cls` moves them. The phone asks when it opens the tab and when its screen moves, never of a quiet one.
- **A line that names no program** is not sent by the hook (a password typed by mistake): its card says "A command".
- **Lines are whole again** and wrap to the phone; output set in columns is moved sideways instead.
- **Never fitted by itself:** a shell seen as cards keeps the PC's width, since what a narrow one prints is cut for good (PowerShell's tables). Its terminal, when asked for, is fitted as before.
- **A full screen program** gets the terminal while it runs, and the cards come back after it, unless the user picked a view.

### 2026-12-28: tasks from the phone (`phone-tasks`)

A task is an agent at work in its own copy of the project (`kaava-ipc/src/task.rs`).

- **See:** Home says how many there are and how they stand; the Tasks view lists them, what waits for you first. One with changes opens what it changed, one at work its chat. A chat says its own tasks in one line under its head.
- **Look:** a task's files, their lines, and which other task changed the same file. Read from the copy when opened and whenever its state or counts change. The diff is cut at 96 KB; the rest is on the PC.
- **Give:** words, Claude or Codex, and the tab it is from. The PC's limits hold (six a tab), and it counts toward the 20 starts an hour. The desktop opens it, in a tab of its own that is not shown.
- **Not here:** bringing work in and removing a copy. The page says so, and the bridge refuses the messages.
- **How** (feature `phone_tasks`, rule Drive): the desktop lists its tasks in `workspace`; phones get them without folders. `task_see { task }` names the desktop's number, never a folder. `task_give` goes to the desktop as `task_asked`, answered `task_taken`. An id is given once, so a task whose answer was lost can be given again.
- **The desktop's window closed** (`open` is missing): said at once. What an agent does since comes from its tab's state; counts may be old; a copy can still be read; nothing can be given.

## 18c. One thing per screen (2026-12-28, `phone-layout`)

The user, of a clickable mock with this layout: "way better". Where it differs from sections 3, 4, 6 and 18b, this holds. The page only: nothing new is asked of the PC.

- **Home:** a row a project: its name, the time, and one line of its most pressing chat (`pressing`, `lineOf` in `together.ts`): needs you, failed, finished unread, working, then the rest. Projects that ask come first, in orange; then the one worked on last (2026-12-30, the user: "newest chat working on should move to top"), by its newest chat, whose time the row shows; a message sent from this phone counts. No sections, no folding. The search finds projects, chats and missions.
- **Totally done is green** (2026-12-30, the user): a turn that ended while agents it sent out still work is not done. The row says "2 helpers still working" in blue (`tab_state`'s `helpers`); 10 seconds after the last one ends, if its agent has not gone on, the row turns green until it is opened, a green line says it once over any other screen, and the alert is sent, with a dot of its colour (🟢 done, 🟠 needs you, 🔴 failed). Background commands don't count: a dev server never ends.
- **A project** opens with a switch: Together, Claude, Codex; with one agent, on that one. What asks, or finished unread, goes before the chat picked last. The name at the top lists every chat and terminal.
- **Together** is Claude's and Codex's current chats in one, by the time each thing was said (`merged`). The PC's clock stamps nearly every item; one without a time stands with what came before it in its own chat, and a chat's own order is never changed. A chat with no times at all stands whole, before the other. Each answer has its agent's name, each message whom it went to. The same words to both within a minute are one message "To both".
- **Together starts with Claude**, and Both is picked: two agents given the same work would do it twice, in one folder. Once picked it stays, for that project, until the page is opened again.
- **To both** is two sends, each with its own check (10.3). Whoever has the message is never sent it again: if one send fails the note says which, and the text stays, addressed to that one only (`afterSend`).
- **Two questions:** one is shown, "Codex is asking too. Show it" under it. The PC shows a phone one screen at a time, so the page asks for the screen of the chat whose question is shown.
- **A question** has the message box's place. **+** has Yes, Continue, a task, the terminal, compact and clear. An agent's terminal is a screen above its chat, with the keys; its message box comes with the other keys (the dots).
- **Tasks** are cards at the end of the chat that gave them (the PC sends no time for a task); more than three are one card that opens the list. A task's page: the result (its agent's last answer, if its chat is still open), the files, then their lines.
- **Found while building:** a finger drawn down a full screen program stopped scrolling when the row it began on was drawn again; the row now passes the touch on.
- **"Build, then critique" and "Let them discuss it"** (2026-12-28, `phone-duo`) are one line each under +, and run in Kaava's window on the PC, which says yes or no (`duo_start`, `duo_asked`, `duo_taken` in `kaava-ipc`). The first is there for one agent too: the PC opens the other beside it. The second only with both shown. What was typed in the message box is taken along. While it runs, one line at the end of the conversation has the PC's own words and Stop; when it is over the line stays where it ended. Without Kaava's window, or with an older one, the lines are not there. Asked twice under one id, it starts once; an answer that never came is said as not known.

## 19. Sources

Read 2026-12-21. "(summary)" means seen only through a search summary, not opened.

**iOS and the web**
- Viewport after the keyboard, iOS 26: https://developer.apple.com/forums/thread/800125
- Short viewport in Home Screen apps: https://dev.to/cederhook/fixing-the-ios-standalone-pwa-keyboard-bug-that-shrinks-your-viewport-for-good-63d
- `interactive-widget`: https://bugs.webkit.org/show_bug.cgi?id=259770
- Separate storage: https://bugs.webkit.org/show_bug.cgi?id=181849 (last official comment 2022)
- Storage rules: https://webkit.org/blog/14403/updates-to-storage-policy/
- Web push needs the Home Screen and a tap: https://webkit.org/blog/13878/web-push-for-web-apps-on-ios-and-ipados/
- Declarative push: https://webkit.org/blog/16535/meet-declarative-web-push/
- Alert opening the wrong page: https://bugs.webkit.org/show_bug.cgi?id=263687
- Smart punctuation (summary): https://developer.apple.com/forums/thread/778398
- The bar above the keyboard (summary): https://bugs.webkit.org/show_bug.cgi?id=155574
- "Open as Web App" in iOS 26 (summary): https://webkit.org/?p=16993
- Focus only inside a tap (summary): https://gist.github.com/cathyxz/73739c1bdea7d7011abb236541dc9aaa
- Dynamic Type on the web (summary): https://furbo.org/?p=2791
- Edge swipe (summary): https://pqina.nl/blog/blocking-navigation-gestures-on-ios-13-4 and https://developer.apple.com/forums/thread/99579
- Reconnecting in an installed app (summary): https://deepwiki.com/gbasin/agentboard/5.3-websocket-connection-management
- Camera prompts in Home Screen apps (summary): https://bugs.webkit.org/show_bug.cgi?id=215884

**Terminals and agents**
- xterm.js and touch: https://github.com/xtermjs/xterm.js/issues/5377
- Claude Code keys: https://code.claude.com/docs/en/interactive-mode ; fullscreen renderer: https://code.claude.com/docs/en/fullscreen
- Codex's default approval keys: https://github.com/openai/codex/blob/main/codex-rs/tui/src/keymap.rs
- Claude redrawing on small screens: https://github.com/anthropics/claude-code/issues/35952
- tmux and the smallest client: https://groups.google.com/g/tmux-users/c/rumpNiJfPH8
- Orca, more: https://github.com/stablyai/orca/issues/13354 , /27448 , /50020 , /5628
- The rest are linked in section 14.

**This repository**
- `docs/plans/2026-11-27-phone-companion.md`. Its spike of 2026-11-27 found an iPhone on iOS 18.7, seen in the Claude app's browser. It may have been updated since.
