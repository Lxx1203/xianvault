import AppKit

// 分布式中心只收发本次测试的随机名称，绝不向其他应用模拟系统锁屏。
let name = Notification.Name("app.xianvault.test.\(UUID().uuidString)")
let workspace = NotificationCenter()
var count = 0
let testObserver = SystemLockObserver({ count += 1 }, workspace: workspace, lockName: name)
workspace.post(name: NSWorkspace.didWakeNotification, object: nil)
precondition(count == 0)
workspace.post(name: NSWorkspace.willSleepNotification, object: nil)
precondition(count == 1)
workspace.post(name: NSWorkspace.sessionDidResignActiveNotification, object: nil)
precondition(count == 2)
DistributedNotificationCenter.default().postNotificationName(
    name, object: nil, userInfo: nil, deliverImmediately: true)
let deadline = Date(timeIntervalSinceNow: 3)
while count == 2 && Date() < deadline {
    RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.02))
}
precondition(count == 3)
