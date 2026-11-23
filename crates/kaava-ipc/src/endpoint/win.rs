//! Windows parts of the endpoint file: a file only its user can read, and process identity.

use std::{
    ffi::OsStr,
    fs::File,
    io,
    os::windows::{ffi::OsStrExt, io::FromRawHandle},
    path::Path,
    ptr,
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, FILETIME, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree, WAIT_TIMEOUT},
    Security::{
        Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    Storage::FileSystem::{CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_WRITE},
    System::Threading::{
        GetCurrentProcess, GetProcessTimes, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        WaitForSingleObject,
    },
};

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

/// Frees a buffer the system allocated with LocalAlloc.
struct Local(HLOCAL);
impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: the pointer came from an API documented to return LocalAlloc'd memory.
        unsafe { LocalFree(self.0) };
    }
}

/// The current user's SID as a string (`S-1-5-21-…`).
pub fn current_user_sid() -> io::Result<String> {
    // SAFETY: plain Win32 calls; every buffer outlives the call that fills it, and each handle or
    // system allocation is released before returning.
    unsafe {
        let mut token: HANDLE = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut len = 0;
        GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut len); // fails by design: sizes the buffer
        let mut buf = vec![0usize; (len as usize).div_ceil(size_of::<usize>())]; // usize: aligned for TOKEN_USER
        let ok = GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), len, &mut len);
        let err = io::Error::last_os_error();
        CloseHandle(token);
        if ok == 0 {
            return Err(err);
        }
        let user = &*buf.as_ptr().cast::<TOKEN_USER>();
        let mut s = ptr::null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut s) == 0 {
            return Err(io::Error::last_os_error());
        }
        let _free = Local(s.cast());
        let n = (0..).take_while(|&i| *s.add(i) != 0).count();
        Ok(String::from_utf16_lossy(std::slice::from_raw_parts(s, n)))
    }
}

/// Creates `path`, which must not exist yet, with a protected DACL that grants the current user
/// full access and nobody else anything: the file holds the supervisor's connection token. The
/// DACL is set at creation, so the file is never readable by others, even before it has content.
pub fn create_private(path: &Path) -> io::Result<File> {
    let sddl = wide(OsStr::new(&format!("D:P(A;;FA;;;{})", current_user_sid()?)));
    // SAFETY: `sddl` is NUL-terminated; the security descriptor is freed after CreateFileW, which
    // copies it; the returned handle is owned by the File.
    unsafe {
        let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, ptr::null_mut()) == 0 {
            return Err(io::Error::last_os_error());
        }
        let _free = Local(sd);
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        let name = wide(path.as_os_str());
        // CREATE_NEW: for an existing file CreateFileW would ignore the security descriptor.
        let h = CreateFileW(name.as_ptr(), FILE_GENERIC_WRITE, 0, &sa, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, ptr::null_mut());
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(File::from_raw_handle(h))
    }
}

/// The creation time (FILETIME ticks) of process `pid`, if it is running and we may open it. A
/// process of another user that we may not open counts as not running: it cannot be our supervisor.
/// One that has exited counts as not running even while handles to it keep its object (and its
/// times) around.
pub fn process_started(pid: u32) -> Option<u64> {
    // SAFETY: the handle is checked and closed; out-pointers refer to locals.
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let (mut created, mut exited, mut kernel, mut user) = Default::default();
        let ok = WaitForSingleObject(h, 0) == WAIT_TIMEOUT && GetProcessTimes(h, &mut created, &mut exited, &mut kernel, &mut user) != 0;
        CloseHandle(h);
        ok.then(|| filetime(created))
    }
}

fn filetime(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

/// The DACL of `path` in SDDL form (tests check the endpoint file's).
#[cfg(test)]
pub fn dacl_sddl(path: &Path) -> io::Result<String> {
    use windows_sys::Win32::Security::{
        Authorization::{ConvertSecurityDescriptorToStringSecurityDescriptorW, GetNamedSecurityInfoW, SE_FILE_OBJECT},
        DACL_SECURITY_INFORMATION,
    };
    let name = wide(path.as_os_str());
    // SAFETY: out-pointers refer to locals; system allocations are freed by `Local`.
    unsafe {
        let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
        let err = GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut sd,
        );
        if err != 0 {
            return Err(io::Error::from_raw_os_error(err as i32));
        }
        let _free_sd = Local(sd);
        let mut s = ptr::null_mut();
        if ConvertSecurityDescriptorToStringSecurityDescriptorW(sd, SDDL_REVISION_1, DACL_SECURITY_INFORMATION, &mut s, ptr::null_mut()) == 0 {
            return Err(io::Error::last_os_error());
        }
        let _free_s = Local(s.cast());
        let n = (0..).take_while(|&i| *s.add(i) != 0).count();
        Ok(String::from_utf16_lossy(std::slice::from_raw_parts(s, n)))
    }
}
