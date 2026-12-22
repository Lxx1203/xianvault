//! XVBK v1 的长度和数量均为小端 u32。明文前缀包含版本、头长度和受保护的库头。
//! 整体密文覆盖同一前缀、条目数和每条记录的 32 字节 ID、密文长度、密文。
//! 换主密码只重新包装数据密钥，因此也必须认证前缀，避免新旧备份的库头被互换。

use std::{
    fs::File,
    io::{ErrorKind, Read, Write},
    path::Path,
};

use tempfile::NamedTempFile;
use xianvault_crypto::{self as crypto, DataKey, Header};
use xianvault_storage::{MAX_BLOB_BYTES, MAX_HEADER_BYTES, MAX_RECORDS, MAX_TOTAL_BYTES, Snapshot};

use crate::Error;

const MAGIC: &[u8; 8] = b"XVBK\x01\0\0\0";
const ID_BYTES: usize = 32;
const MAX_FILE_BYTES: usize = 2 * (MAGIC.len() + 4 + MAX_HEADER_BYTES)
    + crypto::SEAL_OVERHEAD
    + 4
    + MAX_RECORDS * (ID_BYTES + 4)
    + MAX_TOTAL_BYTES;

pub(super) fn write(
    path: &Path,
    snapshot: &Snapshot,
    key: &DataKey,
    vault_id: &str,
) -> Result<(), Error> {
    if !(1..=MAX_HEADER_BYTES).contains(&snapshot.header.len())
        || snapshot.records.len() > MAX_RECORDS
    {
        return Err(Error::InvalidBackup);
    }
    let mut blob_bytes = 0;
    for (id, blob) in &snapshot.records {
        if id.len() != ID_BYTES
            || !(1..=MAX_BLOB_BYTES).contains(&blob.len())
            || blob.len() > MAX_TOTAL_BYTES - blob_bytes
        {
            return Err(Error::InvalidBackup);
        }
        blob_bytes += blob.len();
    }
    let prefix_len = MAGIC.len() + 4 + snapshot.header.len();
    let mut payload =
        Vec::with_capacity(prefix_len + 4 + snapshot.records.len() * (ID_BYTES + 4) + blob_bytes);
    payload.extend_from_slice(MAGIC);
    payload.extend_from_slice(&(snapshot.header.len() as u32).to_le_bytes());
    payload.extend_from_slice(&snapshot.header);
    payload.extend_from_slice(&(snapshot.records.len() as u32).to_le_bytes());
    for (id, blob) in &snapshot.records {
        payload.extend_from_slice(id.as_bytes());
        payload.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        payload.extend_from_slice(blob);
    }
    let sealed = crypto::seal(key, vault_id, "backup", &payload)?;

    let directory = path.parent().ok_or(Error::BackupIo)?;
    let mut file = NamedTempFile::new_in(directory).map_err(|_| Error::BackupIo)?;
    file.write_all(&payload[..prefix_len])
        .and_then(|_| file.write_all(&sealed))
        .and_then(|_| file.as_file().sync_all())
        .map_err(|_| Error::BackupIo)?;
    file.persist_noclobber(path)
        .map_err(|e| match e.error.kind() {
            ErrorKind::AlreadyExists => Error::Exists,
            _ => Error::BackupIo,
        })?;
    Ok(())
}

fn read_size(input: &mut &[u8], limit: usize) -> Result<usize, Error> {
    let mut raw = [0; 4];
    input
        .read_exact(&mut raw)
        .map_err(|_| Error::InvalidBackup)?;
    let n = u32::from_le_bytes(raw) as usize;
    (n <= limit).then_some(n).ok_or(Error::InvalidBackup)
}

pub(super) fn read(path: &Path, password: &str) -> Result<(Snapshot, Header, DataKey), Error> {
    // 先筛掉命名管道等特殊文件，避免打开时阻塞。读取仍限制在已检查的长度内。
    let meta = path.metadata().map_err(|_| Error::BackupIo)?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES as u64 {
        return Err(Error::InvalidBackup);
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize + 1);
    File::open(path)
        .map_err(|_| Error::BackupIo)?
        .take(meta.len() + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::BackupIo)?;
    if bytes.len() as u64 != meta.len() {
        return Err(Error::InvalidBackup);
    }

    let mut sealed = bytes.strip_prefix(MAGIC).ok_or(Error::InvalidBackup)?;
    let header_len = read_size(&mut sealed, MAX_HEADER_BYTES)?;
    let raw = sealed.split_off(..header_len).ok_or(Error::InvalidBackup)?;
    let prefix = &bytes[..bytes.len() - sealed.len()];
    if sealed.len() < crypto::SEAL_OVERHEAD + prefix.len() + 4 {
        return Err(Error::InvalidBackup);
    }
    let header: Header = serde_json::from_slice(raw).map_err(|_| Error::InvalidBackup)?;
    let key = crypto::unlock(&header, password).map_err(|_| Error::InvalidBackup)?;
    let payload =
        crypto::open(&key, &header.vault_id, "backup", sealed).map_err(|_| Error::InvalidBackup)?;
    let input = payload.strip_prefix(prefix).ok_or(Error::InvalidBackup)?;
    let raw = raw.to_vec();
    drop(bytes);
    Ok((parse_records(raw, input)?, header, key))
}

fn parse_records(header: Vec<u8>, mut input: &[u8]) -> Result<Snapshot, Error> {
    let count = read_size(&mut input, MAX_RECORDS)?;
    let mut records = Vec::with_capacity(count);
    let mut remaining = MAX_TOTAL_BYTES;
    for _ in 0..count {
        let id = input.split_off(..ID_BYTES).ok_or(Error::InvalidBackup)?;
        let id = str::from_utf8(id).map_err(|_| Error::InvalidBackup)?;
        let len = read_size(&mut input, MAX_BLOB_BYTES.min(remaining))?;
        if len == 0 {
            return Err(Error::InvalidBackup);
        }
        remaining -= len;
        let blob = input.split_off(..len).ok_or(Error::InvalidBackup)?;
        records.push((id.to_owned(), blob.to_vec()));
    }
    if !input.is_empty() {
        return Err(Error::InvalidBackup);
    }
    Ok(Snapshot { header, records })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_invalid_count_length_truncation_and_trailing_bytes() {
        let mut input = 1_u32.to_le_bytes().to_vec();
        input.extend_from_slice(&[b'a'; ID_BYTES]);
        input.extend_from_slice(&1_u32.to_le_bytes());
        input.push(42);
        for end in 0..input.len() {
            assert!(parse_records(vec![], &input[..end]).is_err());
        }
        let snapshot = parse_records(vec![], &input).unwrap();
        assert_eq!(snapshot.records, vec![("a".repeat(ID_BYTES), vec![42])]);
        input.push(0);
        assert!(parse_records(vec![], &input).is_err());
        input[4 + ID_BYTES..8 + ID_BYTES].fill(0xff);
        assert!(parse_records(vec![], &input).is_err());
        assert!(parse_records(vec![], &u32::MAX.to_le_bytes()).is_err());
    }

    #[test]
    fn export_is_exclusive_and_authenticates_exact_header_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.xvbackup");
        let password = "test-only password";
        let (header, key) = crypto::create(password).unwrap();
        let mut snapshot = Snapshot {
            header: serde_json::to_vec(&header).unwrap(),
            records: vec![],
        };
        snapshot.header.push(b' ');
        write(&path, &snapshot, &key, &header.vault_id).unwrap();
        let (recovered, _, _) = read(&path, password).unwrap();
        assert!(recovered.records.is_empty());
        assert_eq!(recovered.header, snapshot.header);
        let mut bytes = std::fs::read(&path).unwrap();
        assert!(matches!(
            write(&path, &snapshot, &key, &header.vault_id),
            Err(Error::Exists)
        ));
        assert_eq!(bytes, std::fs::read(&path).unwrap());

        // JSON 等价且解包密钥不变，只有外层认证能发现明文前缀的改动。
        bytes[MAGIC.len() + 4 + snapshot.header.len() - 1] = b'\n';
        std::fs::write(&path, bytes).unwrap();
        assert!(matches!(read(&path, password), Err(Error::InvalidBackup)));
    }
}
