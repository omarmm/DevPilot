//! Detection of developer-tool integrations inside each agent's configuration.
//! Config presence is reported as such; it is never claimed as live connectivity.

use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::domain::opencode;
use crate::domain::status::Health;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Integration {
    pub agent: &'static str,
    pub tool: &'static str,
    pub health: Health,
    pub label: String,
    pub detail: String,
    pub path: PathBuf,
}

const MAX_AGENT_CONFIG_BYTES: u64 = 1024 * 1024;

fn read(path: &Path) -> Option<String> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.is_file()
        || metadata.file_type().is_symlink()
        || metadata.len() > MAX_AGENT_CONFIG_BYTES
    {
        return None;
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let current = file.metadata().ok()?;
    if !current.is_file() || current.len() > MAX_AGENT_CONFIG_BYTES {
        return None;
    }
    let mut contents = String::new();
    file.take(MAX_AGENT_CONFIG_BYTES + 1)
        .read_to_string(&mut contents)
        .ok()?;
    (contents.len() as u64 <= MAX_AGENT_CONFIG_BYTES).then_some(contents)
}

fn json(path: &Path) -> Option<Value> {
    read(path).and_then(|t| serde_json::from_str(&t).ok())
}

fn found(agent: &'static str, tool: &'static str, path: PathBuf, detail: &str) -> Integration {
    Integration {
        agent,
        tool,
        health: Health::Ok,
        label: "Configured".into(),
        detail: detail.into(),
        path,
    }
}

fn missing(agent: &'static str, tool: &'static str, path: PathBuf, detail: &str) -> Integration {
    Integration {
        agent,
        tool,
        health: Health::Missing,
        label: "Not configured".into(),
        detail: detail.into(),
        path,
    }
}

/// `true` when `~/.claude.json` declares a Serena MCP server globally or for any project.
pub fn claude_json_has_serena(data: &Value) -> bool {
    let has = |v: &Value| {
        v.get("mcpServers")
            .and_then(Value::as_object)
            .is_some_and(|m| m.keys().any(|k| k.eq_ignore_ascii_case("serena")))
    };
    has(data)
        || data
            .get("projects")
            .and_then(Value::as_object)
            .is_some_and(|p| p.values().any(has))
}

/// `true` when a TOML document has a `[mcp_servers.serena]` table.
pub fn codex_has_serena(toml: &str) -> bool {
    toml.lines().any(|l| {
        let l = l.trim();
        l.starts_with('[')
            && l.trim_matches(['[', ']']).trim().trim_matches('"') == "mcp_servers.serena"
            || l.trim_matches(['[', ']']).replace(['"', ' '], "") == "mcp_servers.serena"
    })
}

pub fn claude_mem_data_dir(home: &Path, env_override: Option<&str>) -> PathBuf {
    match env_override.map(str::trim).filter(|s| !s.is_empty()) {
        Some(dir) => dir
            .strip_prefix("~/")
            .map(|r| home.join(r))
            .unwrap_or_else(|| PathBuf::from(dir)),
        None => home.join(".claude-mem"),
    }
}

pub fn claude_mem_worker_port(data_dir: &Path) -> Option<u16> {
    read(&data_dir.join(".worker.port"))?
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|p| *p > 0)
}

/// Known default worker ports (current releases first, then the earlier default).
pub const CLAUDE_MEM_DEFAULT_PORTS: &[u16] = &[37700, 37777];

/// Ports to probe, most specific first: legacy port file, explicit setting, defaults.
pub fn claude_mem_candidate_ports(data_dir: &Path, env_port: Option<&str>) -> Vec<u16> {
    let setting = json(&data_dir.join("settings.json"))
        .and_then(|v| v.get("CLAUDE_MEM_WORKER_PORT").cloned())
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
        .and_then(|p| u16::try_from(p).ok());
    let mut ports: Vec<u16> = [
        claude_mem_worker_port(data_dir),
        env_port.and_then(|p| p.trim().parse().ok()),
        setting,
    ]
    .into_iter()
    .flatten()
    .chain(CLAUDE_MEM_DEFAULT_PORTS.iter().copied())
    .filter(|p| *p > 0)
    .collect();
    let mut seen = std::collections::HashSet::new();
    ports.retain(|p| seen.insert(*p));
    ports
}

fn claude_mem_claude_code(home: &Path) -> Integration {
    let root = home.join(".claude/plugins");
    let mut stack = vec![(root.clone(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() && !file_type.is_symlink() {
                if entry.file_name() == "claude-mem" {
                    return found("claude", "claude-mem", path, "Plugin directory detected");
                }
                if depth < 5 {
                    stack.push((path, depth + 1));
                }
            }
        }
    }
    missing(
        "claude",
        "claude-mem",
        root,
        "No claude-mem plugin detected",
    )
}

pub fn detect(home: &Path) -> Vec<Integration> {
    let oc_config = home.join(".config/opencode/opencode.json");
    let oc_rtk = home.join(".config/opencode/plugins/rtk.ts");
    let oc_mem = home.join(".config/opencode/plugins/claude-mem.js");
    let claude_settings = home.join(".claude/settings.json");
    let claude_json = home.join(".claude.json");
    let codex_hooks = home.join(".codex/hooks.json");
    let codex_toml = home.join(".codex/config.toml");

    let mut out = Vec::new();
    // Claude Code
    out.push(match json(&claude_settings) {
        Some(v)
            if v.get("hooks")
                .is_some_and(|h| h.to_string().contains("rtk hook")) =>
        {
            found(
                "claude",
                "rtk",
                claude_settings.clone(),
                "RTK hook in settings.json",
            )
        }
        _ => missing(
            "claude",
            "rtk",
            claude_settings.clone(),
            "No RTK hook in settings.json",
        ),
    });
    out.push(match json(&claude_json) {
        Some(v) if claude_json_has_serena(&v) => found(
            "claude",
            "serena",
            claude_json.clone(),
            "Serena MCP server declared",
        ),
        _ => missing(
            "claude",
            "serena",
            claude_json.clone(),
            "No Serena MCP server declared",
        ),
    });
    out.push(claude_mem_claude_code(home));
    // OpenCode
    out.push(if oc_rtk.is_file() {
        found("opencode", "rtk", oc_rtk.clone(), "RTK plugin file")
    } else {
        missing("opencode", "rtk", oc_rtk.clone(), "No RTK plugin file")
    });
    out.push(match read(&oc_config).map(|t| opencode::serena_state(&t)) {
        Some(Some(true)) => found(
            "opencode",
            "serena",
            oc_config.clone(),
            "mcp.serena enabled",
        ),
        Some(Some(false)) => Integration {
            agent: "opencode",
            tool: "serena",
            health: Health::Attention,
            label: "Disabled".into(),
            detail: "mcp.serena exists but is disabled".into(),
            path: oc_config.clone(),
        },
        Some(None)
            if read(&oc_config).is_some_and(|t| serde_json::from_str::<Value>(&t).is_err()) =>
        {
            Integration {
                agent: "opencode",
                tool: "serena",
                health: Health::Unknown,
                label: "Unreadable".into(),
                detail: "opencode.json is JSONC or invalid; not modified".into(),
                path: oc_config.clone(),
            }
        }
        _ => missing(
            "opencode",
            "serena",
            oc_config.clone(),
            "No Serena MCP entry",
        ),
    });
    out.push(if oc_mem.is_file() {
        found("opencode", "claude-mem", oc_mem, "Plugin file detected")
    } else if json(&oc_config)
        .and_then(|v| v.get("plugin").cloned())
        .and_then(|p| p.as_array().cloned())
        .is_some_and(|p| {
            p.iter()
                .any(|x| x.to_string().to_lowercase().contains("claude-mem"))
        })
    {
        found(
            "opencode",
            "claude-mem",
            oc_config.clone(),
            "Plugin reference in opencode.json",
        )
    } else {
        missing(
            "opencode",
            "claude-mem",
            oc_config.clone(),
            "No claude-mem plugin",
        )
    });
    // Codex
    out.push(if read(&codex_hooks).is_some_and(|t| t.contains("rtk")) {
        found(
            "codex",
            "rtk",
            codex_hooks.clone(),
            "RTK hook in hooks.json",
        )
    } else {
        missing("codex", "rtk", codex_hooks, "No RTK hook")
    });
    out.push(if read(&codex_toml).is_some_and(|t| codex_has_serena(&t)) {
        found(
            "codex",
            "serena",
            codex_toml.clone(),
            "[mcp_servers.serena] table",
        )
    } else {
        missing("codex", "serena", codex_toml, "No Serena MCP table")
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn write(home: &Path, rel: &str, text: &str) {
        let p = home.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    #[test]
    fn serena_in_claude_json_requires_a_real_mcp_entry() {
        assert!(claude_json_has_serena(
            &json!({"projects": {"/p": {"mcpServers": {"serena": {}}}}})
        ));
        assert!(
            !claude_json_has_serena(&json!({"history": [{"display": "configure serena please"}]})),
            "mentions are not configuration (T-2)"
        );
    }

    #[test]
    fn codex_table_detection() {
        assert!(codex_has_serena(
            "[mcp_servers.serena]\ncommand = \"serena\"\n"
        ));
        assert!(!codex_has_serena(
            "# mcp_servers.serena later\n[mcp_servers.other]\n"
        ));
    }

    #[cfg(unix)]
    #[test]
    fn does_not_follow_symlinked_agent_settings() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let outside = dir.path().join("outside.json");
        fs::write(
            &outside,
            r#"{"hooks":{"PreToolUse":[{"command":"rtk hook claude"}]}}"#,
        )
        .unwrap();
        fs::create_dir_all(home.join(".claude")).unwrap();
        symlink(&outside, home.join(".claude/settings.json")).unwrap();

        let found = detect(home);
        let rtk = found
            .iter()
            .find(|i| i.agent == "claude" && i.tool == "rtk")
            .unwrap();
        assert_eq!(rtk.health, Health::Missing);
    }

    #[test]
    fn ignores_oversized_agent_config_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, " ".repeat((MAX_AGENT_CONFIG_BYTES + 1) as usize)).unwrap();
        assert!(read(&path).is_none());
    }

    #[test]
    fn detects_integrations_across_agents() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        write(
            home,
            ".claude/settings.json",
            r#"{"hooks":{"PreToolUse":[{"command":"rtk hook claude"}]}}"#,
        );
        write(
            home,
            ".config/opencode/opencode.json",
            r#"{"mcp":{"serena":{"enabled":false}}}"#,
        );
        write(
            home,
            ".claude/plugins/marketplaces/x/claude-mem/plugin.json",
            "{}",
        );
        let found = detect(home);
        let get = |a: &str, t: &str| {
            found
                .iter()
                .find(|i| i.agent == a && i.tool == t)
                .unwrap()
                .health
        };
        assert_eq!(get("claude", "rtk"), Health::Ok);
        assert_eq!(get("claude", "claude-mem"), Health::Ok);
        assert_eq!(get("opencode", "serena"), Health::Attention);
        assert_eq!(get("codex", "serena"), Health::Missing);
    }

    #[test]
    fn claude_mem_paths() {
        let home = Path::new("/home/u");
        assert_eq!(claude_mem_data_dir(home, None), home.join(".claude-mem"));
        assert_eq!(claude_mem_data_dir(home, Some("~/mem")), home.join("mem"));
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".worker.port"), "37777\n").unwrap();
        assert_eq!(claude_mem_worker_port(dir.path()), Some(37777));
        fs::write(
            dir.path().join("settings.json"),
            r#"{"CLAUDE_MEM_WORKER_PORT":"38000"}"#,
        )
        .unwrap();
        assert_eq!(
            claude_mem_candidate_ports(dir.path(), Some("37777")),
            vec![37777, 38000, 37700]
        );
        fs::write(dir.path().join(".worker.port"), "99999").unwrap();
        assert_eq!(claude_mem_worker_port(dir.path()), None);
    }
}
