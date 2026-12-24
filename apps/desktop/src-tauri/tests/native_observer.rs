#![cfg(target_os = "macos")]

// 编译、运行 Swift 测试需要启动子进程。独立运行，避免子进程继承并发会话测试的实例锁。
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
