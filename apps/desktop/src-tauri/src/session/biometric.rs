//! 系统认证在会话互斥锁外进行。等待时只保留操作范围和公开的设备句柄。
use super::{EXPIRED, Request, Response, Session, message};
use vault_core::{DeviceAuthorization, Vault};
use zeroize::Zeroizing;

const UNAVAILABLE: &str = "当前无法使用触控 ID，请使用主密码";
const INVALID: &str = "触控 ID 授权不可用，请使用主密码解锁后重新设置";

#[cfg(target_os = "macos")]
use crate::touch_id;

#[cfg(not(target_os = "macos"))]
mod touch_id {
    use super::*;

    pub fn available() -> bool {
        false
    }

    pub fn enroll() -> Result<(Vec<u8>, Zeroizing<[u8; 32]>), String> {
        Err(UNAVAILABLE.into())
    }

    pub fn authenticate(_: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
        Err(UNAVAILABLE.into())
    }
}

pub(super) fn available() -> bool {
    touch_id::available()
}

enum Action {
    Enable(DeviceAuthorization),
    Unlock { name: String, handle: Vec<u8> },
}

pub(crate) struct Prompt {
    epoch: u32,
    action: Action,
}

pub(crate) struct Verified {
    epoch: u32,
    action: Action,
    // 注册时系统新生成的句柄。解锁时只使用验证前从库中读取的句柄。
    new_handle: Option<Vec<u8>>,
    key: Zeroizing<[u8; 32]>,
}

impl Prompt {
    pub(crate) fn authenticate(self) -> Result<Verified, String> {
        let (new_handle, key) = match &self.action {
            Action::Enable(_) => {
                let (handle, key) = touch_id::enroll()?;
                (Some(handle), key)
            }
            Action::Unlock { handle, .. } => (None, touch_id::authenticate(handle)?),
        };
        Ok(Verified {
            epoch: self.epoch,
            action: self.action,
            new_handle,
            key,
        })
    }
}

impl Session {
    pub(crate) fn prepare_touch_id(
        &mut self,
        epoch: u32,
        request: Request,
    ) -> Result<Prompt, String> {
        self.touch_id_prompt(epoch, request, available())
    }

    fn touch_id_prompt(
        &mut self,
        epoch: u32,
        request: Request,
        supported: bool,
    ) -> Result<Prompt, String> {
        self.check(epoch)?;
        if !supported {
            return Err(UNAVAILABLE.into());
        }
        let action = match request {
            Request::EnableTouchId { password } => {
                let vault = self.active.as_ref().ok_or(EXPIRED)?;
                Action::Enable(vault.authorize_device(&password).map_err(message)?)
            }
            Request::UnlockTouchId { name } if self.active.is_none() => {
                let path = self.library.existing_path(&name)?;
                let handle = Vault::device_handle(&path)
                    .map_err(message)?
                    .ok_or(INVALID)?;
                Action::Unlock { name, handle }
            }
            _ => return Err("当前无法执行此操作".into()),
        };
        Ok(Prompt { epoch, action })
    }

    pub(crate) fn finish_touch_id(&mut self, verified: Verified) -> Result<Response, String> {
        self.check(verified.epoch)?;
        match verified.action {
            Action::Enable(authorization) => {
                let vault = self.active.as_mut().ok_or(EXPIRED)?;
                let handle = verified.new_handle.ok_or(INVALID)?;
                vault
                    .enable_device(authorization, &handle, &verified.key)
                    .map_err(message)?;
                Ok(Response::Done(true))
            }
            Action::Unlock { name, handle } if self.active.is_none() => {
                let path = self.library.existing_path(&name)?;
                let vault = Vault::unlock_with_device(&path, &handle, &verified.key)
                    .map_err(|_| INVALID.to_owned())?;
                self.opened(name, vault)
            }
            _ => Err(EXPIRED.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{Library, ORIGINAL};
    use std::time::Duration;

    const MASTER: &str = "test master password";

    fn setup() -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(Library::new(dir.path().to_owned()).unwrap());
        let create = Request::Create {
            password: MASTER.to_owned().into(),
        };
        s.execute(0, create, None).unwrap();
        (dir, s)
    }

    fn enable(password: &str) -> Request {
        Request::EnableTouchId {
            password: password.to_owned().into(),
        }
    }

    fn unlock() -> Request {
        Request::UnlockTouchId {
            name: ORIGINAL.to_owned(),
        }
    }

    // 模拟系统响应，自动化测试绝不调用指纹验证框。
    fn approve(prompt: Prompt) -> Verified {
        Verified {
            epoch: prompt.epoch,
            new_handle: matches!(prompt.action, Action::Enable(_)).then(|| vec![3; 64]),
            action: prompt.action,
            key: Zeroizing::new([5; 32]),
        }
    }

    #[test]
    fn enabling_requires_an_open_vault_supported_device_and_current_password() {
        let (_dir, mut s) = setup();
        let epoch = s.epoch;
        assert!(s.touch_id_prompt(epoch, enable(MASTER), false).is_err());
        assert!(
            s.touch_id_prompt(epoch, enable("wrong password"), true)
                .is_err()
        );
        assert!(s.touch_id_prompt(epoch, unlock(), true).is_err());
        let pending = s.touch_id_prompt(epoch, enable(MASTER), true).unwrap();
        s.last_activity.clock -= Duration::from_secs(300);
        assert!(s.finish_touch_id(approve(pending)).is_err());
        assert!(s.active.is_none());
        assert!(s.touch_id_prompt(s.epoch, enable(MASTER), true).is_err());
        assert!(s.touch_id_prompt(s.epoch, unlock(), true).is_err());
    }

    #[test]
    fn canceled_and_stale_prompts_cannot_reopen_the_vault_and_disable_revokes_access() {
        let (_dir, mut s) = setup();
        let pending = s.touch_id_prompt(s.epoch, enable(MASTER), true).unwrap();
        s.finish_touch_id(approve(pending)).unwrap();
        s.lock();
        let canceled = s.touch_id_prompt(s.epoch, unlock(), true).unwrap();
        drop(canceled);
        assert!(s.active.is_none());
        let stale = s.touch_id_prompt(s.epoch, unlock(), true).unwrap();
        s.lock();
        assert!(s.finish_touch_id(approve(stale)).is_err());
        assert!(s.active.is_none());
        let next = s.touch_id_prompt(s.epoch, unlock(), true).unwrap();
        assert!(matches!(
            s.finish_touch_id(approve(next)),
            Ok(Response::Opened { .. })
        ));
        s.execute(s.epoch, Request::DisableTouchId, None).unwrap();
        s.lock();
        assert!(s.touch_id_prompt(s.epoch, unlock(), true).is_err());
        let password = Request::Unlock {
            name: ORIGINAL.to_owned(),
            password: MASTER.to_owned().into(),
        };
        s.execute(s.epoch, password, None).unwrap();
    }

    #[test]
    fn restoring_an_identical_copy_during_authentication_keeps_the_new_session() {
        let (dir, mut s) = setup();
        let pending = s.touch_id_prompt(s.epoch, enable(MASTER), true).unwrap();
        s.finish_touch_id(approve(pending)).unwrap();
        let file = dir.path().join("copy.xvbackup");
        s.execute(s.epoch, Request::Backup, Some(&file)).unwrap();
        s.lock();
        let pending = s.touch_id_prompt(s.epoch, unlock(), true).unwrap();
        let restore = Request::Restore {
            password: MASTER.to_owned().into(),
        };
        let Response::Opened { status, .. } = s.execute(s.epoch, restore, Some(&file)).unwrap()
        else {
            panic!("恢复未打开新库");
        };
        let copy = status.vault_name.unwrap();
        assert_ne!(copy, ORIGINAL);
        assert!(s.finish_touch_id(approve(pending)).is_err());
        assert_eq!(s.active_epoch(), Some(status.session));
        assert_eq!(
            s.reset().unwrap().vault_name.as_deref(),
            Some(copy.as_str())
        );
        assert!(
            s.touch_id_prompt(s.epoch, Request::UnlockTouchId { name: copy }, true)
                .is_err()
        );
        assert!(s.touch_id_prompt(s.epoch, unlock(), true).is_ok());
    }
}
