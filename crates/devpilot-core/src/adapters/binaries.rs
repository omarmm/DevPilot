use std::path::PathBuf;
use std::thread;

use serde::Serialize;

use crate::process::{CommandSpec, Runner};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BinaryInfo {
    pub command: String,
    pub path: Option<PathBuf>,
    /// First line of `--version`, or `None` if not installed / not reported.
    pub version: Option<String>,
}

pub fn first_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(100).collect())
}

/// Detect several executables in parallel (each `--version` is capped at 6 s).
pub fn detect_many(runner: &dyn Runner, commands: &[&str]) -> Vec<BinaryInfo> {
    thread::scope(|scope| {
        let handles: Vec<_> = commands
            .iter()
            .map(|command| {
                scope.spawn(move || {
                    let path = runner.which(command);
                    let version = path.as_ref().and_then(|p| {
                        runner
                            .run(
                                &CommandSpec::new(p.to_string_lossy())
                                    .arg("--version")
                                    .timeout_secs(6),
                            )
                            .ok()
                            .filter(|o| o.success())
                            .and_then(|o| first_line(&o.stdout).or_else(|| first_line(&o.stderr)))
                    });
                    BinaryInfo {
                        command: command.to_string(),
                        path,
                        version,
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("detection thread"))
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::{FakeRunner, Output};

    #[test]
    fn detects_installed_and_missing_in_parallel() {
        let runner = FakeRunner::new().with_programs(&["claude"]).on(
            &["/usr/bin/claude", "--version"],
            Ok(Output::ok("\n2.1.0 (Claude Code)\n")),
        );
        let found = detect_many(&runner, &["claude", "codex"]);
        assert_eq!(found[0].version.as_deref(), Some("2.1.0 (Claude Code)"));
        assert!(found[1].path.is_none() && found[1].version.is_none());
    }
}
