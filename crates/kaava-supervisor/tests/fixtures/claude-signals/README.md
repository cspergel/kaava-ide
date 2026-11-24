# Claude Code terminal signals: recordings

Raw output of real Claude Code sessions, recorded for `docs/research/2026-11-24-claude-terminal-signals.md` (Task 3 of `docs/plans/2026-11-24-kaava-look.md`). They are test data for the "working / done / needs you" detector (Tasks 4 and 13).

## How they were made

- **Claude Code 2.1.330** (native `claude.exe`, via the npm shim), Opus 5.5, high effort, on Windows 11 26200, with the user's own settings (`tui: fullscreen`, no `preferredNotifChannel`, a status line, two Stop hooks). No flags, no hooks added, no settings changed.
- Spawned exactly as the supervisor spawns a Claude session (`programs::spawn_spec`: the user's fresh environment plus `TERM_PROGRAM=kaava`, `COLORTERM=truecolor`), under the bundled OpenConsole 1.25.261109001, **120 x 30**, in a new scratch folder with nothing in it.
- No client attached: the supervisor answered Claude Code's terminal queries with xterm.js's replies, as for a hidden tab.
- Every 10 ms the recorder copied what `SessionManager::raw_scrollback` had gained. Input went through `send_input`.

## Files

| Recording | Environment | Scenarios (plan Task 3) | Bytes |
|---|---|---|---|
| `kaava-env-turns.bin` | Kaava's | 1a trust dialog, 1 the prompt, 2 a short turn (P1), 3 a Write permission answered (P2), 4 an AskUserQuestion answered (P3), an extra short turn (a mangled `/exit` sent as a prompt), 6a `/exit` | 41 077 |
| `wt-env-long-turn.bin` | Kaava's plus `WT_SESSION=0b5d3f2e-…` and `WT_PROFILE_ID={61c54bbd-…}` | 1a, 1, 3 a shell permission answered, 5 a 20 s turn (`ping -n 15`), Ctrl+C presses too slow to exit, then 6b Ctrl+C twice | 37 053 |
| `kaava-env-focus.bin` | Kaava's | 1 the prompt (folder already trusted), focus out `ESC [O` and in `ESC [I`, 6a `/exit`. No turn. | 3 062 |

Sidecars (tab-separated, times in ms from launch):
- `<name>.times.tsv`: `ms  offset  length` for each chunk as it arrived.
- `<name>.marks.tsv`: `ms  offset  what`: each input sent (`send …`, with `\r`, `\e`, `\x03` written out) or label (`mark …`), and `exited Some(code)`. The offset is how much output had arrived when it was sent.
- `<name>.labels.tsv` (first two): `from-s  to-s  state  # note`, the hand labels (working, idle, waiting) the doc's precision table was scored against.

`.gitattributes` here keeps every file byte for byte (`-text`): the streams hold CR LF pairs that `core.autocrlf` would otherwise rewrite, and the offsets count them.

## Screens to cut at

`head -c <bytes> <file> > cut.bin`, then `kaava-engine-dump cut.bin 120 30`:

| File | First N bytes | Screen |
|---|---|---|
| `kaava-env-turns.bin` | 1 508 | trust dialog; title `claude`; cursor hidden; normal buffer |
| | 4 061 | the first prompt; title `✳ Claude Code`; cursor shown; alternate buffer |
| | 5 774 | P1 working; title `◐ Basic arithmetic question`; "esc to interrupt" |
| | 7 894 | P1 done; title `✳ Basic arithmetic question`; cursor shown |
| | 12 555 | P2 permission ("Do you want to create hello.txt?"); title `✳ …`; cursor hidden |
| | 23 801 | P3 question ("Red or blue?"); title `✳ …`; cursor hidden |
| | whole | after `/exit`: normal buffer, title empty, "Resume this session with: …" |
| `wt-env-long-turn.bin` | 10 150 | shell permission ("Do you want to proceed?"); `❯` glyphs; cursor hidden |
| | 20 095 | the 20 s turn working; title `◑ Ping 127.0.0.1 last line` |
| | 35 988 | done; title `✳ Ping 127.0.0.1 last line`; cursor shown |
| `kaava-env-focus.bin` | 2 073 | the prompt; title `✳ Claude Code`; cursor shown (unchanged by the focus events) |

## Checked for private content, and what was redacted

Every recording was read by eye: every printable run, every OSC string, and every screen row the engine shows after every chunk. Redactions are same-length byte replacements, so every offset above and in the sidecars still holds, and each file still replays to the screens listed:

| Was | Now | Where |
|---|---|---|
| the Windows user name in the trust dialog's path | `kaava` | `C:\Users\kaava\AppData\…` |
| the session scratchpad's id in paths | `00000000-0000-0000-0000-000000000000` | trust dialog, header |
| remote-control session ids (`claude.ai/code/session_…`) | `session_XXXXXXXXXXXXXXXXXXXXXXXX` | header link, "Approve tool calls from your phone" |
| `claude --resume` ids | `00000000-0000-0000-0000-000000000000` | exit message |
| the subscription plan name | `Claude xxxxx` | header |
| the weekly usage percentage and reset time in the status line, including its one-digit updates | `7d: xx% (xdxh)` | status line |

Left as recorded: the scratch folder's path (`…\scratchpad\claude-signals\work\a` and `\b`), the prompts typed, Claude's replies, the model name, the status line's context percentage, two built-in and one public-plugin entry of the slash-command menu (`/context`, `/exit`, `/cloudflare:nextjs-on-cloudflare`), and Claude Code's tips. No name, email, organisation, token or path outside the scratch folder remains.
