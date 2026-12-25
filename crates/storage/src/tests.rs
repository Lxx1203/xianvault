use super::*;
use std::fs;
use std::time::Duration;
use tempfile::tempdir;

fn fixture() -> Snapshot {
    Snapshot {
        header: vec![1; 64],
        records: vec![("id-1".into(), vec![2; 48])],
    }
}

#[test]
fn writes_survive_reopen_and_invalid_updates_do_not_change_data() {
    fn assert_send<T: Send>() {}
    assert_send::<Store>();

    let dir = tempdir().unwrap();
    let path = dir.path().join("测试库.sqlite");
    let mut store = Store::create_with_seal(&path, &fixture(), Some(&[9])).unwrap();
    store.insert("id-2", &[3; 55], &[1]).unwrap();
    store.delete("id-1", &[2]).unwrap();
    store.update("id-2", &[4; 56], &[3]).unwrap();
    store.replace_header(&[5; 65]).unwrap();
    assert_eq!(store.insert("id-2", &[6], &[4]), Err(Error::Conflict));
    assert_eq!(store.update("id-3", &[7], &[5]), Err(Error::MissingRecord));
    assert_eq!(store.delete("id-3", &[6]), Err(Error::MissingRecord));
    assert_eq!(store.replace_header(&[]), Err(Error::InvalidData));
    assert_eq!(
        store.update("id-2", &vec![0; MAX_BLOB_BYTES + 1], &[7]),
        Err(Error::TooLarge),
    );
    drop(store);
    let (snapshot, seal, _) = Store::open(&path).unwrap().snapshot_with_seal().unwrap();
    assert_eq!(seal, Some(vec![3]));
    assert_eq!(snapshot.header, vec![5; 65]);
    assert_eq!(snapshot.records, vec![("id-2".into(), vec![4; 56])]);
}

#[test]
fn seal_and_records_roll_back_together_on_any_write_failure() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("atomic.sqlite");
    let mut store = Store::create_with_seal(&path, &fixture(), Some(&[5])).unwrap();
    // 校验写入出错时前面的条目修改也必须撤销。
    assert_eq!(store.insert("id-2", &[6], &[]), Err(Error::InvalidData));
    assert_eq!(store.update("id-1", &[6], &[]), Err(Error::InvalidData));
    assert_eq!(store.delete("id-1", &[]), Err(Error::InvalidData));
    // 两项都已写入但 COMMIT 失败。
    store.db.busy_timeout(Duration::ZERO).unwrap();
    let reader = Store::open(&path).unwrap();
    let read = reader.read_transaction().unwrap();
    assert_eq!(read_seal(&read).unwrap(), Some(vec![5]));
    assert_eq!(store.update("id-1", &[7], &[8]), Err(Error::Conflict));
    read.commit().unwrap();
    let (snapshot, seal, _) = Store::open(&path).unwrap().snapshot_with_seal().unwrap();
    assert_eq!(snapshot.records, fixture().records);
    assert_eq!(seal, Some(vec![5]));
}

#[test]
fn record_writes_cannot_create_or_repair_the_seal() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("missing.sqlite");
    let mut store = Store::create(&path, &fixture()).unwrap();
    for schema in [
        "",
        "CREATE TABLE record_integrity (x INTEGER)",
        "DROP TABLE record_integrity;
         CREATE TABLE record_integrity (id INTEGER, seal BLOB);
         INSERT INTO record_integrity VALUES (1, X'01'), (1, X'02');",
        "DROP TABLE record_integrity; CREATE VIEW record_integrity AS SELECT 1 AS id",
    ] {
        store.db.execute_batch(schema).unwrap();
        let before = fs::read(&path).unwrap();
        assert!(store.insert("id-2", &[3], &[4]).is_err());
        assert!(store.update("id-1", &[3], &[4]).is_err());
        assert!(store.delete("id-1", &[4]).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
    }
}

#[test]
fn failed_seal_rebuild_restores_original_table_rows_and_triggers() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("rebuild.sqlite");
    let mut store = Store::create(&path, &fixture()).unwrap();
    store.db.busy_timeout(Duration::ZERO).unwrap();
    store
        .db
        .execute_batch(
            "CREATE TABLE record_integrity (x INTEGER);
             INSERT INTO record_integrity VALUES (42);
             CREATE TRIGGER attached AFTER INSERT ON record_integrity BEGIN SELECT 1; END;",
        )
        .unwrap();
    let before = fs::read(&path).unwrap();
    // 保持读锁，直到删除原表、重建及写入均已执行，令 COMMIT 失败。
    let reader = Store::open(&path).unwrap();
    let read = reader.read_transaction().unwrap();
    assert_eq!(read_seal(&read).unwrap(), Some(vec![]));
    assert_eq!(store.establish_seal(&[1]), Err(Error::Conflict));
    read.commit().unwrap();
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(reader.snapshot_with_seal().unwrap().1, Some(vec![]));
    store.establish_seal(&[1]).unwrap();
    assert_eq!(store.snapshot_with_seal().unwrap().1, Some(vec![1]));
}

#[test]
fn failed_restore_leaves_no_partial_database_and_never_replaces_an_existing_file() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault");
    assert!(Store::open(&path).is_err());
    assert!(!path.exists());

    let mut broken = fixture();
    broken.records.push(broken.records[0].clone());
    assert!(matches!(
        Store::create(&path, &broken),
        Err(Error::Conflict)
    ));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);

    fs::write(&path, b"existing").unwrap();
    assert!(matches!(
        Store::create(&path, &fixture()),
        Err(Error::AlreadyExists)
    ));
    assert_eq!(fs::read(&path).unwrap(), b"existing");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn interrupted_write_is_recovered_on_open() {
    // 子进程中强制 SQLite 将未提交的脏页写入文件，直接退出以跳过 Rust 析构和显式回滚。
    const CHILD: &str = "XIANVAULT_TEST_INTERRUPT";
    if let Some(path) = std::env::var_os(CHILD) {
        let mut store = Store::create(Path::new(&path), &fixture()).unwrap();
        store.db.pragma_update(None, "cache_size", 1).unwrap();
        store.establish_seal(&[7; 72]).unwrap();
        let tx = store.write_transaction().unwrap();
        tx.execute("UPDATE vault SET header = X'00'", []).unwrap();
        tx.execute("UPDATE records SET ciphertext = zeroblob(65536)", [])
            .unwrap();
        write_seal(&tx, &[8; 72]).unwrap();
        std::process::exit(0);
    }
    let dir = tempdir().unwrap();
    let path = dir.path().join("interrupted.sqlite");
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::interrupted_write_is_recovered_on_open"])
        .env(CHILD, &path)
        .output()
        .unwrap();
    assert!(child.status.success(), "{child:?}");
    assert!(dir.path().join("interrupted.sqlite-journal").exists());
    let (snapshot, seal, _) = Store::open(&path).unwrap().snapshot_with_seal().unwrap();
    assert_eq!(seal, Some(vec![7; 72]));
    assert_eq!(snapshot.header, fixture().header);
    assert_eq!(snapshot.records, fixture().records);
}

#[test]
fn unreadable_rows_are_counted_without_hiding_the_rest() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("damaged.sqlite");
    let mut snapshot = fixture();
    // 长密文跨多个溢出页，便于破坏其中的页链而不影响同一叶子页里的其他行。
    snapshot.records.push(("id-2".into(), vec![0xa7; 20_000]));
    snapshot.records.push(("id-3".into(), vec![4; 48]));
    drop(Store::create_with_seal(&path, &snapshot, Some(&[5])).unwrap());
    let healthy = [snapshot.records[0].clone(), snapshot.records[2].clone()];

    let original = fs::read(&path).unwrap();
    let raw = Connection::open(&path).unwrap();
    for change in ["X''", "zeroblob(2 * 1024 * 1024)"] {
        raw.execute(
            &format!("UPDATE records SET ciphertext = {change} WHERE id = 'id-2'"),
            [],
        )
        .unwrap();
        let store = Store::open(&path).unwrap();
        let (loaded, seal, unreadable) = store.snapshot_with_seal().unwrap();
        assert_eq!(loaded.records, healthy);
        assert_eq!((seal, unreadable), (Some(vec![5]), 1));
        assert!(matches!(store.snapshot(), Err(Error::InvalidData)));
    }
    drop(raw);

    let mut bytes = original;
    let page = 4096;
    let overflow = (0..bytes.len() / page)
        .map(|n| n * page)
        .find(|&start| bytes[start + 4..start + page].iter().all(|&b| b == 0xa7))
        .unwrap();
    bytes[overflow..overflow + 4].copy_from_slice(&u32::MAX.to_be_bytes());
    fs::write(&path, bytes).unwrap();
    let mut store = Store::open(&path).unwrap();
    // 重复读取确认事务已正常结束，之后仍可修改主密码。
    for _ in 0..2 {
        let (loaded, _, unreadable) = store.snapshot_with_seal().unwrap();
        assert_eq!(loaded.records, healthy);
        assert_eq!(unreadable, 1);
    }
    store.replace_header(&[8; 64]).unwrap();
}

#[test]
fn unknown_version_is_preserved() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault");
    let store = Store::create(&path, &fixture()).unwrap();
    store.db.pragma_update(None, "user_version", 500).unwrap();
    drop(store);
    let original = fs::read(&path).unwrap();
    assert!(matches!(Store::open(&path), Err(Error::UnsupportedVersion)));
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn stale_connection_cannot_write_or_back_up_a_different_session() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault");
    let mut first = Store::create(&path, &fixture()).unwrap();
    let mut second = Store::open(&path).unwrap();
    second.snapshot().unwrap();
    first.replace_header(&[7; 44]).unwrap();
    assert_eq!(second.update("id-1", &[9], &[8]), Err(Error::Conflict));
    assert!(matches!(second.snapshot(), Err(Error::Conflict)));
    let snapshot = first.snapshot().unwrap();
    assert_eq!(snapshot.header, vec![7; 44]);
    assert_eq!(snapshot.records, fixture().records);
}

#[test]
fn device_unlock_is_lazy_and_does_not_modify_unregistered_v1_vaults() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("v1.sqlite");
    let mut store = Store::create(&path, &fixture()).unwrap();
    assert!(!store.db.table_exists(None, "device_unlock").unwrap());
    store.replace_header(&[3]).unwrap();
    assert!(!store.db.table_exists(None, "device_unlock").unwrap());
    let original = fs::read(&path).unwrap();

    // 既有 v1 只有 vault 和 records，读取和关闭设备授权都不应影响其他会话。
    let mut reopened = Store::open(&path).unwrap();
    assert_eq!(reopened.device_unlock(), Ok(None));
    reopened.clear_device_unlock().unwrap();
    assert_eq!(
        reopened.set_device_unlock(&[], &[1]),
        Err(Error::InvalidData)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(store.device_unlock(), Ok(None));
    reopened.set_device_unlock(&[1], &[2]).unwrap();
    assert_eq!(
        reopened
            .db
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        1
    );
}

#[test]
fn device_unlock_survives_reopen_and_stays_out_of_snapshots() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault");
    let mut store = Store::create(&path, &fixture()).unwrap();
    let handle = vec![0x91; MAX_DEVICE_FIELD_BYTES];
    let wrapped = vec![0x82; MAX_DEVICE_FIELD_BYTES];
    store.set_device_unlock(&[1], &[2]).unwrap();
    store.set_device_unlock(&handle, &wrapped).unwrap();
    drop(store);

    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.device_unlock().unwrap(), Some((handle, wrapped)));
    let snapshot = store.snapshot().unwrap();
    assert_eq!(snapshot.header, fixture().header);
    assert_eq!(snapshot.records, fixture().records);
    let restored = Store::create(&dir.path().join("restored"), &snapshot).unwrap();
    assert_eq!(restored.device_unlock(), Ok(None));
    assert!(!restored.db.table_exists(None, "device_unlock").unwrap());

    store.clear_device_unlock().unwrap();
    let observer = Store::open(&path).unwrap();
    assert_eq!(observer.device_unlock(), Ok(None));
    store.clear_device_unlock().unwrap();
    assert_eq!(observer.device_unlock(), Ok(None));
    store.set_device_unlock(&[3], &[4]).unwrap();
    assert_eq!(store.device_unlock(), Ok(Some((vec![3], vec![4]))));
}

#[test]
fn invalid_device_fields_cannot_replace_an_existing_registration() {
    let dir = tempdir().unwrap();
    let mut store = Store::create(&dir.path().join("vault"), &fixture()).unwrap();
    store.set_device_unlock(&[1], &[2]).unwrap();
    for (field, error) in [
        (vec![], Error::InvalidData),
        (vec![0; MAX_DEVICE_FIELD_BYTES + 1], Error::TooLarge),
    ] {
        assert_eq!(store.set_device_unlock(&field, &[4]).unwrap_err(), error);
        assert_eq!(store.set_device_unlock(&[3], &field).unwrap_err(), error);
    }
    assert_eq!(store.device_unlock(), Ok(Some((vec![1], vec![2]))));
}

#[test]
fn malformed_registrations_are_rejected_but_can_be_disabled() {
    let dir = tempdir().unwrap();
    let mut store = Store::create(&dir.path().join("vault"), &fixture()).unwrap();
    // 模拟约束缺失的外部文件，不能只依赖 CREATE TABLE 中的检查。
    store
        .db
        .execute_batch("CREATE TABLE device_unlock (id, handle, wrapped)")
        .unwrap();
    for (values, error) in [
        ("(2, X'01', X'02')", Error::InvalidData),
        ("('1', X'01', X'02')", Error::InvalidData),
        ("(1, NULL, X'02')", Error::InvalidData),
        ("(1, X'01', 'text')", Error::InvalidData),
        ("(1, X'', X'02')", Error::InvalidData),
        ("(1, X'01', X'')", Error::InvalidData),
        ("(1, zeroblob(16385), X'02')", Error::TooLarge),
        ("(1, X'01', zeroblob(16385))", Error::TooLarge),
        ("(1, X'01', X'02'), (1, X'03', X'04')", Error::InvalidData),
    ] {
        store
            .db
            .execute(&format!("INSERT INTO device_unlock VALUES {values}"), [])
            .unwrap();
        assert_eq!(store.device_unlock().unwrap_err(), error, "{values}");
        assert_eq!(store.set_device_unlock(&[3], &[4]).unwrap_err(), error);
        store.clear_device_unlock().unwrap();
        assert_eq!(store.device_unlock(), Ok(None));
    }
}

#[test]
fn stale_connections_cannot_read_reinstate_or_revoke_device_unlock() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault");
    let mut store = Store::create(&path, &fixture()).unwrap();
    let mut stale = Store::open(&path).unwrap();
    store.set_device_unlock(&[1], &[2]).unwrap();
    assert_eq!(stale.device_unlock(), Err(Error::Conflict));
    assert_eq!(stale.set_device_unlock(&[3], &[4]), Err(Error::Conflict));
    assert_eq!(stale.clear_device_unlock(), Err(Error::Conflict));
    assert_eq!(stale.replace_header(&[5]), Err(Error::Conflict));
    assert_eq!(store.device_unlock(), Ok(Some((vec![1], vec![2]))));

    let mut stale = Store::open(&path).unwrap();
    store.clear_device_unlock().unwrap();
    assert_eq!(stale.device_unlock(), Err(Error::Conflict));
    assert_eq!(stale.set_device_unlock(&[1], &[2]), Err(Error::Conflict));
    assert_eq!(store.device_unlock(), Ok(None));
}

#[test]
fn device_writes_conflict_under_another_write_lock() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault");
    let mut store = Store::create(&path, &fixture()).unwrap();
    let mut other = Store::open(&path).unwrap();
    let _lock = other.write_transaction().unwrap();
    store.db.busy_timeout(Duration::ZERO).unwrap();
    assert_eq!(store.set_device_unlock(&[1], &[2]), Err(Error::Conflict));
    assert_eq!(store.clear_device_unlock(), Err(Error::Conflict));
    assert_eq!(store.device_unlock(), Ok(None));
    assert!(!store.db.table_exists(None, "device_unlock").unwrap());
}

#[test]
fn header_and_device_revocation_commit_or_roll_back_together() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault");
    let mut store = Store::create(&path, &fixture()).unwrap();
    store.db.busy_timeout(Duration::ZERO).unwrap();
    store.set_device_unlock(&[1], &[2]).unwrap();
    let observer = Store::open(&path).unwrap();
    // 持有读锁，允许写事务修改库头并撤销授权，但阻止其提交。
    let read = observer.read_transaction().unwrap();
    assert!(read_device_unlock(&read).unwrap().is_some());
    assert_eq!(store.replace_header(&[5]), Err(Error::Conflict));
    read.commit().unwrap();
    assert_eq!(observer.snapshot().unwrap().header, fixture().header);
    assert_eq!(observer.device_unlock(), Ok(Some((vec![1], vec![2]))));

    store.replace_header(&[5]).unwrap();
    assert_eq!(observer.device_unlock(), Err(Error::Conflict));
    let reopened = Store::open(&path).unwrap();
    assert_eq!(reopened.snapshot().unwrap().header, vec![5]);
    assert_eq!(reopened.device_unlock(), Ok(None));
}

#[test]
fn revocation_failure_rolls_back_the_header_update() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault");
    let mut store = Store::create(&path, &fixture()).unwrap();
    store.set_device_unlock(&[1], &[2]).unwrap();
    // 只让撤销语句失败，捕获先提交库头、再单独撤销的错误实现。
    store
        .db
        .execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE blocker (id INTEGER REFERENCES device_unlock(id));
             INSERT INTO blocker VALUES (1);",
        )
        .unwrap();
    assert_eq!(store.replace_header(&[5]), Err(Error::Conflict));
    let reopened = Store::open(&path).unwrap();
    assert_eq!(reopened.snapshot().unwrap().header, fixture().header);
    assert_eq!(reopened.device_unlock(), Ok(Some((vec![1], vec![2]))));
}
