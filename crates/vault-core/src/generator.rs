use serde::Deserialize;
use zeroize::Zeroizing;

const CLASSES: [&[u8]; 4] = [
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZ",
    b"abcdefghijklmnopqrstuvwxyz",
    b"0123456789",
    b"!@#$%^&*()-_=+[]{}:,.?/~|",
];
const AMBIGUOUS: &[u8] = b"0Oo1Il|";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    pub length: u16,
    pub uppercase: bool,
    pub lowercase: bool,
    pub digits: bool,
    pub symbols: bool,
    pub exclude_ambiguous: bool,
}

pub fn generate(options: Options) -> Result<String, &'static str> {
    let length = usize::from(options.length);
    if !(8..=128).contains(&length) {
        return Err("密码长度应为 8 至 128 位");
    }
    let enabled = [
        options.uppercase,
        options.lowercase,
        options.digits,
        options.symbols,
    ];
    let classes: Vec<_> = CLASSES
        .into_iter()
        .zip(enabled)
        .filter_map(|(class, selected)| selected.then_some(class))
        .collect();
    if classes.is_empty() {
        return Err("请至少选择一类字符");
    }
    let alphabet: Vec<_> = classes
        .iter()
        .flat_map(|class| class.iter().copied())
        .filter(|c| !options.exclude_ambiguous || !AMBIGUOUS.contains(c))
        .collect();

    // 只使用能均分为字符表长度整数倍的区间，避免取模偏差。
    let limit = 256 - 256 % alphabet.len();
    let mut random = Zeroizing::new([0u8; 128]);
    let mut candidate = Zeroizing::new(String::with_capacity(length));
    loop {
        getrandom::fill(&mut random[..]).map_err(|_| "系统随机数不可用")?;
        for &byte in random.iter() {
            let index = usize::from(byte);
            if index >= limit {
                continue;
            }
            candidate.push(char::from(alphabet[index % alphabet.len()]));
            if candidate.len() == length {
                // 整串拒绝采样，所有满足所选字符类别的密码等概率出现。
                if classes
                    .iter()
                    .all(|class| candidate.bytes().any(|c| class.contains(&c)))
                {
                    return Ok(std::mem::take(&mut *candidate));
                }
                candidate.clear();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(mask: u8, length: u16, exclude_ambiguous: bool) -> Options {
        Options {
            length,
            uppercase: mask & 1 != 0,
            lowercase: mask & 2 != 0,
            digits: mask & 4 != 0,
            symbols: mask & 8 != 0,
            exclude_ambiguous,
        }
    }

    #[test]
    fn rejects_invalid_lengths_and_empty_selection() {
        for length in [0, 7, 129, u16::MAX] {
            assert!(generate(options(15, length, false)).is_err());
        }
        assert!(generate(options(0, 20, true)).is_err());
    }

    #[test]
    fn covers_exactly_the_requested_character_classes() {
        for mask in 1..=15 {
            for length in [8, 20, 128] {
                for exclude in [true, false] {
                    let password = generate(options(mask, length, exclude)).unwrap();
                    assert_eq!(password.len(), usize::from(length));
                    let mut classes = 0;
                    for byte in password.bytes() {
                        assert!(!exclude || !AMBIGUOUS.contains(&byte));
                        let index = CLASSES.iter().position(|c| c.contains(&byte)).unwrap();
                        classes |= 1 << index;
                    }
                    assert_eq!(classes, mask);
                }
            }
        }
    }
}
