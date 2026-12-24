use crate::{Error, Result, totp::TotpConfig};
use serde::{Deserialize, Serialize};
use std::mem;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

#[derive(Deserialize, ZeroizeOnDrop)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EntryInput {
    pub id: Option<String>,
    pub title: String,
    pub url: String,
    pub username: String,
    /// 更新条目时，None 表示沿用原密码。
    pub password: Option<String>,
    /// None 保留已有配置，空串移除，其他值作为新密钥或 otpauth 链接解析。
    pub totp: Option<String>,
    pub notes: String,
    pub category: String,
    pub tags: Vec<String>,
    pub favorite: bool,
}

#[derive(Clone, Serialize, ZeroizeOnDrop)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub id: String,
    pub title: String,
    pub url: String,
    pub username: String,
    pub category: String,
    pub tags: Vec<String>,
    pub favorite: bool,
}

impl Summary {
    pub(super) fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || [&self.title, &self.url, &self.username, &self.category]
                .into_iter()
                .chain(&self.tags)
                .any(|field| Zeroizing::new(field.to_lowercase()).contains(query))
    }
}

#[derive(Default, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EntryFields {
    pub id: String,
    pub title: String,
    pub url: String,
    pub username: String,
    pub notes: String,
    pub category: String,
    pub tags: Vec<String>,
    pub favorite: bool,
}

/// 只在详情响应中标识是否已配置，避免在磁盘上重复保存或信任此标识。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    #[serde(flatten)]
    pub fields: EntryFields,
    pub has_totp: bool,
}

impl std::ops::Deref for Detail {
    type Target = EntryFields;

    fn deref(&self) -> &EntryFields {
        &self.fields
    }
}

/// 仅在读写单条密文时使用，不能作为 IPC 的返回类型。
#[derive(Serialize, Deserialize, ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub detail: EntryFields,
    pub password: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp: Option<TotpConfig>,
    // 回收站状态跟随条目一起加密。正常条目省略该字段，保持原有格式。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trashed: bool,
}

impl Record {
    pub fn from_input(id: &str, mut input: EntryInput, mut previous: Option<Self>) -> Result<Self> {
        if input.tags.len() > 32 {
            return Err(Error::InvalidEntry("每个条目最多添加 32 个标签"));
        }
        let mut tags = Vec::new();
        for tag in &input.tags {
            let text = tag.trim();
            if !text.is_empty() && !tags.iter().any(|t| t == text) {
                tags.push(text.to_owned());
            }
        }
        if let Some(old) = &mut previous
            && input.password.is_none()
        {
            input.password = Some(mem::take(&mut old.password));
        }
        let totp = match input.totp.as_deref() {
            None => previous.and_then(|mut old| old.totp.take()),
            Some("") => None,
            Some(value) => Some(TotpConfig::parse(value)?),
        };
        let record = Self {
            detail: EntryFields {
                id: id.to_owned(),
                title: input.title.trim().to_owned(),
                url: input.url.trim().to_owned(),
                username: mem::take(&mut input.username),
                notes: mem::take(&mut input.notes),
                category: input.category.trim().to_owned(),
                tags,
                favorite: input.favorite,
            },
            password: input.password.take().unwrap_or_default(),
            totp,
            trashed: false,
        };
        record.validate()?;
        Ok(record)
    }

    pub fn validate(&self) -> Result<()> {
        let detail = &self.detail;
        if detail.title.trim().is_empty() || self.password.is_empty() {
            return Err(Error::InvalidEntry("标题和密码不能为空"));
        }
        let valid = |text: &str, max| !text.contains('\0') && text.chars().count() <= max;
        if !valid(&detail.title, 256)
            || !valid(&detail.url, 4096)
            || !valid(&detail.username, 1024)
            || !valid(&self.password, 4096)
            || !valid(&detail.notes, 16384)
            || !valid(&detail.category, 128)
            || detail.tags.len() > 32
            || detail.tags.iter().any(|tag| !valid(tag, 64))
        {
            return Err(Error::InvalidEntry("条目内容过长或包含无效字符"));
        }
        if let Some(config) = &self.totp {
            config.validate()?;
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Zeroizing<Vec<u8>>> {
        // 预留 JSON 键名、分隔符和最坏情况下的转义空间，避免扩容留下未擦除的明文。
        let d = &self.detail;
        let string_bytes = [
            &d.id,
            &d.title,
            &d.url,
            &d.username,
            &d.notes,
            &d.category,
            &self.password,
        ]
        .into_iter()
        .chain(&d.tags)
        .map(String::len)
        .sum::<usize>();
        // TOTP 配置含最多 205 字节 Base32 和固定长度的参数。
        let totp_bytes = if self.totp.is_some() { 300 } else { 0 };
        let mut bytes = Zeroizing::new(Vec::with_capacity(512 + totp_bytes + 6 * string_bytes));
        serde_json::to_writer(&mut *bytes, self).map_err(|_| Error::Encoding)?;
        Ok(bytes)
    }

    pub fn summary(&self) -> Summary {
        let detail = &self.detail;
        Summary {
            id: detail.id.clone(),
            title: detail.title.clone(),
            url: detail.url.clone(),
            username: detail.username.clone(),
            category: detail.category.clone(),
            tags: detail.tags.clone(),
            favorite: detail.favorite,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> EntryInput {
        EntryInput {
            id: None,
            title: "  测试  ".into(),
            url: "https://example.test/".into(),
            username: "  user ".into(),
            password: Some(" secret ".into()),
            totp: None,
            notes: " \n".into(),
            category: " 工作 ".into(),
            tags: vec!["  ".into(), " 项目".into(), "测试".into(), "项目 ".into()],
            favorite: false,
        }
    }

    #[test]
    fn trims_organization_fields_but_preserves_credentials() {
        let record = Record::from_input("id", sample(), None).unwrap();
        assert_eq!(record.detail.title, "测试");
        assert_eq!(record.detail.category, "工作");
        assert_eq!(record.detail.tags, ["项目", "测试"]);
        assert_eq!(record.detail.username, "  user ");
        assert_eq!(record.detail.notes, " \n");
        assert!(record.password == " secret ");
    }

    #[test]
    fn records_without_totp_retain_the_original_wire_format() {
        let legacy = br#"{"detail":{"id":"id","title":"title","url":"","username":"","notes":"","category":"","tags":[],"favorite":false},"password":"sample"}"#;
        let record: Record = serde_json::from_slice(legacy).unwrap();
        record.validate().unwrap();
        assert!(record.totp.is_none());
        assert!(!record.trashed);
        assert!(record.encode().unwrap().as_slice() == legacy);
    }

    #[test]
    fn validates_totp_parameters_when_loading_a_stored_record() {
        let mut input = sample();
        input.totp = Some("JBSWY3DPEHPK3PXP".into());
        let record = Record::from_input("id", input, None).unwrap();
        let mut stored = serde_json::to_value(&record).unwrap();
        stored["totp"]["period"] = 0.into();
        let loaded: Record = serde_json::from_value(stored).unwrap();
        assert!(loaded.validate().is_err());
    }

    #[test]
    fn rejects_missing_required_invalid_or_oversized_fields() {
        let mut entry = sample();
        entry.title = "   ".into();
        assert!(Record::from_input("id", entry, None).is_err());
        let mut entry = sample();
        entry.password = None;
        assert!(Record::from_input("id", entry, None).is_err());
        let mut entry = sample();
        entry.password = Some("abc\0def".into());
        assert!(Record::from_input("id", entry, None).is_err());
        let mut entry = sample();
        entry.tags = vec!["标签".into(); 33];
        assert!(Record::from_input("id", entry, None).is_err());
        let mut entry = sample();
        entry.notes = "a".repeat(16385);
        assert!(Record::from_input("id", entry, None).is_err());
    }
}
