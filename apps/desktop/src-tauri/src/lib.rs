//! The Kaava window. Its only job on the Rust side is to find or start the supervisor and tell the
//! webview how to reach it; the webview then talks to the supervisor directly over WebSocket.
use kaava_ipc::{Endpoint, launcher, paths};
use serde::Serialize;
use tauri::{AppHandle, WebviewUrl, WebviewWindowBuilder};

const SUPERVISOR_EXE: &str = "kaava-supervisor.exe";
const MAIN_WINDOW: &str = "main";

/// What the webview needs from the endpoint: its port and token, nothing else. `pid` and
/// `started` stay in Rust; `started` is a u64 above 2^53, which a JavaScript number cannot hold.
/// No `Debug`: it carries the token, which is never logged.
#[derive(Serialize)]
struct Connection {
    port: u16,
    token: String,
}

impl From<Endpoint> for Connection {
    fn from(ep: Endpoint) -> Self {
        Connection { port: ep.port, token: ep.token }
    }
}

/// Finds the running supervisor or launches the one that sits next to this executable. The launch
/// can wait up to `DEFAULT_READY_TIMEOUT` (25 s: a supervisor started while a previous one shuts
/// down waits for its lock), so it runs on the blocking pool, never on the window's thread.
#[tauri::command]
async fn ensure_supervisor() -> Result<Connection, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let state_dir = paths::state_dir().map_err(|e| format!("cannot find the state directory: {e}"))?;
        let exe = std::env::current_exe()
            .map_err(|e| format!("cannot find this executable: {e}"))?
            .with_file_name(SUPERVISOR_EXE);
        launcher::ensure_supervisor(&state_dir, &exe, launcher::DEFAULT_READY_TIMEOUT).map(Connection::from)
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![ensure_supervisor])
        .setup(|app| Ok(open_main_window(app.handle())?))
        .run(tauri::generate_context!())
        .expect("error while running Kaava");
}

/// Builds the main window (`create: false` in tauri.conf.json) on about:blank, turns off WebView2's
/// browser shortcuts, and only then loads the app: WebView2 applies `AreBrowserAcceleratorKeysEnabled`
/// from the next navigation on, so the page must not load before it is set.
fn open_main_window(app: &AppHandle) -> tauri::Result<()> {
    let mut config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN_WINDOW)
        .cloned()
        .expect("tauri.conf.json defines the main window");
    let app_url = app_url(app);
    config.url = WebviewUrl::External("about:blank".parse().expect("valid URL"));
    let window = WebviewWindowBuilder::from_config(app, &config)?.build()?;
    // Both run on the window's thread, in this order.
    window.with_webview(webview2::disable_browser_shortcuts)?;
    window.navigate(app_url)?;
    #[cfg(debug_assertions)]
    if std::env::var_os("KAAVA_DEVTOOLS").is_some_and(|v| !v.is_empty()) {
        // F12 and Ctrl+Shift+I are browser shortcuts, off above; debug builds open devtools on request.
        window.open_devtools();
    }
    Ok(())
}

/// Where Tauri serves the app: the dev server under `tauri dev`, else Tauri's asset protocol,
/// which wry serves on Windows as `http://tauri.localhost` (no `useHttpsScheme`).
fn app_url(app: &AppHandle) -> tauri::Url {
    let dev = if tauri::is_dev() { app.config().build.dev_url.clone() } else { None };
    dev.unwrap_or_else(|| "http://tauri.localhost/".parse().expect("valid URL"))
}

#[cfg(windows)]
mod webview2 {
    use tauri::webview::PlatformWebview;
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings3;
    use windows_core::Interface;

    /// Turns off what makes the window act like a browser rather than a terminal: browser
    /// accelerator keys (F5/Ctrl+R reload, F12/Ctrl+Shift+I devtools, Ctrl+F find, Ctrl+P print,
    /// Ctrl+± zoom, browser back/forward…; editing keys such as Ctrl+C/V stay) and the default
    /// context menu (Reload, Save as, Print, Inspect).
    pub fn disable_browser_shortcuts(webview: PlatformWebview) {
        // SAFETY: COM calls on the live WebView2 controller, on the window's thread (with_webview).
        let result = unsafe {
            webview.controller().CoreWebView2().and_then(|core| core.Settings()).and_then(|settings| {
                settings.SetAreDefaultContextMenusEnabled(false)?;
                settings.cast::<ICoreWebView2Settings3>()?.SetAreBrowserAcceleratorKeysEnabled(false)
            })
        };
        if let Err(e) = result {
            eprintln!("could not turn off WebView2 browser shortcuts: {e}");
        }
    }
}

#[cfg(not(windows))]
mod webview2 {
    pub fn disable_browser_shortcuts(_webview: tauri::webview::PlatformWebview) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_webview_gets_only_the_port_and_token() {
        let ep = Endpoint { port: 52311, token: "t0k".into(), pid: 4242, started: 134_083_756_123_456_789 };
        let json = serde_json::to_value(Connection::from(ep)).unwrap();
        assert_eq!(json, serde_json::json!({ "port": 52311, "token": "t0k" }));
    }
}
