//! Who is at the other end of a connection (the security review, 2026-12-29, item 15).
//!
//! The endpoint file's token is readable by every process of this user, a sandboxed one too: Windows
//! sandboxes hold back an agent's *writes* with a restricted token or a low integrity level, and leave
//! it reading. With the token, such a process could type into any tab, and so leave its sandbox. So a
//! connection that said the right token is still refused when its process runs with less than this one
//! does. A process with the user's full rights is not held back by this, nor could it be: it can do
//! all that this one can.

use std::net::SocketAddr;

/// What holds a process back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// Its token has restricting SIDs (`CreateRestrictedToken`).
    pub restricted: bool,
    /// It runs in an app container.
    pub contained: bool,
    /// Its integrity level's RID (medium: 0x2000).
    pub integrity: u32,
}

impl Held {
    /// Whether a process held so has less than one held as `us`.
    pub fn less_than(&self, us: &Held) -> bool {
        (self.restricted && !us.restricted) || (self.contained && !us.contained) || self.integrity < us.integrity.min(MEDIUM)
    }
}

/// `SECURITY_MANDATORY_MEDIUM_RID`: what a program of the user's has. An elevated supervisor (high)
/// still serves the user's ordinary window.
const MEDIUM: u32 = 0x2000;

/// Whether the process that owns the connection from `peer` to our `local` is held back more than we
/// are. `false` when it can't be told: the token has been checked, and the user's own window must not
/// be shut out by a table that could not be read.
pub fn held_back(peer: SocketAddr, local: SocketAddr) -> bool {
    let (Some(pid), Some(us)) = (crate::notify::win_toast::tcp_owner(peer, local), held(std::process::id())) else { return false };
    held(pid).is_some_and(|them| them.less_than(&us))
}

/// How process `pid` is held back; `None` when it can't be told.
pub fn held(pid: u32) -> Option<Held> {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{GetSidSubAuthority, GetSidSubAuthorityCount, TOKEN_GROUPS, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel, TokenIsAppContainer, TokenRestrictedSids};
    use windows_sys::Win32::System::Threading::{OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};
    struct Owned(HANDLE);
    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: a handle this struct alone owns.
            unsafe { CloseHandle(self.0) };
        }
    }
    // SAFETY: plain calls; each handle is owned and closed once.
    let token = unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if p.is_null() {
            return None;
        }
        let p = Owned(p);
        let mut t: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(p.0, TOKEN_QUERY, &mut t) == 0 {
            return None;
        }
        Owned(t)
    };
    let groups = info(token.0, TokenRestrictedSids)?;
    let label = info(token.0, TokenIntegrityLevel)?;
    let contained = info(token.0, TokenIsAppContainer)?;
    // SAFETY: each buffer is 8-byte aligned and holds the structure its class names, as the call wrote it;
    // the label's SID points into `label`.
    unsafe {
        let sid = (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        let last = (*GetSidSubAuthorityCount(sid)).checked_sub(1)?;
        Some(Held { restricted: (*groups.as_ptr().cast::<TOKEN_GROUPS>()).GroupCount > 0, contained: contained[0] as u32 != 0, integrity: *GetSidSubAuthority(sid, last.into()) })
    }
}

/// What the token says of `class`, in an aligned buffer.
fn info(token: windows_sys::Win32::Foundation::HANDLE, class: windows_sys::Win32::Security::TOKEN_INFORMATION_CLASS) -> Option<Vec<u64>> {
    use windows_sys::Win32::Security::GetTokenInformation;
    let mut size = 0u32;
    // SAFETY: asks for the size only.
    unsafe { GetTokenInformation(token, class, std::ptr::null_mut(), 0, &mut size) };
    let mut buf = vec![0u64; (size as usize).div_ceil(8).max(1)];
    // SAFETY: `buf` is at least `size` bytes.
    let ok = unsafe { GetTokenInformation(token, class, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut size) };
    (ok != 0).then_some(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn less_is_any_hold_we_do_not_have_and_an_elevated_supervisor_serves_the_users_window() {
        let us = Held { restricted: false, contained: false, integrity: MEDIUM };
        assert!(!us.less_than(&us));
        assert!(Held { restricted: true, ..us }.less_than(&us));
        assert!(Held { contained: true, ..us }.less_than(&us));
        assert!(Held { integrity: 0x1000, ..us }.less_than(&us));
        assert!(!Held { integrity: 0x3000, ..us }.less_than(&us));
        assert!(!us.less_than(&Held { integrity: 0x3000, ..us }), "our window, an elevated supervisor");
        // Started in a sandbox ourselves: our window is in it too.
        let boxed = Held { restricted: true, contained: false, integrity: 0x1000 };
        assert!(!boxed.less_than(&boxed));
    }
}
