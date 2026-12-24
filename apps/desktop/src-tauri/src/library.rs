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
}

pub struct Library {
    dir: PathBuf,
    config: Config,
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
        let config = fs::read(dir.join(CONFIG))
            .ok()
            .and_then(|data| serde_json::from_slice::<Config>(&data).ok())
            .filter(|cfg| cfg.preferences.valid())
            .unwrap_or_default();
        Ok(Self {
            dir,
            config,
            _instance: instance,
        })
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

    // 在新库创建成功后、选中它之前清理同名旧库的记录。
    pub fn forget_backup_time(&mut self, name: &str) {
        self.config.last_backups.remove(name);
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
