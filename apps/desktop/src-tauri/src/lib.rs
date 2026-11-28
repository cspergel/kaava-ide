//! The Kaava window. Its job on the Rust side is to find or start the supervisor and tell the
//! webview how to reach it (the webview then talks to the supervisor directly over WebSocket),
//! and to set up the webview itself.
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub mod desktop_log;
pub mod end_session;
pub mod folder_picker;
pub mod placement;
pub mod wt_font;
pub mod wt_scheme;

use desktop_log::Exit;
use kaava_ipc::{Endpoint, WindowPlacement, endpoint, launcher, paths};
use serde::Serialize;
use tauri::{
    AppHandle, Config, Emitter, Manager, PhysicalPosition, PhysicalSize, RunEvent, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent,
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

/// The cursor's blink interval in ms, from Windows' caret settings, or `None` for no blinking:
/// [`blink_interval`].
#[tauri::command]
fn caret_blink() -> Option<u32> {
    let (enabled, time) = caret::settings();
    blink_interval(enabled, time)
}

/// Windows Terminal 1.25's rule (`Terminal::GetBlinkInterval`): the cursor blinks only if
/// `SM_CARETBLINKINGENABLED` is set and `GetCaretBlinkTime` is a time of at most 10 s. That returns
/// INFINITE (0xFFFFFFFF) when Windows has caret blinking turned off (the blink rate set to none),
/// and 0 when it fails; neither blinks.
fn blink_interval(enabled: bool, caret_blink_time: u32) -> Option<u32> {
    (enabled && (1..=10_000).contains(&caret_blink_time)).then_some(caret_blink_time)
}

/// user32's caret settings (linked anyway; no binding crate needed for two functions).
#[cfg(windows)]
mod caret {
    const SM_CARETBLINKINGENABLED: i32 = 0x2002;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetCaretBlinkTime() -> u32;
        fn GetSystemMetrics(index: i32) -> i32;
    }

    /// `(SM_CARETBLINKINGENABLED != 0, GetCaretBlinkTime())`.
    pub fn settings() -> (bool, u32) {
        // SAFETY: both only read system settings.
        unsafe { (GetSystemMetrics(SM_CARETBLINKINGENABLED) != 0, GetCaretBlinkTime()) }
    }
}

#[cfg(not(windows))]
mod caret {
    /// xterm.js's own interval.
    pub fn settings() -> (bool, u32) {
        (true, 600)
    }
}

/// What `terminal_font` replies: the font (its fields, as before) and the colour scheme of the same
/// profile (`scheme`), both read from one read of WT's settings.
#[derive(Debug, Clone, Serialize)]
struct TerminalSettings {
    #[serde(flatten)]
    font: wt_font::TerminalFont,
    scheme: wt_scheme::TerminalSchemes,
}

impl TerminalSettings {
    fn resolve(settings: Option<&str>, shell: wt_font::Shell) -> Self {
        TerminalSettings { font: wt_font::resolve(settings, shell), scheme: wt_scheme::resolve(settings, shell) }
    }
}

/// The terminal's font and size, and its colour scheme, from the user's Windows Terminal profile,
/// read-only (wt_font.rs, wt_scheme.rs): asked at start and whenever the window gets focus. Never
/// fails: the fallback is Cascadia Mono 12pt and Campbell.
#[tauri::command]
async fn terminal_font() -> TerminalSettings {
    tauri::async_runtime::spawn_blocking(|| {
        let shell = wt_font::shell_on(&std::env::var_os("PATH").unwrap_or_default());
        let Some(local) = std::env::var_os("LOCALAPPDATA") else { return TerminalSettings::resolve(None, shell) };
        TerminalSettings::resolve(wt_font::read_first(&wt_font::settings_paths(std::path::Path::new(&local))).as_deref(), shell)
    })
    .await
    .unwrap_or_else(|_| TerminalSettings::resolve(None, wt_font::Shell::WindowsPowerShell))
}

/// A right-click on the title bar's drag region (main.ts asks; the page cannot show it itself):
/// the window's system menu at the cursor, as Windows Terminal shows it for a right-click on its
/// title bar. The menu is shown on the window's thread; the command the user picks (Restore,
/// Move, Size, Minimize, Maximize, Close) is sent to the window as Windows itself would send it.
/// The path box's Browse… (Sidebar.tsx): Windows' folder picker, modal to this window, starting
/// beside `start` (the folder opened last) unless Windows remembers a folder of its own
/// (folder_picker.rs). The folder picked, or `None` for a cancel. The dialog runs on a thread of its
/// own (an STA, as it needs), never the window's, which keeps pumping its messages meanwhile; one
/// at a time.
#[tauri::command]
async fn pick_folder(window: tauri::WebviewWindow, start: Option<String>) -> Option<String> {
    #[cfg(windows)]
    {
        static PICKING: AtomicBool = AtomicBool::new(false);
        let owner = match window.hwnd() {
            Ok(hwnd) => hwnd.0 as isize,
            Err(e) => {
                eprintln!("could not show the folder picker: {e}");
                return None;
            }
        };
        if PICKING.swap(true, Ordering::AcqRel) {
            return None;
        }
        let start = start.as_deref().and_then(folder_picker::start_folder);
        let picked = tauri::async_runtime::spawn_blocking(move || {
            let thread = std::thread::Builder::new().name("folder-picker".into()).spawn(move || folder_picker::pick(owner, start.as_deref()));
            let picked = match thread {
                Ok(thread) => thread.join().ok().flatten(),
                Err(e) => {
                    eprintln!("could not show the folder picker: {e}");
                    None
                }
            };
            PICKING.store(false, Ordering::Release);
            picked
        });
        picked.await.ok().flatten()
    }
    #[cfg(not(windows))]
    {
        let _ = (window, start);
        None
    }
}

#[tauri::command]
fn system_menu(window: tauri::WebviewWindow) {
    #[cfg(windows)]
    match window.hwnd() {
        Ok(hwnd) => {
            let hwnd = hwnd.0 as isize;
            if let Err(e) = window.run_on_main_thread(move || webview2::open_system_menu(hwnd)) {
                eprintln!("could not show the system menu: {e}");
            }
        }
        Err(e) => eprintln!("could not show the system menu: {e}"),
    }
    #[cfg(not(windows))]
    let _ = window;
}

/// How long the window waits, hidden, for the page to place it (`place_window`) before it is shown
/// where Windows put it: Kaava always appears, supervisor or not.
const PLACE_WAIT: Duration = Duration::from_millis(1500);

/// The main window's placement, as the app keeps it: whether it has been shown (once, already
/// placed), and what its own moves say to save ([`placement::Tracker`]).
#[derive(Default)]
struct Placing {
    shown: AtomicBool,
    tracker: Mutex<placement::Tracker>,
}

/// Set by the UI perf harness (scripts/ui-perf.ps1) for the desktop it launches: `<x>,<y>`, a
/// place past every monitor. The window is then built already shown there without being activated,
/// unfocusable and off the taskbar ([`harness_window`]), and never placed or shown again: a
/// measured window can never take the foreground or appear on a monitor, even before the harness's
/// guard first sees it. Honoured only by the harness's own build ([`HARNESS_IDENTIFIER`]): never by
/// the user's Kaava or the user's test copy (`ai.kaava.desktop.g7test`), and not when unset, as in
/// every normal launch.
const HARNESS_WINDOW: &str = "KAAVA_HARNESS_WINDOW";

/// The harness's identifier (ui-perf.ps1 `-Identifier`'s default): the only build that honours
/// [`HARNESS_WINDOW`].
const HARNESS_IDENTIFIER: &str = "ai.kaava.desktop.perftest";

/// Where [`HARNESS_WINDOW`] puts the window: two finite numbers `x,y`, for the harness's identifier
/// only; otherwise `None` (the normal launch).
fn harness_at(value: Option<&str>, identifier: &str) -> Option<(f64, f64)> {
    if identifier != HARNESS_IDENTIFIER {
        return None;
    }
    let (x, y) = value?.split_once(',')?;
    let (x, y) = (x.trim().parse::<f64>().ok()?, y.trim().parse::<f64>().ok()?);
    (x.is_finite() && y.is_finite()).then_some((x, y))
}

/// The harness's window: built visible and unfocused, which tao shows with `SW_SHOWNOACTIVATE`
/// (a window built hidden and shown later is shown with `SW_SHOW`, which activates it);
/// unfocusable, so tao keeps `WS_EX_NOACTIVATE` through every later style change; off the taskbar.
/// Not its place: tao builds a window whose position is on no monitor at its default place
/// (`position_on_monitor`), so [`open_main_window`] moves it past every monitor once built.
fn harness_window(config: &mut WindowConfig) {
    config.visible = true;
    config.focus = false;
    config.focusable = false;
    config.skip_taskbar = true;
}

/// Where the harness's window is built (logical units, as the window config takes them): the
/// bottom-right corner of the monitor that reaches furthest right (the lower one of a tie). tao
/// builds a window at a position only if it is on a monitor, edges included (otherwise at its
/// default place, on a monitor), and from that corner the whole window lies past every monitor.
/// Monitors: `(x, y, width, height, scale)` in physical pixels.
fn corner_past_monitors(monitors: &[(i32, i32, u32, u32, f64)]) -> Option<(f64, f64)> {
    let &(x, y, w, h, scale) = monitors.iter().max_by_key(|&&(x, y, w, h, _)| (i64::from(x) + i64::from(w), i64::from(y) + i64::from(h)))?;
    Some(((f64::from(x) + f64::from(w)) / scale, (f64::from(y) + f64::from(h)) / scale))
}

/// Shows the window, once: the first of `place_window` and the [`PLACE_WAIT`] fallback.
fn show_once(window: &tauri::WebviewWindow) {
    let placing = window.state::<Placing>();
    if placing.shown.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Err(e) = window.show() {
        eprintln!("could not show the window: {e}");
    }
}

/// The monitors there are now, as [`placement::fit`] reads them.
fn monitors_of(window: &tauri::WebviewWindow) -> Vec<placement::Monitor> {
    let primary = window.primary_monitor().ok().flatten().and_then(|m| m.name().cloned());
    window
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let work = m.work_area();
            placement::Monitor {
                name: m.name().cloned(),
                work: placement::Rect { x: work.position.x, y: work.position.y, width: work.size.width, height: work.size.height },
                dpi: dpi_of(m.scale_factor()),
                primary: primary.is_some() && m.name() == primary.as_ref(),
            }
        })
        .collect()
}

/// A scale factor (1.5) as a DPI (144).
fn dpi_of(scale: f64) -> u32 {
    (scale * 96.0).round().clamp(24.0, 1920.0) as u32
}

/// The page's `flushed`, once Windows asked to end the session (end_session.rs).
static FLUSHED: end_session::Flushed = end_session::Flushed::new();

/// The supervisor has saved every screen the page asked it to (`flush` -> `flushed`): a
/// `WM_ENDSESSION` waiting for it goes on.
#[tauri::command]
async fn end_session_flushed() {
    FLUSHED.done();
}

/// The start argument a click on a Windows notification starts Kaava with while no window is open
/// (the supervisor shows them: crates/kaava-supervisor/src/notify/toast.rs, `OPEN_ARG`).
const OPEN_ARG: &str = "--open-session";

/// The tab a launch's arguments ask to open: `--open-session <id>`, a session id and nothing else;
/// anything else, none.
fn open_session_arg<S: AsRef<str>>(args: &[S]) -> Option<u32> {
    let i = args.iter().position(|a| a.as_ref() == OPEN_ARG)?;
    let id = args.get(i + 1)?.as_ref();
    if id.is_empty() || id.len() > 10 || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    id.parse().ok()
}

/// This launch's tab to open, taken once by the page ([`launch_info`]).
#[derive(Default)]
struct LaunchOpen(Mutex<Option<u32>>);

/// What the page asks once it runs: this build's bundle identifier (the Windows notification's
/// AppUserModelID, told to the supervisor) and the tab this launch was started to open, once.
#[derive(Serialize)]
struct LaunchInfo {
    identifier: String,
    open: Option<u32>,
}

#[tauri::command]
fn launch_info(app: AppHandle, open: tauri::State<'_, LaunchOpen>) -> LaunchInfo {
    LaunchInfo { identifier: app.config().identifier.clone(), open: open.0.lock().unwrap_or_else(|e| e.into_inner()).take() }
}

/// A Windows notification was clicked (the supervisor's `notify_open`): the window comes up, as far
/// as Windows lets it (the supervisor passed on what the click granted).
#[tauri::command]
fn bring_to_front(app: AppHandle) {
    focus_main_window(&app);
}

/// A second launch: this window comes up, and opens the tab it was started for (if any).
fn second_launch(app: &AppHandle, argv: &[String]) {
    focus_main_window(app);
    if let Some(session) = open_session_arg(argv)
        && let Some(window) = app.get_webview_window(MAIN_WINDOW)
    {
        let _ = window.emit("kaava://notify-open", session);
    }
}

/// The page's answer to where the window goes (Phase 1 plan, Task 5): the placement the supervisor
/// kept (`state.window`), or none. The window was built hidden; it is put there, fitted to the
/// monitors there are now (`placement::fit`), maximized if it was, and only then shown. Once shown
/// (by this or by the [`PLACE_WAIT`] fallback) it is never moved by this again.
#[tauri::command]
fn place_window(window: tauri::WebviewWindow, placement: Option<WindowPlacement>) {
    if window.state::<Placing>().shown.load(Ordering::SeqCst) {
        return;
    }
    if let Some(p) = placement.as_ref().and_then(|saved| placement::fit(saved, &monitors_of(&window))) {
        let moved = window
            .set_position(PhysicalPosition::new(p.rect.x, p.rect.y))
            .and_then(|()| window.set_size(PhysicalSize::new(p.rect.width, p.rect.height)));
        if let Err(e) = moved {
            eprintln!("could not place the window: {e}");
        }
        window.state::<Placing>().tracker.lock().unwrap_or_else(|e| e.into_inner()).placed(p.rect);
        if p.maximized
            && let Err(e) = window.maximize()
        {
            eprintln!("could not maximize the window: {e}");
        }
    }
    show_once(&window);
}

/// The window moved or was resized: what to save, told to the page (`kaava://placement`), which
/// hands it to the supervisor. Nothing while it is minimized, and never the maximized rectangle as
/// the normal one ([`placement::Tracker`]).
fn track_placement(window: &tauri::WebviewWindow) {
    let (Ok(pos), Ok(size), Ok(maximized), Ok(minimized)) = (window.outer_position(), window.inner_size(), window.is_maximized(), window.is_minimized()) else {
        return;
    };
    let monitor = window.current_monitor().ok().flatten();
    let name = monitor.as_ref().and_then(|m| m.name().cloned());
    let dpi = monitor.as_ref().map_or(96, |m| dpi_of(m.scale_factor()));
    let rect = placement::Rect { x: pos.x, y: pos.y, width: size.width, height: size.height };
    let saved = window.state::<Placing>().tracker.lock().unwrap_or_else(|e| e.into_inner()).update(rect, maximized, minimized, name, dpi);
    if let Some(p) = saved
        && let Err(e) = window.emit_to(MAIN_WINDOW, "kaava://placement", &p)
    {
        eprintln!("could not tell the page the window's placement: {e}");
    }
}

/// The system menu's commands (WM_SYSCOMMAND): SC_RESTORE, SC_MOVE, SC_SIZE, SC_MINIMIZE,
/// SC_MAXIMIZE and SC_CLOSE.
const SC_RESTORE: u32 = 0xF120;
const SC_MOVE: u32 = 0xF010;
const SC_SIZE: u32 = 0xF000;
const SC_MINIMIZE: u32 = 0xF020;
const SC_MAXIMIZE: u32 = 0xF030;
const SC_CLOSE: u32 = 0xF060;

/// Which of the system menu's items are enabled before it is shown, as Windows Terminal sets them
/// (`IslandWindow::OpenSystemMenu`): an undecorated window's menu is not kept up to date by
/// Windows. Restore only while maximized; Move, Size and Maximize only while not; Minimize and
/// Close always.
fn system_menu_items(maximized: bool) -> [(u32, bool); 6] {
    [(SC_RESTORE, maximized), (SC_MOVE, !maximized), (SC_SIZE, !maximized), (SC_MINIMIZE, true), (SC_MAXIMIZE, !maximized), (SC_CLOSE, true)]
}

/// WebView2's `COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN`: a key pressed with Alt (WM_SYSKEYDOWN).
const SYSTEM_KEY_DOWN: i32 = 2;
const VK_SPACE: u32 = 0x20;

/// Whether a key WebView2 reports (`kind`, `virtual_key`, Ctrl held) is Alt+Space: Kaava's window
/// then shows its system menu, as Windows Terminal does (its default `openSystemMenu` binding), and
/// the page never sees the key. AltGr chords arrive as plain key downs; Ctrl+Alt+Space is left to
/// the PTY, as are Alt with any other key and every key up.
fn opens_system_menu(kind: i32, virtual_key: u32, ctrl: bool) -> bool {
    kind == SYSTEM_KEY_DOWN && virtual_key == VK_SPACE && !ctrl
}

/// The file in the state directory that the window's own stdout and stderr go to.
pub const DESKTOP_LOG: &str = "desktop.log";
/// A log bigger than this is started afresh when Kaava starts.
const DESKTOP_LOG_LIMIT: u64 = 1 << 20;

/// The desktop exe is a GUI app in every build (`windows_subsystem = "windows"` in main.rs), so it
/// has no console: started from Explorer (or `pnpm tauri dev`), its stdout and stderr are not
/// there, and what Rust prints (panics, `eprintln!`, Tauri's own messages) would be lost. Those
/// that are missing are pointed at [`DESKTOP_LOG`] in the state directory (`%LOCALAPPDATA%\Kaava`,
/// or `KAAVA_STATE_DIR`), next to the supervisor's `supervisor.log`. Handles the process was
/// started with (a redirect such as `kaava-desktop.exe 2> err.txt`) are kept. Rust's std looks the
/// handles up on every write, so this covers everything printed from here on. Never fails: without
/// a log the app still runs.
pub fn redirect_stdio_to_log() {
    #[cfg(windows)]
    {
        use std::os::windows::io::IntoRawHandle;
        let missing: Vec<u32> = [stdio::STD_OUTPUT_HANDLE, stdio::STD_ERROR_HANDLE]
            .into_iter()
            .filter(|&which| stdio::is_missing(stdio::get(which)))
            .collect();
        if missing.is_empty() {
            return;
        }
        let Ok(state_dir) = paths::state_dir() else { return };
        let Ok(file) = open_log(&state_dir.join(DESKTOP_LOG)) else { return };
        // Kept open for the life of the process: it is the process's stdout and stderr now.
        let handle = file.into_raw_handle();
        for which in missing {
            stdio::set(which, handle);
        }
        let started = format!("--- kaava-desktop {} started ---", env!("CARGO_PKG_VERSION"));
        eprint!("{}", desktop_log::line(std::time::SystemTime::now(), std::process::id(), &started));
    }
}

/// Opens the log for appending; one past [`DESKTOP_LOG_LIMIT`] is emptied first.
fn open_log(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let too_big = std::fs::metadata(path).is_ok_and(|m| m.len() > DESKTOP_LOG_LIMIT);
    let mut options = std::fs::OpenOptions::new();
    if too_big {
        options.write(true).create(true).truncate(true);
    } else {
        options.append(true).create(true);
    }
    options.open(path)
}

/// kernel32's standard-handle calls (linked anyway; no binding crate needed for two functions).
#[cfg(windows)]
mod stdio {
    use std::ffi::c_void;

    pub const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    pub const STD_ERROR_HANDLE: u32 = -12i32 as u32;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(which: u32) -> *mut c_void;
        fn SetStdHandle(which: u32, handle: *mut c_void) -> i32;
    }

    /// Null (a GUI process started without one) or INVALID_HANDLE_VALUE: there is none.
    pub fn is_missing(handle: *mut c_void) -> bool {
        handle.is_null() || handle as isize == -1
    }

    pub fn get(which: u32) -> *mut c_void {
        // SAFETY: only reads the process's standard handle table.
        unsafe { GetStdHandle(which) }
    }

    pub fn set(which: u32, handle: *mut c_void) {
        // SAFETY: `handle` is an open file handle that is never closed.
        unsafe { SetStdHandle(which, handle) };
    }
}

pub fn run() {
    let app = tauri::Builder::default()
        // First: a second Kaava focuses this window and exits before it builds anything.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| second_launch(app, &argv)))
        .plugin(tauri_plugin_opener::init())
        .manage(Placing::default())
        // A click on a Windows notification while no window was open (the supervisor shows them).
        .manage(LaunchOpen(Mutex::new(open_session_arg(&std::env::args().collect::<Vec<_>>()))))
        .invoke_handler(tauri::generate_handler![ensure_supervisor, find_supervisor, caret_blink, terminal_font, system_menu, pick_folder, place_window, end_session_flushed, launch_info, bring_to_front])
        .setup(|app| Ok(open_main_window(app.handle())?))
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(e) => {
            desktop_log::append(&desktop_log::exit_text(&Exit::Error(e.to_string())));
            panic!("error while running Kaava: {e}");
        }
    };
    app.run(|_app, event| {
        if let Some(exit) = exit_of(&event) {
            desktop_log::append(&desktop_log::exit_text(&exit));
        }
    });
}

/// The events that end the window or the app, for `desktop.log`.
fn exit_of(event: &RunEvent) -> Option<Exit> {
    match event {
        RunEvent::WindowEvent { label, event, .. } if label == MAIN_WINDOW => match event {
            WindowEvent::CloseRequested { .. } => Some(Exit::CloseRequested),
            WindowEvent::Destroyed => Some(Exit::WindowDestroyed),
            _ => None,
        },
        RunEvent::ExitRequested { code, .. } => Some(Exit::ExitRequested(*code)),
        RunEvent::Exit => Some(Exit::Exit),
        _ => None,
    }
}

/// Builds the main window (`create: false` in tauri.conf.json) on about:blank, turns off WebView2's
/// browser shortcuts and the browser features a terminal has no use for, and only then loads the
/// app: WebView2 applies `AreBrowserAcceleratorKeysEnabled` from the next navigation on, so the
/// page must not load before it is set. While the window is minimized its webview is hidden and
/// asked to use less memory ([`Minimized`]).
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
    // Built hidden: shown once, already where it was last (`place_window`), so it never flashes at
    // its default place first.
    config.visible = false;
    // Launched by the UI perf harness: shown at once, not activated, past every monitor, and never
    // placed or shown again (HARNESS_WINDOW). A normal launch never has it.
    let harness = harness_at(std::env::var(HARNESS_WINDOW).ok().as_deref(), &app.config().identifier);
    if harness.is_some() {
        harness_window(&mut config);
        let monitors: Vec<_> = app.available_monitors().unwrap_or_default().iter().map(|m| (m.position().x, m.position().y, m.size().width, m.size().height, m.scale_factor())).collect();
        (config.x, config.y) = corner_past_monitors(&monitors).map_or((None, None), |(x, y)| (Some(x), Some(y)));
        app.state::<Placing>().shown.store(true, Ordering::SeqCst);
    }
    // Clipboard reads (right-click paste, `navigator.clipboard.readText`) without a prompt. No
    // general autofill (on by default in WebView2): it would offer suggestions on xterm.js's textarea.
    let window = WebviewWindowBuilder::from_config(app, &config)?.enable_clipboard_access().general_autofill_enabled(false).build()?;
    // And then where the harness asked (SetWindowPos, never activating).
    if let Some((x, y)) = harness
        && let Err(e) = window.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32))
    {
        eprintln!("could not move the harness's window away: {e}");
    }
    // Both run on the window's thread, in this order.
    // Kaava draws its own title bar (`decorations: false`): Alt+Space still opens the system menu.
    #[cfg(windows)]
    let hwnd = window.hwnd()?.0 as isize;
    #[cfg(not(windows))]
    let hwnd = 0isize;
    window.with_webview(move |webview| {
        webview2::disable_browser_shortcuts(&webview);
        webview2::disable_tracking_prevention(&webview);
        webview2::log_process_failures(&webview);
        webview2::system_menu_on_alt_space(&webview, hwnd);
    })?;
    window.navigate(app_url)?;
    let minimized = Mutex::new(Minimized::default());
    let handle = window.clone();
    window.on_window_event(move |event| {
        // A minimize and a restore each resize the window; focus is a second chance to see either.
        if !matches!(event, WindowEvent::Resized(_) | WindowEvent::Focused(_)) {
            return;
        }
        let Ok(now) = handle.is_minimized() else { return };
        let Some(change) = minimized.lock().unwrap_or_else(|e| e.into_inner()).update(now) else { return };
        if let Err(e) = handle.with_webview(move |webview| webview2::set_minimized(&webview, change)) {
            eprintln!("could not tell the webview the window was {}: {e}", if change { "minimized" } else { "restored" });
        }
    });
    // Windows ending the session asks the page to have every screen saved (end_session.rs).
    #[cfg(windows)]
    {
        let page = window.clone();
        let tell = Box::new(move || {
            if let Err(e) = page.emit_to(MAIN_WINDOW, "kaava://flush", ()) {
                eprintln!("could not ask the page to save its screens: {e}");
            }
        });
        if !end_session::install(hwnd, tell, &FLUSHED) {
            eprintln!("could not hear the end of the Windows session: screens are saved by the 2 s and 30 s saves only");
        }
    }
    let placed = window.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Moved(_) | WindowEvent::Resized(_)) {
            track_placement(&placed);
        }
    });
    // Kaava always appears: shown where Windows put it if the page has not placed it by then (no
    // supervisor answered, or an older one that keeps no placement).
    let fallback = window.clone();
    std::thread::spawn(move || {
        std::thread::sleep(PLACE_WAIT);
        let w = fallback.clone();
        if let Err(e) = fallback.run_on_main_thread(move || show_once(&w)) {
            eprintln!("could not show the window: {e}");
        }
    });
    #[cfg(debug_assertions)]
    if std::env::var_os("KAAVA_DEVTOOLS").is_some_and(|v| !v.is_empty()) {
        // F12 and Ctrl+Shift+I are browser shortcuts, off above; debug builds open devtools on request.
        window.open_devtools();
    }
    Ok(())
}

/// Whether the window is minimized, as the webview was last told; [`Minimized::update`] says when
/// to tell it again. Minimized, the webview is hidden (`IsVisible` false, as Microsoft asks apps
/// to do on minimize and wry does not: Chromium then throttles the page's timers and stops
/// drawing) and its memory target is Low (WebView2 trims its working set; scripts keep running,
/// so the WebSocket to the supervisor stays up; never `TrySuspend`, which would stop them).
/// Restored, both go back. The page sees `document.visibilityState` change, and pauses the tab
/// shown while it is hidden (main.ts; `visibility.ts`).
#[derive(Debug, Default)]
struct Minimized(bool);

impl Minimized {
    /// `Some(minimized)` when the window has just been minimized (`true`) or restored (`false`);
    /// `None` when that is what the webview was last told.
    fn update(&mut self, minimized: bool) -> Option<bool> {
        (self.0 != minimized).then(|| {
            self.0 = minimized;
            minimized
        })
    }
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
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_NONE,
        ICoreWebView2_13, ICoreWebView2_19, ICoreWebView2Profile3, ICoreWebView2Settings3,
    };
    use windows_core::Interface;

    /// Turns off what makes the window act like a browser rather than a terminal: browser
    /// accelerator keys (F5/Ctrl+R reload, F12/Ctrl+Shift+I devtools, Ctrl+F find, Ctrl+P print,
    /// Ctrl+± zoom, browser back/forward…; editing keys such as Ctrl+C/V stay) and the default
    /// context menu (Reload, Save as, Print, Inspect).
    pub fn disable_browser_shortcuts(webview: &PlatformWebview) {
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

    /// Tracking prevention guards against third-party trackers on the web; the window shows only
    /// Kaava's own page. Turned off for the profile: the environment option that skips it
    /// altogether (`EnableTrackingPrevention`) is set by wry, which does not expose it.
    pub fn disable_tracking_prevention(webview: &PlatformWebview) {
        // SAFETY: as above.
        let result = unsafe {
            webview.controller().CoreWebView2().and_then(|core| core.cast::<ICoreWebView2_13>()?.Profile()).and_then(|profile| {
                profile.cast::<ICoreWebView2Profile3>()?.SetPreferredTrackingPreventionLevel(COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_NONE)
            })
        };
        if let Err(e) = result {
            eprintln!("could not turn off WebView2 tracking prevention: {e}");
        }
    }

    /// Every `ProcessFailed` event (the browser process exited or crashed, a renderer is
    /// unresponsive or gone, the GPU process exited…) goes to `desktop.log` with its kind, reason
    /// and exit code. Only logged: WebView2 recovers renderers itself, and the page reconnects.
    pub fn log_process_failures(webview: &PlatformWebview) {
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2ProcessFailedEventArgs2;
        let handler = webview2_com::ProcessFailedEventHandler::create(Box::new(|_, args| {
            let Some(args) = args else { return Ok(()) };
            // SAFETY: COM calls on the event's own arguments, on the window's thread.
            unsafe {
                let mut kind = Default::default();
                args.ProcessFailedKind(&mut kind)?;
                let (mut reason, mut exit_code, mut description) = (None, None, None);
                if let Ok(args2) = args.cast::<ICoreWebView2ProcessFailedEventArgs2>() {
                    let mut r = Default::default();
                    reason = args2.Reason(&mut r).ok().map(|()| r.0);
                    let mut code = 0;
                    exit_code = args2.ExitCode(&mut code).ok().map(|()| code);
                    let mut text = windows_core::PWSTR::null();
                    description = args2.ProcessDescription(&mut text).ok().map(|()| webview2_com::take_pwstr(text));
                }
                crate::desktop_log::append(&crate::desktop_log::process_failed_text(kind.0, reason, exit_code, description.as_deref()));
            }
            Ok(())
        }));
        let mut token = 0;
        // SAFETY: as above.
        let result = unsafe { webview.controller().CoreWebView2().and_then(|core| core.add_ProcessFailed(&handler, &mut token)) };
        if let Err(e) = result {
            eprintln!("could not watch WebView2 process failures: {e}");
        }
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
        fn GetKeyState(virtual_key: i32) -> i16;
        fn GetSystemMenu(hwnd: isize, revert: i32) -> isize;
        fn IsZoomed(hwnd: isize) -> i32;
        fn SetMenuItemInfoW(menu: isize, item: u32, by_position: i32, info: *const MenuItemInfo) -> i32;
        fn SetMenuDefaultItem(menu: isize, item: u32, by_position: u32) -> i32;
        fn GetCursorPos(point: *mut Point) -> i32;
        fn TrackPopupMenu(menu: isize, flags: u32, x: i32, y: i32, reserved: i32, hwnd: isize, rect: *const std::ffi::c_void) -> i32;
    }

    /// Win32's POINT.
    #[repr(C)]
    #[derive(Default)]
    struct Point {
        x: i32,
        y: i32,
    }

    /// Win32's MENUITEMINFOW.
    #[repr(C)]
    struct MenuItemInfo {
        size: u32,
        mask: u32,
        kind: u32,
        state: u32,
        id: u32,
        submenu: isize,
        checked: isize,
        unchecked: isize,
        data: usize,
        type_data: *mut u16,
        chars: u32,
        bitmap: isize,
    }
    const MIIM_STATE: u32 = 0x1;
    const MFS_ENABLED: u32 = 0x0;
    const MFS_DISABLED: u32 = 0x3;
    const TPM_RETURNCMD: u32 = 0x100;
    const TPM_RIGHTBUTTON: u32 = 0x2;

    /// Shows the window's system menu at the cursor and sends it the command picked, if any (see
    /// `crate::system_menu`). Run on the window's thread: the menu runs its own message loop there
    /// until it closes.
    pub fn open_system_menu(hwnd: isize) {
        // SAFETY: Win32 calls on our own window and its system menu, on the window's thread; the
        // structures passed live across each call.
        unsafe {
            let menu = GetSystemMenu(hwnd, 0);
            if menu == 0 {
                return;
            }
            for (item, enabled) in crate::system_menu_items(IsZoomed(hwnd) != 0) {
                let info = MenuItemInfo {
                    size: size_of::<MenuItemInfo>() as u32,
                    mask: MIIM_STATE,
                    kind: 0,
                    state: if enabled { MFS_ENABLED } else { MFS_DISABLED },
                    id: 0,
                    submenu: 0,
                    checked: 0,
                    unchecked: 0,
                    data: 0,
                    type_data: std::ptr::null_mut(),
                    chars: 0,
                    bitmap: 0,
                };
                SetMenuItemInfoW(menu, item, 0, &info);
            }
            SetMenuDefaultItem(menu, u32::MAX, 0);
            let mut at = Point::default();
            if GetCursorPos(&mut at) == 0 {
                return;
            }
            let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, 0, hwnd, std::ptr::null());
            if picked != 0 {
                PostMessageW(hwnd, WM_SYSCOMMAND, picked as usize, 0);
            }
        }
    }
    const WM_SYSCOMMAND: u32 = 0x0112;
    const SC_KEYMENU: usize = 0xF100;
    const VK_CONTROL: i32 = 0x11;

    /// Alt+Space (`crate::opens_system_menu`) opens the window's system menu: the key is marked
    /// handled, so the page never sees it, and the window is sent the command Windows itself sends
    /// for Alt+Space (WM_SYSCOMMAND SC_KEYMENU with a space), which shows the menu at its corner.
    pub fn system_menu_on_alt_space(webview: &PlatformWebview, hwnd: isize) {
        let handler = webview2_com::AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            // SAFETY: COM calls on the event's own arguments, on the window's thread; GetKeyState
            // and PostMessageW only read the keyboard state and queue a message to our window.
            unsafe {
                let mut kind = Default::default();
                args.KeyEventKind(&mut kind)?;
                let mut key = 0u32;
                args.VirtualKey(&mut key)?;
                let ctrl = GetKeyState(VK_CONTROL) < 0;
                if crate::opens_system_menu(kind.0, key, ctrl) {
                    args.SetHandled(true)?;
                    PostMessageW(hwnd, WM_SYSCOMMAND, SC_KEYMENU, crate::VK_SPACE as isize);
                }
            }
            Ok(())
        }));
        let mut token = 0;
        // SAFETY: as above.
        let result = unsafe { webview.controller().add_AcceleratorKeyPressed(&handler, &mut token) };
        if let Err(e) = result {
            eprintln!("could not watch for Alt+Space (the system menu): {e}");
        }
    }

    /// The window was minimized (`true`) or restored (`false`): see `Minimized` in lib.rs.
    pub fn set_minimized(webview: &PlatformWebview, minimized: bool) {
        let level = if minimized { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
        let controller = webview.controller();
        // SAFETY: as above.
        let result = unsafe {
            controller
                .SetIsVisible(!minimized)
                .and_then(|()| controller.CoreWebView2()?.cast::<ICoreWebView2_19>()?.SetMemoryUsageTargetLevel(level))
        };
        if let Err(e) = result {
            eprintln!("could not set the WebView2 visibility and memory target (minimized: {minimized}): {e}");
        }
    }
}

#[cfg(not(windows))]
mod webview2 {
    use tauri::webview::PlatformWebview;

    pub fn disable_browser_shortcuts(_webview: &PlatformWebview) {}
    pub fn disable_tracking_prevention(_webview: &PlatformWebview) {}
    pub fn log_process_failures(_webview: &PlatformWebview) {}
    pub fn set_minimized(_webview: &PlatformWebview, _minimized: bool) {}
    pub fn system_menu_on_alt_space(_webview: &PlatformWebview, _hwnd: isize) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaava_supervisor::server::ALLOWED_ORIGINS;

    /// A launch from a notification's click (`--open-session <id>`, as the supervisor starts it)
    /// opens that tab; any other launch opens none.
    #[test]
    fn a_launch_opens_the_tab_its_argument_names_and_nothing_else_does() {
        assert_eq!(OPEN_ARG, kaava_supervisor::notify::toast::OPEN_ARG, "the supervisor starts it with this");
        let args = |a: &[&str]| open_session_arg(a);
        assert_eq!(args(&["kaava-desktop.exe", "--open-session", "3"]), Some(3));
        assert_eq!(args(&["C:\\Kaava\\kaava-desktop.exe", "--open-session", "0"]), Some(0));
        assert_eq!(args(&["kaava-desktop.exe", "--open-session", "4294967295"]), Some(u32::MAX));
        for bad in [
            &["kaava-desktop.exe"][..],
            &["kaava-desktop.exe", "--open-session"],
            &["kaava-desktop.exe", "--open-session", ""],
            &["kaava-desktop.exe", "--open-session", "-1"],
            &["kaava-desktop.exe", "--open-session", "+3"],
            &["kaava-desktop.exe", "--open-session", "3x"],
            &["kaava-desktop.exe", "--open-session", "4294967296"],
            &["kaava-desktop.exe", "--open-session=3"],
            &["kaava-desktop.exe", "3"],
        ] {
            assert_eq!(args(bad), None, "{bad:?}");
        }
        // As the toast's launch argument says it (the supervisor's own round trip).
        let launch = kaava_supervisor::notify::toast::toast_xml("App · S03 Done", 3);
        let id = kaava_supervisor::notify::toast::launch_session(launch.split('"').nth(1).unwrap()).unwrap();
        assert_eq!(args(&["kaava-desktop.exe", OPEN_ARG, &id.to_string()]), Some(3));
    }

    /// The page reads the font's fields where they always were, and the scheme beside them.
    #[test]
    fn terminal_font_replies_the_font_as_before_and_the_scheme_of_the_same_profile() {
        let text = r#"{ "profiles": { "defaults": { "font": { "face": "Fira Code" }, "colorScheme": "One Half Light" }, "list": [] } }"#;
        let v = serde_json::to_value(TerminalSettings::resolve(Some(text), wt_font::Shell::Pwsh)).unwrap();
        assert_eq!((v["face"].as_str(), v["sizePx"].as_f64(), v["lineHeight"].as_f64()), (Some("Fira Code"), Some(16.0), Some(1.0)));
        assert_eq!((v["scheme"]["light"]["name"].as_str(), v["scheme"]["dark"]["theme"]["background"].as_str()), (Some("One Half Light"), Some("#fafafa")));
        assert_eq!(v["scheme"]["profile"].as_str(), Some("defaults"));
        assert_eq!(v["scheme"]["light"]["light"].as_bool(), Some(true));
        assert!(v["scheme"]["dark"]["missing"].is_null());
    }

    #[cfg(windows)]
    #[test]
    fn only_a_null_or_invalid_handle_counts_as_missing() {
        assert!(stdio::is_missing(std::ptr::null_mut()));
        assert!(stdio::is_missing(-1isize as *mut std::ffi::c_void));
        assert!(!stdio::is_missing(0x1234 as *mut std::ffi::c_void));
    }

    #[test]
    fn the_log_is_appended_to_and_started_afresh_once_too_big() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("kaava-desktop-log-test-{}", std::process::id()));
        let path = dir.join("sub").join(DESKTOP_LOG);
        let _ = std::fs::remove_dir_all(&dir);
        open_log(&path).unwrap().write_all(b"one\n").unwrap();
        open_log(&path).unwrap().write_all(b"two\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\ntwo\n", "a run's log replaced the last one's");
        std::fs::write(&path, vec![b'x'; DESKTOP_LOG_LIMIT as usize + 1]).unwrap();
        open_log(&path).unwrap().write_all(b"fresh\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "fresh\n", "an oversized log kept growing");
        std::fs::remove_dir_all(&dir).unwrap();
    }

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
    fn a_bundle_installs_the_vendored_conpty_next_to_the_app() {
        // tauri.bundle.json is merged in by `pnpm tauri build --config src-tauri/tauri.bundle.json`.
        let overlay: serde_json::Value = serde_json::from_str(include_str!("../tauri.bundle.json")).unwrap();
        let resources = overlay["bundle"]["resources"].as_object().expect("a resources map");
        let mut targets: Vec<&str> = resources.values().map(|t| t.as_str().unwrap()).collect();
        targets.sort_unstable();
        assert_eq!(targets, ["OpenConsole.exe", "conpty.dll"], "installed at the root, beside kaava-supervisor.exe");
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        for (src, target) in resources {
            let path = here.join(src);
            assert!(path.is_file(), "{} is not there", path.display());
            assert_eq!(path.file_name().unwrap().to_str(), target.as_str(), "{src}");
        }
    }

    /// Windows Terminal's rule (`GetBlinkInterval`): no blinking when Windows turns it off.
    #[test]
    fn the_cursor_blinks_only_at_a_real_caret_blink_time() {
        assert_eq!(blink_interval(true, 530), Some(530), "the default rate");
        assert_eq!(blink_interval(true, 1), Some(1));
        assert_eq!(blink_interval(true, 10_000), Some(10_000));
        assert_eq!(blink_interval(true, u32::MAX), None, "INFINITE: caret blinking is turned off");
        assert_eq!(blink_interval(true, 10_001), None, "over 10 s counts as off");
        assert_eq!(blink_interval(true, 0), None, "0: GetCaretBlinkTime failed");
        assert_eq!(blink_interval(false, 530), None, "SM_CARETBLINKINGENABLED is 0");
    }

    /// The webview is told once per minimize and once per restore, however many resizes and focus
    /// changes come in between, and not at all before the first minimize.
    #[test]
    fn the_webview_is_told_of_each_minimize_and_restore_once() {
        let mut m = Minimized::default();
        assert_eq!(m.update(false), None, "a resize of a window never minimized");
        assert_eq!(m.update(true), Some(true), "minimized");
        assert_eq!(m.update(true), None, "still minimized");
        assert_eq!(m.update(false), Some(false), "restored");
        assert_eq!(m.update(false), None, "a resize after the restore");
        assert_eq!(m.update(true), Some(true), "minimized again");
    }

    #[test]
    fn only_the_main_window_closing_and_the_app_exiting_are_exits() {
        assert_eq!(exit_of(&RunEvent::Exit), Some(Exit::Exit));
        assert_eq!(exit_of(&RunEvent::Ready), None);
        assert_eq!(exit_of(&RunEvent::Resumed), None);
        assert_eq!(exit_of(&RunEvent::MainEventsCleared), None);
    }

    /// Kaava draws its own title bar (DESIGN §2, plan Task 11): the main window has no native frame,
    /// and its page may move, minimize, maximize and close the window and know whether it is
    /// maximized, and nothing else of the window or its events.
    #[test]
    fn the_main_window_is_frameless_and_its_page_holds_only_the_caption_permissions() {
        let (_, window) = config();
        assert!(!window.decorations, "the main window is undecorated");
        assert!(window.resizable && window.maximizable && window.minimizable, "Snap, Win+Z and the resize borders need all three");
        let capability: serde_json::Value = serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let mut core: Vec<&str> = capability["permissions"].as_array().unwrap().iter().filter_map(|p| p.as_str()).filter(|p| p.starts_with("core:")).collect();
        core.sort_unstable();
        assert_eq!(
            core,
            [
                "core:event:allow-listen",
                "core:event:allow-unlisten",
                "core:window:allow-close",
                "core:window:allow-internal-toggle-maximize",
                "core:window:allow-is-maximized",
                "core:window:allow-minimize",
                "core:window:allow-start-dragging",
                "core:window:allow-toggle-maximize",
            ]
        );
    }

    /// The system menu a right-click on the title bar shows has the items of the window's state
    /// enabled, as Windows Terminal sets them: maximized, Restore and not Move, Size or Maximize.
    #[test]
    fn the_system_menu_enables_the_items_of_the_window_s_state() {
        let enabled = |maximized: bool| -> Vec<u32> { system_menu_items(maximized).iter().filter(|(_, on)| *on).map(|(item, _)| *item).collect() };
        assert_eq!(enabled(true), [SC_RESTORE, SC_MINIMIZE, SC_CLOSE]);
        assert_eq!(enabled(false), [SC_MOVE, SC_SIZE, SC_MINIMIZE, SC_MAXIMIZE, SC_CLOSE]);
        // Windows' own command numbers: a wrong one would send the window a command it ignores.
        assert_eq!([SC_SIZE, SC_MOVE, SC_MINIMIZE, SC_MAXIMIZE, SC_CLOSE, SC_RESTORE], [0xF000, 0xF010, 0xF020, 0xF030, 0xF060, 0xF120]);
        assert_eq!(system_menu_items(false).len(), 6, "every item is set, none left as it was");
    }

    /// The page may ask for the system menu (a right-click on the title bar), and for nothing else
    /// of the app's own than it could before.
    #[test]
    fn the_page_may_ask_for_the_system_menu() {
        let capability: serde_json::Value = serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let mut own: Vec<&str> = capability["permissions"].as_array().unwrap().iter().filter_map(|p| p.as_str()).filter(|p| p.starts_with("allow-")).collect();
        own.sort_unstable();
        assert_eq!(own, ["allow-bring-to-front", "allow-caret-blink", "allow-end-session-flushed", "allow-ensure-supervisor", "allow-find-supervisor", "allow-launch-info", "allow-pick-folder", "allow-place-window", "allow-system-menu", "allow-terminal-font"]);
    }

    /// The notification plugin is gone (the supervisor shows Windows notifications, the review cards
    /// plan's Task 9, "Decided 2026-11-28"): no permission of it is left for the page.
    #[test]
    fn the_page_has_no_notification_plugin_permission() {
        let capability: serde_json::Value = serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let plugin: Vec<&str> = capability["permissions"].as_array().unwrap().iter().filter_map(|p| p.as_str()).filter(|p| p.starts_with("notification:")).collect();
        assert!(plugin.is_empty(), "{plugin:?}");
        assert!(!include_str!("../Cargo.toml").contains("tauri-plugin-notification"));
    }

    /// Alt+Space opens the window's system menu, as in Windows Terminal (its `openSystemMenu`):
    /// WebView2 reports it as a system key down, so the page (and the PTY) never sees it. AltGr
    /// chords are not system keys, and Ctrl+Alt+Space, Alt with another key, or a key-up are not it.
    #[test]
    fn only_alt_space_down_opens_the_system_menu() {
        const SYSTEM_KEY_DOWN: i32 = 2;
        assert!(opens_system_menu(SYSTEM_KEY_DOWN, 0x20, false));
        assert!(!opens_system_menu(SYSTEM_KEY_DOWN, 0x20, true), "Ctrl+Alt+Space reaches the PTY");
        assert!(!opens_system_menu(SYSTEM_KEY_DOWN, 0x41, false), "Alt+A reaches the PTY");
        assert!(!opens_system_menu(0, 0x20, false), "a plain Space");
        assert!(!opens_system_menu(1, 0x20, false), "a key up");
        assert!(!opens_system_menu(3, 0x20, false), "a system key up");
    }

    /// The harness's launch (`KAAVA_HARNESS_WINDOW=<x>,<y>`): only two finite numbers, and only for
    /// the harness's own identifier; without it (the user's launch) nothing changes.
    #[test]
    fn the_harness_window_is_read_only_from_two_numbers_and_only_for_the_harness_identifier() {
        const SCRATCH: &str = "ai.kaava.desktop.perftest";
        assert_eq!(SCRATCH, HARNESS_IDENTIFIER);
        assert_eq!(harness_at(Some("5520,-8"), SCRATCH), Some((5520.0, -8.0)));
        assert_eq!(harness_at(Some(" 5520 , 0 "), SCRATCH), Some((5520.0, 0.0)));
        for other in ["ai.kaava.desktop", "ai.kaava.desktop.g7test", "ai.kaava.desktop.perftest2", "ai.kaava.desktop.perftes", "AI.KAAVA.DESKTOP.PERFTEST", ""] {
            assert_eq!(harness_at(Some("5520,0"), other), None, "{other:?} ignores it");
        }
        let (config, _) = config();
        assert_eq!(harness_at(Some("5520,0"), &config.identifier), None, "the user's own Kaava (tauri.conf.json) ignores it");
        for bad in ["", "1", "1,2,3", "x,1", "1,", "NaN,0", "inf,0", "0,-inf"] {
            assert_eq!(harness_at(Some(bad), SCRATCH), None, "{bad:?}");
        }
        assert_eq!(harness_at(None, SCRATCH), None, "not launched by the harness");
    }

    /// Under the harness the window is built already shown without being activated (tao shows a
    /// window built visible and unfocused with SW_SHOWNOACTIVATE), unfocusable (tao then keeps
    /// WS_EX_NOACTIVATE through every later style change), off the taskbar and at the harness's
    /// place past every monitor; nothing else of the window changes.
    #[test]
    fn the_harness_window_is_shown_without_activation_off_every_monitor() {
        let (_, normal) = config();
        let mut w = normal.clone();
        w.visible = false; // as open_main_window builds it
        harness_window(&mut w);
        // Its place is set apart (corner_past_monitors), from the monitors there are.
        assert_eq!((w.visible, w.focus, w.focusable, w.skip_taskbar, w.x, w.y), (true, false, false, true, normal.x, normal.y));
        assert!(normal.focus && normal.focusable && !normal.skip_taskbar, "the user's launch: focused, focusable, on the taskbar");
        let mut rest = w.clone();
        (rest.visible, rest.focus, rest.focusable, rest.skip_taskbar) = (normal.visible, normal.focus, normal.focusable, normal.skip_taskbar);
        assert_eq!(rest, normal, "only those fields change");
    }

    /// The harness's window is built at the bottom-right corner of the monitor that reaches
    /// furthest right, in that monitor's logical units: tao keeps a position only if it is on a
    /// monitor (its edges included), and from that corner the window lies past every monitor.
    #[test]
    fn the_harness_window_is_built_at_the_corner_past_every_monitor() {
        // One 3440x1440 monitor at 125 %: its corner, in logical units.
        assert_eq!(corner_past_monitors(&[(0, 0, 3440, 1440, 1.25)]), Some((2752.0, 1152.0)));
        // Two side by side: the right one's corner, at its own scale.
        assert_eq!(corner_past_monitors(&[(0, 0, 1920, 1080, 1.0), (1920, -200, 2560, 1440, 2.0)]), Some((2240.0, 620.0)));
        // Right edges equal (one above the other): the lower one's corner.
        assert_eq!(corner_past_monitors(&[(0, 1080, 1920, 1080, 1.0), (0, 0, 1920, 1080, 1.0)]), Some((1920.0, 2160.0)));
        assert_eq!(corner_past_monitors(&[]), None);
    }

    #[test]
    fn the_webview_gets_only_the_port_and_token() {
        let ep = Endpoint { port: 52311, token: "t0k".into(), pid: 4242, started: 134_083_756_123_456_789 };
        let json = serde_json::to_value(Connection::from(ep)).unwrap();
        assert_eq!(json, serde_json::json!({ "port": 52311, "token": "t0k" }));
    }
}
