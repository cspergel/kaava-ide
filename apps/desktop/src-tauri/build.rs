fn main() {
    // Declaring the app's commands makes each one a permission (`allow-ensure-supervisor`,
    // `allow-find-supervisor`, `allow-caret-blink`, `allow-terminal-font`) that a capability must grant; nothing else is
    // reachable from the webview.
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&["ensure_supervisor", "find_supervisor", "caret_blink", "terminal_font"])),
    )
    .expect("tauri build script");
}
