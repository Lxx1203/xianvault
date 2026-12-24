//! 仅限 macOS。系统验证在后台线程同步完成，Swift 不保留任何 Rust 指针。
use zeroize::Zeroizing;

const MAX_HANDLE: usize = 16 * 1024;
const INVALID: &str = "触控 ID 授权不可用，请使用主密码解锁后重新设置";

unsafe extern "C" {
    fn xianvault_touch_id_available() -> i32;
    // 成功时注册返回句柄长度，验证返回 0。失败时返回负数。
    fn xianvault_touch_id_enroll(
        handle: *mut u8,
        capacity: usize,
        key: *mut u8,
        key_len: usize,
    ) -> i32;
    fn xianvault_touch_id_authenticate(
        handle: *const u8,
        len: usize,
        key: *mut u8,
        key_len: usize,
    ) -> i32;
}

fn message(status: i32) -> String {
    match status {
        -2 => "已取消触控 ID 验证，可使用主密码",
        -3 => "指纹验证失败，请重试或使用主密码",
        -4 => INVALID,
        _ => "当前无法使用触控 ID，请使用主密码",
    }
    .into()
}

pub fn available() -> bool {
    // SAFETY: 无参数，仅查询能力，不进行认证。
    unsafe { xianvault_touch_id_available() == 1 }
}

pub fn enroll() -> Result<(Vec<u8>, Zeroizing<[u8; 32]>), String> {
    let mut handle = vec![0; MAX_HANDLE];
    let mut key = Zeroizing::new([0; 32]);
    // SAFETY: 两块独立可写内存均覆盖传入的长度，调用结束后才释放。
    let status = unsafe {
        xianvault_touch_id_enroll(
            handle.as_mut_ptr(),
            handle.len(),
            key.as_mut_ptr(),
            key.len(),
        )
    };
    if !(1..=MAX_HANDLE as i32).contains(&status) {
        return Err(message(status));
    }
    handle.truncate(status as usize);
    Ok((handle, key))
}

pub fn authenticate(handle: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
    if handle.is_empty() || handle.len() > MAX_HANDLE {
        return Err(INVALID.into());
    }
    let mut key = Zeroizing::new([0; 32]);
    // SAFETY: 句柄只读，输出为独立的 32 字节缓冲区，均在调用期间有效。
    let status = unsafe {
        xianvault_touch_id_authenticate(handle.as_ptr(), handle.len(), key.as_mut_ptr(), key.len())
    };
    if status != 0 {
        return Err(message(status));
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_malformed_handles_before_authentication() {
        let invalid = |handle: &[u8]| {
            assert_eq!(authenticate(handle).err().as_deref(), Some(INVALID));
        };
        invalid(&[]);
        invalid(&[1]);
        invalid(&[0; MAX_HANDLE]);
        invalid(&[0; MAX_HANDLE + 1]);

        let mut handle = [0; 69];
        handle[..4].copy_from_slice(&[1, 0, 2, 4]);
        invalid(&handle); // 声明的长度不符
        handle[2] = 1;
        invalid(&handle); // 无效的 P-256 公钥
    }

    #[test]
    #[ignore = "仅供手动验证，需要在此 Mac 上两次按指纹"]
    fn hardware_roundtrip() {
        assert!(available());
        let (handle, key) = enroll().unwrap();
        let recovered = authenticate(&handle).unwrap();
        assert!(key == recovered);
    }
}
