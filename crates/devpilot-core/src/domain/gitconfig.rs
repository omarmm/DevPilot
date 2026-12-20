//! Injection-safe renderers for Git identity files, includeIf blocks and SSH aliases
//! (ADR-0004 rule 4; legacy defect S-3).

use std::sync::LazyLock;

use regex::Regex;

use crate::config::GitProfile;
use crate::error::{CoreError, CoreResult};
use crate::paths::{GIT_BEGIN, GIT_END, SSH_BEGIN, SSH_END};

static SSH_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9._-]{1,253}$").unwrap());
static EMAIL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[^@\s]+@[^@\s]+\.[^@\s]+$").unwrap());
static USERNAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,98}$").unwrap());

fn reject_control(value: &str, label: &str) -> CoreResult<()> {
    if value.chars().any(|c| c.is_control()) {
        return Err(CoreError::invalid(format!(
            "{label} must not contain line breaks or control characters."
        )));
    }
    Ok(())
}

pub fn quote(value: &str, label: &str) -> CoreResult<String> {
    reject_control(value, label)?;
    Ok(format!(
        "\"{}\"",
        value.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

pub fn identity_file(git_name: &str, email: &str) -> CoreResult<String> {
    Ok(format!(
        "[user]\n\tname = {}\n\temail = {}\n",
        quote(git_name, "Commit author name")?,
        quote(email, "Commit email")?
    ))
}

pub fn include_block(entries: &[(String, String)]) -> CoreResult<String> {
    let mut lines = vec![GIT_BEGIN.to_string()];
    for (workspace, include) in entries {
        reject_control(workspace, "Workspace path")?;
        let mut path = workspace.clone();
        if !path.ends_with('/') {
            path.push('/');
        }
        let subsection = format!("gitdir:{path}**")
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        lines.push(format!(
            "[includeIf \"{subsection}\"]\n\tpath = {}",
            quote(include, "Include path")?
        ));
    }
    lines.push(GIT_END.to_string());
    Ok(lines.join("\n"))
}

pub fn ssh_alias_block(
    profiles: &[GitProfile],
    expand: impl Fn(&str) -> String,
) -> CoreResult<String> {
    let mut lines = vec![SSH_BEGIN.to_string()];
    for p in profiles.iter().filter(|p| p.auth == "ssh") {
        if !SSH_TOKEN.is_match(&p.host_alias) {
            return Err(CoreError::invalid(format!(
                "Invalid SSH host alias for profile “{}”.",
                p.name
            )));
        }
        if !SSH_TOKEN.is_match(&p.host) {
            return Err(CoreError::invalid(format!(
                "Invalid Git host for profile “{}”.",
                p.name
            )));
        }
        let key = expand(&p.key_path);
        reject_control(&key, "SSH key path")?;
        if key.contains('"') {
            return Err(CoreError::invalid("SSH key path must not contain quotes."));
        }
        let key = if key.chars().any(char::is_whitespace) {
            format!("\"{key}\"")
        } else {
            key
        };
        lines.extend([
            format!("Host {}", p.host_alias),
            format!("    HostName {}", p.host),
            "    User git".into(),
            format!("    IdentityFile {key}"),
            "    IdentitiesOnly yes".into(),
            String::new(),
        ]);
    }
    lines.push(SSH_END.to_string());
    Ok(lines.join("\n"))
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileInput {
    pub name: String,
    pub git_name: String,
    pub email: String,
    pub host: String,
    pub username: String,
    pub auth: String,
}

pub fn validate_profile(input: &ProfileInput) -> CoreResult<ProfileInput> {
    let clean = ProfileInput {
        name: input.name.trim().into(),
        git_name: input.git_name.trim().into(),
        email: input.email.trim().into(),
        host: input.host.trim().to_lowercase(),
        username: input.username.trim().into(),
        auth: input.auth.trim().to_lowercase(),
    };
    for (value, label) in [
        (&clean.name, "Profile label"),
        (&clean.git_name, "Commit author name"),
        (&clean.email, "Commit email"),
        (&clean.host, "Git host"),
        (&clean.username, "Hosting username"),
    ] {
        if value.is_empty() {
            return Err(CoreError::invalid(format!("{label} is required.")));
        }
        reject_control(value, label)?;
    }
    if !EMAIL.is_match(&clean.email) {
        return Err(CoreError::invalid(
            "Commit email must look like name@example.com.",
        ));
    }
    if !SSH_TOKEN.is_match(&clean.host) || !clean.host.contains('.') {
        return Err(CoreError::invalid(
            "Git host must be a hostname such as github.com.",
        ));
    }
    if !USERNAME.is_match(&clean.username) {
        return Err(CoreError::invalid(
            "Hosting username contains unsupported characters.",
        ));
    }
    if clean.auth != "ssh" && clean.auth != "https" {
        return Err(CoreError::invalid("Authentication must be SSH or HTTPS."));
    }
    Ok(clean)
}

pub fn make_alias(host: &str, label: &str, existing: &[String]) -> String {
    let prefix = host.split('.').next().unwrap_or("git");
    let slug: String = label
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    let mut base = format!("{prefix}-{slug}").trim_matches('-').to_string();
    if base.is_empty() {
        base = "git-profile".into();
    }
    let mut alias = base.clone();
    let mut n = 2;
    while existing.iter().any(|e| e == &alias) {
        alias = format!("{base}-{n}");
        n += 1;
    }
    alias
}

/// Provider page for registering SSH public keys.
pub fn ssh_key_settings_url(host: &str) -> CoreResult<String> {
    let host = host
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let host = host
        .split(['/', ':'])
        .next()
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_lowercase();
    match host.as_str() {
        "" => Err(CoreError::invalid("Git host is required.")),
        "github.com" => Ok("https://github.com/settings/keys".into()),
        "gitlab.com" => Ok("https://gitlab.com/-/profile/keys".into()),
        other if SSH_TOKEN.is_match(other) => Ok(format!("https://{other}/-/profile/keys")),
        _ => Err(CoreError::invalid("Git host must be a valid hostname.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(alias: &str, host: &str) -> GitProfile {
        GitProfile {
            id: "1".into(),
            name: "w".into(),
            git_name: "D".into(),
            email: "d@x.io".into(),
            host: host.into(),
            username: "d".into(),
            auth: "ssh".into(),
            host_alias: alias.into(),
            key_path: "~/.ssh/id_w".into(),
        }
    }

    #[test]
    fn identity_rejects_injection_and_escapes_quotes() {
        assert!(identity_file("Eve\n[core]\n\tsshCommand = x", "e@x.io").is_err());
        assert!(
            identity_file("A \"q\" \\ n", "a@x.io")
                .unwrap()
                .contains(r#"name = "A \"q\" \\ n""#)
        );
    }

    #[test]
    fn include_block_has_markers_and_trailing_slash() {
        let block =
            include_block(&[("/home/u/work".into(), "/home/u/p.gitconfig".into())]).unwrap();
        assert!(block.starts_with(GIT_BEGIN) && block.ends_with(GIT_END));
        assert!(block.contains(r#"[includeIf "gitdir:/home/u/work/**"]"#));
        assert!(block.contains(r#"path = "/home/u/p.gitconfig""#));
    }

    #[test]
    fn ssh_block_validates_and_expands() {
        let block = ssh_alias_block(&[profile("github-work", "github.com")], |p| {
            p.replace('~', "/home/u")
        })
        .unwrap();
        assert!(block.contains("Host github-work\n    HostName github.com\n    User git\n    IdentityFile /home/u/.ssh/id_w\n    IdentitiesOnly yes"));
        assert!(
            ssh_alias_block(&[profile("x", "github.com\n ProxyCommand evil")], |p| p
                .into())
            .is_err()
        );
        assert!(ssh_alias_block(&[profile("a b", "github.com")], |p| p.into()).is_err());
    }

    #[test]
    fn profile_validation_and_alias_generation() {
        let input = ProfileInput {
            name: "Work".into(),
            git_name: "Dev".into(),
            email: "d@example.com".into(),
            host: "GitHub.com".into(),
            username: "dev-1".into(),
            auth: "SSH".into(),
        };
        let clean = validate_profile(&input).unwrap();
        assert_eq!(
            (clean.host.as_str(), clean.auth.as_str()),
            ("github.com", "ssh")
        );
        assert!(
            validate_profile(&ProfileInput {
                email: "nope".into(),
                ..input.clone()
            })
            .is_err()
        );
        assert!(
            validate_profile(&ProfileInput {
                auth: "ftp".into(),
                ..input.clone()
            })
            .is_err()
        );
        assert_eq!(
            make_alias("github.com", "Work", &["github-work".into()]),
            "github-work-2"
        );
        assert_eq!(make_alias("gitlab.com", "Ünïcode!", &[]), "gitlab-ncode");
    }

    #[test]
    fn ssh_key_settings_urls() {
        assert_eq!(
            ssh_key_settings_url("github.com").unwrap(),
            "https://github.com/settings/keys"
        );
        assert_eq!(
            ssh_key_settings_url("https://gitlab.com/").unwrap(),
            "https://gitlab.com/-/profile/keys"
        );
        assert_eq!(
            ssh_key_settings_url("git.corp.io").unwrap(),
            "https://git.corp.io/-/profile/keys"
        );
        assert!(ssh_key_settings_url("").is_err());
    }
}
