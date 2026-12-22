//! 密码库核心。每个 Vault 代表一次解锁会话，锁定时由宿主丢弃整个对象。

mod backup;
mod entry;
pub mod generator;

use entry::Record;
pub use entry::{Detail, EntryInput, Summary};
use std::{collections::BTreeMap, mem, path::Path};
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

/// 仅缓存搜索所需的摘要，密码和备注按需解密。
struct CachedEntry {
    summary: Summary,
    ciphertext: Vec<u8>,
}

pub struct Vault {
    store: Store,
    key: DataKey,
    header: Header,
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
            entries: BTreeMap::new(),
        })
    }

    pub fn unlock(path: &Path, password: &str) -> Result<Self> {
        validate_master(password)?;
        let store = Store::open(path)?;
        let snapshot = store.snapshot()?;
        let header: Header =
            serde_json::from_slice(&snapshot.header).map_err(|_| Error::InvalidVault)?;
        let key = crypto::unlock(&header, password)?;
        let entries = index_records(&snapshot, &key, &header)?;
        Ok(Self {
            store,
            key,
            header,
            entries,
        })
    }

    pub fn change_password(&mut self, current: &str, new_password: &str) -> Result<()> {
        validate_master(current)?;
        validate_master(new_password)?;
        let verified = crypto::unlock(&self.header, current)?;
        let header = crypto::rewrap(&self.header, &verified, new_password)?;
        // 存储层在事务内检查版本，另一进程修改过密码库时拒绝写入。
        self.store.replace_header(&encode_header(&header)?)?;
        self.header = header;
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
        Ok(mem::take(&mut self.load(id)?.detail))
    }

    pub fn password(&self, id: &str) -> Result<Zeroizing<String>> {
        Ok(Zeroizing::new(mem::take(&mut self.load(id)?.password)))
    }

    pub fn save(&mut self, mut input: EntryInput) -> Result<String> {
        let updating = input.id.is_some();
        let id = match input.id.take() {
            Some(id) => {
                if !self.entries.contains_key(&id) {
                    return Err(Error::NotFound);
                }
                if input.password.is_none() {
                    input.password = Some(mem::take(&mut self.load(&id)?.password));
                }
                id
            }
            None => crypto::new_id()?,
        };
        let record = Record::from_input(&id, input)?;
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
