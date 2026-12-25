//! Whether text holds something that looks like a credential.
use regex::Regex;
use std::sync::LazyLock;

/// Shapes that are credentials wherever they appear.
static KNOWN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"-----BEGIN [A-Z ]*PRIVATE KEY",
        r"|\b(?:sk|pk|rk)[-_][A-Za-z0-9_-]{16,}",
        r"|\bgh[pousr]_[A-Za-z0-9]{20,}|\bgithub_pat_\w{20,}|\bglpat-[\w-]{16,}",
        r"|\bxox[a-z]-[\w-]{10,}|\b(?:AKIA|ASIA)[A-Z0-9]{16}\b|\bAIza[\w-]{30,}",
        r"|\b(?:npm|hf)_[A-Za-z0-9]{20,}",
        r"|\beyJ[\w-]{8,}\.[\w-]{8,}\.[\w-]{4,}",
        r"|(?i:\bbearer\s+[\w.~+/-]{16,})",
        r"|(?i:\b(?:set-)?cookie\s*:\s*[^\s=;]+=[^\s;]{6,})",
        r"|://[^\s/:@]+:[^\s/@]{4,}@",
    ))
    .expect("credential shapes")
});

/// A value given to a name that says it is secret.
static NAMED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)(?:passw(?:or)?d|passphrase|secret|token|api[ _-]?key|access[ _-]?key|cookie|",
        r"密码|口令|密钥|令牌|パスワード|トークン)",
        r#"["'`*]*\s*(?:[:=：＝]|\bis\b|是|为)\s*["'`*]*([\x21-\x7e]{6,})"#,
    ))
    .expect("credential names")
});

#[must_use]
pub fn contains_secret(text: &str) -> bool {
    KNOWN.is_match(text)
        || NAMED.captures_iter(text).any(|found| {
            // An ordinary word after "token:" is prose, not a value.
            let value = &found[1];
            value.bytes().any(|b| b.is_ascii_digit())
                && value.bytes().any(|b| b.is_ascii_alphabetic())
        })
}
