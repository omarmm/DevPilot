use std::path::Path;

use serde::Serialize;

use crate::process::{CommandSpec, Runner};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoStatus {
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub changed: u32,
    pub untracked: u32,
    /// Effective identity in this repository (after includes and local overrides).
    pub user_name: Option<String>,
    pub user_email: Option<String>,
}

/// Parse `git status --porcelain=v2 --branch`.
pub fn parse_porcelain(output: &str) -> RepoStatus {
    let mut status = RepoStatus::default();
    for line in output.lines() {
        if let Some(head) = line.strip_prefix("# branch.head ") {
            status.branch = (head != "(detached)").then(|| head.to_string());
        } else if let Some(up) = line.strip_prefix("# branch.upstream ") {
            status.upstream = Some(up.to_string());
        } else if let Some(ab) = line.strip_prefix("# branch.ab ") {
            for part in ab.split_whitespace() {
                if let Some(n) = part.strip_prefix('+') {
                    status.ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = part.strip_prefix('-') {
                    status.behind = n.parse().unwrap_or(0);
                }
            }
        } else if line.starts_with("? ") {
            status.untracked += 1;
        } else if line.starts_with(['1', '2', 'u']) {
            status.changed += 1;
        }
    }
    status
}

pub fn repo_status(runner: &dyn Runner, repo: &Path) -> Option<RepoStatus> {
    let dir = repo.to_string_lossy().to_string();
    let out = runner
        .run(
            &CommandSpec::new("git")
                .args([
                    "-C",
                    &dir,
                    "status",
                    "--porcelain=v2",
                    "--branch",
                    "--untracked-files=normal",
                ])
                .c_locale()
                .timeout_secs(8),
        )
        .ok()
        .filter(|o| o.success())?;
    let mut status = parse_porcelain(&out.stdout);
    let get = |key: &str| {
        runner
            .run(
                &CommandSpec::new("git")
                    .args(["-C", &dir, "config", "--get", key])
                    .timeout_secs(5),
            )
            .ok()
            .filter(|o| o.success())
            .map(|o| o.stdout.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    status.user_name = get("user.name");
    status.user_email = get("user.email");
    Some(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_branch_tracking_and_changes() {
        let out = "# branch.oid abc\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +2 -1\n1 .M N... 100644 100644 100644 a b src/x.rs\n? new.txt\n? other\n";
        let s = parse_porcelain(out);
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert_eq!((s.ahead, s.behind, s.changed, s.untracked), (2, 1, 1, 2));
    }
}
