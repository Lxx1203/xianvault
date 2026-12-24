//! 系统通知不能等待下一次空闲检查。先释放密码库，再让两个窗口丢弃旧界面。
use crate::{quick, session::Session};
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Emitter, Manager};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

// 原生通知回调与桌面进程同寿命，不借用 setup 栈上的对象。
static APP: OnceLock<AppHandle> = OnceLock::new();

fn invalidate(session: &mut Session) -> Option<u32> {
    let previous = session.active_epoch();
    // 即使当前没有打开的库，也必须让进行中的主密码、指纹和恢复请求失效。
    session.lock();
    previous
}

extern "C" fn lock() {
    let Some(app) = APP.get() else { return };
    let state = app.state::<Mutex<Session>>();
    let previous = invalidate(&mut state.lock().unwrap_or_else(|error| error.into_inner()));
    if let Some(epoch) = previous {
        quick::dismiss(app, epoch);
    }
    let _ = app.emit_to("main", "system-lock", ());
}

pub fn register(app: &AppHandle) {
    if APP.set(app.clone()).is_err() {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn xianvault_watch_system_lock(callback: extern "C" fn());
        }
        // SAFETY: 主线程注册一次。回调不捕获借用，且在整个进程期间有效。
        unsafe { xianvault_watch_system_lock(lock) };
    }
    #[cfg(windows)]
    windows::register(app);
    #[cfg(target_os = "linux")]
    linux::register(app);
}

#[test]
fn system_event_immediately_invalidates_open_and_pending_sessions() {
    use crate::{library::Library, session::Request};
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(Library::new(dir.path().to_owned()).unwrap());
    let create = || Request::Create {
        password: "test-only password".to_owned().into(),
    };
    let pending = session.reset().unwrap().session;
    assert_eq!(invalidate(&mut session), None);
    assert!(session.execute(pending, create(), None).is_err());
    let next = session.reset().unwrap().session;
    session.execute(next, create(), None).unwrap();
    let opened = session.active_epoch().unwrap();
    assert_eq!(invalidate(&mut session), Some(opened));
    assert_eq!(session.active_epoch(), None);
    assert!(session.execute(opened, Request::Activity, None).is_err());
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn native_observer_receives_sleep_session_and_distributed_notifications() {
    use std::process::Command;
    let dir = tempfile::tempdir().unwrap();
    let test = dir.path().join("observer");
    assert!(
        Command::new("xcrun")
            .args([
                "swiftc",
                "native/SystemLock.swift",
                "native/tests/main.swift",
                "-o"
            ])
            .arg(&test)
            .status()
            .unwrap()
            .success()
    );
    assert!(Command::new(test).status().unwrap().success());
}
