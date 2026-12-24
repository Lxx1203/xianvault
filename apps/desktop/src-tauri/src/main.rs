#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod clipboard;
mod library;
mod quick;
mod session;
#[cfg(target_os = "macos")]
mod touch_id;
mod tray;

use library::{Library, Status};
use session::{Request, Response, Session};
use std::{sync::Mutex, time::Duration};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow, async_runtime::spawn_blocking};
use time::OffsetDateTime;

fn backup_filename(now: OffsetDateTime) -> String {
    let (year, month, day) = now.to_calendar_date();
    let (hour, minute, second, millis) = now.to_hms_milli();
    format!(
        "XianVault-{year:04}{:02}{day:02}-{hour:02}{minute:02}{second:02}-{millis:03}Z.xvbackup",
        month as u8
    )
}

fn require_main(window: &WebviewWindow) -> Result<(), String> {
    if window.label() != "main" {
        return Err("不允许从该窗口访问密码库".into());
    }
    Ok(())
}

// 命令本身也可能先于定时线程发现会话过期。释放互斥锁后再通知两个窗口。
fn with_session<T>(
    app: &AppHandle,
    run: impl FnOnce(&mut Session) -> Result<T, String>,
) -> Result<T, String> {
    let state = app.state::<Mutex<Session>>();
    let mut session = state.lock().map_err(|_| "密码库不可用，请重新启动应用")?;
    let previous = session.active_epoch();
    let result = run(&mut session);
    let current = session.active_epoch();
    drop(session);
    if let Some(epoch) = previous.filter(|_| current != previous) {
        quick::dismiss(app, epoch);
        if current.is_none() {
            let _ = app.emit_to("main", "vault-locked", epoch);
        }
    }
    result
}

#[tauri::command]
async fn lock(window: WebviewWindow) -> Result<Status, String> {
    require_main(&window)?;
    spawn_blocking(move || with_session(window.app_handle(), Session::reset))
        .await
        .map_err(|_| "锁定失败，请退出应用")?
}

#[tauri::command]
async fn vault(window: WebviewWindow, session: u32, request: Request) -> Result<Response, String> {
    require_main(&window)?;
    spawn_blocking(move || {
        let app = window.app_handle();
        if matches!(
            request,
            Request::EnableTouchId { .. } | Request::UnlockTouchId { .. }
        ) {
            // 同时只允许一个系统验证框。等待指纹时释放会话锁，允许锁库、退出和剪贴板清理。
            static PROMPT: Mutex<()> = Mutex::new(());
            let _guard = PROMPT
                .try_lock()
                .map_err(|_| "请先完成当前的触控 ID 验证")?;
            let pending = with_session(app, |s| s.prepare_touch_id(session, request))?;
            let verified = pending.authenticate()?;
            return with_session(app, |s| s.finish_touch_id(verified));
        }
        // 文件选择可能长时间挂起。在此期间让计时线程继续锁库，返回后再次校验会话。
        let selected = if matches!(
            request,
            Request::Backup | Request::Restore { .. } | Request::VerifyBackup { .. }
        ) {
            with_session(app, |s| s.check(session))?;
            let dialog = rfd::FileDialog::new()
                .set_parent(&window)
                .add_filter("XianVault 加密备份", &["xvbackup"]);
            if matches!(request, Request::Backup) {
                dialog
                    .set_title("导出加密备份")
                    .set_file_name(backup_filename(OffsetDateTime::now_utc()))
                    .save_file()
            } else if matches!(request, Request::VerifyBackup { .. }) {
                dialog.set_title("仅验证加密备份").pick_file()
            } else {
                dialog.set_title("从加密备份恢复").pick_file()
            }
        } else {
            None
        };
        with_session(app, |s| s.execute(session, request, selected.as_deref()))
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
            if let Some(notice) = &library.reset_notice {
                rfd::MessageDialog::new()
                    .set_title("XianVault · 设置已重置")
                    .set_level(rfd::MessageLevel::Warning)
                    .set_description(notice)
                    .show();
            }
            app.manage(Mutex::new(Session::new(library)));
            let shortcut = quick::register(app.handle());
            if let Err(error) = tray::create(app, shortcut) {
                eprintln!("无法创建系统托盘，关闭主窗口时将退出应用：{error}");
            }
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_secs(1));
                    if with_session(&handle, |s| Ok(s.tick())).is_err() {
                        break;
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            lock,
            vault,
            quick::quick_shortcut,
            quick::open_quick,
            quick::quick,
            quick::close_quick
        ])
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
