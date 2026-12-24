use gio::{BusType, Cancellable, DBusSignalFlags, bus_get_sync};
use tauri::{AppHandle, Manager};

pub(super) fn register(app: &AppHandle) {
    // GTK 主循环负责分发通知。只接受来自相应服务的信号，忽略解锁和唤醒。
    let mut subscriptions = Vec::new();
    for (bus, sender, interface, signal) in [
        (
            BusType::System,
            "org.freedesktop.login1",
            "org.freedesktop.login1.Manager",
            "PrepareForSleep",
        ),
        (
            BusType::Session,
            "org.freedesktop.ScreenSaver",
            "org.freedesktop.ScreenSaver",
            "ActiveChanged",
        ),
        (
            BusType::Session,
            "org.gnome.ScreenSaver",
            "org.gnome.ScreenSaver",
            "ActiveChanged",
        ),
    ] {
        let Ok(connection) = bus_get_sync(bus, Cancellable::NONE) else {
            eprintln!("无法连接 D-Bus，未监听 {interface}.{signal}");
            continue;
        };
        subscriptions.push(connection.subscribe_to_signal(
            Some(sender),
            Some(interface),
            Some(signal),
            None,
            None,
            DBusSignalFlags::NONE,
            |event| {
                if event.parameters.get::<(bool,)>() == Some((true,)) {
                    super::lock();
                }
            },
        ));
    }
    app.manage(subscriptions);
}
