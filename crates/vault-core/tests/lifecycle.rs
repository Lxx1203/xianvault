//! 第一阶段验收。测试只使用虚构凭据和临时目录。

use std::{fs, path::Path};
use tempfile::tempdir;
use vault_core::{EntryInput, Vault};
use xianvault_storage::Store;

const MASTER: &str = "Demo-master-before-7zC!";
const NEW_MASTER: &str = "Demo-master-after-6vU!";
const ALICE: &str = "alice-demo-9qX";
const BOB: &str = "bob-demo-3hT";

fn login(username: &str) -> EntryInput {
    EntryInput {
        id: None,
        title: "海边书店 6pJ".into(),
        url: "https://books.example.test/sign-in".into(),
        username: username.into(),
        password: Some(format!("  Demo-pass-8bY-{username}  ")),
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
            ALICE,
            BOB,
            "海边书店",
            "books.example.test",
            "Demo-pass-8bY",
            "便签 4qM",
            "阅读 9rT",
            "小说 2aR",
            "Demo-Club",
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
fn copying_a_valid_ciphertext_to_another_record_blocks_unlock() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("vault.sqlite");
    let mut vault = Vault::create(&path, MASTER).unwrap();
    vault.save(login(ALICE)).unwrap();
    vault.save(login(BOB)).unwrap();
    drop(vault);

    let mut store = Store::open(&path).unwrap();
    let records = store.snapshot().unwrap().records;
    store.update(&records[0].0, &records[1].1).unwrap();
    drop(store);
    assert!(Vault::unlock(&path, MASTER).is_err());
}
