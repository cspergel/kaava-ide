# Kaava terminal test: your checklist

Plan on about 40 minutes, done in four rounds. Tell me PASS, FAIL or "weird" for each line, plus anything you notice. I record the results and run the measurements myself.

**Setup:** I build the app and launch it, `target\debug\kaava-desktop.exe`. Keep **Windows Terminal** open next to it to compare.

---

## Round 1: Claude side by side (Kaava vs Windows Terminal)
Open `claude` in a Kaava tab, and in a Windows Terminal tab in the same folder.

| # | Do this | Expect |
|---|---|---|
| ★1 | Look at Claude's welcome box | Colors and box lines look the same as in WT |
| ★2 | Ask for a long answer; type while it streams | No lag, no dropped letters |
| ★3 | Drag the window narrow and wide, during and after output | Claude reflows; nothing stays garbled |
| ★4 | Ctrl+C with nothing selected; then twice | Interrupts Claude; twice exits |
| ★5 | Esc while Claude is answering | Stops the answer |
| ★6 | "Create a file test.txt", then answer the permission prompt with arrow keys and Enter | The choice works |
| ★7 | Select text and press Ctrl+C; then Ctrl+V a multi-line snippet | Copies; the paste arrives as one block |
| 8 | Shift+Enter inside Claude's input box | Same as WT (new line, or not) |
| 9 | Ask Claude to print `✓ ✗ 日本語 🚀 ─│┌┐` | Characters line up |
| ★14 | `/mcp`, `/status` and `/doctor` in both | Same MCP servers, plugins and settings |
| ★15 | `+ Shell` tab, run `start notepad`; if you use Claude in Chrome or computer use, try one action | Notepad opens; the tool works as it does in WT |

## Round 2: survival and restarts
| # | Do this | Expect |
|---|---|---|
| ★11 | Mid-conversation, in another terminal: `Stop-Process -Name kaava-desktop`, then relaunch Kaava | Tabs come back with their history; Claude answers a new prompt |
| 20 | Same, with about 9 tabs open. While it reloads, type normal letters, an accented letter and a Win+. emoji | It's usable quickly; everything you typed arrives once |
| 26 | Launch Kaava a second time from Explorer | The existing window comes to the front |
| 12 | `/exit` in Claude, then × on the tab | The tab shows "exited", then closes |
| 27 | I stop the background process both ways | You tell me what the tabs and status line show |

## Round 3: keyboard and mouse
| # | Do this | Expect |
|---|---|---|
| 23 | Paste with Ctrl+V, Ctrl+Shift+V, Shift+Insert and right-click; right-click with text selected | All four paste; right-click with a selection copies |
| 28 | Ctrl+click a URL; plain-click a URL | Ctrl+click opens your browser; a plain click does nothing |
| keys | In a Shell tab: `ping -t 8.8.8.8`, then Ctrl+Break | It prints statistics and keeps going; Ctrl+C stops it |
| keys | F5, Ctrl+R, Ctrl+F, Ctrl+P, F12 | Nothing browser-like happens (no reload, find, print or devtools) |
| keys | Alt+F4 | Kaava closes (sessions keep running; relaunch to check) |
| 25 | Look at the bottom row; drag-resize hard while Claude writes | The bottom line is fully visible; no lasting garbage |

## Round 4: under load (I start the load for you)
| # | Do this | Expect |
|---|---|---|
| ★18 | With 8 busy tabs and 1 flooding tab hidden, type in a real Claude tab and switch tabs | Typing feels instant; switching is immediate |
| 21 | Switch to the flooding tab | It catches up after one refresh, then streams live, with no repeated resets |
| 24 | Switch tabs about 30 times quickly | Stays smooth |
| vis | In the visible tab, run something that floods (e.g. `Get-Content` a big file) | No repeated flicker or resets |

## What I check myself while the app is open
- ★16: new tabs get your current Windows environment, with no leftover build variables.
- ★17: speed measurements with the app running: typing delay, CPU, memory, and Kaava vs VS Code vs Windows Terminal.
- Memory over a few minutes with the window minimized and Claude tabs busy.
