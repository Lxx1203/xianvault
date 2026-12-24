#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod tray;

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            if let Err(error) = tray::create(app) {
                eprintln!("无法创建系统托盘，关闭主窗口时将退出应用：{error}");
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("无法启动 XianVault")
        .run(|app, event| {
            if let Err(error) = tray::handle_event(app, event) {
                eprintln!("无法操作 XianVault 主窗口：{error}");
            }
        });
}
