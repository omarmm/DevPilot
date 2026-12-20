//! Masking of secrets in text that may be logged, shown in task output or exported.

use std::sync::LazyLock;

use regex::Regex;

pub const MASK: &str = "••••••";

static PATTERNS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    vec![
        // URL userinfo: https://user:pass@host, https://token@host
        (Regex::new(r"(?i)\b((?:https?|ftp)://)[^/@\s]+@").unwrap(), "${1}••••••@"),
        // Authorization headers
        (Regex::new(r"(?i)\b(authorization\s*[:=]\s*)(?:bearer|basic|token)?\s*\S+").unwrap(), "${1}••••••"),
        (Regex::new(r"(?i)\b(bearer\s+)[A-Za-z0-9._~+/=-]{8,}").unwrap(), "${1}••••••"),
        // key=value / key: value where the key looks secret
        (
            Regex::new(r#"(?i)\b([A-Za-z0-9_.-]*(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|private[_-]?key)[A-Za-z0-9_.-]*\s*[:=]\s*)("[^"]*"|'[^']*'|\S+)"#).unwrap(),
            "${1}••••••",
        ),
        // Well-known token shapes
        (Regex::new(r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}\b").unwrap(), "••••••"),
        (Regex::new(r"\bgithub_pat_[A-Za-z0-9_]{20,}\b").unwrap(), "••••••"),
        (Regex::new(r"\bglpat-[A-Za-z0-9_-]{20,}\b").unwrap(), "••••••"),
        (Regex::new(r"\bsk-(?:ant-|proj-)?[A-Za-z0-9_-]{20,}\b").unwrap(), "••••••"),
        (Regex::new(r"\bxox[abprs]-[A-Za-z0-9-]{10,}\b").unwrap(), "••••••"),
    ]
});

pub fn redact(text: &str) -> String {
    let mut out = text.to_string();
    for (pattern, replacement) in PATTERNS.iter() {
        if pattern.is_match(&out) {
            out = pattern.replace_all(&out, *replacement).into_owned();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::redact;

    #[test]
    fn masks_common_secret_shapes() {
        let cases = [
            (
                "remote: https://user:pa55@github.com/o/r",
                "https://••••••@github.com/o/r",
            ),
            ("Authorization: Bearer abc.def.ghi", "Authorization: ••••••"),
            (
                "export OPENAI_API_KEY=sk-proj-abcdefghijklmnopqrstuvwx",
                "OPENAI_API_KEY=••••••",
            ),
            ("token ghp_abcdefghijklmnopqrstuvwxyz0123", "••••••"),
            (r#"password: "hunter2 with spaces""#, "password: ••••••"),
        ];
        for (input, expected) in cases {
            let output = redact(input);
            assert!(output.contains(expected), "{input} -> {output}");
        }
    }

    #[test]
    fn leaves_ordinary_output_alone() {
        let line = "Setting up git (1:2.43.0-1ubuntu7) ... ssh://git@github.com/o/r";
        assert_eq!(redact(line), line);
    }
}
