//! PROTOTYPE, not product code: the measuring probe for the review cards plan's Task 9 crate
//! question ("Measured 2026-11-28" in docs/plans/2026-11-27-review-cards-timeline.md). A Windows
//! toast shown by a windowless process (as the supervisor is), two ways:
//!
//! - `--features proto-toast-winrt`: option B, the `windows` crate's WinRT
//!   `ToastNotificationManager` directly (`b` below);
//! - `--features proto-toast-crate`: option A's own toast crate, `tauri-winrt-notification`, which
//!   `tauri-plugin-notification` shows its toasts through (the plugin itself needs a Tauri app, so
//!   it can't live in the supervisor);
//! - neither: the baseline for the size delta (the same probe, no toast code).
//!
//! Modes (`cargo run -p kaava-supervisor --example toast_probe --features ... -- <mode>`):
//! - `idle [seconds]`: threads and per-thread CPU cycles before and after making the toast notifier (B: the
//!   notifier and its `Setting`), then over the given seconds (10) with nothing pending. Shows nothing.
//! - `setting`: what Windows says it would do with a toast for a few app ids. Shows nothing.
//! - `show <app id>`: one toast, "Kaava test notification", then its events for 12 s and the
//!   threads before and after. Never takes the foreground (a toast doesn't; nothing here makes a
//!   window or activates one).
//!
//! Not wired into the supervisor: the user picks the crate first.

#![allow(clippy::print_stdout)]

use std::{collections::HashMap, time::Duration};

/// Windows PowerShell's AppUserModelID: the id an unpackaged program borrows to get a toast shown
/// (what `tauri-plugin-notification` does when run from `target\debug` or `target\release`).
#[cfg_attr(not(any(feature = "proto-toast-winrt", feature = "proto-toast-crate")), allow(dead_code))]
const POWERSHELL: &str = "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe";
/// The desktop's Tauri identifier (tauri.conf.json): the id an installed Kaava would use.
#[cfg_attr(not(feature = "proto-toast-winrt"), allow(dead_code))]
const KAAVA: &str = "ai.kaava.desktop";
/// An id with no Start-menu shortcut and no registration.
const UNREGISTERED: &str = "Kaava.Prototype.Unregistered";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("idle") => idle(args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10)),
        Some("setting") => setting(),
        Some("show") => show(args.get(1).map(String::as_str).unwrap_or(UNREGISTERED)),
        _ => println!("modes: idle | setting | show <app id>"),
    }
}

// ------------------------------------------------------------------ measuring

/// This process's threads and each one's CPU cycles so far.
#[cfg(windows)]
fn threads() -> HashMap<u32, u64> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        System::{
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next},
            Threading::{OpenThread, THREAD_QUERY_LIMITED_INFORMATION},
            WindowsProgramming::QueryThreadCycleTime,
        },
    };
    let me = std::process::id();
    let mut out = HashMap::new();
    // SAFETY: plain Win32 calls on handles this function opens and closes itself.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        assert_ne!(snap, INVALID_HANDLE_VALUE, "thread snapshot failed");
        let mut e = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut more = Thread32First(snap, &mut e) != 0;
        while more {
            if e.th32OwnerProcessID == me {
                let h = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, e.th32ThreadID);
                let mut cycles = 0u64;
                if !h.is_null() {
                    QueryThreadCycleTime(h, &mut cycles);
                    CloseHandle(h);
                }
                out.insert(e.th32ThreadID, cycles);
            }
            more = Thread32Next(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    out
}

#[cfg(not(windows))]
fn threads() -> HashMap<u32, u64> {
    HashMap::new()
}

/// Threads that ran (cycles grew) between two looks, and the ones that are new.
fn report(label: &str, before: &HashMap<u32, u64>, after: &HashMap<u32, u64>) {
    let new = after.keys().filter(|t| !before.contains_key(t)).count();
    let gone = before.keys().filter(|t| !after.contains_key(t)).count();
    let ran = after.iter().filter(|(t, c)| before.get(t).is_some_and(|b| *c > b)).count();
    println!("{label}: threads {} -> {} (+{new} new, -{gone} gone); {ran} existing threads ran", before.len(), after.len());
}

/// The idle look: the probe's own thread is the one asking, so it is left out of "ran".
fn idle_window(label: &str, secs: u64) {
    let me = current_thread();
    let a = threads();
    std::thread::sleep(Duration::from_secs(secs));
    let mut b = threads();
    let mut a2 = a.clone();
    a2.remove(&me);
    b.remove(&me);
    report(label, &a2, &b);
}

#[cfg(windows)]
fn current_thread() -> u32 {
    // SAFETY: no arguments, no failure.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

#[cfg(not(windows))]
fn current_thread() -> u32 {
    0
}

// ------------------------------------------------------------------ modes

fn idle(secs: u64) {
    let t0 = threads();
    println!("start: {} threads", t0.len());
    #[cfg(all(windows, feature = "proto-toast-winrt"))]
    {
        let notifier = b::notifier(POWERSHELL).expect("notifier");
        println!("B notifier made; setting {:?}", b::setting(&notifier));
        report("after the notifier", &t0, &threads());
        idle_window(&format!("{secs} s idle, notifier held, nothing pending"), secs);
        drop(notifier);
        idle_window(&format!("{secs} s idle, notifier dropped"), secs);
    }
    #[cfg(all(windows, feature = "proto-toast-crate"))]
    {
        // The crate makes nothing until `show`: building a toast is plain data.
        let toast = tauri_winrt_notification::Toast::new(POWERSHELL).title("Kaava").text1("Kaava test notification");
        report("after building a crate toast (not shown)", &t0, &threads());
        idle_window(&format!("{secs} s idle, crate toast built, nothing pending"), secs);
        drop(toast);
    }
    #[cfg(not(any(feature = "proto-toast-winrt", feature = "proto-toast-crate")))]
    idle_window(&format!("{secs} s idle, no toast code (baseline)"), secs);
}

fn setting() {
    #[cfg(all(windows, feature = "proto-toast-winrt"))]
    for id in [UNREGISTERED, KAAVA, POWERSHELL] {
        let s = b::notifier(id).map(|n| b::setting(&n));
        println!("{id}: {s:?}");
    }
    #[cfg(not(all(windows, feature = "proto-toast-winrt")))]
    println!("setting needs --features proto-toast-winrt");
}

fn show(id: &str) {
    let me = current_thread();
    let mut t0 = threads();
    t0.remove(&me);
    #[cfg(all(windows, feature = "proto-toast-winrt"))]
    {
        let (tx, rx) = std::sync::mpsc::channel();
        let shown = b::show(id, "Kaava", "Kaava test notification", "proto-1", tx);
        println!("B show({id}): {shown:?}");
        let mut t1 = threads();
        t1.remove(&me);
        report("right after show", &t0, &t1);
        let end = std::time::Instant::now() + Duration::from_secs(12);
        while let Some(left) = end.checked_duration_since(std::time::Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(ev) => println!("event: {ev:?}"),
                Err(_) => break,
            }
        }
        drop(shown);
        // Whether Windows let go of the handlers once our reference went: a waiter like the
        // plugin's (one thread per toast, blocked on its events) ends only if it did.
        let released = matches!(rx.recv_timeout(Duration::from_secs(2)), Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
        println!("handlers released after drop: {released}");
        let mut t2 = threads();
        t2.remove(&me);
        report("12 s after show, toast dropped", &t0, &t2);
    }
    #[cfg(all(windows, feature = "proto-toast-crate"))]
    {
        let r = tauri_winrt_notification::Toast::new(id)
            .title("Kaava")
            .text1("Kaava test notification")
            .on_activated(|a| {
                println!("event: activated {a:?}");
                Ok(())
            })
            .on_dismissed(|r| {
                println!("event: dismissed {r:?}");
                Ok(())
            })
            .show();
        println!("crate show({id}): {r:?}");
        std::thread::sleep(Duration::from_secs(12));
        let mut t2 = threads();
        t2.remove(&me);
        report("12 s after show", &t0, &t2);
    }
    #[cfg(not(any(feature = "proto-toast-winrt", feature = "proto-toast-crate")))]
    {
        let _ = (id, t0);
        println!("show needs a proto-toast-* feature");
    }
}

// ------------------------------------------------------------------ option B

#[cfg(all(windows, feature = "proto-toast-winrt"))]
mod b {
    use std::sync::mpsc::Sender;

    use windows::{
        Data::Xml::Dom::XmlDocument,
        Foundation::TypedEventHandler,
        UI::Notifications::{ToastActivatedEventArgs, ToastDismissedEventArgs, ToastFailedEventArgs, ToastNotification, ToastNotificationManager, ToastNotifier},
        core::{HSTRING, IInspectable, Interface},
    };

    /// What came back from a shown toast (printed with `Debug`).
    #[derive(Debug)]
    #[allow(dead_code)]
    pub enum Event {
        /// A click; the toast's `launch` argument says which card ("kaava-card:<tag>").
        Activated(String),
        Dismissed(i32),
        Failed(String),
    }

    pub fn notifier(app_id: &str) -> windows::core::Result<ToastNotifier> {
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id))
    }

    /// `NotificationSetting`: 0 Enabled, 1 DisabledForApplication, 2 DisabledForUser,
    /// 3 DisabledByGroupPolicy, 4 DisabledByManifest. An error for an id Windows can't place.
    pub fn setting(n: &ToastNotifier) -> windows::core::Result<i32> {
        n.Setting().map(|s| s.0)
    }

    /// The words go in as text nodes: escaped, so a project's name can't add markup.
    fn escape(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
    }

    /// Shows one toast. `tag` is the card it opens (the session id in a real build). The returned
    /// toast keeps its handlers alive; dropping it drops them.
    pub fn show(app_id: &str, title: &str, body: &str, tag: &str, events: Sender<Event>) -> windows::core::Result<ToastNotification> {
        let xml = format!(
            "<toast launch=\"kaava-card:{}\"><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
            escape(tag),
            escape(title),
            escape(body)
        );
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        let tx = events.clone();
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, args| {
            let launch = args.as_ref().and_then(|a| a.cast::<ToastActivatedEventArgs>().ok()).and_then(|a| a.Arguments().ok()).map(|h| h.to_string()).unwrap_or_default();
            let _ = tx.send(Event::Activated(launch));
            Ok(())
        }))?;
        let tx = events.clone();
        toast.Dismissed(&TypedEventHandler::<ToastNotification, ToastDismissedEventArgs>::new(move |_, args| {
            let reason = args.as_ref().and_then(|a| a.Reason().ok()).map(|r| r.0).unwrap_or(-1);
            let _ = tx.send(Event::Dismissed(reason));
            Ok(())
        }))?;
        toast.Failed(&TypedEventHandler::<ToastNotification, ToastFailedEventArgs>::new(move |_, args| {
            let code = args.as_ref().and_then(|a| a.ErrorCode().ok()).map(|e| format!("{e:?}")).unwrap_or_default();
            let _ = events.send(Event::Failed(code));
            Ok(())
        }))?;
        notifier(app_id)?.Show(&toast)?;
        Ok(toast)
    }
}
