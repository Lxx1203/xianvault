use crate::quick;
use tauri::{
    App, AppHandle, Emitter, Manager, RunEvent, WebviewWindow, WindowEvent,
    menu::MenuBuilder,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

const MAIN_WINDOW: &str = "main";
const TRAY_ID: &str = "xianvault";
const SHOW: &str = "tray.show";
const SEARCH: &str = "tray.search";
const HIDE: &str = "tray.hide";
const QUIT: &str = "tray.quit";

pub fn create(app: &App, shortcut: Option<&str>) -> tauri::Result<()> {
    let search = match shortcut {
        Some(keys) => format!("快捷搜索    {keys}"),
        None => "快捷搜索（全局快捷键不可用）".to_string(),
    };
    let menu = MenuBuilder::new(app)
        .text(SEARCH, search)
        .separator()
        .text(SHOW, "显示主窗口")
        .text(HIDE, "隐藏主窗口")
        .separator()
        .text(QUIT, "退出 XianVault")
        .build()?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(tauri::include_image!("icons/32x32.png"))
        .tooltip("XianVault")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .build(app)?;
    Ok(())
}

pub fn main_window(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    app.get_webview_window(MAIN_WINDOW)
        .ok_or(tauri::Error::WindowNotFound)
}

pub fn show_main_window(app: &AppHandle) -> tauri::Result<()> {
    let window = main_window(app)?;
    window.show()?;
    window.unminimize()?;
    window.set_focus()
}

// 只有用户主动关闭或隐藏主窗口才取消快捷解锁。验证框失焦和正常返回托盘不算取消。
fn hide_by_user(app: &AppHandle) -> tauri::Result<()> {
    main_window(app)?.hide()?;
    if let Err(error) = app.emit_to(MAIN_WINDOW, "quick-cancel", ()) {
        eprintln!("无法通知主窗口取消快捷解锁：{error}");
    }
    Ok(())
}

pub fn return_to_tray(app: &AppHandle) -> tauri::Result<()> {
    if app.tray_by_id(TRAY_ID).is_some() {
        main_window(app)?.hide()?;
    }
    Ok(())
}

pub fn handle_event(app: &AppHandle, event: RunEvent) -> tauri::Result<()> {
    match event {
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } if label == MAIN_WINDOW && app.tray_by_id(TRAY_ID).is_some() => {
            // 只有托盘可用且隐藏成功时才拦截关闭，避免留下无法恢复的后台进程。
            hide_by_user(app)?;
            api.prevent_close();
        }
        RunEvent::TrayIconEvent(TrayIconEvent::Click {
            id,
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        }) if id == TRAY_ID => show_main_window(app)?,
        RunEvent::MenuEvent(event) => match event.id().as_ref() {
            SEARCH => quick::request(app),
            SHOW => show_main_window(app)?,
            HIDE => hide_by_user(app)?,
            QUIT => app.exit(0),
            _ => {}
        },
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => show_main_window(app)?,
        _ => {}
    }
    Ok(())
}
