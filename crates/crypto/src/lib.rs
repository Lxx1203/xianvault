//! 密码库 v1。主密码只用于保护随机数据密钥，修改主密码无需重新加密条目。

use argon2::{Algorithm, Argon2, Block, Params, Version};
use chacha20poly1305::{AeadInOut, KeyInit, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

const FORMAT: u32 = 1;
const KEY_BYTES: usize = 32;
const NONCE_BYTES: usize = 24;
/// 密文由加密后的内容、16 字节认证标签和 24 字节随机 nonce 组成。
pub const SEAL_OVERHEAD: usize = 16 + NONCE_BYTES;
const WRAPPED_KEY_BYTES: usize = KEY_BYTES + SEAL_OVERHEAD;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Argon2id {
    memory_kib: u32,
    iterations: u32,
    lanes: u32,
}

// RFC 9106 §4 第二组参数。v1 只接受此配置，避免不可信备份指定任意计算量。
const KDF: Argon2id = Argon2id {
    memory_kib: 64 * 1024,
    iterations: 3,
    lanes: 4,
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    format: u32,
    pub vault_id: String,
    argon2id: Argon2id,
    salt: [u8; 16],
    wrapped_key: Vec<u8>,
}

/// 仅由已解锁会话持有。不可克隆、序列化或调试打印。
pub struct DataKey(Zeroizing<Vec<u8>>);

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Authentication,
    InvalidFormat,
    Random,
    Derivation,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Authentication => "主密码错误或密文验证失败",
            Self::InvalidFormat => "不支持的密码库格式",
            Self::Random => "无法获取系统随机数",
            Self::Derivation => "密钥派生失败",
        })
    }
}

impl std::error::Error for Error {}

pub fn new_id() -> Result<String, Error> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| Error::Random)?;
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}

pub fn create(password: &str) -> Result<(Header, DataKey), Error> {
    let mut key = DataKey(Zeroizing::new(vec![0; KEY_BYTES]));
    getrandom::fill(&mut key.0).map_err(|_| Error::Random)?;
    let header = wrap(new_id()?, &key, password)?;
    Ok((header, key))
}

pub fn unlock(header: &Header, password: &str) -> Result<DataKey, Error> {
    header.validate()?;
    let protector = derive(password, &header.salt)?;
    let aad = key_aad(&header.vault_id);
    decrypt(&protector, aad.as_bytes(), &header.wrapped_key).map(DataKey)
}

pub fn rewrap(header: &Header, key: &DataKey, new_password: &str) -> Result<Header, Error> {
    header.validate()?;
    wrap(header.vault_id.clone(), key, new_password)
}

impl Header {
    pub fn validate(&self) -> Result<(), Error> {
        if self.format != FORMAT
            || self.argon2id != KDF
            || self.wrapped_key.len() != WRAPPED_KEY_BYTES
            || self.vault_id.len() != 32
            || !self
                .vault_id
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(Error::InvalidFormat);
        }
        Ok(())
    }
}

fn derive(password: &str, salt: &[u8; 16]) -> Result<Zeroizing<Vec<u8>>, Error> {
    let params = Params::new(KDF.memory_kib, KDF.iterations, KDF.lanes, Some(KEY_BYTES))
        .map_err(|_| Error::Derivation)?;
    // 显式提供运算工作区，派生完成或出错时一并清零。
    let mut blocks = Zeroizing::new(vec![Block::default(); params.block_count()]);
    let mut key = Zeroizing::new(vec![0; KEY_BYTES]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into_with_memory(password.as_bytes(), salt, &mut key, blocks.as_mut_slice())
        .map_err(|_| Error::Derivation)?;
    Ok(key)
}

fn wrap(vault_id: String, key: &DataKey, password: &str) -> Result<Header, Error> {
    let mut salt = [0; 16];
    getrandom::fill(&mut salt).map_err(|_| Error::Random)?;
    let protector = derive(password, &salt)?;
    let aad = key_aad(&vault_id);
    let wrapped_key = encrypt(&protector, aad.as_bytes(), &key.0)?;
    Ok(Header {
        format: FORMAT,
        vault_id,
        argon2id: KDF,
        salt,
        wrapped_key,
    })
}

fn key_aad(vault_id: &str) -> String {
    format!("XianVault/{FORMAT}/key/{vault_id}")
}

// 认证原始库头（含主密码封装），长度前缀明确区分库头和不透明的二进制句柄。
fn device_aad(header: &[u8], handle: &[u8]) -> Result<Vec<u8>, Error> {
    if header.is_empty() || handle.is_empty() {
        return Err(Error::InvalidFormat);
    }
    let mut aad = format!("XianVault/{FORMAT}/device/{}/", header.len()).into_bytes();
    aad.extend_from_slice(header);
    aad.extend_from_slice(handle);
    Ok(aad)
}

/// 仅供本机设备授权使用，设备密钥由宿主借出，不随封装保存。
pub fn wrap_for_device(
    key: &DataKey,
    header: &[u8],
    handle: &[u8],
    device_key: &[u8; KEY_BYTES],
) -> Result<Vec<u8>, Error> {
    encrypt(device_key, &device_aad(header, handle)?, &key.0)
}

/// header 必须是已通过格式检查的库头原始字节。
pub fn unlock_with_device(
    header: &[u8],
    handle: &[u8],
    device_key: &[u8; KEY_BYTES],
    wrapped: &[u8],
) -> Result<DataKey, Error> {
    if wrapped.len() != WRAPPED_KEY_BYTES {
        return Err(Error::InvalidFormat);
    }
    decrypt(device_key, &device_aad(header, handle)?, wrapped).map(DataKey)
}

// 将库标识的字节长度一起纳入认证，确保不同的标识组合不会生成同一串认证数据。
fn record_aad(vault_id: &str, record_id: &str) -> String {
    format!(
        "XianVault/{FORMAT}/record/{}/{vault_id}/{record_id}",
        vault_id.len()
    )
}

/// record_id 为条目标识，或用于备份快照的保留标识 "backup"。
pub fn seal(
    key: &DataKey,
    vault_id: &str,
    record_id: &str,
    plaintext: &[u8],
) -> Result<Vec<u8>, Error> {
    let aad = record_aad(vault_id, record_id);
    encrypt(&key.0, aad.as_bytes(), plaintext)
}

pub fn open(
    key: &DataKey,
    vault_id: &str,
    record_id: &str,
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>, Error> {
    let aad = record_aad(vault_id, record_id);
    decrypt(&key.0, aad.as_bytes(), ciphertext)
}

fn encrypt(key: &[u8], aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, Error> {
    let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|_| Error::InvalidFormat)?;
    let mut nonce = XNonce::default();
    getrandom::fill(&mut nonce).map_err(|_| Error::Random)?;
    let mut buffer = Zeroizing::new(Vec::with_capacity(plaintext.len() + SEAL_OVERHEAD));
    buffer.extend_from_slice(plaintext);
    cipher
        .encrypt_in_place(&nonce, aad, &mut *buffer)
        .map_err(|_| Error::Authentication)?;
    buffer.extend_from_slice(&nonce);
    Ok(std::mem::take(&mut *buffer))
}

fn decrypt(key: &[u8], aad: &[u8], ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>, Error> {
    let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|_| Error::InvalidFormat)?;
    let (encrypted, nonce) = ciphertext
        .split_last_chunk::<NONCE_BYTES>()
        .ok_or(Error::InvalidFormat)?;
    let mut buffer = Zeroizing::new(encrypted.to_vec());
    cipher
        .decrypt_in_place(nonce.into(), aad, &mut *buffer)
        .map_err(|_| Error::Authentication)?;
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_password_and_altered_header_fail() {
        let (header, _) = create("fictional password").unwrap();
        assert!(matches!(
            unlock(&header, "incorrect"),
            Err(Error::Authentication)
        ));

        let mut tampered = header.clone();
        tampered.vault_id = new_id().unwrap();
        assert!(matches!(
            unlock(&tampered, "fictional password"),
            Err(Error::Authentication)
        ));

        let mut tampered = header.clone();
        tampered.wrapped_key[0] ^= 1;
        assert!(matches!(
            unlock(&tampered, "fictional password"),
            Err(Error::Authentication)
        ));
    }

    #[test]
    fn reject_invalid_format_before_derivation() {
        let valid = Header {
            format: FORMAT,
            vault_id: new_id().unwrap(),
            argon2id: KDF,
            salt: [0; 16],
            wrapped_key: vec![0; KEY_BYTES + SEAL_OVERHEAD],
        };
        for change in [
            |h: &mut Header| h.format += 1,
            |h: &mut Header| h.argon2id.memory_kib = u32::MAX,
            |h: &mut Header| h.argon2id.iterations = 0,
            |h: &mut Header| h.argon2id.lanes = 0,
            |h: &mut Header| h.vault_id.clear(),
            |h: &mut Header| h.wrapped_key.clear(),
        ] {
            let mut header = valid.clone();
            change(&mut header);
            assert!(matches!(unlock(&header, "test"), Err(Error::InvalidFormat)));
        }
    }

    #[test]
    fn new_master_password_rewraps_the_same_data_key() {
        let (header, key) = create("old passphrase").unwrap();
        let ciphertext = seal(&key, &header.vault_id, "example", b"test").unwrap();
        let updated = rewrap(&header, &key, "new passphrase").unwrap();
        assert_ne!(header.salt, updated.salt);
        assert_ne!(header.wrapped_key, updated.wrapped_key);
        assert_eq!(header.vault_id, updated.vault_id);
        let unlocked = unlock(&updated, "new passphrase").unwrap();
        let plaintext = open(&unlocked, &updated.vault_id, "example", &ciphertext).unwrap();
        assert_eq!(plaintext.as_slice(), b"test");
    }

    #[test]
    fn nonces_and_context_separate_records_and_backups() {
        let key = DataKey(Zeroizing::new(vec![0; KEY_BYTES]));
        let first = seal(&key, "vault", "record", b"data").unwrap();
        let second = seal(&key, "vault", "record", b"data").unwrap();
        assert_eq!(first.len(), SEAL_OVERHEAD + 4);
        assert_ne!(
            first.last_chunk::<NONCE_BYTES>(),
            second.last_chunk::<NONCE_BYTES>()
        );
        assert!(open(&key, "other", "record", &first).is_err());
        assert!(open(&key, "vault", "different", &first).is_err());
        assert!(open(&key, "vault", "backup", &first).is_err());
    }

    #[test]
    fn device_wrap_authenticates_header_and_handle_in_its_own_domain() {
        let key = DataKey(Zeroizing::new(vec![1; KEY_BYTES]));
        let device = [2; KEY_BYTES];
        let header = b"header";
        let handle = b"/opaque\0\xff";
        let first = wrap_for_device(&key, header, handle, &device).unwrap();
        let second = wrap_for_device(&key, header, handle, &device).unwrap();
        assert_eq!(first.len(), KEY_BYTES + SEAL_OVERHEAD);
        assert_ne!(
            first.last_chunk::<NONCE_BYTES>(),
            second.last_chunk::<NONCE_BYTES>()
        );
        let unlocked = unlock_with_device(header, handle, &device, &first).unwrap();
        let sealed = seal(&key, "vault", "record", b"test").unwrap();
        assert_eq!(
            open(&unlocked, "vault", "record", &sealed)
                .unwrap()
                .as_slice(),
            b"test"
        );

        assert!(unlock_with_device(b"header/", &handle[1..], &device, &first).is_err());
        assert!(unlock_with_device(header, b"other", &device, &first).is_err());
        assert!(decrypt(&device, key_aad("vault").as_bytes(), &first).is_err());
        assert!(decrypt(&device, record_aad("vault", "backup").as_bytes(), &first).is_err());
    }

    #[test]
    fn device_unwrap_rejects_even_authenticated_keys_of_the_wrong_size() {
        let device = [2; KEY_BYTES];
        let aad = device_aad(b"header", b"handle").unwrap();
        for len in [0, KEY_BYTES - 1, KEY_BYTES + 1] {
            let wrapped = encrypt(&device, &aad, &vec![1; len]).unwrap();
            assert!(matches!(
                unlock_with_device(b"header", b"handle", &device, &wrapped),
                Err(Error::InvalidFormat)
            ));
        }
    }

    #[test]
    fn reject_tampering_and_truncation() {
        let key = DataKey(Zeroizing::new(vec![0; KEY_BYTES]));
        let mut ciphertext = seal(&key, "vault", "record", b"example").unwrap();
        for offset in 0..ciphertext.len() {
            assert!(open(&key, "vault", "record", &ciphertext[..offset]).is_err());
            ciphertext[offset] ^= 1;
            assert!(open(&key, "vault", "record", &ciphertext).is_err());
            ciphertext[offset] ^= 1;
        }
    }
}
