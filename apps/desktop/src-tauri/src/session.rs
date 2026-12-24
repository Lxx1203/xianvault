use crate::{
    clipboard::Clipboard,
    library::{Library, ORIGINAL, Preferences, Status, Theme},
};
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    time::{Duration, Instant, SystemTime},
};
use vault_core::{Detail, EntryInput, Summary, TotpCode, Vault, generator};
use zeroize::Zeroizing;

mod biometric;

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Field {
    Password,
    Username,
    Totp,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub enum Request {
    Create {
        password: Zeroizing<String>,
    },
    Unlock {
        name: String,
        password: Zeroizing<String>,
    },
    TouchIdStatus {
        name: String,
    },
    EnableTouchId {
        password: Zeroizing<String>,
    },
    DisableTouchId,
    UnlockTouchId {
        name: String,
    },
    Restore {
        password: Zeroizing<String>,
    },
    Configure {
        preferences: Preferences,
    },
    Activity,
    ChangePassword {
        current: Zeroizing<String>,
        password: Zeroizing<String>,
    },
    Backup,
    Search {
        query: Zeroizing<String>,
    },
    Save {
        input: EntryInput,
    },
    Delete {
        id: String,
    },
    Detail {
        id: String,
    },
    Reveal {
        id: String,
    },
    Totp {
        id: String,
    },
    Copy {
        id: String,
        field: Field,
    },
    Generate {
        options: generator::Options,
    },
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum Response {
    Opened {
        status: Status,
        entries: Vec<Summary>,
    },
    TouchId {
        available: bool,
        enabled: bool,
    },
    List(Vec<Summary>),
    Detail(Detail),
    Secret(Zeroizing<String>),
    Totp(TotpCode),
    Saved {
        id: String,
        entries: Vec<Summary>,
    },
    Done(bool),
}

pub const EXPIRED: &str = "SESSION_EXPIRED";

struct Activity {
    clock: Instant,
    wall: SystemTime,
}

impl Activity {
    fn now() -> Self {
        Self {
            clock: Instant::now(),
            wall: SystemTime::now(),
        }
    }

    fn expired(&self, minutes: u64) -> bool {
        let timeout = Duration::from_secs(minutes * 60);
        self.clock.elapsed() >= timeout || self.wall.elapsed().is_ok_and(|d| d >= timeout)
    }
}

pub struct Session {
    epoch: u32,
    library: Library,
    active: Option<Vault>,
    clipboard: Clipboard,
    last_activity: Activity,
}

fn message(error: vault_core::Error) -> String {
    error.to_string()
}

// 只按本机当前时间生成，界面不能指定计数器或请求未来的验证码。
fn unix_seconds() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .map_err(|_| "无法生成动态验证码，请检查系统时间".into())
}

impl Session {
    pub fn new(library: Library) -> Self {
        Self {
            epoch: 0,
            library,
            active: None,
            clipboard: Clipboard::default(),
            last_activity: Activity::now(),
        }
    }

    pub fn lock(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.active = None;
        self.clipboard.clear();
    }

    pub fn active_epoch(&self) -> Option<u32> {
        self.active.as_ref().map(|_| self.epoch)
    }

    pub fn theme(&self) -> Theme {
        self.library.preferences().theme
    }

    pub fn reset(&mut self) -> Result<Status, String> {
        self.lock();
        self.library.status(self.epoch)
    }

    pub fn tick(&mut self) -> Option<u32> {
        if self.active.is_some()
            && self
                .last_activity
                .expired(self.library.preferences().idle_minutes)
        {
            let expired = self.epoch;
            self.lock();
            return Some(expired);
        }
        self.clipboard.tick();
        None
    }

    pub fn check(&mut self, session: u32) -> Result<(), String> {
        self.tick();
        if session != self.epoch {
            // 新库可能已经打开，但上一会话的活动通知才到达。禁止重置新会话。
            if self.active.is_some() {
                return Err("会话已切换".into());
            }
            return Err(EXPIRED.into());
        }
        Ok(())
    }

    fn opened(&mut self, name: String, vault: Vault) -> Result<Response, String> {
        self.lock();
        self.library.select(name);
        let status = self.library.status(self.epoch)?;
        let entries = vault.search("");
        self.active = Some(vault);
        self.last_activity = Activity::now();
        Ok(Response::Opened { status, entries })
    }

    pub fn execute(
        &mut self,
        session: u32,
        request: Request,
        selected: Option<&Path>,
    ) -> Result<Response, String> {
        self.check(session)?;
        use Request::*;
        let action = match request {
            Configure { preferences } => {
                self.library.set_preferences(preferences)?;
                return Ok(Response::Done(true));
            }
            Create { password } if self.active.is_none() => {
                let vault =
                    Vault::create(&self.library.initial_path()?, &password).map_err(message)?;
                return self.opened(ORIGINAL.to_string(), vault);
            }
            Unlock { name, password } if self.active.is_none() => {
                let path = self.library.existing_path(&name)?;
                let vault = Vault::unlock(&path, &password).map_err(message)?;
                return self.opened(name, vault);
            }
            TouchIdStatus { name } => {
                let path = self.library.existing_path(&name)?;
                return Ok(Response::TouchId {
                    available: biometric::available(),
                    enabled: Vault::device_handle(&path).map_err(message)?.is_some(),
                });
            }
            Restore { password } => {
                let Some(file) = selected else {
                    return Ok(Response::Done(false));
                };
                let (name, path) = self.library.restore_target()?;
                let vault = Vault::restore(file, &path, &password).map_err(message)?;
                return self.opened(name, vault);
            }
            action => action,
        };

        let vault = self.active.as_mut().ok_or(EXPIRED)?;
        match action {
            Activity => self.last_activity = self::Activity::now(),
            DisableTouchId => vault.disable_device().map_err(message)?,
            ChangePassword { current, password } => {
                vault
                    .change_password(&current, &password)
                    .map_err(message)?;
            }
            Backup => {
                let Some(path) = selected else {
                    return Ok(Response::Done(false));
                };
                vault.backup(path).map_err(message)?;
            }
            Search { query } => {
                if query.len() > 16 * 1024 {
                    return Err("搜索内容过长".into());
                }
                return Ok(Response::List(vault.search(&query)));
            }
            Save { input } => {
                let id = vault.save(input).map_err(message)?;
                return Ok(Response::Saved {
                    id,
                    entries: vault.search(""),
                });
            }
            Delete { id } => {
                vault.delete(&id).map_err(message)?;
                return Ok(Response::List(vault.search("")));
            }
            Detail { id } => return vault.detail(&id).map(Response::Detail).map_err(message),
            Reveal { id } => return vault.password(&id).map(Response::Secret).map_err(message),
            Totp { id } => {
                return vault
                    .totp(&id, unix_seconds()?)
                    .map(Response::Totp)
                    .map_err(message);
            }
            Copy { id, field } => {
                let seconds = self.library.preferences().clipboard_seconds;
                match field {
                    Field::Username => self
                        .clipboard
                        .copy(&vault.detail(&id).map_err(message)?.username, seconds)?,
                    Field::Password => self
                        .clipboard
                        .copy(&vault.password(&id).map_err(message)?, seconds)?,
                    Field::Totp => {
                        // 点击复制时重新计算，避免在换码时复制界面上一次显示的值。
                        let now = unix_seconds()?;
                        let current = vault.totp(&id, now).map_err(message)?;
                        self.clipboard
                            .copy(&current.code, seconds.min(current.expires_at - now))?;
                    }
                }
            }
            Generate { options } => {
                return Ok(Response::Secret(Zeroizing::new(generator::generate(
                    options,
                )?)));
            }
            _ => return Err("请先锁定当前密码库".into()),
        }
        Ok(Response::Done(true))
    }
}

#[cfg(test)]
mod tests;
