//! 密码库生命周期验收。测试只使用虚构凭据和临时目录。

use std::{fs, path::Path};
use tempfile::tempdir;
use vault_core::{BackupInfo, EntryInput, IntegrityWarning, Vault};
use xianvault_storage::Store;

const MASTER: &str = "Demo-master-before-7zC!";
const NEW_MASTER: &str = "Demo-master-after-6vU!";
const ALICE: &str = "alice-demo-9qX";
const BOB: &str = "bob-demo-3hT";
// RFC 6238 测试用密钥，十进制文本 12345678901234567890 的 Base32。
const TOTP_SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
const NEW_TOTP: &str = "JBSWY3DPEHPK3PXP";
const HANDLE: &[u8] = b"test-device\0\xff";
const DEVICE_KEY: [u8; 32] = [0x5a; 32];

fn enroll(vault: &mut Vault, password: &str) {
    let authorization = vault.authorize_device(password).unwrap();
    vault
        .enable_device(authorization, HANDLE, &DEVICE_KEY)
        .unwrap();
}

fn login(username: &str) -> EntryInput {
    EntryInput {
        id: None,
        title: "海边书店 6pJ".into(),
        url: "https://books.example.test/sign-in".into(),
        username: username.into(),
        password: Some(format!("  Demo-pass-8bY-{username}  ")),
        totp: None,
        notes: format!("便签 4qM\n{username} 的阅读清单"),
        category: "阅读 9rT".into(),
        tags: vec!["小说 2aR".into(), "Demo-Club".into()],
        favorite: username == ALICE,
    }
}

fn check_accounts(vault: &Vault) {
    let results = vault.search("BOOKS.EXAMPLE.TEST");
    assert_eq!(results.len(), 2);
    assert_eq!(vault.search("海边书店").len(), 2);
    assert_eq!(vault.search("阅读").len(), 2);
    assert_eq!(vault.search("demo-club").len(), 2);
    assert_eq!(vault.search("ALICE").len(), 1);
    assert!(vault.search("Demo-pass-8bY").is_empty());
    for username in [ALICE, BOB] {
        let expected = login(username);
        let summary = results.iter().find(|row| row.username == username).unwrap();
        let item = vault.detail(&summary.id).unwrap();
        assert_eq!(item.title, expected.title);
        assert_eq!(item.url, expected.url);
        assert_eq!(item.username, expected.username);
        assert_eq!(item.notes, expected.notes);
        assert_eq!(item.category, expected.category);
        assert_eq!(item.tags, expected.tags);
        assert_eq!(item.favorite, expected.favorite);
        let password = expected.password.as_deref().unwrap();
        assert!(vault.password(&summary.id).unwrap().as_str() == password);

        // 检查实际发给前端的字段，查看详情也需单独请求密码。
        let list_json = serde_json::to_value(summary).unwrap();
        let detail_json = serde_json::to_value(&item).unwrap();
        assert!(list_json.get("notes").is_none());
        assert!(list_json.get("hasTotp").is_none());
        assert_eq!(detail_json["hasTotp"], false);
        for payload in [list_json, detail_json] {
            assert!(payload.get("password").is_none());
            assert!(!payload.to_string().contains(password));
        }
    }
}

fn check_files(directory: &Path) {
    // 同时扫描数据库、备份和仍在目录中的 SQLite 辅助文件。
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        let bytes = fs::read(&path).unwrap();
        for marker in [
            MASTER,
            NEW_MASTER,
            TOTP_SECRET,
            NEW_TOTP,
            "12345678901234567890",
            "otpauth://",
            ALICE,
            BOB,
            "海边书店",
            "books.example.test",
            "Demo-pass-8bY",
            "便签 4qM",
            "阅读 9rT",
            "小说 2aR",
            "Demo-Club",
            "\"trashed\"",
        ] {
            assert!(
                !bytes
                    .windows(marker.len())
                    .any(|chunk| chunk == marker.as_bytes()),
                "在 {path:?} 中检测到明文"
            );
        }
    }
}

#[test]
fn restart_rotate_password_and_transfer_an_older_backup() {
    let source = tempdir().unwrap();
    let destination = tempdir().unwrap();
    let database = source.path().join("原库.sqlite");
    let mut vault = Vault::create(&database, MASTER).unwrap();
    vault.save(login(ALICE)).unwrap();
    let bob_id = vault.save(login(BOB)).unwrap();
    drop(vault);

    assert!(Vault::unlock(&database, NEW_MASTER).is_err());
    let mut vault = Vault::unlock(&database, MASTER).unwrap();
    check_accounts(&vault);
    let export = source.path().join("导出.xvbackup");
    vault.backup(&export).unwrap();
    assert!(
        vault
            .change_password("Demo-wrong-3kH!", NEW_MASTER)
            .is_err()
    );
    vault.change_password(MASTER, NEW_MASTER).unwrap();
    vault.delete(&bob_id).unwrap();
    assert!(vault.backup(&export).is_err());
    check_files(source.path());
    drop(vault);

    // 只复制备份文件，另一台设备没有原库及其任何辅助文件。
    let import = destination.path().join("导入.xvbackup");
    let recovered = destination.path().join("新库.sqlite");
    fs::copy(export, &import).unwrap();
    assert!(Vault::verify_backup(&import, NEW_MASTER).is_err());
    assert_eq!(
        Vault::verify_backup(&import, MASTER).unwrap(),
        BackupInfo {
            entries: 2,
            trashed: 0
        }
    );
    assert_eq!(fs::read_dir(destination.path()).unwrap().count(), 1);
    assert!(Vault::restore(&import, &recovered, NEW_MASTER).is_err());
    assert!(!recovered.exists());
    let restored = Vault::restore(&import, &recovered, MASTER).unwrap();
    check_accounts(&restored);
    check_files(destination.path());
    drop(restored);
    fs::remove_file(import).unwrap();
    check_accounts(&Vault::unlock(&recovered, MASTER).unwrap());

    assert!(Vault::unlock(&database, MASTER).is_err());
    let original = Vault::unlock(&database, NEW_MASTER).unwrap();
    assert_eq!(original.search("").len(), 1);
    assert_eq!(original.search("alice").len(), 1);
    assert!(original.detail(&bob_id).is_err());
}

#[test]
fn damaged_backup_and_existing_destination_never_replace_the_original() {
    let directory = tempdir().unwrap();
    let database = directory.path().join("vault.sqlite");
    let backup = directory.path().join("vault.xvbackup");
    let target = directory.path().join("restored.sqlite");
    let mut vault = Vault::create(&database, MASTER).unwrap();
    let id = vault.save(login(ALICE)).unwrap();
    vault.backup(&backup).unwrap();
    vault.save(login(BOB)).unwrap();
    drop(vault);

    let before = fs::read(&database).unwrap();
    assert!(Vault::restore(&backup, &database, MASTER).is_err());
    let mut corrupted = fs::read(&backup).unwrap();
    *corrupted.last_mut().unwrap() ^= 1;
    fs::write(&backup, corrupted).unwrap();
    assert!(Vault::verify_backup(&backup, MASTER).is_err());
    assert!(Vault::restore(&backup, &target, MASTER).is_err());
    assert!(!target.exists());
    assert!(fs::read(&database).unwrap() == before);
    let vault = Vault::unlock(&database, MASTER).unwrap();
    assert_eq!(vault.detail(&id).unwrap().username, ALICE);
    check_accounts(&vault);
}

#[test]
fn edit_without_revealing_then_replace_password_and_delete() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("vault.sqlite");
    let mut vault = Vault::create(&path, MASTER).unwrap();
    let id = vault.save(login(ALICE)).unwrap();
    let mut edit = login(BOB);
    edit.id = Some(id.clone());
    edit.password = None;
    assert_eq!(vault.save(edit).unwrap(), id);
    assert_eq!(vault.search("").len(), 1);
    assert!(vault.search("alice").is_empty());
    assert_eq!(vault.detail(&id).unwrap().username, BOB);
    assert!(vault.password(&id).unwrap().as_str() == login(ALICE).password.as_deref().unwrap());

    let mut replacement = login(BOB);
    replacement.id = Some(id.clone());
    vault.save(replacement).unwrap();
    drop(vault);
    let mut vault = Vault::unlock(&path, MASTER).unwrap();
    assert!(vault.password(&id).unwrap().as_str() == login(BOB).password.as_deref().unwrap());
    vault.delete(&id).unwrap();
    assert!(vault.password(&id).is_err());
    assert!(vault.detail(&id).is_err());
    assert!(vault.delete(&id).is_err());
    assert!(vault.search("").is_empty());
}

#[test]
fn trash_is_isolated_and_recoverable_after_restart_and_backup() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault.sqlite");
    let backup = dir.path().join("vault.xvbackup");
    let target = dir.path().join("restored.sqlite");
    let mut vault = Vault::create(&path, MASTER).unwrap();
    let mut alice = login(ALICE);
    alice.totp = Some(TOTP_SECRET.into());
    let id = vault.save(alice).unwrap();
    let bob = vault.save(login(BOB)).unwrap();
    assert!(vault.purge(&id).is_err());
    assert!(vault.restore_entry(&id).is_err());
    vault.delete(&id).unwrap();
    assert_eq!(vault.trash_count(), 1);
    assert!(vault.search(ALICE).is_empty());
    assert!(vault.detail(&id).is_err());
    assert!(vault.password(&id).is_err());
    assert!(vault.totp(&id, 59).is_err());
    let mut edit = login(BOB);
    edit.id = Some(id.clone());
    assert!(vault.save(edit).is_err());
    vault.backup(&backup).unwrap();
    drop(vault);

    let before = fs::read(&backup).unwrap();
    let info = Vault::verify_backup(&backup, MASTER).unwrap();
    assert_eq!(
        serde_json::to_value(info).unwrap(),
        serde_json::json!({"entries": 1, "trashed": 1})
    );
    assert!(fs::read(&backup).unwrap() == before);
    let mut vault = Vault::unlock(&path, MASTER).unwrap();
    assert_eq!(vault.search("")[0].id, bob);
    assert_eq!(vault.trash()[0].id, id);
    vault.purge(&id).unwrap();
    assert!(vault.purge(&id).is_err());
    assert!(vault.restore_entry(&id).is_err());
    assert!(vault.trash().is_empty());
    drop(vault);
    let records = Store::open(&path).unwrap().snapshot().unwrap().records;
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].0, bob);

    // 彻底删除只影响当前库。之前的备份依然可以还原回收站。
    let mut restored = Vault::restore(&backup, &target, MASTER).unwrap();
    assert!(restored.search(ALICE).is_empty());
    assert!(restored.password(&id).is_err());
    let trash = restored.trash();
    assert_eq!(trash.len(), 1);
    assert_eq!(trash[0].username, ALICE);
    let summary = serde_json::to_value(&trash[0]).unwrap();
    for field in ["notes", "password", "totp", "hasTotp"] {
        assert!(summary.get(field).is_none());
    }
    restored.restore_entry(&id).unwrap();
    assert!(restored.restore_entry(&id).is_err());
    assert_eq!(restored.trash_count(), 0);
    drop(restored);
    let restored = Vault::unlock(&target, MASTER).unwrap();
    let expected = login(ALICE);
    let detail = restored.detail(&id).unwrap();
    assert_eq!(detail.username, ALICE);
    assert_eq!(detail.notes, expected.notes);
    assert_eq!(detail.category, expected.category);
    assert_eq!(detail.tags, expected.tags);
    assert!(detail.favorite && detail.has_totp);
    assert!(restored.password(&id).unwrap().as_str() == expected.password.as_deref().unwrap());
    assert_eq!(restored.totp(&id, 59).unwrap().code, "287082");
    check_files(dir.path());
}

#[test]
fn failed_trash_writes_leave_both_indexes_intact() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault.sqlite");
    let mut writer = Vault::create(&path, MASTER).unwrap();
    let id = writer.save(login(ALICE)).unwrap();
    writer.delete(&id).unwrap();
    let bob = writer.save(login(BOB)).unwrap();
    let mut stale = Vault::unlock(&path, MASTER).unwrap();
    writer.restore_entry(&id).unwrap();

    assert!(stale.delete(&bob).is_err());
    assert!(stale.restore_entry(&id).is_err());
    assert!(stale.purge(&id).is_err());
    assert_eq!(stale.search("").len(), 1);
    assert_eq!(stale.detail(&bob).unwrap().username, BOB);
    assert_eq!(stale.trash_count(), 1);
    assert_eq!(stale.trash()[0].id, id);
    check_accounts(&Vault::unlock(&path, MASTER).unwrap());
}

#[test]
fn totp_survives_restart_and_backup_without_disclosing_the_key() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault.sqlite");
    let backup = dir.path().join("vault.xvbackup");
    let target = dir.path().join("restored.sqlite");
    let mut vault = Vault::create(&path, MASTER).unwrap();
    let mut alice = login(ALICE);
    alice.totp = Some(format!("otpauth://totp/Demo?secret={TOTP_SECRET}&digits=8"));
    let id = vault.save(alice).unwrap();
    let other = vault.save(login(BOB)).unwrap();
    vault.backup(&backup).unwrap();
    vault.change_password(MASTER, NEW_MASTER).unwrap();
    drop(vault);

    for vault in [
        Vault::unlock(&path, NEW_MASTER).unwrap(),
        Vault::restore(&backup, &target, MASTER).unwrap(),
    ] {
        assert!(vault.search(TOTP_SECRET).is_empty());
        let summary = serde_json::to_value(&vault.search(ALICE)[0]).unwrap();
        let detail = serde_json::to_value(vault.detail(&id).unwrap()).unwrap();
        let code = vault.totp(&id, 59).unwrap();
        assert_eq!(code.code, "94287082");
        assert_eq!(code.expires_at, 60);
        assert_eq!(code.period, 30);
        assert!(!vault.detail(&other).unwrap().has_totp);
        assert!(vault.totp(&other, 59).is_err());
        assert!(summary.get("hasTotp").is_none());
        assert_eq!(detail["hasTotp"], true);
        assert_eq!(detail["username"], ALICE);
        for payload in [summary, detail] {
            assert!(payload.get("totp").is_none());
            assert!(!payload.to_string().contains(TOTP_SECRET));
            assert!(!payload.to_string().contains(&code.code));
        }
        assert!(!serde_json::to_string(&code).unwrap().contains(TOTP_SECRET));
        check_files(dir.path());
    }
}

#[test]
fn totp_edit_preserves_replaces_or_explicitly_removes_the_key() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault.sqlite");
    let mut vault = Vault::create(&path, MASTER).unwrap();
    let id = vault.save(login(ALICE)).unwrap();
    let edit = |totp: Option<&str>| {
        let mut entry = login(ALICE);
        entry.id = Some(id.clone());
        entry.password = None;
        entry.totp = totp.map(str::to_owned);
        entry
    };
    vault.save(edit(Some(TOTP_SECRET))).unwrap();
    assert_eq!(vault.totp(&id, 59).unwrap().code, "287082");

    let mut favorite = edit(None);
    favorite.favorite = false;
    vault.save(favorite).unwrap();
    assert!(!vault.detail(&id).unwrap().favorite);
    let mut change = edit(None);
    change.password = Some("updated-demo-password".into());
    vault.save(change).unwrap();
    assert_eq!(vault.totp(&id, 59).unwrap().code, "287082");

    let mut invalid = edit(Some("invalid-secret-123"));
    invalid.password = Some("must-not-be-saved".into());
    let error = vault.save(invalid).unwrap_err();
    assert!(!error.to_string().contains("invalid-secret-123"));
    assert_eq!(vault.totp(&id, 59).unwrap().code, "287082");
    assert!(vault.password(&id).unwrap().as_str() == "updated-demo-password");

    vault.save(edit(Some(NEW_TOTP))).unwrap();
    drop(vault);
    let mut vault = Vault::unlock(&path, MASTER).unwrap();
    assert_ne!(vault.totp(&id, 59).unwrap().code, "287082");
    check_files(dir.path());

    vault.save(edit(Some(""))).unwrap();
    drop(vault);
    let mut vault = Vault::unlock(&path, MASTER).unwrap();
    assert!(!vault.detail(&id).unwrap().has_totp);
    assert!(vault.totp(&id, 59).is_err());
    assert!(vault.password(&id).unwrap().as_str() == "updated-demo-password");
    vault.save(edit(Some(TOTP_SECRET))).unwrap();
    vault.delete(&id).unwrap();
    assert!(vault.totp(&id, 59).is_err());
}

#[test]
fn missing_rows_warn_both_unlock_methods_without_losing_other_records() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("missing.sqlite");
    let backup = dir.path().join("original.xvbackup");
    let mut vault = Vault::create(&path, MASTER).unwrap();
    let alice = vault.save(login(ALICE)).unwrap();
    let bob = vault.save(login(BOB)).unwrap();
    enroll(&mut vault, MASTER);
    vault.backup(&backup).unwrap();
    drop(vault);
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("DELETE FROM records WHERE id = ?1", [&alice])
        .unwrap();
    for mut vault in [
        Vault::unlock(&path, MASTER).unwrap(),
        Vault::unlock_with_device(&path, HANDLE, &DEVICE_KEY).unwrap(),
    ] {
        assert_eq!(vault.integrity_warning(), Some(IntegrityWarning::Mismatch));
        assert_eq!(vault.detail(&bob).unwrap().username, BOB);
        assert!(vault.save(login(ALICE)).is_err());
        assert!(vault.delete(&bob).is_err());
        assert!(
            vault
                .backup(&dir.path().join("unverified.xvbackup"))
                .is_err()
        );
    }
    assert_eq!(
        Vault::unlock(&path, MASTER).unwrap().integrity_warning(),
        Some(IntegrityWarning::Mismatch)
    );
    let new_path = dir.path().join("restored.sqlite");
    let restored = Vault::restore(&backup, &new_path, MASTER).unwrap();
    assert_eq!(restored.integrity_warning(), None);
    check_accounts(&restored);
    drop(restored);
    assert_eq!(
        Vault::unlock(&new_path, MASTER)
            .unwrap()
            .integrity_warning(),
        None
    );
}

#[test]
fn replaying_an_older_valid_ciphertext_and_deleting_trash_are_detected() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("replay.sqlite");
    let mut vault = Vault::create(&path, MASTER).unwrap();
    let id = vault.save(login(ALICE)).unwrap();
    let old = Store::open(&path)
        .unwrap()
        .snapshot()
        .unwrap()
        .records
        .pop()
        .unwrap()
        .1;
    let mut update = login(BOB);
    update.id = Some(id.clone());
    vault.save(update).unwrap();
    vault.change_password(MASTER, NEW_MASTER).unwrap();
    drop(vault);
    let reopen = || Vault::unlock(&path, NEW_MASTER).unwrap();
    assert_eq!(reopen().integrity_warning(), None);
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute(
        "UPDATE records SET ciphertext = ?1 WHERE id = ?2",
        (&old, &id),
    )
    .unwrap();
    let mut replayed = reopen();
    assert_eq!(
        replayed.integrity_warning(),
        Some(IntegrityWarning::Mismatch)
    );
    assert_eq!(replayed.detail(&id).unwrap().username, ALICE);
    replayed.confirm_records().unwrap();
    replayed.delete(&id).unwrap();
    drop(replayed);
    assert_eq!(reopen().integrity_warning(), None);
    db.execute("DELETE FROM records", []).unwrap();
    assert_eq!(
        reopen().integrity_warning(),
        Some(IntegrityWarning::Mismatch)
    );
}

#[test]
fn legacy_and_stripped_v1_vaults_require_explicit_confirmation() {
    let dir = tempdir().unwrap();
    let original = dir.path().join("original.sqlite");
    let path = dir.path().join("legacy.sqlite");
    let mut vault = Vault::create(&original, MASTER).unwrap();
    let id = vault.save(login(ALICE)).unwrap();
    drop(vault);
    let snapshot = Store::open(&original).unwrap().snapshot().unwrap();
    Store::create(&path, &snapshot).unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    let reopen = || Vault::unlock(&path, MASTER).unwrap();
    let before = fs::read(&path).unwrap();
    assert!(Vault::unlock(&path, NEW_MASTER).is_err());
    let mut legacy = reopen();
    assert_eq!(legacy.integrity_warning(), Some(IntegrityWarning::Missing));
    assert_eq!(legacy.detail(&id).unwrap().username, ALICE);
    assert!(legacy.save(login(BOB)).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    legacy.confirm_records().unwrap();
    assert_eq!(legacy.integrity_warning(), None);
    legacy.save(login(BOB)).unwrap();
    drop(legacy);
    check_accounts(&reopen());
    assert_eq!(reopen().integrity_warning(), None);
    let current = Store::open(&path).unwrap().snapshot().unwrap();
    assert_eq!(snapshot.header, current.header);
    assert!(current.records.contains(&snapshot.records[0]));
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        1
    );

    db.execute_batch("DELETE FROM records; DROP TABLE record_integrity;")
        .unwrap();
    let mut stripped = reopen();
    assert_eq!(
        stripped.integrity_warning(),
        Some(IntegrityWarning::Missing)
    );
    assert!(stripped.search("").is_empty());
    assert_eq!(
        reopen().integrity_warning(),
        Some(IntegrityWarning::Missing)
    );
    // 用户核对期间其他进程已经修改了库，不能对新内容做静默确认。
    db.execute(
        "INSERT INTO records (id, ciphertext) VALUES (?1, ?2)",
        (&id, &snapshot.records[0].1),
    )
    .unwrap();
    assert!(stripped.confirm_records().is_err());
    assert_eq!(
        stripped.integrity_warning(),
        Some(IntegrityWarning::Missing)
    );
    reopen().confirm_records().unwrap();
    assert_eq!(reopen().integrity_warning(), None);
    for sql in [
        "UPDATE record_integrity SET seal = zeroblob(72)",
        "DELETE FROM record_integrity",
    ] {
        db.execute(sql, []).unwrap();
        let mut changed = reopen();
        assert_eq!(
            changed.integrity_warning(),
            Some(IntegrityWarning::Mismatch)
        );
        changed.confirm_records().unwrap();
        assert_eq!(reopen().integrity_warning(), None);
    }
}

fn check_integrity_repair(schema: &str) {
    let dir = tempdir().unwrap();
    let path = dir.path().join("repair.sqlite");
    let backup = dir.path().join("repaired.xvbackup");
    let mut vault = Vault::create(&path, MASTER).unwrap();
    let id = vault.save(login(ALICE)).unwrap();
    drop(vault);
    let original = Store::open(&path).unwrap().snapshot().unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    let table_definition = || {
        db.query_row(
            "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = 'record_integrity'",
            [],
            |row| row.get::<_, String>(0),
        )
        .unwrap()
    };
    let standard = table_definition();
    db.execute_batch("DROP TABLE record_integrity").unwrap();
    db.execute_batch(schema).unwrap();

    let mut vault = Vault::unlock(&path, MASTER).unwrap();
    assert_eq!(vault.integrity_warning(), Some(IntegrityWarning::Mismatch));
    assert_eq!(vault.detail(&id).unwrap().username, ALICE);
    assert!(vault.save(login(BOB)).is_err());
    assert!(vault.delete(&id).is_err());
    assert!(vault.backup(&backup).is_err());

    vault.confirm_records().unwrap();
    assert_eq!(vault.integrity_warning(), None);
    let repaired = Store::open(&path).unwrap().snapshot().unwrap();
    assert_eq!(repaired.header, original.header);
    assert_eq!(repaired.records, original.records);
    assert_eq!(table_definition(), standard);
    let triggers: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type = 'trigger' AND name = 'attached'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(triggers, 0);
    vault.save(login(BOB)).unwrap();
    vault.backup(&backup).unwrap();
    drop(vault);

    let reopened = Vault::unlock(&path, MASTER).unwrap();
    assert_eq!(reopened.integrity_warning(), None);
    assert_eq!(reopened.detail(&id).unwrap().username, ALICE);
    check_accounts(&reopened);
    check_accounts(&Vault::restore(&backup, &dir.path().join("restored.sqlite"), MASTER).unwrap());
}

#[test]
fn confirm_repairs_integrity_table_with_wrong_columns() {
    check_integrity_repair(
        "CREATE TABLE record_integrity (x INTEGER);
         CREATE TRIGGER attached AFTER INSERT ON record_integrity BEGIN SELECT 1; END;",
    );
}

#[test]
fn confirm_repairs_integrity_table_with_duplicate_rows() {
    check_integrity_repair(
        "CREATE TABLE record_integrity (id INTEGER, seal BLOB);
         INSERT INTO record_integrity VALUES (1, X'01'), (1, X'02');",
    );
}

#[test]
fn confirm_repairs_integrity_view() {
    check_integrity_repair(
        "CREATE VIEW record_integrity AS SELECT 1 AS id, X'01' AS seal;
         CREATE TRIGGER attached INSTEAD OF INSERT ON record_integrity BEGIN SELECT 1; END;",
    );
}

#[test]
fn damaged_records_leave_the_rest_readable_and_the_vault_read_only() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("vault.sqlite");
    let backup = directory.path().join("good.xvbackup");
    let mut vault = Vault::create(&path, MASTER).unwrap();
    let alice = vault.save(login(ALICE)).unwrap();
    let bob = vault.save(login(BOB)).unwrap();
    let trashed = vault.save(login("trash-demo")).unwrap();
    vault.delete(&trashed).unwrap();
    enroll(&mut vault, MASTER);
    vault.backup(&backup).unwrap();
    drop(vault);

    let records = Store::open(&path).unwrap().snapshot().unwrap().records;
    let ciphertext = |id: &str| records.iter().find(|r| r.0 == id).unwrap().1.clone();
    let mut flipped = ciphertext(&bob);
    flipped[0] ^= 1;
    let db = rusqlite::Connection::open(&path).unwrap();
    // 密文改动、调换其他条目的有效密文、空密文，均只影响这一条。
    for broken in [flipped, ciphertext(&alice), Vec::new()] {
        db.execute(
            "UPDATE records SET ciphertext = ?1 WHERE id = ?2",
            (&broken, &bob),
        )
        .unwrap();
        let before = fs::read(&path).unwrap();
        assert!(Vault::unlock(&path, NEW_MASTER).is_err());
        for mut vault in [
            Vault::unlock(&path, MASTER).unwrap(),
            Vault::unlock_with_device(&path, HANDLE, &DEVICE_KEY).unwrap(),
        ] {
            assert_eq!(vault.integrity_warning(), Some(IntegrityWarning::Damaged));
            assert_eq!(vault.damaged_count(), 1);
            assert_eq!(vault.search("").len(), 1);
            assert_eq!(vault.trash_count(), 1);
            let expected = login(ALICE);
            let password = expected.password.as_deref().unwrap();
            assert!(vault.password(&alice).unwrap().as_str() == password);
            assert!(vault.detail(&bob).is_err());
            assert!(vault.confirm_records().is_err());
            assert!(vault.save(login(BOB)).is_err());
            assert!(vault.delete(&alice).is_err());
            assert!(vault.restore_entry(&trashed).is_err());
            assert!(vault.purge(&trashed).is_err());
            let partial = directory.path().join("partial.xvbackup");
            assert!(vault.backup(&partial).is_err());
            assert!(!partial.exists());
            assert_eq!(vault.integrity_warning(), Some(IntegrityWarning::Damaged));
        }
        assert!(fs::read(&path).unwrap() == before);
    }

    // 全部条目损坏时仍能进入密码库，从设置恢复备份。
    db.execute("UPDATE records SET ciphertext = X'00'", [])
        .unwrap();
    let vault = Vault::unlock(&path, MASTER).unwrap();
    assert_eq!(vault.damaged_count(), 3);
    assert!(vault.search("").is_empty());
    let restored = Vault::restore(&backup, &directory.path().join("new.sqlite"), MASTER).unwrap();
    assert_eq!(restored.integrity_warning(), None);
    assert_eq!(restored.damaged_count(), 0);
    check_accounts(&restored);
}

#[test]
fn empty_vault_requires_an_intact_device_wrap_and_exact_header_bytes() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("vault.sqlite");
    let mut vault = Vault::create(&path, MASTER).unwrap();
    assert!(vault.authorize_device(NEW_MASTER).is_err());
    assert_eq!(Vault::device_handle(&path).unwrap(), None);
    assert!(Vault::unlock_with_device(&path, HANDLE, &DEVICE_KEY).is_err());
    enroll(&mut vault, MASTER);
    drop(vault);

    assert_eq!(
        Vault::device_handle(&path).unwrap().as_deref(),
        Some(HANDLE)
    );
    assert!(Vault::unlock_with_device(&path, HANDLE, &DEVICE_KEY).is_ok());
    assert!(Vault::unlock_with_device(&path, HANDLE, &[0; 32]).is_err());
    assert!(
        !fs::read(&path)
            .unwrap()
            .windows(DEVICE_KEY.len())
            .any(|w| w == DEVICE_KEY)
    );

    let mut store = Store::open(&path).unwrap();
    let (_, wrapped) = store.device_unlock().unwrap().unwrap();
    // 系统弹框前取得的旧句柄和替换后的句柄都不得放行。
    store.set_device_unlock(b"other", &wrapped).unwrap();
    assert!(Vault::unlock_with_device(&path, HANDLE, &DEVICE_KEY).is_err());
    assert!(Vault::unlock_with_device(&path, b"other", &DEVICE_KEY).is_err());
    let mut damaged = wrapped.clone();
    damaged[0] ^= 1;
    store.set_device_unlock(HANDLE, &damaged).unwrap();
    assert!(Vault::unlock_with_device(&path, HANDLE, &DEVICE_KEY).is_err());
    store.set_device_unlock(HANDLE, &wrapped[1..]).unwrap();
    assert!(Vault::unlock_with_device(&path, HANDLE, &DEVICE_KEY).is_err());

    let mut header = store.snapshot().unwrap().header;
    header.push(b' ');
    store.replace_header(&header).unwrap();
    store.set_device_unlock(HANDLE, &wrapped).unwrap();
    assert!(Vault::unlock_with_device(&path, HANDLE, &DEVICE_KEY).is_err());
    let mut vault = Vault::unlock(&path, MASTER).unwrap();
    enroll(&mut vault, MASTER);
    assert!(Vault::unlock_with_device(&path, HANDLE, &DEVICE_KEY).is_ok());
}

#[test]
fn late_device_authorizations_cannot_replace_or_reinstate_an_enrollment() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("vault.sqlite");
    let mut vault = Vault::create(&path, MASTER).unwrap();
    let first = vault.authorize_device(MASTER).unwrap();
    enroll(&mut vault, MASTER);
    assert!(vault.enable_device(first, b"other", &[1; 32]).is_err());
    assert!(Vault::unlock_with_device(&path, HANDLE, &DEVICE_KEY).is_ok());

    let pending = vault.authorize_device(MASTER).unwrap();
    vault.disable_device().unwrap();
    assert!(vault.enable_device(pending, HANDLE, &DEVICE_KEY).is_err());
    assert_eq!(Vault::device_handle(&path).unwrap(), None);
    assert!(Vault::unlock_with_device(&path, HANDLE, &DEVICE_KEY).is_err());
    assert!(Vault::unlock(&path, MASTER).is_ok());
}

#[test]
fn device_authorization_cannot_follow_a_backup_or_survive_password_rotation() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("vault.sqlite");
    let backup = directory.path().join("vault.xvbackup");
    let copy = directory.path().join("restored.sqlite");
    let mut vault = Vault::create(&path, MASTER).unwrap();
    vault.save(login(ALICE)).unwrap();
    vault.save(login(BOB)).unwrap();
    enroll(&mut vault, MASTER);
    drop(vault);

    let mut vault = Vault::unlock_with_device(&path, HANDLE, &DEVICE_KEY).unwrap();
    check_accounts(&vault);
    vault.backup(&backup).unwrap();
    let mut restored = Vault::restore(&backup, &copy, MASTER).unwrap();
    check_accounts(&restored);
    let cross_vault = vault.authorize_device(MASTER).unwrap();
    assert!(
        restored
            .enable_device(cross_vault, HANDLE, &DEVICE_KEY)
            .is_err()
    );
    assert_eq!(Vault::device_handle(&copy).unwrap(), None);
    assert!(Vault::unlock_with_device(&copy, HANDLE, &DEVICE_KEY).is_err());

    let (_, wrapped) = Store::open(&path)
        .unwrap()
        .device_unlock()
        .unwrap()
        .unwrap();
    let pending = vault.authorize_device(MASTER).unwrap();
    vault.change_password(MASTER, NEW_MASTER).unwrap();
    assert!(vault.enable_device(pending, HANDLE, &DEVICE_KEY).is_err());
    assert_eq!(Vault::device_handle(&path).unwrap(), None);
    assert!(Vault::unlock_with_device(&path, HANDLE, &DEVICE_KEY).is_err());
    drop(vault);

    // 改密后库 ID 和条目密钥保持不变，放回旧设备封装也必须失败。
    Store::open(&path)
        .unwrap()
        .set_device_unlock(HANDLE, &wrapped)
        .unwrap();
    assert!(Vault::unlock_with_device(&path, HANDLE, &DEVICE_KEY).is_err());
    assert!(Vault::unlock(&path, MASTER).is_err());
    let mut vault = Vault::unlock(&path, NEW_MASTER).unwrap();
    enroll(&mut vault, NEW_MASTER);
    check_accounts(&Vault::unlock_with_device(&path, HANDLE, &DEVICE_KEY).unwrap());
}
