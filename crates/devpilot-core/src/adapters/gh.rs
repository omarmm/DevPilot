//! GitHub CLI authentication status, without ever reading tokens.

use serde::Serialize;

use crate::domain::status::Health;
use crate::process::{CommandSpec, Runner};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthStatus {
    pub health: Health,
    pub label: String,
    pub detail: String,
}

pub fn parse_status(output: &str, host: &str, username: &str, exit_ok: bool) -> AuthStatus {
    let needle = format!(
        "logged in to {} account {}",
        host.to_lowercase(),
        username.to_lowercase()
    );
    let lower = output.to_lowercase();
    let found = lower.lines().enumerate().find(|(_, line)| {
        line.contains(&needle)
            && line[line.find(&needle).unwrap() + needle.len()..]
                .chars()
                .next()
                .is_none_or(|c| c.is_whitespace())
    });
    match found {
        Some((index, _)) => {
            // Only this account's block: stop at the next "logged in to" line.
            let active = lower
                .lines()
                .skip(index + 1)
                .take_while(|l| !l.contains("logged in to"))
                .any(|l| l.contains("active account: true"));
            if active {
                AuthStatus {
                    health: Health::Ok,
                    label: "Authenticated".into(),
                    detail: format!("GitHub account {username} is active in GitHub CLI."),
                }
            } else {
                AuthStatus {
                    health: Health::Attention,
                    label: "Signed in, inactive".into(),
                    detail: format!(
                        "{username} is saved in GitHub CLI but another account is active."
                    ),
                }
            }
        }
        None if exit_ok => AuthStatus {
            health: Health::Missing,
            label: "Not signed in".into(),
            detail: format!("No GitHub CLI login for {username} on {host}."),
        },
        None => AuthStatus {
            health: Health::Missing,
            label: "Not signed in".into(),
            detail: format!("GitHub CLI has no usable login for {username} on {host}."),
        },
    }
}

pub fn status(runner: &dyn Runner, host: &str, username: &str) -> AuthStatus {
    if runner.which("gh").is_none() {
        return AuthStatus {
            health: Health::Unknown,
            label: "GitHub CLI missing".into(),
            detail: "Install GitHub CLI (gh) to sign in over HTTPS.".into(),
        };
    }
    match runner.run(
        &CommandSpec::new("gh")
            .args(["auth", "status", "--hostname", host])
            .c_locale()
            .timeout_secs(10),
    ) {
        Ok(out) => parse_status(&out.combined(), host, username, out.success()),
        Err(err) => AuthStatus {
            health: Health::Unknown,
            label: "Unknown".into(),
            detail: err.message,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUT: &str = "github.com\n  ✓ Logged in to github.com account work-dev (keyring)\n  - Active account: false\n  ✓ Logged in to github.com account me (keyring)\n  - Active account: true\n";

    #[test]
    fn distinguishes_active_inactive_and_missing_accounts() {
        assert_eq!(
            parse_status(OUT, "github.com", "me", true).health,
            Health::Ok
        );
        assert_eq!(
            parse_status(OUT, "github.com", "work-dev", true).health,
            Health::Attention
        );
        assert_eq!(
            parse_status(OUT, "github.com", "work", true).health,
            Health::Missing,
            "prefix must not match"
        );
    }

    #[test]
    fn missing_gh_binary_is_unknown_not_signed_out() {
        use crate::process::FakeRunner;
        let got = status(&FakeRunner::new(), "github.com", "me");
        assert_eq!(got.health, Health::Unknown);
        assert_eq!(got.label, "GitHub CLI missing");
    }
}
