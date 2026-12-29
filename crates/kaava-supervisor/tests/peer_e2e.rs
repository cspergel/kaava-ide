//! A process held back by Windows (a sandbox's restricted token) is refused, the right token or not
//! (src/peer.rs). The process is this test's own exe, run again as [`the_other_end`].
#![cfg(windows)]
mod common;

use std::sync::Arc;

use kaava_ipc::{ClientMsg, ServerMsg};
use kaava_supervisor::{server::serve_with, session::SessionManager};
use tokio::{net::TcpListener, sync::Notify};
use tokio_tungstenite::tungstenite::{self, Message};

const TOKEN: &str = "secret";
const PORT: &str = "PEER_TEST_PORT";

/// Not a test of its own: what the child does. It passes when it is let in.
#[test]
#[ignore = "run by the test below, as a child"]
fn the_other_end() {
    let port: u16 = std::env::var(PORT).unwrap().parse().unwrap();
    let stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let (mut ws, _) = tungstenite::client::client(format!("ws://127.0.0.1:{port}/"), stream).unwrap();
    ws.send(Message::text(serde_json::to_string(&ClientMsg::Hello { token: TOKEN.into(), role: None }).unwrap())).unwrap();
    let Message::Text(t) = ws.read().unwrap() else { std::process::exit(9) };
    std::process::exit(match serde_json::from_str::<ServerMsg>(t.as_str()).unwrap() {
        ServerMsg::Welcome { .. } => 0,
        ServerMsg::Error { message } if message == "unauthorized" => 5,
        _ => 9,
    });
}

/// Runs the child, with a restricted token if `held`; its exit code and pid's hold.
fn child(held: bool) -> (u32, kaava_supervisor::peer::Held) {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{CreateRestrictedToken, CreateWellKnownSid, GetTokenInformation, SID_AND_ATTRIBUTES, TOKEN_ALL_ACCESS, TOKEN_GROUPS, TOKEN_USER, TokenLogonSid, TokenUser, WRITE_RESTRICTED, WinWorldSid};
    use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED, CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, PROCESS_INFORMATION, ResumeThread, STARTUPINFOW, WaitForSingleObject};
    let exe = std::env::current_exe().unwrap();
    let mut line: Vec<u16> = format!("\"{}\" --exact the_other_end --ignored\0", exe.display()).encode_utf16().collect();
    // SAFETY: plain calls over live buffers; every handle is closed once.
    unsafe {
        let mut own: HANDLE = std::ptr::null_mut();
        assert_ne!(OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut own), 0);
        let mut sid = [0u64; 9];
        let mut n = size_of_val(&sid) as u32;
        assert_ne!(CreateWellKnownSid(WinWorldSid, std::ptr::null_mut(), sid.as_mut_ptr().cast(), &mut n), 0);
        // Everyone, this logon (its desktop) and the user (what the child itself makes): without them the
        // child does not start. A real sandbox gives the last by other means; the token is as restricted.
        let mut logon = [0u64; 32];
        assert_ne!(GetTokenInformation(own, TokenLogonSid, logon.as_mut_ptr().cast(), size_of_val(&logon) as u32, &mut n), 0);
        let logon = (*logon.as_ptr().cast::<TOKEN_GROUPS>()).Groups[0].Sid;
        let mut user = [0u64; 16];
        assert_ne!(GetTokenInformation(own, TokenUser, user.as_mut_ptr().cast(), size_of_val(&user) as u32, &mut n), 0);
        let user = (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        let allowed = [sid.as_mut_ptr().cast(), logon, user].map(|s| SID_AND_ATTRIBUTES { Sid: s, Attributes: 0 });
        let mut token: HANDLE = own;
        if held {
            assert_ne!(CreateRestrictedToken(own, WRITE_RESTRICTED, 0, std::ptr::null(), 0, std::ptr::null(), 3, allowed.as_ptr(), &mut token), 0);
        }
        let si = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..std::mem::zeroed() };
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        assert_ne!(CreateProcessAsUserW(token, std::ptr::null(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, CREATE_NO_WINDOW | CREATE_SUSPENDED, std::ptr::null(), std::ptr::null(), &si, &mut pi), 0, "{}", std::io::Error::last_os_error());
        let hold = kaava_supervisor::peer::held(pi.dwProcessId).expect("a child's token can be read");
        ResumeThread(pi.hThread);
        assert_eq!(WaitForSingleObject(pi.hProcess, 30_000), 0, "the child ends");
        let mut code = 0;
        GetExitCodeProcess(pi.hProcess, &mut code);
        for h in [pi.hThread, pi.hProcess, own] {
            CloseHandle(h);
        }
        if held {
            CloseHandle(token);
        }
        (code, hold)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_process_a_sandbox_holds_back_is_refused_with_the_right_token() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let manager = Arc::new(SessionManager::new(1 << 16));
    let task = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), Default::default()));
    // SAFETY: set before any child starts; nothing else in this test's process reads it.
    unsafe { std::env::set_var(PORT, port.to_string()) };
    let (code, hold) = tokio::task::spawn_blocking(|| child(false)).await.unwrap();
    assert!(!hold.restricted);
    assert_eq!(code, 0, "an ordinary process of the user's is let in");
    let (code, hold) = tokio::task::spawn_blocking(|| child(true)).await.unwrap();
    assert!(hold.restricted);
    assert_eq!(code, 5, "one held back is not");
    task.abort();
}
