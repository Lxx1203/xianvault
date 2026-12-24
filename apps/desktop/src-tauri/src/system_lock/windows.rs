use tauri::AppHandle;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::RemoteDesktop::{
        NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
    },
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            PBT_APMSUSPEND, WM_NCDESTROY, WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK,
        },
    },
};

unsafe extern "system" fn observe(
    hwnd: HWND,
    message: u32,
    event: WPARAM,
    data: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match (message, event as u32) {
        (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) | (WM_POWERBROADCAST, PBT_APMSUSPEND) => {
            super::lock()
        }
        // SAFETY: 主窗口仍有效，在窗口所属线程注销本回调。
        (WM_NCDESTROY, _) => unsafe {
            WTSUnRegisterSessionNotification(hwnd);
            RemoveWindowSubclass(hwnd, Some(observe), id);
        },
        _ => {}
    }
    // SAFETY: 保持原始消息处理链及参数不变。
    unsafe { DefSubclassProc(hwnd, message, event, data) }
}

pub(super) fn register(app: &AppHandle) {
    let Ok(hwnd) = crate::tray::main_window(app).and_then(|window| window.hwnd()) else {
        eprintln!("无法取得主窗口，系统锁定监听不可用");
        return;
    };
    // SAFETY: setup 在主窗口所属线程运行。回调不持有用户数据指针。
    unsafe {
        if SetWindowSubclass(hwnd.0, Some(observe), 1, 0) == 0 {
            eprintln!("无法监听 Windows 锁屏与睡眠");
        } else if WTSRegisterSessionNotification(hwnd.0, NOTIFY_FOR_THIS_SESSION) == 0 {
            eprintln!("无法监听 Windows 锁屏");
        }
    }
}
