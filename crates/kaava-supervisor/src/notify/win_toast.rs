//! Windows' side of [`super::toast`]: the WinRT toast (`windows` 0.62's `ToastNotificationManager`,
//! as the 2026-11-28 probe measured it), the foreground window's process, the process at the other
//! end of a loopback connection, and starting the desktop. Nothing here runs until a toast is due
//! or clicked.

use std::{
    any::Any,
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
};

use kaava_ipc::SessionId;
use windows::{
    Data::Xml::Dom::XmlDocument,
    Foundation::TypedEventHandler,
    UI::Notifications::{ToastActivatedEventArgs, ToastDismissedEventArgs, ToastFailedEventArgs, ToastNotification, ToastNotificationManager, ToastNotifier},
    core::{HSTRING, IInspectable, Interface},
};

pub use super::shortcut::{DESKTOP_EXE, desktop_exe};
use super::toast::{Notifier, OPEN_ARG, Os, ToastEvent};

/// Windows itself.
pub struct WinOs {
    /// The desktop exe started by a click while none is connected.
    pub desktop: Option<PathBuf>,
}

struct WinNotifier(ToastNotifier);

impl Notifier for WinNotifier {
    fn show(&self, xml: &str, events: Box<dyn Fn(ToastEvent) + Send + Sync>) -> Result<Box<dyn Any + Send>, String> {
        let events: Arc<dyn Fn(ToastEvent) + Send + Sync> = Arc::from(events);
        let toast = (|| -> windows::core::Result<ToastNotification> {
            let doc = XmlDocument::new()?;
            doc.LoadXml(&HSTRING::from(xml))?;
            let toast = ToastNotification::CreateToastNotification(&doc)?;
            let ev = Arc::clone(&events);
            toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, args| {
                let launch = args.as_ref().and_then(|a| a.cast::<ToastActivatedEventArgs>().ok()).and_then(|a| a.Arguments().ok()).map(|h| h.to_string()).unwrap_or_default();
                ev(ToastEvent::Activated(launch));
                Ok(())
            }))?;
            let ev = Arc::clone(&events);
            toast.Dismissed(&TypedEventHandler::<ToastNotification, ToastDismissedEventArgs>::new(move |_, _| {
                ev(ToastEvent::Dismissed);
                Ok(())
            }))?;
            let ev = Arc::clone(&events);
            toast.Failed(&TypedEventHandler::<ToastNotification, ToastFailedEventArgs>::new(move |_, args| {
                let code = args.as_ref().and_then(|a| a.ErrorCode().ok()).map(|e| format!("{e:?}")).unwrap_or_default();
                ev(ToastEvent::Failed(code));
                Ok(())
            }))?;
            self.0.Show(&toast)?;
            Ok(toast)
        })()
        .map_err(|e| e.to_string())?;
        Ok(Box::new(toast))
    }
}

impl Os for WinOs {
    fn foreground_pid(&self) -> Option<u32> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
        // SAFETY: reads which window is in front and its process; no handle is kept.
        unsafe {
            let w = GetForegroundWindow();
            if w.is_null() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(w, &mut pid);
            (pid != 0).then_some(pid)
        }
    }

    fn peer_pid(&self, peer: SocketAddr, local: SocketAddr) -> Option<u32> {
        tcp_owner(peer, local)
    }

    fn notifier(&self, app_id: &str) -> Result<Arc<dyn Notifier>, String> {
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id)).map(|n| Arc::new(WinNotifier(n)) as Arc<dyn Notifier>).map_err(|e| e.to_string())
    }

    fn allow_foreground(&self, pid: u32) {
        // SAFETY: a plain call; it only passes on the foreground right this process holds, if any.
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid) };
    }

    fn start_desktop(&self, session: SessionId) -> Result<(), String> {
        let exe = self.desktop.as_ref().filter(|p| p.is_file()).ok_or("no kaava-desktop.exe beside the supervisor")?;
        std::process::Command::new(exe).arg(OPEN_ARG).arg(session.to_string()).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().map(drop).map_err(|e| e.to_string())
    }
}

/// The process that owns the TCP connection from `peer` to our `local` (IPv4 loopback): its row in
/// the system's connection table.
pub(crate) fn tcp_owner(peer: SocketAddr, local: SocketAddr) -> Option<u32> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS};
    const AF_INET: u32 = 2;
    let (SocketAddr::V4(peer), SocketAddr::V4(local)) = (peer, local) else { return None };
    let mut size = 0u32;
    let mut buf: Vec<u64> = Vec::new();
    for _ in 0..4 {
        // SAFETY: the table is written into `buf`, `size` bytes long; a too-small buffer only sets `size`.
        let rc = unsafe { GetExtendedTcpTable(buf.as_mut_ptr().cast(), &mut size, 0, AF_INET, TCP_TABLE_OWNER_PID_CONNECTIONS, 0) };
        if rc == 0 {
            // SAFETY: the call filled `buf` with a MIB_TCPTABLE_OWNER_PID of `dwNumEntries` rows.
            let rows = unsafe {
                let t = &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID);
                std::slice::from_raw_parts(t.table.as_ptr(), t.dwNumEntries as usize)
            };
            let port = |p: u32| u16::from_be(p as u16);
            let addr = |a: u32| std::net::Ipv4Addr::from(u32::from_be(a));
            let row: Option<&MIB_TCPROW_OWNER_PID> = rows.iter().find(|r| port(r.dwLocalPort) == peer.port() && addr(r.dwLocalAddr) == *peer.ip() && port(r.dwRemotePort) == local.port() && addr(r.dwRemoteAddr) == *local.ip());
            return row.map(|r| r.dwOwningPid).filter(|p| *p != 0);
        }
        // ERROR_INSUFFICIENT_BUFFER: again, at the size asked for (the table may grow between calls).
        if rc != 122 {
            return None;
        }
        buf = vec![0u64; (size as usize).div_ceil(8) + 64];
        size = (buf.len() * 8) as u32;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The process at the other end of a loopback connection this test makes is this process.
    #[test]
    fn a_loopback_connections_other_end_is_found_by_its_ports() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, peer) = listener.accept().unwrap();
        let local = server.local_addr().unwrap();
        assert_eq!(peer, client.local_addr().unwrap());
        assert_eq!(tcp_owner(peer, local), Some(std::process::id()));
        // Ends no connection has: no process.
        assert_eq!(tcp_owner(SocketAddr::from(([127, 0, 0, 1], 1)), local), None);
        drop((client, server));
    }

    #[test]
    fn the_desktop_is_looked_for_beside_the_supervisor() {
        let exe = desktop_exe().unwrap();
        assert_eq!(exe.file_name().unwrap(), DESKTOP_EXE);
        assert_eq!(exe.parent(), std::env::current_exe().unwrap().parent());
        // Not there (a test binary's folder): a click says so rather than starting anything.
        let os = WinOs { desktop: Some(std::env::temp_dir().join("no-such-kaava-desktop.exe")) };
        assert!(os.start_desktop(1).is_err());
        assert!(WinOs { desktop: None }.start_desktop(1).is_err());
    }
}
