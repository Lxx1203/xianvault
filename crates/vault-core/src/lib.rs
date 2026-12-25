//! 密码库核心。每个 Vault 代表一次解锁会话，锁定时由宿主丢弃整个对象。

mod backup;
mod entry;
pub mod generator;
mod integrity;
mod totp;

use entry::Record;
pub use entry::{Detail, EntryInput, Summary};
pub use integrity::IntegrityWarning;
use std::{collections::BTreeMap, mem, path::Path, sync::Arc};
pub use totp::TotpCode;
use xianvault_crypto::{self as crypto, DataKey, Header};
use xianvault_storage::{Snapshot, Store};
use zeroize::Zeroizing;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("主密码需至少 10 个字符且不超过 1024 字节")]
    MasterLength,
    #[error("{0}")]
    InvalidEntry(&'static str),
    #[error("未找到条目，请刷新列表")]
    NotFound,
    #[error("密码库损坏或格式不受支持")]
    InvalidVault,
    #[error("请先核对密码库条目并确认完整性，再修改条目或导出备份")]
    Unverified,
    #[error("部分条目无法读取，当前密码库只能查看，请从备份恢复到新库")]
    Damaged,
    #[error("设备授权已失效，请使用主密码重新授权")]
    InvalidDevice,
    #[error("备份损坏、版本不受支持或备份时的主密码错误")]
    InvalidBackup,
    #[error("无法读写备份，请检查文件位置和访问权限")]
    BackupIo,
    #[error("文件已存在，请选择新位置")]
    Exists,
    #[error("无法编码条目")]
    Encoding,
    #[error(transparent)]
    Crypto(#[from] crypto::Error),
    #[error(transparent)]
    Storage(#[from] xianvault_storage::Error),
}

type Result<T> = std::result::Result<T, Error>;

/// 仅缓存搜索所需的摘要，密码、动态验证码密钥和备注按需解密。
struct CachedEntry {
    summary: Summary,
    ciphertext: Vec<u8>,
}

impl CachedEntry {
    fn encrypt(key: &DataKey, vault_id: &str, record: Record) -> Result<Self> {
        let plaintext = record.encode()?;
        let ciphertext = crypto::seal(key, vault_id, &record.detail.id, &plaintext)?;
        Ok(Self {
            summary: record.summary(),
            ciphertext,
        })
    }
}

#[derive(Default)]
struct EntryIndex {
    active: BTreeMap<String, CachedEntry>,
    trash: BTreeMap<String, CachedEntry>,
}

/// 只返回通过完整校验的条目数量，不暴露备份中的条目内容。
#[derive(serde::Serialize, Debug, PartialEq, Eq)]
pub struct BackupInfo {
    pub entries: usize,
    pub trashed: usize,
}

struct VerifiedBackup {
    snapshot: Snapshot,
    header: Header,
    key: DataKey,
    entries: EntryIndex,
}

/// 一次性授权只持有本次会话的库头原始字节，不保留主密码或解包后的密钥。
pub struct DeviceAuthorization(Arc<[u8]>);

pub struct Vault {
    store: Store,
    key: DataKey,
    header: Header,
    header_bytes: Arc<[u8]>,
    entries: EntryIndex,
    warning: Option<IntegrityWarning>,
    damaged: usize,
}

fn validate_master(password: &str) -> Result<()> {
    if password.len() > 1024 || password.chars().count() < 10 {
        return Err(Error::MasterLength);
    }
    Ok(())
}

fn encode_header(header: &Header) -> Result<Vec<u8>> {
    serde_json::to_vec(header).map_err(|_| Error::InvalidVault)
}

fn decrypt(key: &DataKey, vault_id: &str, id: &str, ciphertext: &[u8]) -> Result<Record> {
    let bytes = crypto::open(key, vault_id, id, ciphertext).map_err(|_| Error::InvalidVault)?;
    let record: Record = serde_json::from_slice(&bytes).map_err(|_| Error::InvalidVault)?;
    if record.detail.id != id || record.validate().is_err() {
        return Err(Error::InvalidVault);
    }
    Ok(record)
}

/// 返回通过逐条认证的记录和未通过的数量，由调用方决定是否接受部分结果。
fn index_records(snapshot: &Snapshot, key: &DataKey, header: &Header) -> (EntryIndex, usize) {
    let mut entries = EntryIndex::default();
    let mut damaged = 0;
    for (id, ciphertext) in &snapshot.records {
        if id.len() != 32
            || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            || entries.active.contains_key(id)
            || entries.trash.contains_key(id)
        {
            damaged += 1;
            continue;
        }
        let Ok(record) = decrypt(key, &header.vault_id, id, ciphertext) else {
            damaged += 1;
            continue;
        };
        let target = if record.trashed {
            &mut entries.trash
        } else {
            &mut entries.active
        };
        target.insert(
            id.clone(),
            CachedEntry {
                summary: record.summary(),
                ciphertext: ciphertext.clone(),
            },
        );
    }
    (entries, damaged)
}

fn read_verified_backup(path: &Path, password: &str) -> Result<VerifiedBackup> {
    validate_master(password)?;
    let (snapshot, header, key) = backup::read(path, password)?;
    // 验证和恢复复用同一套逐条检查，包括回收站中的记录。备份不接受部分结果。
    let (entries, damaged) = index_records(&snapshot, &key, &header);
    if damaged > 0 {
        return Err(Error::InvalidBackup);
    }
    Ok(VerifiedBackup {
        snapshot,
        header,
        key,
        entries,
    })
}

fn summaries(source: &BTreeMap<String, CachedEntry>, query: &str) -> Vec<Summary> {
    let query = Zeroizing::new(query.trim().to_lowercase());
    let mut results: Vec<_> = source
        .values()
        .map(|entry| &entry.summary)
        .filter(|item| item.matches(&query))
        .cloned()
        .collect();
    results.sort_by(|a, b| {
        a.title
            .cmp(&b.title)
            .then_with(|| a.username.cmp(&b.username))
    });
    results
}

impl Vault {
    pub fn create(path: &Path, password: &str) -> Result<Self> {
        validate_master(password)?;
        let (header, key) = crypto::create(password)?;
        let snapshot = Snapshot {
            header: encode_header(&header)?,
            records: Vec::new(),
        };
        let entries = EntryIndex::default();
        let seal = entries.seal(&key, &header.vault_id)?;
        Ok(Self {
            store: Store::create_with_seal(path, &snapshot, Some(&seal))?,
            key,
            header,
            header_bytes: snapshot.header.into(),
            entries,
            warning: None,
            damaged: 0,
        })
    }

    pub fn unlock(path: &Path, password: &str) -> Result<Self> {
        validate_master(password)?;
        Self::open_with(Store::open(path)?, |header, _| {
            Ok(crypto::unlock(header, password)?)
        })
    }

    /// 系统认证前只查询公开句柄，不解密或加载条目。
    pub fn device_handle(path: &Path) -> Result<Option<Vec<u8>>> {
        Ok(Store::open(path)?
            .device_unlock()?
            .map(|(handle, _)| handle))
    }

    pub fn unlock_with_device(path: &Path, handle: &[u8], key: &[u8; 32]) -> Result<Self> {
        let store = Store::open(path)?;
        // 系统认证期间授权可能已经替换或撤销。与快照共用同一版本检查过的连接。
        let (stored_handle, wrapped) = store.device_unlock()?.ok_or(Error::InvalidDevice)?;
        if stored_handle != handle {
            return Err(Error::InvalidDevice);
        }
        Self::open_with(store, |header, bytes| {
            header.validate()?;
            Ok(crypto::unlock_with_device(bytes, handle, key, &wrapped)?)
        })
    }

    fn open_with(
        store: Store,
        unlock: impl FnOnce(&Header, &[u8]) -> Result<DataKey>,
    ) -> Result<Self> {
        let (snapshot, seal, unreadable) = store.snapshot_with_seal()?;
        let header: Header =
            serde_json::from_slice(&snapshot.header).map_err(|_| Error::InvalidVault)?;
        let key = unlock(&header, &snapshot.header)?;
        // 数据密钥已通过认证，单条损坏不再阻止读取其余条目。
        let (entries, damaged) = index_records(&snapshot, &key, &header);
        let damaged = damaged + unreadable;
        let warning = if damaged > 0 {
            Some(IntegrityWarning::Damaged)
        } else {
            entries.check_seal(&key, &header.vault_id, seal.as_deref())
        };
        Ok(Self {
            warning,
            damaged,
            store,
            key,
            header,
            header_bytes: snapshot.header.into(),
            entries,
        })
    }

    pub fn authorize_device(&self, password: &str) -> Result<DeviceAuthorization> {
        validate_master(password)?;
        drop(crypto::unlock(&self.header, password)?);
        Ok(DeviceAuthorization(Arc::clone(&self.header_bytes)))
    }

    pub fn enable_device(
        &mut self,
        authorization: DeviceAuthorization,
        handle: &[u8],
        key: &[u8; 32],
    ) -> Result<()> {
        // 比较会话持有的库头实例，即使是从相同备份恢复的副本也不能复用授权。
        if !Arc::ptr_eq(&authorization.0, &self.header_bytes) {
            return Err(Error::InvalidDevice);
        }
        drop(authorization);
        let wrapped = crypto::wrap_for_device(&self.key, &self.header_bytes, handle, key)?;
        self.store.set_device_unlock(handle, &wrapped)?;
        self.invalidate_device_authorizations();
        Ok(())
    }

    pub fn disable_device(&mut self) -> Result<()> {
        self.store.clear_device_unlock()?;
        self.invalidate_device_authorizations();
        Ok(())
    }

    fn invalidate_device_authorizations(&mut self) {
        // 若还有系统弹框持有旧库头，分离共享实例，使迟到的授权不能覆盖当前设置。
        Arc::make_mut(&mut self.header_bytes);
    }

    pub fn change_password(&mut self, current: &str, new_password: &str) -> Result<()> {
        validate_master(current)?;
        validate_master(new_password)?;
        let verified = crypto::unlock(&self.header, current)?;
        let header = crypto::rewrap(&self.header, &verified, new_password)?;
        let bytes = encode_header(&header)?;
        // 存储层在事务内检查版本，另一进程修改过密码库时拒绝写入。
        self.store.replace_header(&bytes)?;
        self.header = header;
        self.header_bytes = bytes.into();
        Ok(())
    }

    pub fn backup(&self, path: &Path) -> Result<()> {
        self.require_verified()?;
        let snapshot = self.store.snapshot()?;
        backup::write(path, &snapshot, &self.key, &self.header.vault_id)
    }

    pub fn verify_backup(backup: &Path, password: &str) -> Result<BackupInfo> {
        let verified = read_verified_backup(backup, password)?;
        Ok(BackupInfo {
            entries: verified.entries.active.len(),
            trashed: verified.entries.trash.len(),
        })
    }

    pub fn restore(backup: &Path, new_path: &Path, password: &str) -> Result<Self> {
        let VerifiedBackup {
            snapshot,
            header,
            key,
            entries,
        } = read_verified_backup(backup, password)?;
        let seal = entries.seal(&key, &header.vault_id)?;
        let store = Store::create_with_seal(new_path, &snapshot, Some(&seal))?;
        Ok(Self {
            warning: None,
            damaged: 0,
            store,
            key,
            header,
            header_bytes: snapshot.header.into(),
            entries,
        })
    }

    pub fn search(&self, query: &str) -> Vec<Summary> {
        summaries(&self.entries.active, query)
    }

    pub fn trash(&self) -> Vec<Summary> {
        summaries(&self.entries.trash, "")
    }

    pub fn trash_count(&self) -> usize {
        self.entries.trash.len()
    }

    fn load(&self, id: &str) -> Result<Record> {
        let entry = self.entries.active.get(id).ok_or(Error::NotFound)?;
        decrypt(&self.key, &self.header.vault_id, id, &entry.ciphertext)
    }

    pub fn detail(&self, id: &str) -> Result<Detail> {
        let mut record = self.load(id)?;
        Ok(Detail {
            fields: mem::take(&mut record.detail),
            has_totp: record.totp.is_some(),
        })
    }

    pub fn password(&self, id: &str) -> Result<Zeroizing<String>> {
        Ok(Zeroizing::new(mem::take(&mut self.load(id)?.password)))
    }

    pub fn totp(&self, id: &str, unix_seconds: u64) -> Result<TotpCode> {
        self.load(id)?
            .totp
            .as_ref()
            .ok_or(Error::InvalidEntry("此条目未配置动态验证码"))?
            .generate(unix_seconds)
    }

    pub fn save(&mut self, mut input: EntryInput) -> Result<String> {
        let (id, previous) = match input.id.take() {
            Some(id) => {
                let existing = self.load(&id)?;
                (id, Some(existing))
            }
            None => (crypto::new_id()?, None),
        };
        let updating = previous.is_some();
        let record = Record::from_input(&id, input, previous)?;
        let entry = CachedEntry::encrypt(&self.key, &self.header.vault_id, record)?;
        let seal = self.seal_change(&id, Some(&entry))?;
        if updating {
            self.store.update(&id, &entry.ciphertext, &seal)?;
        } else {
            self.store.insert(&id, &entry.ciphertext, &seal)?;
        }
        self.entries.active.insert(id.clone(), entry);
        Ok(id)
    }

    /// 移入回收站，保留原条目标识及全部字段。
    pub fn delete(&mut self, id: &str) -> Result<()> {
        self.set_trashed(id, true)
    }

    pub fn restore_entry(&mut self, id: &str) -> Result<()> {
        self.set_trashed(id, false)
    }

    fn set_trashed(&mut self, id: &str, trashed: bool) -> Result<()> {
        let source = if trashed {
            &self.entries.active
        } else {
            &self.entries.trash
        };
        let entry = source.get(id).ok_or(Error::NotFound)?;
        let mut record = decrypt(&self.key, &self.header.vault_id, id, &entry.ciphertext)?;
        record.trashed = trashed;
        let updated = CachedEntry::encrypt(&self.key, &self.header.vault_id, record)?;
        // 写入成功后才移动索引，写入冲突时界面仍可读取原记录。
        let seal = self.seal_change(id, Some(&updated))?;
        self.store.update(id, &updated.ciphertext, &seal)?;
        let (source, target) = if trashed {
            (&mut self.entries.active, &mut self.entries.trash)
        } else {
            (&mut self.entries.trash, &mut self.entries.active)
        };
        source.remove(id);
        target.insert(id.to_owned(), updated);
        Ok(())
    }

    /// 只有回收站里的条目才允许从当前库彻底删除。
    pub fn purge(&mut self, id: &str) -> Result<()> {
        if !self.entries.trash.contains_key(id) {
            return Err(Error::NotFound);
        }
        let seal = self.seal_change(id, None)?;
        self.store.delete(id, &seal)?;
        self.entries.trash.remove(id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn master_length_uses_characters_for_minimum_and_bytes_for_limit() {
        assert!(validate_master("").is_err());
        assert!(validate_master(&"字".repeat(9)).is_err());
        assert!(validate_master(&"字".repeat(10)).is_ok());
        assert!(validate_master(&"a".repeat(1024)).is_ok());
        assert!(validate_master(&"字".repeat(342)).is_err());
    }

    #[test]
    fn valid_device_wrap_cannot_bypass_header_validation_in_an_empty_vault() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("invalid.sqlite");
        let (header, key) = crypto::create("test-only password").unwrap();
        let mut invalid = serde_json::to_value(header).unwrap();
        invalid["format"] = 999.into();
        let snapshot = Snapshot {
            header: serde_json::to_vec(&invalid).unwrap(),
            records: Vec::new(),
        };
        let device = [1; 32];
        let wrapped = crypto::wrap_for_device(&key, &snapshot.header, b"handle", &device).unwrap();
        Store::create(&path, &snapshot)
            .unwrap()
            .set_device_unlock(b"handle", &wrapped)
            .unwrap();
        assert!(matches!(
            Vault::unlock_with_device(&path, b"handle", &device),
            Err(Error::Crypto(crypto::Error::InvalidFormat))
        ));
    }

    #[test]
    fn authenticated_backup_with_invalid_inner_record_never_creates_a_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("invalid.xvbackup");
        let destination = dir.path().join("new.sqlite");
        let password = "test-only password";
        let (header, key) = crypto::create(password).unwrap();
        let snapshot = Snapshot {
            header: encode_header(&header).unwrap(),
            records: vec![(crypto::new_id().unwrap(), vec![1, 2, 3])],
        };
        backup::write(&path, &snapshot, &key, &header.vault_id).unwrap();
        assert!(matches!(
            Vault::verify_backup(&path, password),
            Err(Error::InvalidBackup)
        ));
        assert!(matches!(
            Vault::restore(&path, &destination, password),
            Err(Error::InvalidBackup)
        ));
        assert!(!destination.exists());
    }
}
