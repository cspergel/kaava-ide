//! The path box's Browse… (Sidebar.tsx `PathBox`): Windows' own folder picker, IFileOpenDialog
//! with FOS_PICKFOLDERS, owned by the Kaava window so it is modal to it, called through COM
//! directly (no dialog plugin). It runs on a thread of its own, initialized as a single-threaded
//! apartment as the dialog requires; the window's thread keeps pumping its messages meanwhile, so
//! the WebView never freezes (the owner is only disabled, as for any modal dialog).
//!
//! It starts in the folder Windows remembers for Kaava's last pick, else (`SetDefaultFolder`) in
//! the parent of the folder opened last ([`start_folder`]), where the next project most likely
//! sits beside it.
use std::path::{Path, PathBuf};

/// Where a pick starts when Windows remembers none: the parent of the folder opened last, or that
/// folder itself when it is a drive's root (or has no parent); `None` for nothing to start from.
pub fn start_folder(recent: &str) -> Option<PathBuf> {
    let recent = recent.trim();
    if recent.is_empty() {
        return None;
    }
    let path = Path::new(recent);
    Some(path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(path).to_path_buf())
}

/// A path as COM takes it: UTF-16, nul-terminated.
#[cfg(windows)]
pub fn to_wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

/// The picked folder's path as the page gets it, from the dialog's UTF-16 (without its nul):
/// `None` for an empty path, or one that is not valid UTF-16 (JSON could not carry it whole).
pub fn from_wide(wide: &[u16]) -> Option<String> {
    String::from_utf16(wide).ok().filter(|s| !s.is_empty())
}

#[cfg(windows)]
mod dialog {
    use super::{from_wide, to_wide};
    use std::{ffi::c_void, path::Path};
    use windows::{
        Win32::{
            Foundation::{ERROR_CANCELLED, HWND},
            System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize},
            UI::Shell::{FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH},
        },
        core::{PCWSTR, Result, w},
    };

    /// The dialog, set up to pick one file-system folder, starting in `start` if Windows remembers
    /// no folder of its own. Not shown. Call on an STA thread.
    pub fn create(start: Option<&Path>) -> Result<IFileOpenDialog> {
        // SAFETY: COM calls on the dialog this creates, on the calling (STA) thread; the UTF-16
        // path lives across the call that reads it.
        unsafe {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)?;
            dialog.SetTitle(w!("Open a folder as a project"))?;
            if let Some(start) = start {
                let wide = to_wide(start);
                // A folder that has gone is no reason not to pick: the dialog starts where it would.
                if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None) {
                    dialog.SetDefaultFolder(&item)?;
                }
            }
            Ok(dialog)
        }
    }

    /// Shows the dialog over `owner` (modal to it) and waits: the folder picked, or `None` if the
    /// user cancelled (or it failed, which is logged). Initializes COM on this thread and
    /// uninitializes it after, so run it on a thread of its own, never the window's.
    pub fn pick(owner: isize, start: Option<&Path>) -> Option<String> {
        // SAFETY: COM is initialized for this thread before any COM call and uninitialized after
        // the last (the dialog and its items are dropped inside `show`).
        unsafe {
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            if init.is_err() {
                eprintln!("could not show the folder picker: COM: {init:?}");
                return None;
            }
            let picked = show(owner, start);
            CoUninitialize();
            picked
        }
    }

    fn show(owner: isize, start: Option<&Path>) -> Option<String> {
        let shown = create(start).and_then(|dialog| {
            // SAFETY: COM calls on the dialog and the item it returns, on this STA thread; the
            // path's memory is the dialog's, freed once copied.
            unsafe {
                dialog.Show(Some(HWND(owner as *mut c_void)))?;
                let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let path = from_wide(name.as_wide());
                CoTaskMemFree(Some(name.0 as *const c_void));
                Ok(path)
            }
        });
        match shown {
            Ok(path) => path,
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => None,
            Err(e) => {
                eprintln!("could not show the folder picker: {e}");
                None
            }
        }
    }
}

#[cfg(windows)]
pub use dialog::{create, pick};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pick_starts_beside_the_folder_opened_last() {
        assert_eq!(start_folder(r"C:\Work\Alpha"), Some(PathBuf::from(r"C:\Work")));
        assert_eq!(start_folder(r"C:\Work\Alpha\"), Some(PathBuf::from(r"C:\Work")), "a trailing separator");
        assert_eq!(start_folder(r"  D:\Code\Beta  "), Some(PathBuf::from(r"D:\Code")), "the box's spaces");
        assert_eq!(start_folder(r"C:\"), Some(PathBuf::from(r"C:\")), "a drive's root has no parent: itself");
        assert_eq!(start_folder(r"\\server\share\proj"), Some(PathBuf::from(r"\\server\share\")), "a share");
        assert_eq!(start_folder("Alpha"), Some(PathBuf::from("Alpha")), "a bare name: itself, not an empty path");
        assert_eq!(start_folder(""), None);
        assert_eq!(start_folder("   "), None);
    }

    #[cfg(windows)]
    #[test]
    fn paths_cross_to_com_and_back_whole() {
        let path = r"C:\Users\Zoë\Проекты\日本語 ✳";
        let wide = to_wide(Path::new(path));
        assert_eq!(wide.last(), Some(&0), "nul-terminated");
        assert_eq!(wide.iter().filter(|&&c| c == 0).count(), 1, "one nul, at the end");
        assert_eq!(from_wide(&wide[..wide.len() - 1]).as_deref(), Some(path));
        assert_eq!(from_wide(&[]), None, "an empty path is no pick");
        assert_eq!(from_wide(&[0x43, 0x3a, 0xd800]), None, "an unpaired surrogate cannot reach the page");
    }

    /// The dialog itself, created and set up but never shown (a shown one would need a person):
    /// it picks folders, file-system ones only, and starts in the folder asked for.
    #[cfg(windows)]
    #[test]
    fn the_dialog_picks_file_system_folders_starting_where_asked() {
        use windows::Win32::{
            System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            UI::Shell::{FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH},
        };
        let dir = std::env::temp_dir();
        std::thread::spawn(move || {
            // SAFETY: COM initialized on this new thread for the calls below, uninitialized after
            // the dialog is dropped.
            unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
                {
                    let dialog = create(Some(&dir)).unwrap();
                    let options = dialog.GetOptions().unwrap();
                    assert!(options.contains(FOS_PICKFOLDERS) && options.contains(FOS_FORCEFILESYSTEM), "{options:?}");
                    // With no folder of its own yet, GetFolder is the default folder set.
                    let folder = dialog.GetFolder().unwrap().GetDisplayName(SIGDN_FILESYSPATH).unwrap();
                    let shown = from_wide(folder.as_wide()).unwrap();
                    windows::Win32::System::Com::CoTaskMemFree(Some(folder.0 as *const _));
                    let canon = |p: &Path| std::fs::canonicalize(p).unwrap();
                    assert_eq!(canon(Path::new(&shown)), canon(&dir), "this test never shows the dialog, so Windows remembers no folder of its own");
                    // A folder that does not exist is ignored, not an error.
                    create(Some(Path::new(r"C:\no\such\folder\kaava-test"))).unwrap();
                }
                CoUninitialize();
            }
        })
        .join()
        .unwrap();
    }
}
