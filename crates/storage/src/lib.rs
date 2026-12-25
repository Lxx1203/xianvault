//! SQLite 只接收受保护的库头、随机记录标识、密文和可选的设备授权。业务字段的认证由 vault-core 负责。

use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Params, Statement, Transaction, TransactionBehavior,
    config::DbConfig, limits::Limit, params, types::ValueRef,
};
use std::io::ErrorKind;
use std::path::Path;
use tempfile::NamedTempFile;

const APPLICATION_ID: i32 = i32::from_be_bytes(*b"XVLT");
const SCHEMA_VERSION: i32 = 1;
const MAX_DEVICE_FIELD_BYTES: usize = 16 * 1024;
const MAX_SEAL_BYTES: usize = 256;
pub const MAX_HEADER_BYTES: usize = 16 * 1024;
pub const MAX_RECORDS: usize = 100_000;
pub const MAX_BLOB_BYTES: usize = 1024 * 1024;
pub const MAX_TOTAL_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("无法读写密码库")]
    Storage,
    #[error("目标文件已存在")]
    AlreadyExists,
    #[error("不支持此密码库版本")]
    UnsupportedVersion,
    #[error("密码库发生冲突，请重新打开")]
    Conflict,
    #[error("密码库格式无效")]
    InvalidData,
    #[error("超出密码库容量限制")]
    TooLarge,
    #[error("未找到条目")]
    MissingRecord,
}

// 避免向上层传播包含路径、SQL 或数据片段的底层错误。
impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode::*;
        match error.sqlite_error_code() {
            Some(DatabaseBusy | DatabaseLocked | ConstraintViolation) => Self::Conflict,
            Some(DatabaseCorrupt | NotADatabase) => Self::InvalidData,
            Some(TooBig) => Self::TooLarge,
            _ => Self::Storage,
        }
    }
}

type Result<T> = std::result::Result<T, Error>;
type DeviceUnlock = (Vec<u8>, Vec<u8>);

/// 仅包含可移植的库数据，设备授权始终留在原库。
pub struct Snapshot {
    pub header: Vec<u8>,
    pub records: Vec<(String, Vec<u8>)>,
}

pub struct Store {
    db: Connection,
    data_version: i64,
}

fn connect(path: &Path) -> Result<Connection> {
    // macOS 的临时目录等可能经由符号链接访问。允许父目录链接，拒绝文件本身的链接。
    #[cfg(unix)]
    let path = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()
        .map_err(|_| Error::Storage)?
        .join(path.file_name().ok_or(Error::Storage)?);
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false)?;
    // 在 SQLite 分配整行内存前限制损坏文件中的异常长度。预留行头及记录标识空间。
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, (MAX_BLOB_BYTES + 256) as i32)?;
    db.execute_batch(
        "PRAGMA temp_store = MEMORY;
         PRAGMA synchronous = FULL;
         PRAGMA secure_delete = ON;",
    )?;
    Ok(db)
}

fn check_size(len: usize, max: usize) -> Result<()> {
    match len {
        0 => Err(Error::InvalidData),
        n if n > max => Err(Error::TooLarge),
        _ => Ok(()),
    }
}

fn check_record(id: &str, blob: &[u8]) -> Result<()> {
    check_size(id.len(), 64)?;
    check_size(blob.len(), MAX_BLOB_BYTES)
}

// 仅将归因于单行的损坏视为不可读。磁盘读写和锁冲突等错误继续中止整个读取。
fn read_record(query: &mut Statement<'_>, rowid: i64) -> Result<Option<(String, Vec<u8>)>> {
    let record = query.query_row([rowid], |row| {
        Ok(match (row.get_ref(0)?, row.get_ref(1)?) {
            (ValueRef::Text(id), ValueRef::Blob(blob)) => str::from_utf8(id)
                .ok()
                .filter(|id| check_record(id, blob).is_ok())
                .map(|id| (id.to_owned(), blob.to_vec())),
            _ => None,
        })
    });
    match record.map_err(Error::from) {
        Err(Error::InvalidData | Error::TooLarge) => Ok(None),
        other => other,
    }
}

fn data_version(db: &Connection) -> Result<i64> {
    Ok(db.query_row("PRAGMA data_version", [], |row| row.get(0))?)
}

fn has_device_table(tx: &Transaction<'_>) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema
         WHERE name = 'device_unlock' COLLATE NOCASE AND type IN ('table', 'view'))",
        [],
        |row| row.get(0),
    )?)
}

fn read_device_unlock(tx: &Transaction<'_>) -> Result<Option<DeviceUnlock>> {
    if !has_device_table(tx)? {
        return Ok(None);
    }
    // 即使表约束损坏，也不能忽略非法 id 或额外的行。
    let mut query = tx.prepare("SELECT id, handle, wrapped FROM device_unlock LIMIT 2")?;
    let mut rows = query.query([])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let (ValueRef::Integer(1), ValueRef::Blob(handle), ValueRef::Blob(wrapped)) =
        (row.get_ref(0)?, row.get_ref(1)?, row.get_ref(2)?)
    else {
        return Err(Error::InvalidData);
    };
    check_size(handle.len(), MAX_DEVICE_FIELD_BYTES)?;
    check_size(wrapped.len(), MAX_DEVICE_FIELD_BYTES)?;
    let device = (handle.to_vec(), wrapped.to_vec());
    if rows.next()?.is_some() {
        return Err(Error::InvalidData);
    }
    Ok(Some(device))
}

fn revoke_device_unlock(tx: &Transaction<'_>) -> Result<()> {
    // 不读取损坏的授权也能禁用。保留 WHERE，避免 SQLite 对空表执行整表截断写入。
    if has_device_table(tx)? {
        tx.execute("DELETE FROM device_unlock WHERE 1", [])?;
    }
    Ok(())
}

fn seal_object(tx: &Transaction<'_>) -> Result<Option<String>> {
    Ok(tx
        .query_row(
            "SELECT type FROM sqlite_schema
             WHERE name = 'record_integrity' COLLATE NOCASE AND type IN ('table', 'view')",
            [],
            |row| row.get(0),
        )
        .optional()?)
}

// 可选的本地校验表，保持 v1 库头、条目和备份不变。缺表可能是旧库或校验数据被移除。
// 表存在但不可读或行异常时，返回无效封装，使上层仍能展示逐条认证通过的数据并报警。
fn read_seal(tx: &Transaction<'_>) -> Result<Option<Vec<u8>>> {
    match seal_object(tx)?.as_deref() {
        None => return Ok(None),
        Some("table") => {}
        // 不查询同名视图，也不能把它当成缺少校验的旧库。
        Some(_) => return Ok(Some(Vec::new())),
    }
    let seal = tx
        .query_row(
            "SELECT seal FROM record_integrity
             WHERE id = 1 AND (SELECT count(*) FROM record_integrity) = 1",
            [],
            |row| match row.get_ref(0)? {
                ValueRef::Blob(bytes) if bytes.len() <= MAX_SEAL_BYTES => Ok(bytes.to_vec()),
                _ => Ok(Vec::new()),
            },
        )
        .unwrap_or_default();
    Ok(Some(seal))
}

fn create_seal(tx: &Transaction<'_>, seal: &[u8]) -> Result<()> {
    check_size(seal.len(), MAX_SEAL_BYTES)?;
    tx.execute_batch(
        "CREATE TABLE record_integrity (
             id INTEGER PRIMARY KEY CHECK(id = 1),
             seal BLOB NOT NULL
         ) STRICT;",
    )?;
    tx.execute(
        "INSERT INTO record_integrity (id, seal) VALUES (1, ?1)",
        [seal],
    )?;
    Ok(())
}

// 普通写入只能更新已有校验行。缺失或异常时，连同本次条目操作一起回滚。
fn write_seal(tx: &Transaction<'_>, seal: &[u8]) -> Result<()> {
    check_size(seal.len(), MAX_SEAL_BYTES)?;
    if tx.execute("UPDATE record_integrity SET seal = ?1 WHERE id = 1", [seal])? != 1
        || read_seal(tx)?.as_deref() != Some(seal)
    {
        return Err(Error::InvalidData);
    }
    Ok(())
}

const INSERT: &str = "INSERT INTO records (id, ciphertext) VALUES (?1, ?2)";

impl Store {
    /// 在同目录临时库中提交完整快照，关闭连接后再发布。目标已存在时绝不替换。
    pub fn create(path: &Path, snapshot: &Snapshot) -> Result<Self> {
        Self::create_with_seal(path, snapshot, None)
    }

    pub fn create_with_seal(path: &Path, snapshot: &Snapshot, seal: Option<&[u8]>) -> Result<Self> {
        check_size(snapshot.header.len(), MAX_HEADER_BYTES)?;
        if snapshot.records.len() > MAX_RECORDS {
            return Err(Error::TooLarge);
        }
        let temp = NamedTempFile::new_in(path.parent().ok_or(Error::Storage)?)
            .map_err(|_| Error::Storage)?
            .into_temp_path();
        let mut db = connect(&temp)?;
        let tx = db.transaction()?;
        tx.pragma_update(None, "application_id", APPLICATION_ID)?;
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        tx.execute_batch(
            "CREATE TABLE vault (
                 id INTEGER PRIMARY KEY CHECK(id = 1),
                 header BLOB NOT NULL
             ) STRICT;
             CREATE TABLE records (
                 id TEXT PRIMARY KEY,
                 ciphertext BLOB NOT NULL
             ) STRICT;",
        )?;
        tx.execute(
            "INSERT INTO vault (id, header) VALUES (1, ?1)",
            [&snapshot.header],
        )?;
        {
            let mut insert = tx.prepare(INSERT)?;
            let mut bytes = 0;
            for (id, blob) in &snapshot.records {
                check_record(id, blob)?;
                bytes += blob.len();
                check_size(bytes, MAX_TOTAL_BYTES)?;
                insert.execute(params![id, blob])?;
            }
        }
        if let Some(seal) = seal {
            create_seal(&tx, seal)?;
        }
        tx.commit()?;
        db.close().map_err(|_| Error::Storage)?;
        temp.persist_noclobber(path)
            .map_err(|e| match e.error.kind() {
                ErrorKind::AlreadyExists => Error::AlreadyExists,
                _ => Error::Storage,
            })?;
        Self::open(path)
    }

    pub fn open(path: &Path) -> Result<Self> {
        let mut db = connect(path)?;
        let tx = db.transaction()?;
        let app: i32 = tx.query_row("PRAGMA application_id", [], |row| row.get(0))?;
        if app != APPLICATION_ID {
            return Err(Error::InvalidData);
        }
        let version: i32 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version != SCHEMA_VERSION {
            return Err(Error::UnsupportedVersion);
        }
        let data_version = data_version(&tx)?;
        tx.commit()?;
        Ok(Self { db, data_version })
    }

    fn read_transaction(&self) -> Result<Transaction<'_>> {
        let tx = self.db.unchecked_transaction()?;
        if data_version(&tx)? != self.data_version {
            return Err(Error::Conflict);
        }
        Ok(tx)
    }

    /// 在同一读事务中取得库头和记录，防止备份跨越一次主密码修改。
    pub fn snapshot(&self) -> Result<Snapshot> {
        match self.snapshot_with_seal()? {
            (snapshot, _, 0) => Ok(snapshot),
            _ => Err(Error::InvalidData),
        }
    }

    /// 跳过单条损坏的记录并返回其数量，使其余记录仍可读取。导出必须使用严格的 snapshot。
    pub fn snapshot_with_seal(&self) -> Result<(Snapshot, Option<Vec<u8>>, usize)> {
        let tx = self.read_transaction()?;
        let header: Vec<u8> = tx.query_row("SELECT header FROM vault WHERE id = 1", [], |row| {
            row.get(0)
        })?;
        check_size(header.len(), MAX_HEADER_BYTES)?;
        let mut records = Vec::new();
        let mut unreadable = 0;
        {
            // 先只列出行号再逐行读取，一行的内容损坏不会中断后面的行。
            let rowids = tx
                .prepare("SELECT rowid FROM records NOT INDEXED LIMIT ?1")?
                .query_map([MAX_RECORDS as i64 + 1], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<i64>>>()?;
            if rowids.len() > MAX_RECORDS {
                return Err(Error::TooLarge);
            }
            let mut query = tx.prepare("SELECT id, ciphertext FROM records WHERE rowid = ?1")?;
            let mut bytes = 0;
            for rowid in rowids {
                let Some((id, blob)) = read_record(&mut query, rowid)? else {
                    unreadable += 1;
                    continue;
                };
                bytes += blob.len();
                if bytes > MAX_TOTAL_BYTES {
                    return Err(Error::TooLarge);
                }
                records.push((id, blob));
            }
        }
        let seal = read_seal(&tx)?;
        // 只读事务无需提交。读到损坏页后 SQLite 会拒绝 COMMIT，回滚则能正常结束。
        tx.rollback()?;
        Ok((Snapshot { header, records }, seal, unreadable))
    }

    fn write_transaction(&mut self) -> Result<Transaction<'_>> {
        // 先取得写锁再检查其他连接是否提交过数据，避免覆盖旧会话看不到的修改。
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if data_version(&tx)? != self.data_version {
            return Err(Error::Conflict);
        }
        Ok(tx)
    }

    /// 仅在显式开启时创建可选表，旧版 v1 密码库无需迁移。
    pub fn set_device_unlock(&mut self, handle: &[u8], wrapped: &[u8]) -> Result<()> {
        check_size(handle.len(), MAX_DEVICE_FIELD_BYTES)?;
        check_size(wrapped.len(), MAX_DEVICE_FIELD_BYTES)?;
        let tx = self.write_transaction()?;
        let sql = if read_device_unlock(&tx)?.is_some() {
            "UPDATE device_unlock SET handle = ?1, wrapped = ?2 WHERE id = 1"
        } else {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS device_unlock (
                     id INTEGER PRIMARY KEY CHECK(id = 1),
                     handle BLOB NOT NULL CHECK(length(handle) BETWEEN 1 AND 16384),
                     wrapped BLOB NOT NULL CHECK(length(wrapped) BETWEEN 1 AND 16384)
                 ) STRICT;",
            )?;
            "INSERT INTO device_unlock (id, handle, wrapped) VALUES (1, ?1, ?2)"
        };
        if tx.execute(sql, params![handle, wrapped])? != 1 {
            return Err(Error::InvalidData);
        }
        tx.commit()?;
        Ok(())
    }

    /// 依次返回设备句柄和设备包裹的密钥。
    pub fn device_unlock(&self) -> Result<Option<DeviceUnlock>> {
        let tx = self.read_transaction()?;
        let device = read_device_unlock(&tx)?;
        tx.commit()?;
        Ok(device)
    }

    pub fn clear_device_unlock(&mut self) -> Result<()> {
        let tx = self.write_transaction()?;
        revoke_device_unlock(&tx)?;
        tx.commit()?;
        Ok(())
    }

    fn write_one(&mut self, sql: &str, values: impl Params) -> Result<Transaction<'_>> {
        let tx = self.write_transaction()?;
        if tx.execute(sql, values)? != 1 {
            return Err(Error::MissingRecord);
        }
        let (count, bytes): (i64, i64) = tx.query_row(
            "SELECT count(*), coalesce(sum(length(ciphertext)), 0) FROM records",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        if count > MAX_RECORDS as i64 || bytes > MAX_TOTAL_BYTES as i64 {
            return Err(Error::TooLarge);
        }
        Ok(tx)
    }

    /// 用户核对旧库或异常库后才单独建立校验。写锁与版本检查确保内容仍为已核对的快照。
    pub fn establish_seal(&mut self, seal: &[u8]) -> Result<()> {
        let tx = self.write_transaction()?;
        // DROP 同时移除附属触发器。只在用户确认后替换对象，不复用未知列或约束。
        match seal_object(&tx)?.as_deref() {
            Some("table") => tx.execute_batch("DROP TABLE record_integrity")?,
            Some("view") => tx.execute_batch("DROP VIEW record_integrity")?,
            None => {}
            Some(_) => return Err(Error::InvalidData),
        }
        create_seal(&tx, seal)?;
        tx.commit()?;
        Ok(())
    }

    pub fn insert(&mut self, id: &str, blob: &[u8], seal: &[u8]) -> Result<()> {
        check_record(id, blob)?;
        let tx = self.write_one(INSERT, params![id, blob])?;
        write_seal(&tx, seal)?;
        tx.commit()?;
        Ok(())
    }

    pub fn update(&mut self, id: &str, blob: &[u8], seal: &[u8]) -> Result<()> {
        check_record(id, blob)?;
        let tx = self.write_one(
            "UPDATE records SET ciphertext = ?2 WHERE id = ?1",
            params![id, blob],
        )?;
        write_seal(&tx, seal)?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete(&mut self, id: &str, seal: &[u8]) -> Result<()> {
        let tx = self.write_one("DELETE FROM records WHERE id = ?1", [id])?;
        write_seal(&tx, seal)?;
        tx.commit()?;
        Ok(())
    }

    pub fn replace_header(&mut self, header: &[u8]) -> Result<()> {
        check_size(header.len(), MAX_HEADER_BYTES)?;
        let tx = self.write_one("UPDATE vault SET header = ?1 WHERE id = 1", [header])?;
        revoke_device_unlock(&tx)?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
