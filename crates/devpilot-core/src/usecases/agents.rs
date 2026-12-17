use std::fs::{self, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::Ctx;
use crate::adapters::binaries::{self, BinaryInfo};
use crate::adapters::integrations::{self, Integration};
use crate::catalog::{self, Agent};
use crate::domain::status::Health;

const MAX_CONFIG_METADATA_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentConfigFile {
    pub path: PathBuf,
    pub format: &'static str,
    pub exists: bool,
    pub readable: bool,
    pub symlink: bool,
    pub size_bytes: Option<u64>,
    pub label: &'static str,
    pub detail: &'static str,
}

fn inspect_config(home: &Path, relative: &str, format: &'static str) -> AgentConfigFile {
    let path = home.join(relative);
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return AgentConfigFile {
                path,
                format,
                exists: false,
                readable: false,
                symlink: false,
                size_bytes: None,
                label: "Missing",
                detail: "No file exists at this supported global configuration location.",
            };
        }
        Err(_) => {
            return AgentConfigFile {
                path,
                format,
                exists: false,
                readable: false,
                symlink: false,
                size_bytes: None,
                label: "Unavailable",
                detail: "Metadata could not be read.",
            };
        }
    };

    if metadata.file_type().is_symlink() {
        return AgentConfigFile {
            path,
            format,
            exists: true,
            readable: false,
            symlink: true,
            size_bytes: None,
            label: "Symlink not followed",
            detail: "Configuration symlinks are not followed during discovery.",
        };
    }
    if !metadata.is_file() {
        return AgentConfigFile {
            path,
            format,
            exists: true,
            readable: false,
            symlink: false,
            size_bytes: None,
            label: "Not a regular file",
            detail: "The configuration location exists but is not a regular file.",
        };
    }
    if metadata.len() > MAX_CONFIG_METADATA_BYTES {
        return AgentConfigFile {
            path,
            format,
            exists: true,
            readable: false,
            symlink: false,
            size_bytes: Some(metadata.len()),
            label: "Too large",
            detail: "File exceeds the 1 MiB discovery metadata limit; contents were not read.",
        };
    }

    // O_NOFOLLOW prevents opening a symlink if the path changes after metadata inspection.
    let opened = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path);
    match opened {
        Ok(file) => {
            let current = file.metadata().ok();
            let safe = current
                .as_ref()
                .is_some_and(|m| m.is_file() && m.len() <= MAX_CONFIG_METADATA_BYTES);
            AgentConfigFile {
                path,
                format,
                exists: true,
                readable: safe,
                symlink: false,
                size_bytes: current.map(|m| m.len()),
                label: if safe {
                    "Readable"
                } else {
                    "Changed or unsupported"
                },
                detail: if safe {
                    "File metadata is readable; configuration contents are not exposed."
                } else {
                    "File changed during inspection or is not a supported regular file."
                },
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => AgentConfigFile {
            path,
            format,
            exists: false,
            readable: false,
            symlink: false,
            size_bytes: None,
            label: "Missing",
            detail: "File disappeared during discovery.",
        },
        Err(_) => AgentConfigFile {
            path,
            format,
            exists: true,
            readable: false,
            symlink: false,
            size_bytes: Some(metadata.len()),
            label: "Unreadable",
            detail: "File could not be opened safely.",
        },
    }
}

fn config_files(home: &Path, agent_id: &str) -> Vec<AgentConfigFile> {
    let locations: &[(&str, &str)] = match agent_id {
        "claude" => &[(".claude/settings.json", "JSON"), (".claude.json", "JSON")],
        "opencode" => &[(".config/opencode/opencode.json", "JSON / JSONC")],
        "codex" => &[
            (".codex/config.toml", "TOML"),
            (".codex/hooks.json", "JSON"),
        ],
        _ => &[],
    };
    locations
        .iter()
        .map(|(path, format)| inspect_config(home, path, format))
        .collect()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatus {
    #[serde(flatten)]
    pub agent: Agent,
    pub binary: BinaryInfo,
    pub health: Health,
    pub label: &'static str,
    pub config_files: Vec<AgentConfigFile>,
    pub integrations: Vec<Integration>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentsSnapshot {
    pub agents: Vec<AgentStatus>,
    pub curl_available: bool,
}

pub fn snapshot(ctx: &Ctx) -> AgentsSnapshot {
    let commands: Vec<&str> = catalog::AGENTS.iter().map(|a| a.command).collect();
    let found = binaries::detect_many(ctx.runner.as_ref(), &commands);
    let all_integrations = integrations::detect(ctx.paths.home());
    let agents = catalog::AGENTS
        .iter()
        .zip(found)
        .map(|(agent, binary)| AgentStatus {
            health: match (&binary.path, &binary.version) {
                (Some(_), Some(_)) => Health::Ok,
                (Some(_), None) => Health::Attention,
                _ => Health::Missing,
            },
            label: match (&binary.path, &binary.version) {
                (Some(_), Some(_)) => "Installed",
                (Some(_), None) => "Found, version unavailable",
                _ => "Not installed",
            },
            config_files: config_files(ctx.paths.home(), agent.id),
            integrations: all_integrations
                .iter()
                .filter(|i| i.agent == agent.id)
                .cloned()
                .collect(),
            agent: agent.clone(),
            binary,
        })
        .collect();
    AgentsSnapshot {
        agents,
        curl_available: ctx.runner.which("curl").is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use crate::process::FakeRunner;
    use crate::tasks::{NullSink, TaskManager};
    use std::sync::Arc;

    #[test]
    fn reports_known_global_config_locations_without_exposing_contents() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".claude")).unwrap();
        fs::write(
            dir.path().join(".claude/settings.json"),
            r#"{"apiKey":"must-not-leak"}"#,
        )
        .unwrap();

        let files = config_files(dir.path(), "claude");
        assert_eq!(files.len(), 2);
        assert!(files[0].exists && files[0].readable);
        assert_eq!(files[0].label, "Readable");
        assert!(!files[1].exists);
        let serialized = serde_json::to_string(&files).unwrap();
        assert!(!serialized.contains("must-not-leak"));
    }

    #[cfg(unix)]
    #[test]
    fn does_not_follow_symlinked_agent_config_files() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside.json");
        fs::write(&outside, "{}").unwrap();
        fs::create_dir_all(dir.path().join(".claude")).unwrap();
        symlink(&outside, dir.path().join(".claude/settings.json")).unwrap();

        let files = config_files(dir.path(), "claude");
        assert!(files[0].exists);
        assert!(files[0].symlink);
        assert!(!files[0].readable);
        assert_eq!(files[0].label, "Symlink not followed");
    }

    #[test]
    fn snapshot_includes_agent_config_inventory() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Ctx {
            runner: Arc::new(FakeRunner::new()),
            paths: AppPaths::new(dir.path()),
            tasks: TaskManager::new(Arc::new(NullSink)),
        };
        let snapshot = snapshot(&ctx);
        assert_eq!(snapshot.agents.len(), catalog::AGENTS.len());
        assert_eq!(snapshot.agents[0].config_files.len(), 2);
        assert_eq!(snapshot.agents[1].config_files.len(), 1);
        assert_eq!(snapshot.agents[2].config_files.len(), 2);
        assert!(snapshot.agents[3].config_files.is_empty());
    }
}
