# Kaava

Terminal-first AI development command center. Canonical product spec: `planning docs/Kaava_Master_Product_Blueprint.docx`.

## Layout
- `crates/kaava-ipc` — wire protocol, output frame codec, endpoint file, supervisor launcher
- `crates/kaava-supervisor` — headless process that owns PTY sessions
- `apps/desktop` — Tauri 2 shell + xterm.js frontend

## Dev
    cargo test --workspace
    cd apps/desktop; pnpm install; pnpm test; pnpm tauri dev
