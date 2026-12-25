//! 只接受应用目录里已有的库名。导入和导出路径完全由系统文件选择器提供。
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::PathBuf,
};
use tempfile::NamedTempFile;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Light,
    Dark,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Preferences {
    pub theme: Theme,
    pub idle_minutes: u64,
    pub clipboard_seconds: u64,
}

impl Preferences {
    fn valid(self) -> bool {
        matches!(self.idle_minutes, 1 | 5 | 15 | 30 | 60)
            && matches!(self.clipboard_seconds, 10 | 30 | 60 | 120)
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: Theme::Light,
            idle_minutes: 5,
            clipboard_seconds: 30,
        }
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct Config {
    active: Option<String>,
    preferences: Preferences,
    // 恢复出的副本有独立的文件名，即使库标识相同，也分别记录本机导出时间。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    last_backups: BTreeMap<String, u64>,
    // 用户推迟备份提醒的时间，与导出时间一样按本机文件名区分。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    backup_snoozes: BTreeMap<String, u64>,
}

pub struct Library {
    dir: PathBuf,
    config: Config,
    pub reset_notice: Option<String>,
    // 持有至进程退出，避免多个桌面进程同时缓存同一密码库的解锁密钥。
    _instance: fs::File,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub session: u32,
    pub vaults: Vec<String>,
    pub vault_name: Option<String>,
    pub preferences: Preferences,
}

const DAY: u64 = 24 * 60 * 60;
const BACKUP_INTERVAL: u64 = 30 * DAY;
const BACKUP_SNOOZE: u64 = 7 * DAY;
const CONFIG: &str = "settings.json";
const IO_ERROR: &str = "无法访问密码库目录，请检查磁盘空间和读写权限";
pub const ORIGINAL: &str = "个人密码库.sqlite3";

impl Library {
    pub fn new(dir: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        let instance = fs::File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join(".instance"))?;
        instance.try_lock()?;
        let mut library = Self {
            dir,
            config: Config::default(),
            reset_notice: None,
            _instance: instance,
        };
        let data = match fs::read(library.dir.join(CONFIG)) {
            Ok(data) => data,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(library),
            Err(error) => return Err(error),
        };
        if let Ok(config) = serde_json::from_slice::<Config>(&data)
            && config.preferences.valid()
        {
            library.config = config;
        } else {
            // 独占创建副本并刷盘成功后才能原子替换原设置。读取或备份失败时保留原件。
            let mut copy = tempfile::Builder::new()
                .prefix("settings.corrupt-")
                .suffix(".json")
                .tempfile_in(&library.dir)?;
            copy.write_all(&data)?;
            copy.as_file().sync_all()?;
            let (_, path) = copy.keep()?;
            library.write(&library.config)?;
            library.reset_notice = Some(format!(
                "设置文件损坏，已重置为默认设置（空闲 5 分钟锁定，复制后 30 秒清理剪贴板）。原文件副本保存在密码库目录下的 {}。请核对当前密码库和设置。",
                path.file_name().unwrap().to_string_lossy()
            ));
        }
        Ok(library)
    }

    pub fn preferences(&self) -> Preferences {
        self.config.preferences
    }

    pub fn status(&self, session: u32) -> Result<Status, String> {
        let vaults = self.list().map_err(|_| IO_ERROR)?;
        let vault_name = self
            .config
            .active
            .clone()
            .filter(|name| vaults.contains(name))
            .or_else(|| vaults.first().cloned());
        Ok(Status {
            session,
            vaults,
            vault_name,
            preferences: self.preferences(),
        })
    }

    fn list(&self) -> io::Result<Vec<String>> {
        let mut names = vec![];
        for item in fs::read_dir(&self.dir)? {
            let entry = item?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if name.ends_with(".sqlite3") && entry.file_type()?.is_file() {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }

    pub fn existing_path(&self, name: &str) -> Result<PathBuf, String> {
        if !self
            .list()
            .map_err(|_| IO_ERROR)?
            .iter()
            .any(|item| item == name)
        {
            return Err("所选密码库不存在，请重新打开应用".into());
        }
        Ok(self.dir.join(name))
    }

    pub fn initial_path(&self) -> Result<PathBuf, String> {
        if !self.list().map_err(|_| IO_ERROR)?.is_empty() {
            return Err("已有密码库，请重新打开应用并解锁".into());
        }
        Ok(self.dir.join(ORIGINAL))
    }

    pub fn restore_target(&self) -> Result<(String, PathBuf), String> {
        let names = self.list().map_err(|_| IO_ERROR)?;
        for number in 1..=names.len() + 1 {
            let name = format!("恢复的密码库 {number}.sqlite3");
            if names.binary_search(&name).is_err() {
                return Ok((name.clone(), self.dir.join(name)));
            }
        }
        Err(IO_ERROR.into())
    }

    fn write(&self, config: &Config) -> io::Result<()> {
        let mut file = NamedTempFile::new_in(&self.dir)?;
        let bytes = serde_json::to_vec(config)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist(self.dir.join(CONFIG))?;
        Ok(())
    }

    pub fn set_preferences(&mut self, preferences: Preferences) -> Result<(), String> {
        if !preferences.valid() {
            return Err("无效的锁定时间或剪贴板清理时间".into());
        }
        let next = Config {
            preferences,
            ..self.config.clone()
        };
        self.write(&next).map_err(|_| IO_ERROR)?;
        self.config = next;
        Ok(())
    }

    pub fn select(&mut self, name: String) {
        self.config.active = Some(name);
        // 记录上次所选库只是便利功能。配置写入失败时仍可选择已成功创建的库。
        let _ = self.write(&self.config);
    }

    pub fn last_backup(&self) -> Option<u64> {
        self.config
            .last_backups
            .get(self.config.active.as_ref()?)
            .copied()
    }

    pub fn backup_due(&self, now: u64) -> bool {
        let Some(name) = self.config.active.as_ref() else {
            return false;
        };
        // 用时间差的绝对值，避免系统时钟曾经超前时长期不再提醒。
        let within = |times: &BTreeMap<String, u64>, limit| {
            times.get(name).is_some_and(|at| now.abs_diff(*at) < limit)
        };
        !within(&self.config.last_backups, BACKUP_INTERVAL)
            && !within(&self.config.backup_snoozes, BACKUP_SNOOZE)
    }

    pub fn snooze_backup(&mut self, now: u64) -> bool {
        let Some(name) = self.config.active.clone() else {
            return false;
        };
        self.config.backup_snoozes.insert(name, now);
        self.write(&self.config).is_ok()
    }

    // 在新库创建成功后、选中它之前清理同名旧库的记录。
    pub fn forget_backup_time(&mut self, name: &str) {
        self.config.last_backups.remove(name);
        self.config.backup_snoozes.remove(name);
    }

    // 刚用于恢复的文件就是一份有效备份，不立即提醒重新导出。设置随后由 select 写入。
    pub fn mark_restored(&mut self, name: &str, now: u64) {
        self.forget_backup_time(name);
        self.config.backup_snoozes.insert(name.to_owned(), now);
    }

    pub fn record_backup(&mut self, saved_at: u64) -> bool {
        let Some(name) = self.config.active.clone() else {
            return false;
        };
        self.config.last_backups.insert(name, saved_at);
        self.write(&self.config).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_settings_are_silent_and_unreadable_settings_are_not_reset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG);
        let library = Library::new(dir.path().to_owned()).unwrap();
        assert!(library.reset_notice.is_none());
        assert!(!path.exists());
        drop(library);
        fs::create_dir(&path).unwrap();
        assert!(Library::new(dir.path().to_owned()).is_err());
        assert!(path.is_dir());
    }

    #[test]
    fn corrupt_settings_are_preserved_before_reset_and_warn_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG);
        let mut copies = Vec::new();
        for data in [
            b"{\xff".as_slice(),
            br#"{"preferences":{"theme":"dark","idleMinutes":0,"clipboardSeconds":10}}"#,
        ] {
            fs::write(&path, data).unwrap();
            let library = Library::new(dir.path().to_owned()).unwrap();
            let notice = library.reset_notice.as_ref().unwrap();
            assert!(notice.contains("已重置"));
            assert_eq!(library.preferences().idle_minutes, 5);
            let copy = fs::read_dir(dir.path())
                .unwrap()
                .flatten()
                .find(|file| {
                    file.file_name()
                        .to_string_lossy()
                        .starts_with("settings.corrupt-")
                        && notice.contains(file.file_name().to_str().unwrap())
                })
                .unwrap();
            copies.push((copy.path(), data));
            drop(library);
            assert!(
                Library::new(dir.path().to_owned())
                    .unwrap()
                    .reset_notice
                    .is_none()
            );
        }
        for (copy, data) in copies {
            assert_eq!(fs::read(copy).unwrap(), data);
        }
    }

    #[test]
    fn backup_reminders_follow_each_vault_and_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Library::new(dir.path().to_owned()).unwrap();
        let now = 1_700_000_000;
        let mut library = open();
        assert!(!library.backup_due(now));
        library.select("a.sqlite3".into());
        assert!(library.backup_due(now));
        assert!(library.snooze_backup(now));
        drop(library);
        let mut library = open();
        assert!(!library.backup_due(now + BACKUP_SNOOZE - 1));
        assert!(library.backup_due(now + BACKUP_SNOOZE));
        library.select("b.sqlite3".into());
        assert!(library.backup_due(now));
        assert!(library.record_backup(now));
        assert!(!library.backup_due(now + BACKUP_INTERVAL - 1));
        assert!(library.backup_due(now + BACKUP_INTERVAL));
        assert!(library.backup_due(now - BACKUP_INTERVAL));
        library.forget_backup_time("b.sqlite3");
        assert!(library.backup_due(now));
    }

    #[test]
    fn only_local_files_are_selectable_and_settings_are_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let mut library = Library::new(dir.path().to_owned()).unwrap();
        assert!(Library::new(dir.path().to_owned()).is_err());
        assert!(library.existing_path("../outside.sqlite3").is_err());
        assert!(library.existing_path("/tmp/other.sqlite3").is_err());
        assert!(
            library
                .set_preferences(Preferences {
                    idle_minutes: 0,
                    ..Preferences::default()
                })
                .is_err()
        );
        fs::write(dir.path().join(ORIGINAL), []).unwrap();
        library
            .set_preferences(Preferences {
                idle_minutes: 1,
                ..Preferences::default()
            })
            .unwrap();
        drop(library);
        let library = Library::new(dir.path().to_owned()).unwrap();
        assert_eq!(library.preferences().idle_minutes, 1);
        assert!(library.initial_path().is_err());
        assert!(library.existing_path(ORIGINAL).is_ok());
    }
}
