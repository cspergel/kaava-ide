# Kaava

Terminal-first AI development command center. Canonical product spec: `planning docs/Kaava_Master_Product_Blueprint.docx`.

## Layout
- `crates/kaava-ipc` — wire protocol, output frame codec, endpoint file, supervisor launcher
- `crates/kaava-supervisor` — headless process that owns PTY sessions
- `apps/desktop` — Tauri 2 shell + xterm.js frontend

## Dev
    cargo test --workspace
    cd apps/desktop; pnpm install; pnpm test; pnpm tauri dev

Browser shortcuts (F5, F12, Ctrl+Shift+I, ...) are off in the Kaava window. In a debug build, set `KAAVA_DEVTOOLS=1` before starting it to open devtools. The window has no console in any build (it is a Windows GUI app, so no second console window opens, and closing one cannot kill it): what it prints to stdout/stderr (panics, Rust and Tauri messages) goes to `desktop.log` in the state directory (`%LOCALAPPDATA%\Kaava`, or `KAAVA_STATE_DIR`), next to the supervisor's `supervisor.log`; a log over 1 MiB starts afresh at the next launch. Started with its output redirected (`kaava-desktop.exe 2> err.txt`), it keeps that redirect. The webview's own console is in devtools. A running supervisor locks its exe: stop it with `target\debug\kaava-supervisor.exe stop` before rebuilding (`pnpm dev` / `pnpm build` do this).
