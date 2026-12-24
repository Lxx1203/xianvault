import AppKit

final class SystemLockObserver: NSObject {
    private let callback: @convention(c) () -> Void

    init(_ callback: @escaping @convention(c) () -> Void,
         workspace: NotificationCenter = NSWorkspace.shared.notificationCenter,
         lockName: Notification.Name = Notification.Name("com.apple.screenIsLocked")) {
        self.callback = callback
        super.init()
        for name in [NSWorkspace.willSleepNotification, NSWorkspace.sessionDidResignActiveNotification] {
            workspace.addObserver(self, selector: #selector(lock), name: name, object: nil)
        }
        // 锁屏不一定切换登录会话。后台挂起时也应立刻处理这条分布式通知。
        DistributedNotificationCenter.default().addObserver(
            self, selector: #selector(lock), name: lockName, object: nil,
            suspensionBehavior: .deliverImmediately)
    }

    @objc private func lock(_ notification: Notification) {
        callback()
    }
}

// 与应用同寿命，在 Tauri 启动时由主线程注册一次。
private var observer: SystemLockObserver?

@_cdecl("xianvault_watch_system_lock")
public func watchSystemLock(_ callback: @escaping @convention(c) () -> Void) {
    observer = SystemLockObserver(callback)
}
