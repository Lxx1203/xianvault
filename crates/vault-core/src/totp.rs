//! 仅保存生成验证码所需的参数。链接中的网站、账号和发行方不会写入条目。

use crate::{Error, Result};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeSet;
use totp_rs::{Algorithm, Builder, Secret};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

const BAD_KEY: Error =
    Error::InvalidEntry("请输入有效的 Base32 动态验证码密钥（不含填充符，16 至 205 个字符）");
const BAD_URI: Error = Error::InvalidEntry("请输入有效的 otpauth://totp/ 链接");
const BAD_DIGITS: Error = Error::InvalidEntry("动态验证码仅支持 6 位或 8 位");
const BAD_ALGORITHM: Error = Error::InvalidEntry("动态验证码仅支持 SHA1、SHA256 或 SHA512");
const BAD_PERIOD: Error = Error::InvalidEntry("动态验证码的更新周期需为 15 至 120 秒");

#[derive(Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
pub(crate) struct TotpConfig {
    #[serde(deserialize_with = "deserialize_secret")]
    secret: Secret,
    #[zeroize(skip)]
    algorithm: Algorithm,
    digits: u8,
    period: u64,
}

#[derive(Serialize, ZeroizeOnDrop)]
#[serde(rename_all = "camelCase")]
pub struct TotpCode {
    pub code: String,
    pub expires_at: u64,
    pub period: u64,
}

// 检查规范编码，防止宽松的解码器丢弃末尾残缺的字符或非零填充位。
fn decode(key: &str) -> Result<Secret> {
    if !(16..=205).contains(&key.len()) {
        return Err(BAD_KEY);
    }
    let secret = Secret::try_from_base32(key).map_err(|_| BAD_KEY)?;
    if Zeroizing::new(secret.to_base32()).as_str() != key {
        return Err(BAD_KEY);
    }
    Ok(secret)
}

fn deserialize_secret<'de, D: Deserializer<'de>>(de: D) -> std::result::Result<Secret, D::Error> {
    let text = Zeroizing::<String>::deserialize(de)?;
    decode(&text).map_err(serde::de::Error::custom)
}

impl TotpConfig {
    pub(crate) fn parse(input: &str) -> Result<Self> {
        if input.len() > 4096 {
            return Err(Error::InvalidEntry("动态验证码密钥或链接过长"));
        }
        let input = input.trim();
        let mut algorithm = Algorithm::SHA1;
        let mut digits = 6;
        let mut period = 30;
        let mut key = if let Some((scheme, path)) = input.split_once("://") {
            let (kind, rest) = path.split_once('/').ok_or(BAD_URI)?;
            let (label, query) = rest.split_once('?').ok_or(BAD_URI)?;
            if !scheme.eq_ignore_ascii_case("otpauth")
                || !kind.eq_ignore_ascii_case("totp")
                || label.trim().is_empty()
                || input.contains('#')
                || input.chars().any(char::is_control)
            {
                return Err(BAD_URI);
            }

            let mut seen = BTreeSet::new();
            let mut secret = None;
            for (name, value) in form_urlencoded::parse(query.as_bytes()) {
                let value = Zeroizing::new(value.into_owned());
                // counter 属于 HOTP，不能将混用两种模式的链接当成普通 TOTP。
                let name = name.to_ascii_lowercase();
                match name.as_str() {
                    "counter" => return Err(BAD_URI),
                    "secret" | "algorithm" | "digits" | "period"
                        if value.is_empty() || !seen.insert(name.clone()) =>
                    {
                        return Err(BAD_URI);
                    }
                    "secret" => secret = Some(value),
                    "algorithm" => algorithm = value.parse().map_err(|_| BAD_ALGORITHM)?,
                    "digits" | "period" if !value.bytes().all(|b| b.is_ascii_digit()) => {
                        return Err(BAD_URI);
                    }
                    "digits" => digits = value.parse().map_err(|_| BAD_DIGITS)?,
                    "period" => period = value.parse().map_err(|_| BAD_PERIOD)?,
                    _ => continue,
                }
            }
            secret.ok_or(BAD_URI)?
        } else {
            let mut key = Zeroizing::new(input.to_owned());
            key.retain(|c| !c.is_ascii_whitespace());
            key
        };
        key.make_ascii_uppercase();
        let bare = key.trim_end_matches('=');
        if key.len() != bare.len() && (key.len() - bare.len() > 6 || !key.len().is_multiple_of(8)) {
            return Err(BAD_KEY);
        }
        let config = Self {
            secret: decode(bare)?,
            algorithm,
            digits,
            period,
        };
        config.validate()?;
        Ok(config)
    }

    pub(crate) fn validate(&self) -> Result<()> {
        if !matches!(
            self.algorithm,
            Algorithm::SHA1 | Algorithm::SHA256 | Algorithm::SHA512
        ) {
            return Err(BAD_ALGORITHM);
        }
        if !matches!(self.digits, 6 | 8) {
            return Err(BAD_DIGITS);
        }
        if !(15..=120).contains(&self.period) {
            return Err(BAD_PERIOD);
        }
        Ok(())
    }

    pub(crate) fn generate(&self, unix_seconds: u64) -> Result<TotpCode> {
        self.validate()?;
        let expires_at = unix_seconds
            .checked_add(self.period - unix_seconds % self.period)
            .ok_or(Error::InvalidEntry("系统时间异常，请检查日期与时间"))?;
        // 兼容服务商下发的 16 字符 Base32 密钥。密钥、位数、周期已在本模块验证。
        let totp = Builder::new()
            .with_secret(self.secret.clone())
            .with_algorithm(self.algorithm)
            .with_digits(self.digits)
            .with_step_duration(self.period)
            .build_noncompliant();
        Ok(TotpCode {
            code: totp.generate(unix_seconds).to_string(),
            expires_at,
            period: self.period,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc_6238_appendix_b() {
        let seeds = "1234567890".repeat(7);
        // RFC 6238 附录 A 给出三种算法各自使用的测试密钥长度。
        for (algorithm, len, first, second, future) in [
            ("SHA1", 20, "94287082", "07081804", "65353130"),
            ("SHA256", 32, "46119246", "68084774", "77737706"),
            ("SHA512", 64, "90693936", "25091201", "47863826"),
        ] {
            let key = Secret::from(&seeds.as_bytes()[..len]).to_base32();
            let uri = format!("otpauth://totp/test?secret={key}&algorithm={algorithm}&digits=8");
            let config = TotpConfig::parse(&uri).unwrap();
            assert_eq!(config.generate(59).unwrap().code, first);
            assert_eq!(config.generate(1_111_111_109).unwrap().code, second);
            assert_eq!(config.generate(20_000_000_000).unwrap().code, future);
        }
    }

    #[test]
    fn bare_keys_use_six_digits_and_refresh_on_the_boundary() {
        let config = TotpConfig::parse(" gezd gnBV gy3t qojq GEZD GNBV GY3T QOJQ ").unwrap();
        let code = config.generate(59).unwrap();
        assert_eq!(code.code, "287082");
        assert_eq!((code.expires_at, code.period), (60, 30));
        let fresh = config.generate(60).unwrap();
        assert_eq!(fresh.code, "359152");
        assert_eq!(fresh.expires_at, 90);
        assert!(config.generate(u64::MAX).is_err());
        assert!(TotpConfig::parse("JBSWY3DPEHPK3PXP").is_ok());
    }

    #[test]
    fn links_keep_only_the_required_fields_and_support_custom_periods() {
        let uri = "otpauth://totp/Example%3Auser?issuer=Example&secret=JBSWY3DPEHPK3PXPAA%3D%3D%3D%3D%3D%3D&algorithm=sha256&period=45";
        let config = TotpConfig::parse(uri).unwrap();
        let encoded = serde_json::to_string(&config).unwrap();
        assert!(!encoded.contains("Example") && !encoded.contains("user"));
        let stored: TotpConfig = serde_json::from_str(&encoded).unwrap();
        assert_eq!(stored.algorithm, Algorithm::SHA256);
        let code = stored.generate(45).unwrap();
        assert_eq!(code.expires_at, 90);
        assert_eq!(code.period, 45);
        assert_eq!(code.code, config.generate(89).unwrap().code);
        assert_eq!(serde_json::to_value(&code).unwrap()["expiresAt"], 90);
    }

    #[test]
    fn ignores_metadata_but_keeps_calculation_parameters_unambiguous() {
        let uri = "otpauth://totp/test?secret=JBSWY3DPEHPK3PXP&algorithm=sha256&digits=8&period=45";
        let extra = format!("{uri}&image=https%3A%2F%2Fexample.test%2Ficon&image=&foo&issuer=Site");
        let config = TotpConfig::parse(&extra).unwrap();
        assert_eq!(
            serde_json::to_vec(&config).unwrap(),
            serde_json::to_vec(&TotpConfig::parse(uri).unwrap()).unwrap()
        );
        for duplicate in [
            "secret=JBSWY3DPEHPK3PXP",
            "algorithm=sha256",
            "digits=8",
            "per%69od=45",
            "DIGITS=6",
        ] {
            assert!(TotpConfig::parse(&format!("{extra}&{duplicate}")).is_err());
        }
        for invalid in [
            "secret=",
            "secret=bad",
            "secret=JBSWY3DPEHPK3PXP&digits=",
            "secret=JBSWY3DPEHPK3PXP&period=",
        ] {
            assert!(TotpConfig::parse(&format!("otpauth://totp/test?image=x&{invalid}")).is_err());
        }
    }

    #[test]
    fn validates_stored_parameters_and_key_encoding() {
        let mut saved = serde_json::json!({
            "algorithm": "SHA1", "digits": 6, "period": 0, "secret": "JBSWY3DPEHPK3PXP"
        });
        let config: TotpConfig = serde_json::from_value(saved.clone()).unwrap();
        assert!(config.generate(59).is_err());
        saved["secret"] = "JBSWY3DPEHPK3PXPA".into();
        assert!(serde_json::from_value::<TotpConfig>(saved).is_err());
    }

    #[test]
    fn rejects_ambiguous_or_unsupported_inputs_without_echoing_secrets() {
        for invalid in [
            "",
            " ",
            "short",
            "JBSWY3DPEHPK3PX0",
            "JBSWY3DPEHPK3PXP=",
            "JBSWY3DPEHPK3PXPA",
            "JBSWY3DPEHPK3PXPAB",
            "otpauth://hotp/test?secret=JBSWY3DPEHPK3PXP",
            "https://totp/test?secret=JBSWY3DPEHPK3PXP",
            "otpauth://totp/test?issuer=example",
            &"A".repeat(206),
            &"A".repeat(4097),
        ] {
            assert!(TotpConfig::parse(invalid).is_err());
        }
        for bad in [
            "secret=JBSWY3DPEHPK3PXP",
            "algorithm=md5",
            "algorithm=",
            "counter=1",
            "digits=7",
            "digits=10",
            "digits=%2B6",
            "period=0",
            "period=14",
            "period=121",
            "period=30&period=60",
            "issuer=A#x",
        ] {
            let uri = format!("otpauth://totp/test?secret=JBSWY3DPEHPK3PXP&{bad}");
            let error = TotpConfig::parse(&uri).err().unwrap().to_string();
            assert!(!error.contains("JBSWY3DPEHPK3PXP"));
        }
    }
}
