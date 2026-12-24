//! 快捷窗口仅在使用时创建。会话编号由原生窗口标签绑定，网页不能指定其他会话。
use crate::{
    library::Theme,
    require_main,
    session::{EXPIRED, Field, Request, Response, Session},
    tray, with_session,
};
use serde::{Deserialize, Serialize};
use std::{mem, sync::Mutex};
use tauri::{
    AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
    async_runtime::spawn_blocking, window::Color,
};
use tauri_plugin_global_shortcut::{Builder, GlobalShortcut, ShortcutState};
use vault_core::Summary;
use zeroize::{ZeroizeOnDrop, Zeroizing};

const SHORTCUT: &str = "CommandOrControl+Alt+K";
const KEYS: &str = if cfg!(target_os = "macos") {
    "⌥⌘K"
} else {
    "Ctrl+Alt+K"
};
const OPEN_ERROR: &str = "无法打开快捷搜索，请使用主窗口搜索";

pub fn register(app: &AppHandle) -> Option<&'static str> {
    // global-hotkey 在 Linux 使用 X11。没有显示服务时仍可从菜单和侧栏打开。
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_none_or(|value| value.is_empty()) {
        return None;
    }
    let plugin = Builder::new()
        .with_shortcut(SHORTCUT)
        .ok()?
        .with_handler(|app, _, event| {
            if event.state == ShortcutState::Pressed {
                request(app);
            }
        })
        .build();
    if let Err(error) = app.plugin(plugin) {
        eprintln!("全局快捷键不可用，可通过托盘打开快捷搜索：{error}");
        return None;
    }
    Some(KEYS)
}

#[tauri::command]
pub fn quick_shortcut(window: WebviewWindow) -> Result<Option<&'static str>, String> {
    require_main(&window)?;
    let registered = window
        .try_state::<GlobalShortcut<tauri::Wry>>()
        .is_some_and(|shortcuts| shortcuts.is_registered(SHORTCUT));
    Ok(registered.then_some(KEYS))
}

pub fn request(app: &AppHandle) {
    // Windows 创建 WebView2 时会等待主线程，不能在原生事件回调里直接创建。
    let app = app.clone();
    spawn_blocking(move || {
        if let Err(error) = launch(&app) {
            report_error(&app, error);
        }
    });
}

fn report_error(app: &AppHandle, error: impl std::fmt::Display) {
    eprintln!("无法打开快捷搜索：{error}");
    let _ = tray::show_main_window(app);
    let _ = app.emit_to("main", "quick-error", ());
}

fn launch(app: &AppHandle) -> Result<(), String> {
    let (epoch, needs_review) = with_session(app, |s| {
        s.tick();
        Ok((s.active_epoch(), s.needs_record_review()))
    })?;
    if needs_review {
        return tray::show_main_window(app).map_err(|_| OPEN_ERROR.into());
    }
    if let Some(epoch) = epoch {
        return show(app, epoch);
    }
    // 在同一轮主线程回调里显示窗口并发送请求，避免关闭事件先于解锁请求到达。
    let handle = app.clone();
    app.run_on_main_thread(move || {
        if let Err(error) = request_unlock(&handle) {
            report_error(&handle, error);
        }
    })
    .map_err(|_| OPEN_ERROR.into())
}

fn request_unlock(app: &AppHandle) -> tauri::Result<()> {
    let hidden = !tray::main_window(app)?.is_visible()?;
    tray::show_main_window(app)?;
    app.emit_to("main", "quick-unlock", hidden)
}

fn label(epoch: u32) -> String {
    format!("quick-{epoch}")
}

fn window_epoch(label: &str) -> Result<u32, String> {
    label
        .strip_prefix("quick-")
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| "不允许从该窗口使用快捷搜索".into())
}

pub fn dismiss(app: &AppHandle, epoch: u32) {
    if let Some(window) = app.get_webview_window(&label(epoch))
        && window.destroy().is_err()
    {
        let _ = window.hide();
    }
}

fn prepare_open(s: &mut Session, epoch: u32) -> Result<(&'static str, Color), String> {
    s.execute(epoch, Request::Activity, None)?;
    if s.needs_record_review() {
        return Err("请在主窗口核对密码库条目".into());
    }
    // WebView 加载前的窗口底色与 @xianvault/ui 的 --bg 保持一致。
    Ok(match s.theme() {
        Theme::Light => ("light", Color(255, 255, 255, 255)),
        Theme::Dark => ("dark", Color(0x1a, 0x24, 0x24, 255)),
    })
}

fn show(app: &AppHandle, epoch: u32) -> Result<(), String> {
    // 连按快捷键时复用同一个窗口，不在创建 WebView 期间占用密码库。
    static OPENING: Mutex<()> = Mutex::new(());
    let _opening = OPENING.lock().map_err(|_| OPEN_ERROR)?;
    let (theme, background) = with_session(app, |s| prepare_open(s, epoch))?;
    let name = label(epoch);
    if let Some(window) = app.get_webview_window(&name) {
        return window.set_focus().map_err(|_| OPEN_ERROR.into());
    }
    let window = WebviewWindowBuilder::new(app, name, WebviewUrl::App("index.html".into()))
        .title("XianVault · 快捷搜索")
        .background_color(background)
        // 初始化脚本可能早于 <html>。根节点一出现就设置主题，不等首次搜索返回。
        .initialization_script(format!(
            r#"
            (() => {{
                const apply = () => document.documentElement.dataset.theme = "{theme}";
                if (document.documentElement) return apply();
                const observer = new MutationObserver(() => {{
                    if (!document.documentElement) return;
                    observer.disconnect();
                    apply();
                }});
                observer.observe(document, {{ childList: true }});
            }})();
        "#
        ))
        .inner_size(580.0, 414.0)
        .center()
        .decorations(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .incognito(true)
        .general_autofill_enabled(false)
        .disable_drag_drop_handler()
        .visible(false)
        .build()
        .map_err(|_| OPEN_ERROR)?;
    // 创建期间可能已锁定或切换了密码库。
    let result = with_session(app, |s| s.check(epoch)).and_then(|_| {
        window
            .show()
            .and_then(|_| window.set_focus())
            .map_err(|_| OPEN_ERROR.to_string())
    });
    if result.is_err() {
        let _ = window.destroy();
    } else {
        let handle = app.clone();
        window.on_window_event(move |event| {
            if let WindowEvent::Focused(false) = event {
                dismiss(&handle, epoch);
            }
        });
    }
    result
}

#[tauri::command]
pub async fn open_quick(
    window: WebviewWindow,
    session: Option<u32>,
    hide_main: bool,
) -> Result<(), String> {
    require_main(&window)?;
    spawn_blocking(move || {
        let app = window.app_handle();
        if let Some(epoch) = session {
            show(app, epoch)?;
        }
        if hide_main {
            tray::return_to_tray(app).map_err(|_| "无法隐藏主窗口")?;
        }
        Ok(())
    })
    .await
    .map_err(|_| OPEN_ERROR)?
}

// 快捷搜索只允许复制用户名和密码，不继承主窗口新增的字段权限。
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QuickField {
    Password,
    Username,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub enum QuickRequest {
    Search { query: Zeroizing<String> },
    Copy { id: String, field: QuickField },
    Activity,
}

#[derive(Serialize, ZeroizeOnDrop)]
pub struct Hit {
    id: String,
    title: String,
    username: String,
    url: String,
    favorite: bool,
}

impl From<Summary> for Hit {
    fn from(mut entry: Summary) -> Self {
        Self {
            id: mem::take(&mut entry.id),
            title: mem::take(&mut entry.title),
            username: mem::take(&mut entry.username),
            url: mem::take(&mut entry.url),
            favorite: entry.favorite,
        }
    }
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum Reply {
    Results { theme: Theme, entries: Vec<Hit> },
    Done(bool),
}

fn execute(s: &mut Session, epoch: u32, request: QuickRequest) -> Result<Reply, String> {
    let request = match request {
        QuickRequest::Search { query } => Request::Search { query },
        QuickRequest::Copy { id, field } => Request::Copy {
            id,
            field: match field {
                QuickField::Username => Field::Username,
                QuickField::Password => Field::Password,
            },
        },
        QuickRequest::Activity => Request::Activity,
    };
    match s.execute(epoch, request, None)? {
        Response::List(entries) => Ok(Reply::Results {
            theme: s.theme(),
            entries: entries.into_iter().map(Hit::from).collect(),
        }),
        Response::Done(done) => Ok(Reply::Done(done)),
        _ => Err(EXPIRED.into()),
    }
}

#[tauri::command]
pub async fn quick(window: WebviewWindow, request: QuickRequest) -> Result<Reply, String> {
    let epoch = window_epoch(window.label())?;
    spawn_blocking(move || with_session(window.app_handle(), |s| execute(s, epoch, request)))
        .await
        .map_err(|_| "快捷搜索失败，请重试")?
}

#[tauri::command]
pub async fn close_quick(window: WebviewWindow) -> Result<(), String> {
    window_epoch(window.label())?;
    window.destroy().map_err(|_| "无法关闭快捷搜索".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{Library, ORIGINAL, Preferences};
    use serde_json::{Value, json};
    use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};

    #[test]
    fn global_shortcut_uses_the_platform_command_key() {
        let command = if cfg!(target_os = "macos") {
            Modifiers::SUPER
        } else {
            Modifiers::CONTROL
        };
        let shortcut: Shortcut = SHORTCUT.parse().unwrap();
        assert!(shortcut.matches(command | Modifiers::ALT, Code::KeyK));
    }

    #[test]
    fn only_the_quick_window_can_issue_the_limited_requests() {
        assert_eq!(window_epoch(&label(10)).unwrap(), 10);
        for name in ["main", "quick", "quick-", "quick-1.5", "quick-42-more"] {
            assert!(window_epoch(name).is_err());
        }
        for request in [
            json!({"action":"reveal","id":"demo"}),
            json!({"action":"detail","id":"demo"}),
            json!({"action":"delete","id":"demo"}),
            json!({"action":"trash"}),
            json!({"action":"restoreEntry","id":"demo"}),
            json!({"action":"purge","id":"demo"}),
            json!({"action":"verifyBackup","password":"test"}),
            json!({"action":"confirmRecords"}),
            json!({"action":"unlock","name":ORIGINAL,"password":"test"}),
            json!({"action":"unlockTouchId","name":ORIGINAL}),
            json!({"action":"touchIdStatus","name":ORIGINAL}),
            json!({"action":"enableTouchId","password":"test"}),
            json!({"action":"disableTouchId"}),
            json!({"action":"search","query":"","session":2}),
            json!({"action":"copy","id":"demo","field":"notes"}),
            json!({"action":"totp","id":"demo"}),
            json!({"action":"copy","id":"demo","field":"totp"}),
        ] {
            assert!(serde_json::from_value::<QuickRequest>(request).is_err());
        }
    }

    #[test]
    fn quick_window_and_results_use_the_saved_theme_after_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Session::new(Library::new(dir.path().to_owned()).unwrap());
        let master = || Zeroizing::new(String::from("test master password"));
        let configure = |s: &mut Session, theme| {
            let preferences = Preferences {
                theme,
                ..Preferences::default()
            };
            s.execute(
                s.active_epoch().unwrap(),
                Request::Configure { preferences },
                None,
            )
            .unwrap();
        };
        let mut s = open();
        let status = s.reset().unwrap();
        s.execute(status.session, Request::Create { password: master() }, None)
            .unwrap();
        configure(&mut s, Theme::Dark);
        drop(s);

        let mut s = open();
        let status = s.reset().unwrap();
        assert!(matches!(status.preferences.theme, Theme::Dark));
        assert!(prepare_open(&mut s, status.session).is_err());
        s.execute(
            status.session,
            Request::Unlock {
                name: ORIGINAL.to_owned(),
                password: master(),
            },
            None,
        )
        .unwrap();
        let epoch = s.active_epoch().unwrap();
        let check = |s: &mut Session, theme, background| {
            assert_eq!(prepare_open(s, epoch).unwrap(), (theme, background));
            let search = QuickRequest::Search {
                query: String::new().into(),
            };
            let reply = serde_json::to_value(execute(s, epoch, search).unwrap()).unwrap();
            assert_eq!(reply["theme"], theme);
        };
        check(&mut s, "dark", Color(0x1a, 0x24, 0x24, 255));
        configure(&mut s, Theme::Light);
        check(&mut s, "light", Color(255, 255, 255, 255));
    }

    #[test]
    fn results_omit_private_fields_and_expired_windows_cannot_search_or_copy() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(Library::new(dir.path().to_owned()).unwrap());
        let status = s.reset().unwrap();
        let search = || QuickRequest::Search {
            query: "internal-tag".to_owned().into(),
        };
        assert!(execute(&mut s, status.session, search()).is_err());
        let master = || Zeroizing::new(String::from("test master password"));
        s.execute(status.session, Request::Create { password: master() }, None)
            .unwrap();
        let epoch = s.active_epoch().unwrap();
        for user in ["work", "home"] {
            let save = json!({"action":"save","input":{
                "id":null, "title":"Demo", "url":"https://demo.test", "username":user,
                "password":"fake-password", "notes":"secret notes", "category":"private",
                "tags":["internal-tag"], "favorite":false
            }});
            s.execute(epoch, serde_json::from_value(save).unwrap(), None)
                .unwrap();
        }
        let reply: Value = serde_json::to_value(execute(&mut s, epoch, search()).unwrap()).unwrap();
        let hits = reply["entries"].as_array().unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0]["username"], "home");
        assert_eq!(hits[1]["username"], "work");
        assert_eq!(reply["theme"], "light");
        for key in ["notes", "password", "category", "tags", "totp", "hasTotp"] {
            assert!(!hits[0].as_object().unwrap().contains_key(key));
        }
        let copy = || QuickRequest::Copy {
            id: hits[0]["id"].as_str().unwrap().to_owned(),
            field: QuickField::Password,
        };
        let id = hits[0]["id"].as_str().unwrap().to_owned();
        s.execute(epoch, Request::Delete { id }, None).unwrap();
        let remaining = serde_json::to_value(execute(&mut s, epoch, search()).unwrap()).unwrap();
        assert_eq!(remaining["entries"], json!([hits[1]]));
        let locked = s.reset().unwrap();
        assert!(matches!(execute(&mut s, epoch, copy()), Err(e) if e == EXPIRED));
        s.execute(
            locked.session,
            Request::Unlock {
                name: ORIGINAL.to_owned(),
                password: master(),
            },
            None,
        )
        .unwrap();
        for request in [search(), copy(), QuickRequest::Activity] {
            assert!(matches!(execute(&mut s, epoch, request), Err(e) if e == "会话已切换"));
        }
        let next = s.active_epoch().unwrap();
        assert!(execute(&mut s, next, search()).is_ok());
    }
}
