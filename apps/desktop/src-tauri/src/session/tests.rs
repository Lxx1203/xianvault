//! 以实际 IPC 字段和会话编号验证锁定边界。文件对话框通过临时路径代替。
use super::*;
use serde_json::{Value, json};
use std::fs;

fn send(s: &mut Session, epoch: u32, request: Value, file: Option<&Path>) -> Result<Value, String> {
    let request = serde_json::from_value(request).unwrap();
    let response = s.execute(epoch, request, file)?;
    Ok(serde_json::to_value(response).unwrap())
}

const MASTER: &str = "test master password";

fn unlock(s: &mut Session) -> u32 {
    let epoch = s.epoch;
    let opened = send(
        s,
        epoch,
        json!({"action":"unlock","name":ORIGINAL,"password":MASTER}),
        None,
    )
    .unwrap();
    assert!(opened["entries"].is_array());
    s.epoch
}

fn create(s: &mut Session) -> u32 {
    let status = s.reset().unwrap();
    assert!(status.vaults.is_empty());
    let opened = send(
        s,
        status.session,
        json!({"action":"create","password":MASTER}),
        None,
    )
    .unwrap();
    assert_eq!(opened["status"]["vaultName"], ORIGINAL);
    assert_eq!(opened["status"]["preferences"]["idleMinutes"], 5);
    assert_eq!(opened["status"]["session"], s.epoch);
    s.epoch
}

#[test]
fn expired_and_replaced_sessions_cannot_read_or_change_credentials() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(Library::new(dir.path().to_owned()).unwrap());
    let epoch = create(&mut s);
    let saved = send(&mut s, epoch, json!({"action":"save","input":{
        "id":null,"title":"示例","url":"https://demo.test","username":"reader",
        "password":"example credential","notes":"笔记","category":"工作","tags":["demo"],"favorite":true
    }}), None).unwrap();
    assert_eq!(saved["entries"][0]["title"], "示例");
    assert!(!saved.to_string().contains("example credential"));
    let reveal = json!({"action":"reveal","id":saved["id"]});
    assert!(send(&mut s, epoch, reveal.clone(), None).unwrap() == "example credential");
    let locked = s.reset().unwrap();
    assert!(!locked.vaults.is_empty());
    assert!(send(&mut s, locked.session, reveal.clone(), None).is_err());
    let next = unlock(&mut s);
    for command in [
        reveal.clone(),
        json!({"action":"search","query":""}),
        json!({"action":"detail","id":saved["id"]}),
        json!({"action":"copy","field":"password","id":saved["id"]}),
        json!({"action":"totp","id":saved["id"]}),
        json!({"action":"copy","field":"totp","id":saved["id"]}),
        json!({"action":"delete","id":saved["id"]}),
        json!({"action":"trash"}),
        json!({"action":"restoreEntry","id":saved["id"]}),
        json!({"action":"purge","id":saved["id"]}),
        json!({"action":"verifyBackup","password":MASTER}),
    ] {
        assert_eq!(
            send(&mut s, epoch, command, None).unwrap_err(),
            "会话已切换"
        );
    }
    assert!(send(&mut s, next, reveal.clone(), None).is_ok());
    s.last_activity.clock -= Duration::from_secs(300);
    // 用户刚唤醒机器时产生的事件不能让已过期会话续期。
    assert_eq!(
        send(&mut s, next, json!({"action":"activity"}), None).unwrap_err(),
        EXPIRED
    );
    assert!(s.active.is_none());
    let next = unlock(&mut s);
    s.last_activity.wall -= Duration::from_secs(300);
    assert_eq!(s.tick(), Some(next));
    assert!(s.tick().is_none());
    assert!(send(&mut s, next, reveal, None).is_err());
}

#[test]
fn totp_is_scoped_to_the_active_session_and_refresh_does_not_reset_idle_lock() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(Library::new(dir.path().to_owned()).unwrap());
    let epoch = create(&mut s);
    let secret = "JBSWY3DPEHPK3PXP";
    let save = json!({"action":"save","input":{
        "title":"示例","url":"","username":"","password":"example credential",
        "notes":"","category":"","tags":[],"favorite":false,"totp":secret
    }});
    let saved = send(&mut s, epoch, save, None).unwrap();
    assert!(!saved.to_string().contains(secret));
    assert!(saved["entries"][0].get("hasTotp").is_none());
    let id = &saved["id"];
    let detail = send(&mut s, epoch, json!({"action":"detail","id":id}), None).unwrap();
    assert_eq!(detail["hasTotp"], true);
    assert!(detail.get("totp").is_none());
    assert!(!detail.to_string().contains(secret));
    let read = json!({"action":"totp","id":id});
    let copy = json!({"action":"copy","field":"totp","id":id});
    s.last_activity.clock -= Duration::from_secs(250);
    let before = unix_seconds().unwrap();
    let result = send(&mut s, epoch, read.clone(), None).unwrap();
    assert_eq!(result.as_object().unwrap().len(), 3);
    let code = result["code"].as_str().unwrap();
    assert!(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()));
    assert_eq!(result["period"], 30);
    let expiry = result["expiresAt"].as_u64().unwrap();
    assert!(expiry > before && expiry <= unix_seconds().unwrap() + 30);
    s.last_activity.clock -= Duration::from_secs(50);
    assert_eq!(
        send(&mut s, epoch, read.clone(), None).unwrap_err(),
        EXPIRED
    );
    let locked = s.epoch;
    for request in [read, copy] {
        assert_eq!(send(&mut s, locked, request, None).unwrap_err(), EXPIRED);
    }
}

#[test]
fn restoring_cannot_replace_original_or_reopen_a_locked_session() {
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join("demo.xvbackup");
    let restore = json!({"action":"restore","password":MASTER});
    let mut s = Session::new(Library::new(dir.path().to_owned()).unwrap());
    let epoch = create(&mut s);
    send(&mut s, epoch, json!({"action":"backup"}), Some(&backup)).unwrap();
    let original = fs::read(dir.path().join(ORIGINAL)).unwrap();
    assert_eq!(send(&mut s, epoch, restore.clone(), None).unwrap(), false);
    let corrupt = dir.path().join("broken.xvbackup");
    fs::write(&corrupt, b"broken").unwrap();
    assert!(send(&mut s, epoch, restore.clone(), Some(&corrupt)).is_err());
    assert!(s.active.is_some());
    let locked = s.reset().unwrap();
    assert_eq!(locked.vaults.len(), 1);
    assert_eq!(
        send(&mut s, epoch, restore.clone(), Some(&backup)).unwrap_err(),
        EXPIRED
    );
    let restored = send(&mut s, locked.session, restore, Some(&backup)).unwrap();
    assert_eq!(restored["status"]["vaults"].as_array().unwrap().len(), 2);
    assert_ne!(restored["status"]["vaultName"], ORIGINAL);
    assert_eq!(fs::read(dir.path().join(ORIGINAL)).unwrap(), original);
    s.lock();
    drop(s);
    let mut s = Session::new(Library::new(dir.path().to_owned()).unwrap());
    let status = s.reset().unwrap();
    assert_eq!(status.vault_name.unwrap(), restored["status"]["vaultName"]);
    unlock(&mut s);
}

#[test]
fn parameters_do_not_grant_filesystem_access() {
    for request in [
        json!({"action":"restore","password":MASTER,"path":"/tmp/example"}),
        json!({"action":"verifyBackup","password":MASTER,"path":"/tmp/example"}),
        json!({"action":"unlockTouchId","name":ORIGINAL,"key":[0,0]}),
        json!({"action":"enableTouchId","password":MASTER,"handle":[1,2,3]}),
        json!({"action":"copy","id":"id","field":"notes"}),
        json!({"action":"totp","id":"id","time":1234567890}),
        json!({"action":"copy","id":"id","field":"totp","code":"123456"}),
        json!({"action":"configure","preferences":{"idleMinutes":1,"clipboardSeconds":0,"theme":"invalid"}}),
    ] {
        assert!(serde_json::from_value::<Request>(request).is_err());
    }
}

#[test]
fn backup_names_are_sortable_and_platform_safe() {
    let then = time::OffsetDateTime::from_unix_timestamp(1_704_067_200).unwrap();
    assert_eq!(
        crate::backup_filename(then),
        "XianVault-20240101-000000-000Z.xvbackup"
    );
    assert!(crate::backup_filename(then) < crate::backup_filename(then + Duration::from_millis(1)));
}

#[test]
fn backup_time_follows_successful_exports_of_each_local_vault() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("example.xvbackup");
    let mut s = Session::new(Library::new(dir.path().to_owned()).unwrap());
    let epoch = create(&mut s);
    let export = json!({"action":"backup"});
    assert_eq!(send(&mut s, epoch, export.clone(), None).unwrap(), false);
    assert_eq!(s.library.last_backup(), None);
    let saved = send(&mut s, epoch, export.clone(), Some(&file)).unwrap();
    assert_eq!(saved["recorded"], true);
    let time = saved["savedAt"].as_u64().unwrap();
    assert_eq!(s.library.last_backup(), Some(time));
    let opened = send(
        &mut s,
        epoch,
        json!({"action":"restore","password":MASTER}),
        Some(&file),
    )
    .unwrap();
    assert!(opened["lastBackup"].is_null());
    let restored = s.epoch;
    assert!(send(&mut s, restored, export, Some(&file)).is_err());
    assert_eq!(s.library.last_backup(), None);
    s.library
        .set_preferences(Preferences {
            idle_minutes: 1,
            ..Preferences::default()
        })
        .unwrap();
    drop(s);
    let mut s = Session::new(Library::new(dir.path().to_owned()).unwrap());
    let epoch = s.reset().unwrap().session;
    let original = send(
        &mut s,
        epoch,
        json!({"action":"unlock","name":ORIGINAL,"password":MASTER}),
        None,
    )
    .unwrap();
    assert_eq!(original["lastBackup"], time);
    assert_eq!(original["status"]["preferences"]["idleMinutes"], 1);
}

#[test]
fn backup_file_remains_usable_if_the_local_timestamp_cannot_be_saved() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("example.xvbackup");
    let mut s = Session::new(Library::new(dir.path().to_owned()).unwrap());
    let epoch = create(&mut s);
    let settings = dir.path().join("settings.json");
    fs::remove_file(&settings).unwrap();
    fs::create_dir(&settings).unwrap();
    let saved = send(&mut s, epoch, json!({"action":"backup"}), Some(&file)).unwrap();
    assert_eq!(saved["recorded"], false);
    assert_eq!(Vault::verify_backup(&file, MASTER).unwrap().entries, 0);
}

#[test]
fn trash_and_verification_keep_the_active_vault_and_locked_state() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("example.xvbackup");
    let mut s = Session::new(Library::new(dir.path().to_owned()).unwrap());
    let epoch = create(&mut s);
    let saved = send(
        &mut s,
        epoch,
        json!({"action":"save","input":{
            "title":"测试条目","url":"","username":"user","password":"test-only",
            "notes":"只在详情显示","category":"","tags":[],"favorite":true
        }}),
        None,
    )
    .unwrap();
    let id = &saved["id"];
    let delete = json!({"action":"delete","id":id});
    let purge = json!({"action":"purge","id":id});
    let trash = json!({"action":"trash"});
    let verify = json!({"action":"verifyBackup","password":MASTER});
    assert!(send(&mut s, epoch, purge.clone(), None).is_err());
    let moved = send(&mut s, epoch, delete.clone(), None).unwrap();
    assert_eq!(moved, json!({"entries":[],"trashCount":1}));
    let list = send(&mut s, epoch, trash.clone(), None).unwrap();
    assert_eq!(list, saved["entries"]);
    assert!(send(&mut s, epoch, json!({"action":"detail","id":id}), None).is_err());
    send(&mut s, epoch, json!({"action":"backup"}), Some(&file)).unwrap();
    let restored = send(
        &mut s,
        epoch,
        json!({"action":"restoreEntry","id":id}),
        None,
    )
    .unwrap();
    assert_eq!(restored["entries"], saved["entries"]);
    assert_eq!(restored["trashCount"], 0);
    let counts = json!({"entries":0,"trashed":1});
    assert_eq!(
        send(&mut s, epoch, verify.clone(), Some(&file)).unwrap(),
        counts
    );
    assert_eq!(s.active_epoch(), Some(epoch));
    assert_eq!(send(&mut s, epoch, verify.clone(), None).unwrap(), false);
    assert!(
        send(
            &mut s,
            epoch,
            json!({"action":"verifyBackup","password":"wrong password"}),
            Some(&file)
        )
        .is_err()
    );
    send(&mut s, epoch, delete, None).unwrap();
    assert_eq!(
        send(&mut s, epoch, purge, None).unwrap(),
        json!({"entries":[],"trashCount":0})
    );
    let locked = s.reset().unwrap();
    assert!(send(&mut s, locked.session, trash, None).is_err());
    assert_eq!(
        send(&mut s, locked.session, verify, Some(&file)).unwrap(),
        counts
    );
    assert!(s.active_epoch().is_none());
    assert_eq!(s.epoch, locked.session);
    assert_eq!(s.library.status(s.epoch).unwrap().vaults, [ORIGINAL]);
}

#[test]
fn touch_id_status_only_exposes_flags_for_a_local_vault() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(Library::new(dir.path().to_owned()).unwrap());
    let epoch = create(&mut s);
    let status = |name| json!({"action":"touchIdStatus", "name":name});
    let result = send(&mut s, epoch, status(ORIGINAL), None).unwrap();
    assert_eq!(result.as_object().unwrap().len(), 2);
    assert!(result["available"].is_boolean());
    assert_eq!(result["enabled"], false);
    assert!(send(&mut s, epoch, status("../other.sqlite3"), None).is_err());
    let locked = s.reset().unwrap();
    assert!(send(&mut s, epoch, status(ORIGINAL), None).is_err());
    assert!(
        send(
            &mut s,
            locked.session,
            json!({"action":"disableTouchId"}),
            None
        )
        .is_err()
    );
    assert!(send(&mut s, locked.session, status(ORIGINAL), None).is_ok());
}

#[test]
fn damaged_entries_open_read_only_and_healthy_vaults_get_backup_reminders() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(Library::new(dir.path().to_owned()).unwrap());
    let epoch = create(&mut s);
    let open = |s: &mut Session| {
        let epoch = s.reset().unwrap().session;
        let request = json!({"action":"unlock","name":ORIGINAL,"password":MASTER});
        send(s, epoch, request, None).unwrap()
    };
    let save = |title| {
        json!({"action":"save","input":{
            "title":title,"url":"","username":"","password":"test-only","notes":"",
            "category":"","tags":[],"favorite":false
        }})
    };
    let snooze = json!({"action":"snoozeBackup"});
    send(&mut s, epoch, save("完好"), None).unwrap();
    let broken = send(&mut s, epoch, save("损坏"), None).unwrap();

    let opened = open(&mut s);
    assert_eq!(opened["backupDue"], true);
    assert_eq!(opened["damagedCount"], 0);
    let epoch = s.epoch;
    assert_eq!(send(&mut s, epoch, snooze.clone(), None).unwrap(), true);
    assert_eq!(open(&mut s)["backupDue"], false);
    s.library.forget_backup_time(ORIGINAL);
    assert_eq!(open(&mut s)["backupDue"], true);
    let file = dir.path().join("example.xvbackup");
    let epoch = s.epoch;
    send(&mut s, epoch, json!({"action":"backup"}), Some(&file)).unwrap();
    assert_eq!(open(&mut s)["backupDue"], false);
    let epoch = s.epoch;
    let restore = json!({"action":"restore","password":MASTER});
    let restored = send(&mut s, epoch, restore, Some(&file)).unwrap();
    assert!(restored["lastBackup"].is_null());
    assert_eq!(restored["backupDue"], false);
    s.library.forget_backup_time(ORIGINAL);
    let locked = s.reset().unwrap().session;
    assert_eq!(send(&mut s, locked, snooze, None).unwrap_err(), EXPIRED);

    // 用另一条目的有效密文覆盖，使这一条无法通过认证。
    let path = dir.path().join(ORIGINAL);
    let id = broken["id"].as_str().unwrap();
    let mut store = xianvault_storage::Store::open(&path).unwrap();
    store.update(id, &[0; 64], &[1]).unwrap();
    drop(store);
    let opened = open(&mut s);
    assert_eq!(opened["integrityWarning"], "damaged");
    assert_eq!(opened["damagedCount"], 1);
    assert_eq!(opened["backupDue"], false);
    assert_eq!(opened["entries"].as_array().unwrap().len(), 1);
    assert_eq!(opened["entries"][0]["title"], "完好");
    assert!(s.needs_record_review());
    let epoch = s.epoch;
    for request in [
        save("新条目"),
        json!({"action":"confirmRecords"}),
        json!({"action":"backup"}),
    ] {
        let target = dir.path().join("partial.xvbackup");
        let error = send(&mut s, epoch, request, Some(&target)).unwrap_err();
        assert!(error.contains("从备份恢复"));
        assert!(!target.exists());
    }
}
