//! Redaction, merging and path rewriting for the portable workstation bundle.
//! Behaviour matches the classic app's v1 format.

use std::collections::HashMap;
use std::path::Path;

use regex::Regex;
use regex::bytes::Regex as BytesRegex;
use serde_json::{Map, Value};

pub const REDACTED: &str = "<redacted by DevPilot>";

const SENSITIVE: &[&str] = &[
    "token",
    "secret",
    "password",
    "passwd",
    "apikey",
    "accesskey",
    "authorization",
    "credential",
    "privatekey",
    "bearer",
];
const SKIP_DIRS: &[&str] = &[
    "node_modules",
    "vendor",
    ".venv",
    "venv",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    "dist",
    "build",
    "coverage",
    ".next",
    ".nuxt",
];
const SKIP_NAMES: &[&str] = &[
    "id_rsa",
    "id_ed25519",
    "id_ecdsa",
    "id_dsa",
    "credentials",
    "credentials.json",
    ".git-credentials",
    ".netrc",
    ".pgpass",
];
const SKIP_SUFFIXES: &[&str] = &[".pem", ".key", ".p12", ".pfx", ".sqlite-wal", ".sqlite-shm"];
const ENV_TEMPLATES: &[&str] = &[".env.example", ".env.sample", ".env.template", ".env.dist"];

pub fn skipped_dir(name: &str) -> bool {
    SKIP_DIRS.contains(&name)
}

/// Whether a project file must never enter a bundle. `path` is relative to the project.
pub fn excluded(path: &Path) -> bool {
    if path
        .components()
        .any(|c| c.as_os_str().to_str().is_some_and(skipped_dir))
    {
        return true;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if ENV_TEMPLATES.contains(&name.as_str()) {
        return false;
    }
    SKIP_NAMES.contains(&name.as_str())
        || name.starts_with(".env")
        || SKIP_SUFFIXES.iter().any(|s| name.ends_with(s))
}

fn is_sensitive_key(key: &str) -> bool {
    let normalized: String = key
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    SENSITIVE.iter().any(|word| normalized.contains(word))
}

/// Replace secret-like JSON values with a placeholder, keeping the keys.
pub fn redact_json(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, item)| {
                    let scalar = !item.is_object() && !item.is_array();
                    let empty = item.is_null() || item.as_str() == Some("");
                    let item = if is_sensitive_key(&key) && scalar && !empty {
                        Value::String(REDACTED.into())
                    } else {
                        redact_json(item)
                    };
                    (key, item)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(redact_json).collect()),
        other => other,
    }
}

/// Merge restored JSON over the destination without writing placeholders over
/// real secrets or dropping secrets that exist only on the destination.
pub fn merge_json(incoming: Value, existing: Option<&Value>) -> Value {
    match incoming {
        Value::Object(map) => {
            let empty = Map::new();
            let existing = existing.and_then(Value::as_object).unwrap_or(&empty);
            let keys: Vec<String> = map.keys().cloned().collect();
            let mut merged = Map::new();
            for (key, item) in map {
                if item.as_str() == Some(REDACTED) {
                    if let Some(old) = existing.get(&key) {
                        if old.as_str() != Some(REDACTED) {
                            merged.insert(key, old.clone());
                        }
                    }
                    continue;
                }
                let value = merge_json(item, existing.get(&key));
                merged.insert(key, value);
            }
            for (key, item) in existing {
                if !merged.contains_key(key) && !keys.contains(key) && is_sensitive_key(key) {
                    merged.insert(key.clone(), item.clone());
                }
            }
            Value::Object(merged)
        }
        Value::Array(items) => {
            Value::Array(items.into_iter().map(|v| merge_json(v, None)).collect())
        }
        other => other,
    }
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("static pattern")
}

fn assignment() -> Regex {
    regex(r#"^(\s*)([A-Za-z0-9_."'-]+)(\s*=\s*)(.*)$"#)
}

fn table() -> Regex {
    regex(r"^\s*\[\[?([^\]]+)\]\]?\s*(#.*)?$")
}

fn join_lines(lines: Vec<String>, original: &str) -> String {
    let mut out = lines.join("\n");
    if original.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// Line-based TOML redaction of single-line values with secret-looking keys.
pub fn redact_toml(text: &str) -> String {
    let assignment = assignment();
    let lines = text
        .lines()
        .map(|line| match assignment.captures(line) {
            Some(m) if is_sensitive_key(m[2].trim_matches(['"', '\''])) => {
                format!("{}{}{}\"{REDACTED}\"", &m[1], &m[2], &m[3])
            }
            _ => line.to_string(),
        })
        .collect();
    join_lines(lines, text)
}

/// Restore destination lines for redacted TOML values; drop those with none.
pub fn merge_toml(incoming: &str, existing: &str) -> String {
    let (assignment, table) = (assignment(), table());
    let mut known = HashMap::new();
    let mut section = String::new();
    for line in existing.lines() {
        if let Some(m) = table.captures(line) {
            section = m[1].trim().to_string();
        } else if let Some(m) = assignment.captures(line) {
            known.insert((section.clone(), m[2].to_string()), line.to_string());
        }
    }
    section.clear();
    let mut result = Vec::new();
    for line in incoming.lines() {
        if let Some(m) = table.captures(line) {
            section = m[1].trim().to_string();
        }
        match assignment.captures(line) {
            Some(m) if m[4].contains(REDACTED) => {
                if let Some(old) = known.get(&(section.clone(), m[2].to_string())) {
                    if !old.contains(REDACTED) {
                        result.push(old.clone());
                    }
                }
            }
            _ => result.push(line.to_string()),
        }
    }
    join_lines(result, incoming)
}

/// Replace a home prefix only where it is a whole path component.
pub fn replace_home(text: &str, old: &str, new: &str) -> String {
    if old.is_empty() || old == new {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(old) {
        let after = &rest[at + old.len()..];
        let boundary = after
            .chars()
            .next()
            .is_none_or(|c| c.is_whitespace() || "/\"'`;:,)]}".contains(c));
        out.push_str(&rest[..at]);
        out.push_str(if boundary { new } else { old });
        rest = after;
    }
    out.push_str(rest);
    out
}

pub fn rewrite_home_paths(value: Value, old: &str, new: &str) -> Value {
    match value {
        Value::String(s) => Value::String(replace_home(&s, old, new)),
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|v| rewrite_home_paths(v, old, new))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| (k, rewrite_home_paths(v, old, new)))
                .collect(),
        ),
        other => other,
    }
}

/// Remove credentials in remote URLs and HTTP auth headers from a Git config.
pub fn scrub_git_config(data: &[u8]) -> Vec<u8> {
    let bytes = |p: &str| BytesRegex::new(p).expect("static pattern");
    let header = bytes(r"(?im)^[ \t]*extraheader[ \t]*=.*(\r?\n|$)");
    let password = bytes(r"(?i)\b([a-z][a-z0-9+.-]*://)[^/@\s:]+:[^/@\s]+@");
    let userinfo = bytes(r"(?i)\b((?:https?|ftp)://)[^/@\s]+@");
    let data = header.replace_all(data, &b""[..]);
    let data = password.replace_all(&data, &b"$1"[..]);
    userinfo.replace_all(&data, &b"$1"[..]).into_owned()
}

pub fn scrub_npmrc(data: &[u8]) -> Vec<u8> {
    let secret =
        BytesRegex::new(r"(?i)(_auth|_authtoken|_password|:always-auth)").expect("static pattern");
    data.split_inclusive(|b| *b == b'\n')
        .filter(|line| !secret.is_match(line))
        .flatten()
        .copied()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn secrets_are_redacted_and_the_destination_keeps_its_own() {
        let redacted =
            redact_json(json!({"env": {"ANTHROPIC_API_KEY": "src", "MODE": "a"}, "apiKey": "x"}));
        assert_eq!(redacted["env"]["ANTHROPIC_API_KEY"], REDACTED);
        let merged = merge_json(
            redacted,
            Some(&json!({"env": {"ANTHROPIC_API_KEY": "dst"}})),
        );
        assert_eq!(
            merged,
            json!({"env": {"ANTHROPIC_API_KEY": "dst", "MODE": "a"}})
        );

        let toml = redact_toml("[env]\nGITHUB_TOKEN = \"src\"\nOTHER = \"keep\"\n");
        assert!(!toml.contains("src"));
        let merged = merge_toml(&toml, "[env]\nGITHUB_TOKEN = \"dst\"\n");
        assert_eq!(merged, "[env]\nGITHUB_TOKEN = \"dst\"\nOTHER = \"keep\"\n");
    }

    #[test]
    fn paths_credentials_and_exclusions() {
        assert_eq!(
            replace_home("/home/a/x /home/ab/y", "/home/a", "/home/z"),
            "/home/z/x /home/ab/y"
        );
        let config = scrub_git_config(
            b"url = https://user:ghp_S@github.com/o/r.git\nurl = https://ghp_T@github.com/o/r\nurl = ssh://git@github.com/o/r\n\textraheader = AUTHORIZATION: basic abc\n",
        );
        let config = String::from_utf8(config).unwrap();
        assert!(!config.contains("ghp_") && !config.contains("AUTHORIZATION"));
        assert!(config.contains("ssh://git@github.com/o/r"));
        assert_eq!(scrub_npmrc(b"a=1\n//r/:_authToken=s\n"), b"a=1\n");
        assert!(excluded(Path::new(".env")) && excluded(Path::new("a/node_modules/x")));
        assert!(excluded(Path::new("deploy.pem")) && !excluded(Path::new(".env.example")));
    }
}
