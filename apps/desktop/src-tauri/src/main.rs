#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod clipboard;
mod library;
mod session;
mod tray;

use library::{Library, Status};
use session::{Request, Response, Session};
use std::{
    sync::{Mutex, MutexGuard},
    time::Duration,
};
use tauri::{Emitter, Manager, WebviewWindow, async_runtime::spawn_blocking};

fn state(window: &WebviewWindow) -> Result<MutexGuard<'_, Session>, String> {
    if window.label() != "main" {
        return Err("不允许从该窗口访问密码库".into());
    }
    window
        .state::<Mutex<Session>>()
        .inner()
        .lock()
        .map_err(|_| "密码库不可用，请重新启动应用".into())
}

#[tauri::command]
async fn lock(window: WebviewWindow) -> Result<Status, String> {
    spawn_blocking(move || state(&window)?.reset())
        .await
        .map_err(|_| "锁定失败，请退出应用")?
}

#[tauri::command]
async fn vault(window: WebviewWindow, session: u32, request: Request) -> Result<Response, String> {
    spawn_blocking(move || {
        // 文件选择可能长时间挂起。在此期间让计时线程继续锁库，返回后再次校验会话。
        let selected = if matches!(request, Request::Backup | Request::Restore { .. }) {
            state(&window)?.check(session)?;
            let dialog = rfd::FileDialog::new()
                .set_parent(&window)
                .add_filter("XianVault 加密备份", &["xvbackup"]);
            if matches!(request, Request::Backup) {
                dialog
                    .set_title("导出加密备份")
                    .set_file_name("XianVault.xvbackup")
                    .save_file()
            } else {
                dialog.set_title("从加密备份恢复").pick_file()
            }
        } else {
            None
        };
        state(&window)?.execute(session, request, selected.as_deref())
    })
    .await
    .map_err(|_| "操作失败，请重新启动应用")?
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let library = match Library::new(app.path().app_local_data_dir()?.join("vaults")) {
                Ok(library) => library,
                Err(error) => {
                    let message = if error.kind() == std::io::ErrorKind::WouldBlock {
                        "XianVault 已在运行。若窗口已隐藏，请在托盘菜单中选择「显示主窗口」。"
                    } else {
                        "无法访问本地密码库目录，请检查磁盘空间和读写权限。"
                    };
                    rfd::MessageDialog::new()
                        .set_title("XianVault")
                        .set_description(message)
                        .show();
                    std::process::exit(1);
                }
            };
            app.manage(Mutex::new(Session::new(library)));
            if let Err(error) = tray::create(app) {
                eprintln!("无法创建系统托盘，关闭主窗口时将退出应用：{error}");
            }
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_secs(1));
                    let session = handle.state::<Mutex<Session>>();
                    let Ok(mut guard) = session.lock() else { break };
                    let expired = guard.tick();
                    drop(guard);
                    if let Some(epoch) = expired {
                        let _ = handle.emit_to("main", "vault-locked", epoch);
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![lock, vault])
        .build(tauri::generate_context!())
        .expect("无法启动 XianVault")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit)
                && let Ok(mut session) = app.state::<Mutex<Session>>().lock()
            {
                session.lock();
            } else if let Err(error) = tray::handle_event(app, event) {
                eprintln!("无法操作 XianVault 主窗口：{error}");
            }
        });
}
