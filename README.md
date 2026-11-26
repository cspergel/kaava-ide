# Kaava

Terminal-first AI development command center. Canonical product spec: `planning docs/Kaava_Master_Product_Blueprint.docx`.

## Layout
- `crates/kaava-ipc` — wire protocol, output frame codec, endpoint file, supervisor launcher
- `crates/kaava-supervisor` — headless process that owns PTY sessions
- `apps/desktop` — Tauri 2 shell + xterm.js frontend
- `vendor/conpty` — Microsoft's ConPTY 1.25 (`conpty.dll` + `OpenConsole.exe`, MIT, signed by Microsoft; see its README): every session runs under it, as in Windows Terminal. The supervisor's build checks their SHA-256 and copies them next to `kaava-supervisor.exe` (`target\<profile>\`)
- `vendor/alacritty_terminal` — alacritty_terminal 0.26.0 (Apache-2.0), the supervisor's headless VT, with Kaava's patches (see its README: upstream checksum, every patch), some of them ports of xterm.js 6.0.0 code (MIT, `LICENSE-xterm.js`)
- `vendor/vte` — vte 0.15.0 (Apache-2.0 OR MIT), alacritty_terminal's parser, with Kaava's patches (see its README); both are used through the workspace `[patch.crates-io]`

## Dev
    cargo test --workspace
    cd apps/desktop; pnpm install; pnpm test; pnpm tauri dev
    cd apps/desktop; pnpm k7   # the bundle's sizes against K7's budgets; exits 1 over one (docs/plans/2026-11-24-kaava-look.md)

Tests and agents never touch the user's own state: set `KAAVA_STATE_DIR` to a scratch folder and `KAAVA_TEST=1` for every test run and every supervisor or app they start. With `KAAVA_TEST=1` (and in any test build) the supervisor refuses `%LOCALAPPDATA%\Kaava`, and says so. The supervisor keeps its saved state in `state.db` in the state directory, which must be on a local disk.

Browser shortcuts (F5, F12, Ctrl+Shift+I, ...) are off in the Kaava window. In a debug build, set `KAAVA_DEVTOOLS=1` before starting it to open devtools. The window has no console in any build (it is a Windows GUI app, so no second console window opens, and closing one cannot kill it): what it prints to stdout/stderr (panics, Rust and Tauri messages) goes to `desktop.log` in the state directory (`%LOCALAPPDATA%\Kaava`, or `KAAVA_STATE_DIR`), next to the supervisor's `supervisor.log`; a log over 1 MiB starts afresh at the next launch. Started with its output redirected (`kaava-desktop.exe 2> err.txt`), it keeps that redirect. The webview's own console is in devtools. A running supervisor locks its exe: stop it with `target\debug\kaava-supervisor.exe stop` before rebuilding (`pnpm dev` / `pnpm build` do this).
