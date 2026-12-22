use super::*;
use std::fs;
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
    let mut store = Store::create(&path, &fixture()).unwrap();
    store.insert("id-2", &[3; 55]).unwrap();
    store.delete("id-1").unwrap();
    store.update("id-2", &[4; 56]).unwrap();
    store.replace_header(&[5; 65]).unwrap();
    assert_eq!(store.insert("id-2", &[6]), Err(Error::Conflict));
    assert_eq!(store.update("id-3", &[7]), Err(Error::MissingRecord));
    assert_eq!(store.delete("id-3"), Err(Error::MissingRecord));
    assert_eq!(store.replace_header(&[]), Err(Error::InvalidData));
    assert_eq!(
        store.update("id-2", &vec![0; MAX_BLOB_BYTES + 1]),
        Err(Error::TooLarge),
    );
    drop(store);
    let snapshot = Store::open(&path).unwrap().snapshot().unwrap();
    assert_eq!(snapshot.header, vec![5; 65]);
    assert_eq!(snapshot.records, vec![("id-2".into(), vec![4; 56])]);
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
        let tx = store.db.transaction().unwrap();
        tx.execute("UPDATE vault SET header = X'00'", []).unwrap();
        tx.execute("UPDATE records SET ciphertext = zeroblob(65536)", [])
            .unwrap();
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
    let snapshot = Store::open(&path).unwrap().snapshot().unwrap();
    assert_eq!(snapshot.header, fixture().header);
    assert_eq!(snapshot.records, fixture().records);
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
    assert_eq!(second.update("id-1", &[9]), Err(Error::Conflict));
    assert!(matches!(second.snapshot(), Err(Error::Conflict)));
    let snapshot = first.snapshot().unwrap();
    assert_eq!(snapshot.header, vec![7; 44]);
    assert_eq!(snapshot.records, fixture().records);
}
