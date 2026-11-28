//! The Start-menu shortcut that gives Kaava's toasts their AppUserModelID (the review cards plan,
//! Task 9, "Decided 2026-11-28"): Windows shows a toast from an unpackaged program only under an id
//! a Start-menu shortcut carries (or a registry entry, which Kaava doesn't write).
//!
//! - **Only on the user's click** (Customize → Windows notifications → Create): nothing here runs
//!   by itself.
//! - **One file, one place:** `<Start menu>\Programs\<name>.lnk` (the user's own Start menu,
//!   `FOLDERID_Programs`: `%APPDATA%\Microsoft\Windows\Start Menu\Programs`), pointing at the
//!   desktop exe beside the supervisor, with `System.AppUserModel.ID` = the desktop's identifier.
//!   The name is per identifier ([`kaava_ipc::os_notify::shortcut_name`]: "Kaava", "Kaava (test)").
//!   Written through `IShellLinkW` and `IPropertyStore` (COM, a file write; no registry call).
//! - **Remove** removes only a shortcut whose target and id are what Kaava makes; Create never
//!   overwrites a file at that path that isn't Kaava's.
//! - **The only writes** are [`write_link`] and [`remove_link`] (the repo-safety harness's S5t holds
//!   it: no other function in the supervisor writes there, and no other file names these COM types).

use std::path::{Path, PathBuf};

use kaava_ipc::OsShortcut;

/// What a shortcut for one identifier would be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The `.lnk` file.
    pub path: PathBuf,
    /// The desktop exe it points at.
    pub target: PathBuf,
    /// Its AppUserModelID.
    pub app_id: String,
}

/// The shortcut for identifier `app_id` in folder `dir` (the Start menu's Programs, or a test's
/// temporary folder), pointing at `target`; `None` for an identifier that isn't Kaava's.
pub fn plan(dir: &Path, target: &Path, app_id: &str) -> Option<Plan> {
    let name = kaava_ipc::os_notify::shortcut_name(app_id)?;
    Some(Plan { path: dir.join(format!("{name}.lnk")), target: target.to_path_buf(), app_id: app_id.to_owned() })
}

/// The desktop exe's name beside the supervisor (Cargo's name for apps/desktop/src-tauri's binary).
pub const DESKTOP_EXE: &str = "kaava-desktop.exe";

/// The desktop exe in the supervisor's own folder: what the shortcut points at, and what a click
/// starts while no desktop is connected.
pub fn desktop_exe() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join(DESKTOP_EXE))
}

/// Two paths name the same file (Windows compares them without case).
fn same_path(a: &Path, b: &Path) -> bool {
    a.as_os_str().to_string_lossy().to_lowercase() == b.as_os_str().to_string_lossy().to_lowercase()
}

/// Whether a shortcut that points at `target` with `app_id` is the one `plan` makes.
pub fn is_ours(plan: &Plan, target: &Path, app_id: &str) -> bool {
    same_path(target, &plan.target) && app_id == plan.app_id
}

/// The shortcut as it is: whether a file is there, and whether it is Kaava's.
pub fn status(plan: &Plan) -> OsShortcut {
    let exists = plan.path.exists();
    let ours = exists && read_link(&plan.path).is_some_and(|(t, id)| is_ours(plan, &t, &id));
    OsShortcut { path: plan.path.display().to_string(), target: plan.target.display().to_string(), app_id: plan.app_id.clone(), exists, ours }
}

/// Makes the shortcut (the user clicked Create). A file at its path that isn't Kaava's is left as it is.
pub fn create(plan: &Plan) -> Result<(), String> {
    if !plan.path.parent().is_some_and(Path::is_dir) {
        return Err("the Start menu's folder isn't there".into());
    }
    if plan.path.exists() && !status(plan).ours {
        return Err(format!("{} is there and isn't Kaava's: left as it is", plan.path.display()));
    }
    write_link(plan)
}

/// Removes the shortcut (the user clicked Remove), only if it is Kaava's.
pub fn remove(plan: &Plan) -> Result<(), String> {
    if !plan.path.exists() {
        return Ok(());
    }
    if !status(plan).ours {
        return Err(format!("{} isn't the shortcut Kaava made (another target or id): left as it is", plan.path.display()));
    }
    remove_link(plan)
}

/// The user's Start menu's Programs folder.
#[cfg(windows)]
pub fn programs_dir() -> Option<PathBuf> {
    use windows::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_Programs, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
    };
    // SAFETY: the returned string is the shell's, read once and freed here.
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

#[cfg(not(windows))]
pub fn programs_dir() -> Option<PathBuf> {
    None
}

/// COM on this thread for `f` (an STA, as the shell's objects want), and off again after.
#[cfg(windows)]
fn with_com<T>(f: impl FnOnce() -> windows::core::Result<T>) -> windows::core::Result<T> {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize};
    // SAFETY: balanced: uninitialized only if this call initialized it (S_OK or S_FALSE).
    let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    let out = f();
    if init.is_ok() {
        unsafe { CoUninitialize() };
    }
    out
}

/// A shortcut's target and AppUserModelID (`None`: not a shortcut it can read).
#[cfg(windows)]
pub fn read_link(path: &Path) -> Option<(PathBuf, String)> {
    use windows::{
        Win32::{
            Storage::EnhancedStorage::PKEY_AppUserModel_ID,
            System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ},
            UI::Shell::{IShellLinkW, PropertiesSystem::IPropertyStore, ShellLink},
        },
        core::{HSTRING, Interface},
    };
    with_com(|| {
        // SAFETY: COM calls on objects made here, on this thread; the buffer outlives the call.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.cast::<IPersistFile>()?.Load(&HSTRING::from(path.as_os_str()), STGM_READ)?;
            let mut buf = [0u16; 1024];
            link.GetPath(&mut buf, std::ptr::null_mut(), 0)?;
            let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
            let target = PathBuf::from(String::from_utf16_lossy(&buf[..n]));
            let id = link.cast::<IPropertyStore>()?.GetValue(&PKEY_AppUserModel_ID)?.to_string();
            Ok((target, id))
        }
    })
    .ok()
}

#[cfg(not(windows))]
pub fn read_link(_path: &Path) -> Option<(PathBuf, String)> {
    None
}

/// Writes the shortcut: the one file write of the Windows notification.
#[cfg(windows)]
fn write_link(plan: &Plan) -> Result<(), String> {
    use windows::{
        Win32::{
            Storage::EnhancedStorage::PKEY_AppUserModel_ID,
            System::{
                Com::{
                    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile,
                    StructuredStorage::{PROPVAR_CHANGE_FLAGS, PROPVARIANT, PropVariantChangeType},
                },
                Variant::VT_LPWSTR,
            },
            UI::Shell::{IShellLinkW, PropertiesSystem::IPropertyStore, ShellLink},
        },
        core::{HSTRING, Interface},
    };
    let dir = plan.target.parent().map(|p| HSTRING::from(p.as_os_str())).unwrap_or_default();
    with_com(|| {
        // SAFETY: COM calls on objects made here, on this thread.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(plan.target.as_os_str()))?;
            link.SetWorkingDirectory(&dir)?;
            link.SetDescription(&HSTRING::from("Kaava"))?;
            let mut id = PROPVARIANT::default();
            PropVariantChangeType(&mut id, &PROPVARIANT::from(plan.app_id.as_str()), PROPVAR_CHANGE_FLAGS(0), VT_LPWSTR)?;
            let store = link.cast::<IPropertyStore>()?;
            store.SetValue(&PKEY_AppUserModel_ID, &id)?;
            store.Commit()?;
            link.cast::<IPersistFile>()?.Save(&HSTRING::from(plan.path.as_os_str()), true)
        }
    })
    .map_err(|e| format!("the shortcut was not made ({e})"))
}

#[cfg(not(windows))]
fn write_link(_plan: &Plan) -> Result<(), String> {
    Err("Windows only".into())
}

/// Deletes the shortcut (already checked to be Kaava's).
fn remove_link(plan: &Plan) -> Result<(), String> {
    std::fs::remove_file(&plan.path).map_err(|e| format!("the shortcut was not removed ({e})"))
}

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;

    /// Every write here is in a temporary folder this test makes: never the real Start menu.
    #[test]
    fn create_reads_back_as_ours_and_remove_refuses_a_shortcut_kaava_did_not_make() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("bin").join("kaava-desktop.exe");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"MZ").unwrap();
        let plan = plan(dir.path(), &exe, "ai.kaava.desktop.g7test").unwrap();
        assert_eq!(plan.path, dir.path().join("Kaava (test).lnk"));
        assert!(!status(&plan).exists);
        create(&plan).unwrap();
        let s = status(&plan);
        assert!(s.exists && s.ours, "{s:?}");
        let (target, id) = read_link(&plan.path).unwrap();
        assert!(same_path(&target, &exe), "{target:?}");
        assert_eq!(id, "ai.kaava.desktop.g7test");
        // Made again: the same file, still ours.
        create(&plan).unwrap();
        // Another identifier's shortcut beside it is another file.
        let user = super::plan(dir.path(), &exe, "ai.kaava.desktop").unwrap();
        assert_eq!(user.path, dir.path().join("Kaava.lnk"));
        assert!(!status(&user).exists);
        // A shortcut at the same path with another id isn't ours: Remove and Create leave it.
        let foreign = Plan { app_id: "ai.kaava.desktop.other".into(), ..plan.clone() };
        write_link(&foreign).unwrap();
        assert!(!status(&plan).ours);
        assert!(remove(&plan).unwrap_err().contains("isn't the shortcut Kaava made"));
        assert!(create(&plan).unwrap_err().contains("isn't Kaava's"));
        assert!(plan.path.exists());
        // One pointing elsewhere isn't either.
        let elsewhere = Plan { target: dir.path().join("other.exe"), ..plan.clone() };
        write_link(&elsewhere).unwrap();
        assert!(remove(&plan).is_err());
        // Ours again: removed.
        write_link(&plan).unwrap();
        remove(&plan).unwrap();
        assert!(!plan.path.exists());
        assert_eq!(remove(&plan), Ok(()), "nothing there: nothing to do");
        // A file that isn't a shortcut at all is left as it is.
        std::fs::write(&plan.path, b"not a shortcut").unwrap();
        assert!(remove(&plan).is_err());
        assert!(plan.path.exists());
    }

    #[test]
    fn the_plan_names_the_file_per_identifier_and_refuses_another_programs() {
        let dir = Path::new(r"C:\Start\Programs");
        let exe = Path::new(r"C:\Kaava\kaava-desktop.exe");
        assert_eq!(plan(dir, exe, "ai.kaava.desktop").unwrap().path, dir.join("Kaava.lnk"));
        assert_eq!(plan(dir, exe, "ai.kaava.desktop.g7test").unwrap().path, dir.join("Kaava (test).lnk"));
        for bad in ["com.other.app", "ai.kaava.desktop.a/../b", "ai.kaava.desktop\\x", ""] {
            assert_eq!(plan(dir, exe, bad), None, "{bad:?}");
        }
        let p = plan(dir, exe, "ai.kaava.desktop").unwrap();
        assert!(is_ours(&p, Path::new(r"c:\kaava\KAAVA-DESKTOP.EXE"), "ai.kaava.desktop"), "paths without case");
        assert!(!is_ours(&p, exe, "ai.kaava.desktop.g7test"));
        assert!(!is_ours(&p, Path::new(r"C:\Other\kaava-desktop.exe"), "ai.kaava.desktop"));
        // A missing Start-menu folder is said, not made.
        let gone = plan(Path::new(r"C:\no\such\folder\here"), exe, "ai.kaava.desktop").unwrap();
        assert!(create(&gone).unwrap_err().contains("isn't there"));
    }

    #[test]
    fn the_start_menu_folder_is_the_users_programs_folder() {
        let p = programs_dir().unwrap();
        assert!(p.ends_with(r"Microsoft\Windows\Start Menu\Programs"), "{p:?}");
    }
}
