//! v1 记录集合的独立认证。只处理随机 ID 和密文，回收站也属于同一集合。
//! 备份已有整体认证，恢复时为新库重新生成封装，不改变 XVBK 格式。
use super::{CachedEntry, DataKey, EntryIndex, Error, Result, Vault, crypto};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const DOMAIN: &str = "record-set/v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum IntegrityWarning {
    Missing,
    Mismatch,
    /// 部分记录无法读取或认证。只能只读使用，不能通过重新建立校验来忽略。
    Damaged,
}

impl EntryIndex {
    // 先在临时视图中应用增删改，事务提交前不改动会话索引。
    fn digest(&self, change: Option<(&str, Option<&CachedEntry>)>) -> [u8; 32] {
        let mut records: BTreeMap<_, _> = self
            .active
            .iter()
            .chain(&self.trash)
            .map(|(id, entry)| (id.as_str(), entry))
            .collect();
        match change {
            Some((id, Some(entry))) => {
                records.insert(id, entry);
            }
            Some((id, None)) => {
                records.remove(id);
            }
            None => {}
        }
        let mut hash = Sha256::new();
        hash.update((records.len() as u64).to_le_bytes());
        for (id, entry) in records {
            // 通过逐条认证的 ID 固定为 32 个 ASCII 字节，密文使用显式长度前缀。
            hash.update(id.as_bytes());
            hash.update((entry.ciphertext.len() as u64).to_le_bytes());
            hash.update(&entry.ciphertext);
        }
        hash.finalize().into()
    }

    pub(super) fn check_seal(
        &self,
        key: &DataKey,
        vault_id: &str,
        seal: Option<&[u8]>,
    ) -> Option<IntegrityWarning> {
        let Some(seal) = seal else {
            // 没有独立可信的版本信息，不能自动将缺表的文件当成可信旧库。
            return Some(IntegrityWarning::Missing);
        };
        match crypto::open(key, vault_id, DOMAIN, seal) {
            Ok(bytes) if bytes.as_slice() == self.digest(None) => None,
            _ => Some(IntegrityWarning::Mismatch),
        }
    }

    pub(super) fn seal(&self, key: &DataKey, vault_id: &str) -> Result<Vec<u8>> {
        Ok(crypto::seal(key, vault_id, DOMAIN, &self.digest(None))?)
    }
}

impl Vault {
    pub fn integrity_warning(&self) -> Option<IntegrityWarning> {
        self.warning
    }

    /// 解锁时跳过的记录数量。无法得知这些记录的标题，也无法判断是否在回收站。
    pub fn damaged_count(&self) -> usize {
        self.damaged
    }

    /// 用户明确核对后才可建立或替换校验。失败时保持原警告和只读状态。
    pub fn confirm_records(&mut self) -> Result<()> {
        if self.damaged > 0 {
            return Err(Error::Damaged);
        }
        if self.warning.is_some() {
            let seal = self.entries.seal(&self.key, &self.header.vault_id)?;
            self.store.establish_seal(&seal)?;
            self.warning = None;
        }
        Ok(())
    }

    pub(super) fn require_verified(&self) -> Result<()> {
        match self.warning {
            None => Ok(()),
            Some(IntegrityWarning::Damaged) => Err(Error::Damaged),
            Some(_) => Err(Error::Unverified),
        }
    }

    pub(super) fn seal_change(&self, id: &str, entry: Option<&CachedEntry>) -> Result<Vec<u8>> {
        self.require_verified()?;
        let digest = self.entries.digest(Some((id, entry)));
        Ok(crypto::seal(
            &self.key,
            &self.header.vault_id,
            DOMAIN,
            &digest,
        )?)
    }
}
