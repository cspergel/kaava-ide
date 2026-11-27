//! Windows' suspend and resume notices (the plan's §2.4): `PowerRegisterSuspendResumeNotification`
//! with a callback, so no thread and no timer of the bridge's own. On suspend every phone is told
//! `pc { asleep, at }` and its channel closes; on resume phones connect again by themselves (the
//! listener stays open).

use tokio::sync::broadcast;

use crate::Power;

/// Registers for the notices; they are sent on `tx` for as long as the process runs.
#[cfg(windows)]
pub fn register(tx: broadcast::Sender<Power>) -> anyhow::Result<()> {
    use windows_sys::Win32::{
        System::Power::{DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, PowerRegisterSuspendResumeNotification},
        UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND},
    };

    unsafe extern "system" fn notice(context: *const core::ffi::c_void, kind: u32, _setting: *const core::ffi::c_void) -> u32 {
        // SAFETY: `context` is the leaked sender below, alive for the whole process.
        let tx = unsafe { &*(context as *const broadcast::Sender<Power>) };
        match kind {
            PBT_APMSUSPEND => _ = tx.send(Power::Suspend(now_ms())),
            PBT_APMRESUMEAUTOMATIC => _ = tx.send(Power::Resume(now_ms())),
            _ => {}
        }
        0
    }

    // Both live as long as the process: the registration is never removed (the process ends).
    let context: &'static broadcast::Sender<Power> = Box::leak(Box::new(tx));
    let params: &'static DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(notice), Context: context as *const _ as *mut core::ffi::c_void }));
    let mut handle: *mut core::ffi::c_void = std::ptr::null_mut();
    // SAFETY: `params` is valid for the process's life; `handle` receives the registration.
    let err = unsafe { PowerRegisterSuspendResumeNotification(DEVICE_NOTIFY_CALLBACK, params as *const _ as *mut core::ffi::c_void, &mut handle) };
    anyhow::ensure!(err == 0, "PowerRegisterSuspendResumeNotification failed: {err}");
    Ok(())
}

#[cfg(not(windows))]
pub fn register(_tx: broadcast::Sender<Power>) -> anyhow::Result<()> {
    Ok(())
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}
