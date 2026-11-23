//! The Kaava window. Its only job on the Rust side is to find or start the supervisor and tell the
//! webview how to reach it; the webview then talks to the supervisor directly over WebSocket.
use kaava_ipc::{Endpoint, endpoint, launcher, paths};
use serde::Serialize;
use tauri::{
    AppHandle, Config, Manager, Url, WebviewUrl, WebviewWindowBuilder,
    utils::config::{FrontendDist, WindowConfig},
};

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

/// The live supervisor, if there is one; never starts one. After the connection drops, this tells
/// "the supervisor is still there (reattach)" from "it is gone, and its sessions with it".
#[tauri::command]
async fn find_supervisor() -> Result<Option<Connection>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let state_dir = paths::state_dir().map_err(|e| format!("cannot find the state directory: {e}"))?;
        Ok(endpoint::read_live(&state_dir).map(Connection::from))
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn run() {
    tauri::Builder::default()
        // First: a second Kaava focuses this window and exits before it builds anything.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| focus_main_window(app)))
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![ensure_supervisor, find_supervisor])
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
    let app_url = app_url(app.config(), &config, tauri::is_dev())?;
    config.url = WebviewUrl::External("about:blank".parse().expect("valid URL"));
    // Clipboard reads (right-click paste, `navigator.clipboard.readText`) without a prompt.
    let window = WebviewWindowBuilder::from_config(app, &config)?.enable_clipboard_access().build()?;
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

/// Brings the main window to the front (a second launch of Kaava asked for it).
fn focus_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Where Tauri serves `window`'s page, worked out as Tauri itself does (`get_app_url` and
/// `protocol::origin` in tauri 2's manager, both crate-private): the dev server under `tauri dev`
/// (or a `frontendDist` URL), else Tauri's own protocol: `http://tauri.localhost` on Windows, or
/// `https://` with the window's `useHttpsScheme`, and `tauri://localhost` elsewhere. Its origin
/// must be in the supervisor's `ALLOWED_ORIGINS` (crates/kaava-supervisor/src/server.rs), or the
/// WebSocket handshake is refused with 403; a test below checks every case.
fn app_url(config: &Config, window: &WindowConfig, dev: bool) -> tauri::Result<Url> {
    let served = if dev {
        config.build.dev_url.clone()
    } else {
        match &config.build.frontend_dist {
            Some(FrontendDist::Url(url)) => Some(url.clone()),
            _ => None,
        }
    };
    let base = match served {
        Some(url) => url,
        None => {
            let origin = if cfg!(windows) {
                format!("{}://tauri.localhost/", if window.use_https_scheme { "https" } else { "http" })
            } else {
                "tauri://localhost/".to_string()
            };
            origin.parse().expect("valid URL")
        }
    };
    match &window.url {
        WebviewUrl::App(path) if path.to_str() != Some("index.html") => base.join(&path.to_string_lossy()).map_err(tauri::Error::InvalidUrl),
        _ => Ok(base),
    }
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
    use kaava_supervisor::server::ALLOWED_ORIGINS;

    fn config() -> (Config, WindowConfig) {
        let config: Config = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let window = config.app.windows.iter().find(|w| w.label == MAIN_WINDOW).unwrap().clone();
        (config, window)
    }

    #[test]
    fn the_built_app_is_served_from_tauri_localhost_following_use_https_scheme() {
        let (config, mut window) = config();
        assert_eq!(app_url(&config, &window, false).unwrap().as_str(), "http://tauri.localhost/");
        window.use_https_scheme = true;
        assert_eq!(app_url(&config, &window, false).unwrap().as_str(), "https://tauri.localhost/");
    }

    #[test]
    fn under_tauri_dev_the_app_comes_from_the_dev_server() {
        let (config, window) = config();
        assert_eq!(app_url(&config, &window, true).unwrap().as_str(), "http://localhost:1420/");
    }

    #[test]
    fn a_page_other_than_index_html_is_joined_to_the_base() {
        let (config, mut window) = config();
        window.url = WebviewUrl::App("other/page.html".into());
        assert_eq!(app_url(&config, &window, false).unwrap().as_str(), "http://tauri.localhost/other/page.html");
    }

    /// The supervisor refuses browser connections from any origin not in ALLOWED_ORIGINS: every
    /// way the app can be served must be in it.
    #[test]
    fn every_origin_the_app_can_be_served_from_is_allowed_by_the_supervisor() {
        let (config, mut window) = config();
        for (dev, https) in [(false, false), (false, true), (true, false)] {
            window.use_https_scheme = https;
            let origin = app_url(&config, &window, dev).unwrap().origin().ascii_serialization();
            assert!(ALLOWED_ORIGINS.contains(&origin.as_str()), "{origin} (dev {dev}, https {https}) is not in ALLOWED_ORIGINS {ALLOWED_ORIGINS:?}");
        }
    }

    #[test]
    fn the_webview_gets_only_the_port_and_token() {
        let ep = Endpoint { port: 52311, token: "t0k".into(), pid: 4242, started: 134_083_756_123_456_789 };
        let json = serde_json::to_value(Connection::from(ep)).unwrap();
        assert_eq!(json, serde_json::json!({ "port": 52311, "token": "t0k" }));
    }
}
