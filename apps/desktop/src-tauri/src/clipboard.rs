use std::time::{Duration, Instant, SystemTime};

#[cfg(target_os = "macos")]
use arboard::SetExtApple;
#[cfg(target_os = "linux")]
use arboard::SetExtLinux;
#[cfg(windows)]
use arboard::SetExtWindows;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

#[derive(Default)]
pub struct Clipboard {
    // 在 X11 上，复制后仍须持有剪贴板，其他程序才能粘贴。
    pending: Option<(arboard::Clipboard, Pending)>,
}

struct Pending {
    digest: Zeroizing<[u8; 32]>,
    revision: Option<u64>,
    copied: Instant,
    wall_clock: SystemTime,
    lifetime: Duration,
    retries: u8,
}

impl Pending {
    fn new(text: &str, revision: Option<u64>, seconds: u64) -> Self {
        Self {
            digest: fingerprint(text),
            revision,
            copied: Instant::now(),
            wall_clock: SystemTime::now(),
            lifetime: Duration::from_secs(seconds),
            retries: 3,
        }
    }

    fn expired(&self) -> bool {
        // 部分平台休眠时单调时钟暂停，唤醒后仍需及时清理。
        self.copied.elapsed() >= self.lifetime
            || self.wall_clock.elapsed().is_ok_and(|d| d >= self.lifetime)
    }

    fn matches(&self, text: &str, revision: Option<u64>) -> bool {
        revision == self.revision && fingerprint(text) == self.digest
    }

    fn clear_if_owned(&self, board: &mut arboard::Clipboard) -> Result<(), arboard::Error> {
        // 平台提供变更序号时，用户重新复制了相同文本也要保留。
        if revision() != self.revision {
            return Ok(());
        }
        let current = Zeroizing::new(board.get_text()?);
        #[cfg(windows)]
        let _guard = clipboard_win::Clipboard::new_attempts(5)
            .map_err(|_| arboard::Error::ClipboardOccupied)?;
        if !self.matches(&current, revision()) {
            return Ok(());
        }
        #[cfg(windows)]
        return clipboard_win::empty().map_err(|_| arboard::Error::ClipboardOccupied);
        #[cfg(not(windows))]
        board.clear()
    }
}

fn fingerprint(text: &str) -> Zeroizing<[u8; 32]> {
    Zeroizing::new(Sha256::digest(text.as_bytes()).into())
}

fn revision() -> Option<u64> {
    #[cfg(target_os = "macos")]
    return Some(objc2_app_kit::NSPasteboard::generalPasteboard().changeCount() as u64);
    #[cfg(windows)]
    return clipboard_win::seq_num().map(|n| u64::from(n.get()));
    #[cfg(target_os = "linux")]
    None
}

impl Clipboard {
    pub fn copy(&mut self, text: &str, seconds: u64) -> Result<(), &'static str> {
        let mut board = arboard::Clipboard::new().map_err(|_| "无法访问系统剪贴板")?;
        let before = revision();
        #[cfg(windows)]
        let writer = board.set().exclude_from_monitoring();
        #[cfg(not(windows))]
        let writer = board.set().exclude_from_history();
        let result = writer.text(text);
        let after = revision();
        // Windows 可能已写入文本，随后才在设置历史记录排除标记时出错。
        if result.is_ok()
            || (before != after && matches!(result, Err(arboard::Error::Unknown { .. })))
        {
            self.pending = Some((board, Pending::new(text, after, seconds)));
            if result.is_err() {
                self.clear();
            }
        }
        result.map_err(|_| "复制失败，请稍后重试")
    }

    pub fn tick(&mut self) {
        if self.pending.as_ref().is_some_and(|(_, p)| p.expired()) {
            self.clear();
        }
    }

    pub fn clear(&mut self) {
        let Some((mut board, mut pending)) = self.pending.take() else {
            return;
        };
        if let Err(arboard::Error::ClipboardOccupied | arboard::Error::Unknown { .. }) =
            pending.clear_if_owned(&mut board)
            && pending.retries > 0
        {
            // 暂时被其他进程占用时，在后续 tick 中重新核对内容并限次重试。
            pending.retries -= 1;
            pending.lifetime = Duration::ZERO;
            self.pending = Some((board, pending));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clears_only_our_copy() {
        let pending = Pending::new("虚构账号", Some(7), 30);
        assert!(pending.matches("虚构账号", Some(7)));
        assert!(!pending.matches("用户后来复制的文本", Some(7)));
        assert!(!pending.matches("虚构账号", Some(8)));
        assert!(!pending.matches("虚构账号", None));
        let without_revision = Pending::new("虚构账号", None, 30);
        assert!(without_revision.matches("虚构账号", None));
        assert!(!without_revision.matches("新内容", None));
    }

    #[test]
    fn expires_after_timeout_or_system_sleep() {
        let mut pending = Pending::new("test", None, 30);
        assert!(!pending.expired());
        pending.copied -= Duration::from_secs(30);
        assert!(pending.expired());
        let mut next = Pending::new("next", None, 30);
        assert!(!next.expired());
        next.wall_clock -= Duration::from_secs(30);
        assert!(next.expired());
    }
}
