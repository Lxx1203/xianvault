//! 密码库核心。每个 Vault 代表一次解锁会话，锁定时由宿主丢弃整个对象。

mod backup;
mod entry;
pub mod generator;
mod totp;

use entry::Record;
pub use entry::{Detail, EntryInput, Summary};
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

/// 一次性授权只持有本次会话的库头原始字节，不保留主密码或解包后的密钥。
pub struct DeviceAuthorization(Arc<[u8]>);

pub struct Vault {
    store: Store,
    key: DataKey,
    header: Header,
    header_bytes: Arc<[u8]>,
    entries: BTreeMap<String, CachedEntry>,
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

fn index_records(
    snapshot: &Snapshot,
    key: &DataKey,
    header: &Header,
) -> Result<BTreeMap<String, CachedEntry>> {
    let mut entries = BTreeMap::new();
    for (id, ciphertext) in &snapshot.records {
        if id.len() != 32
            || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            || entries.contains_key(id)
        {
            return Err(Error::InvalidVault);
        }
        let summary = decrypt(key, &header.vault_id, id, ciphertext)?.summary();
        entries.insert(
            id.clone(),
            CachedEntry {
                summary,
                ciphertext: ciphertext.clone(),
            },
        );
    }
    Ok(entries)
}

impl Vault {
    pub fn create(path: &Path, password: &str) -> Result<Self> {
        validate_master(password)?;
        let (header, key) = crypto::create(password)?;
        let snapshot = Snapshot {
            header: encode_header(&header)?,
            records: Vec::new(),
        };
        Ok(Self {
            store: Store::create(path, &snapshot)?,
            key,
            header,
            header_bytes: snapshot.header.into(),
            entries: BTreeMap::new(),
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
        let snapshot = store.snapshot()?;
        let header: Header =
            serde_json::from_slice(&snapshot.header).map_err(|_| Error::InvalidVault)?;
        let key = unlock(&header, &snapshot.header)?;
        let entries = index_records(&snapshot, &key, &header)?;
        Ok(Self {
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
        let snapshot = self.store.snapshot()?;
        backup::write(path, &snapshot, &self.key, &self.header.vault_id)
    }

    pub fn restore(backup: &Path, new_path: &Path, password: &str) -> Result<Self> {
        validate_master(password)?;
        let (snapshot, header, key) = backup::read(backup, password)?;
        // 验证整个备份后逐条核验密文、字段与标识，全部通过才创建新文件。
        let entries = index_records(&snapshot, &key, &header).map_err(|_| Error::InvalidBackup)?;
        let store = Store::create(new_path, &snapshot)?;
        Ok(Self {
            store,
            key,
            header,
            header_bytes: snapshot.header.into(),
            entries,
        })
    }

    pub fn search(&self, query: &str) -> Vec<Summary> {
        let query = Zeroizing::new(query.trim().to_lowercase());
        let mut results: Vec<_> = self
            .entries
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

    fn load(&self, id: &str) -> Result<Record> {
        let entry = self.entries.get(id).ok_or(Error::NotFound)?;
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
        let plaintext = record.encode()?;
        let ciphertext = crypto::seal(&self.key, &self.header.vault_id, &id, &plaintext)?;
        drop(plaintext);
        let summary = record.summary();
        drop(record);
        if updating {
            self.store.update(&id, &ciphertext)?;
        } else {
            self.store.insert(&id, &ciphertext)?;
        }
        self.entries.insert(
            id.clone(),
            CachedEntry {
                summary,
                ciphertext,
            },
        );
        Ok(id)
    }

    pub fn delete(&mut self, id: &str) -> Result<()> {
        if !self.entries.contains_key(id) {
            return Err(Error::NotFound);
        }
        self.store.delete(id)?;
        self.entries.remove(id);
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
            Vault::restore(&path, &destination, password),
            Err(Error::InvalidBackup)
        ));
        assert!(!destination.exists());
    }
}
