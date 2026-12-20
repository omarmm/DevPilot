//! Agent and developer-tool installation, integration setup and usage reports.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Ctx, actions, backups};
use crate::adapters::terminal;
use crate::catalog::{self, InstallSpec};
use crate::domain::ccusage::{self, UsageSummary};
use crate::domain::opencode;
use crate::error::{CoreError, CoreResult};
use crate::fsutil::{read_or_empty, write_preserving};
use crate::process::CommandSpec;
use crate::tasks::TaskId;

const INSTALL_TIMEOUT: u64 = 900;

/// Run a vendor installer pipeline from the fixed catalog as the current user.
fn vendor_script(script: &str) -> CommandSpec {
    CommandSpec::new("bash")
        .args(["-o", "pipefail", "-lc", script])
        .timeout_secs(INSTALL_TIMEOUT)
}

pub fn install_agent(ctx: &Ctx, id: &str) -> CoreResult<TaskId> {
    let agent = catalog::agent(id).ok_or_else(|| CoreError::invalid("Unknown agent."))?;
    actions::require(ctx, "curl", "Install curl from the Environment page.")?;
    actions::command_task(
        ctx,
        format!("Install {}", agent.name),
        "agent",
        vendor_script(agent.install_command),
        "Installer",
    )
}

/// Install a tool, or upgrade it when it is already present and supports that.
pub fn install_tool(ctx: &Ctx, id: &str) -> CoreResult<TaskId> {
    let tool = catalog::tool(id).ok_or_else(|| CoreError::invalid("Unknown tool."))?;
    let spec = match &tool.install {
        InstallSpec::VendorScript { command, requires } => {
            actions::require(ctx, requires, "Install it from the Environment page.")?;
            vendor_script(command)
        }
        InstallSpec::Argv {
            install,
            upgrade,
            requires,
        } => {
            actions::require(ctx, requires, "Install the required package manager first.")?;
            let argv = if ctx.runner.which(tool.command).is_some() {
                upgrade
            } else {
                install
            };
            CommandSpec::new(argv[0])
                .args(argv[1..].iter().copied())
                .timeout_secs(INSTALL_TIMEOUT)
        }
        InstallSpec::Interactive { .. } => {
            return Err(CoreError::invalid(
                "This tool has an interactive installer. Use its setup buttons.",
            ));
        }
    };
    actions::command_task(
        ctx,
        format!("Install {}", tool.name),
        "toolkit",
        spec,
        "Installer",
    )
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClaudeMemAction {
    InstallClaudeCode,
    InstallOpenCode,
    DisableTelemetry,
}

/// claude-mem asks its own questions, so it always runs in a visible terminal.
pub fn claude_mem(ctx: &Ctx, action: ClaudeMemAction) -> CoreResult<()> {
    let npx = actions::require(ctx, "npx", "Install Node.js and npm first.")?;
    check_node_for_claude_mem(ctx)?;
    let tail: &[&str] = match action {
        ClaudeMemAction::InstallClaudeCode => &["install"],
        ClaudeMemAction::InstallOpenCode => &["install", "--ide", "opencode"],
        ClaudeMemAction::DisableTelemetry => &["telemetry", "disable"],
    };
    let mut argv = vec![npx.as_str(), "--yes", "claude-mem"];
    argv.extend_from_slice(tail);
    let home = ctx.paths.home();
    actions::open_terminal(ctx, home, &terminal::script_in_dir(home, &argv))
}

/// claude-mem needs Node ^20.19 or >=22.12. Check what the user's own terminal
/// would run (an interactive shell, so nvm and similar are honoured).
fn check_node_for_claude_mem(ctx: &Ctx) -> CoreResult<()> {
    let spec = CommandSpec::new("bash")
        .args(["-ic", "node --version"])
        .timeout_secs(15);
    let Ok(output) = ctx.runner.run(&spec) else {
        return Ok(());
    };
    let Some(version) = output
        .stdout
        .lines()
        .rev()
        .find_map(|l| l.trim().strip_prefix('v').map(str::to_string))
    else {
        return Ok(());
    };
    if node_supported_by_claude_mem(&version) {
        return Ok(());
    }
    Err(CoreError::invalid(format!(
        "claude-mem needs Node.js 20.19+ (or 22.12+), but your terminal uses v{version}."
    ))
    .with_hint(
        "Install a newer Node with nvm: curl -o- https://raw.githubusercontent.com/nvm-sh/nvm/master/install.sh | bash, then open a new terminal and run: nvm install 22 && nvm alias default 22. Restart DevPilot afterwards.",
    ))
}

fn node_supported_by_claude_mem(version: &str) -> bool {
    let mut parts = version.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let (major, minor) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    (major == 20 && minor >= 19) || (major == 22 && minor >= 12) || major > 22
}

fn rtk_targets(ctx: &Ctx) -> Vec<PathBuf> {
    [
        ".claude/settings.json",
        ".claude/CLAUDE.md",
        ".config/opencode/plugins/rtk.ts",
        ".codex/hooks.json",
        ".codex/AGENTS.md",
    ]
    .iter()
    .map(|rel| ctx.paths.home().join(rel))
    .collect()
}

/// `rtk init` for one agent: back up its files, run, then show RTK's own view.
pub fn configure_rtk(ctx: &Ctx, client: &str) -> CoreResult<TaskId> {
    let flags: &[&str] = match client {
        "claude" => &["init", "-g"],
        "opencode" => &["init", "-g", "--opencode"],
        "codex" => &["init", "-g", "--codex"],
        _ => {
            return Err(CoreError::invalid(
                "RTK setup is not supported for this agent.",
            ));
        }
    };
    let rtk = actions::require(ctx, "rtk", "Install RTK first.")?;
    let init = CommandSpec::new(rtk.clone())
        .args(flags.iter().copied())
        .timeout_secs(120);
    let show = CommandSpec::new(rtk)
        .args(["init", "--show"])
        .timeout_secs(15);
    let backup = backups::create(ctx, &rtk_targets(ctx))?;
    let runner = ctx.runner.clone();
    ctx.tasks.spawn(
        format!("Configure RTK for {client}"),
        "toolkit",
        Some("toolkit".into()),
        move |task| {
            task.line(&format!("Backup: {}", backup.display()));
            actions::run_logged(task, runner.as_ref(), &init, "RTK setup")?;
            actions::run_logged(task, runner.as_ref(), &show, "RTK verification")?;
            Ok(json!(Value::Null))
        },
    )
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SerenaAction {
    Configure,
    Enable,
    Disable,
}

/// Add, enable or disable the Serena MCP entry in OpenCode, keeping other settings.
pub fn serena_opencode(ctx: &Ctx, action: SerenaAction) -> CoreResult<()> {
    let path = ctx.paths.home().join(".config/opencode/opencode.json");
    let current = read_or_empty(&path)?;
    let updated = match action {
        SerenaAction::Configure => {
            let serena = actions::require(ctx, "serena", "Install Serena first.")?;
            let command = [
                serena,
                "start-mcp-server".to_string(),
                "--project-from-cwd".to_string(),
            ];
            opencode::merge_serena(&current, Some(&command), Some(true))?
        }
        SerenaAction::Enable | SerenaAction::Disable => {
            if opencode::serena_state(&current).is_none() {
                return Err(CoreError::not_found("Configure Serena for OpenCode first."));
            }
            let enabled = matches!(action, SerenaAction::Enable);
            opencode::merge_serena(&current, None, Some(enabled))?
        }
    };
    backups::create(ctx, std::slice::from_ref(&path))?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    write_preserving(&path, updated.as_bytes(), 0o600)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageReport {
    pub command: String,
    pub output: String,
    /// Parsed totals for ccusage reports.
    pub summary: Option<UsageSummary>,
}

/// Run `rtk gain` or a ccusage report. `ccusage` falls back to `npx`.
pub fn usage_report(ctx: &Ctx, kind: &str) -> CoreResult<UsageReport> {
    let spec = match kind {
        "rtk" => CommandSpec::new(actions::require(ctx, "rtk", "Install RTK first.")?).arg("gain"),
        "daily" | "weekly" | "session" => match ctx.runner.which("ccusage") {
            Some(path) => {
                CommandSpec::new(path.to_string_lossy().into_owned()).args([kind, "--json"])
            }
            None => {
                let npx = actions::require(ctx, "npx", "Install ccusage or Node.js first.")?;
                CommandSpec::new(npx).args(["--yes", "ccusage@latest", kind, "--json"])
            }
        },
        _ => return Err(CoreError::invalid("Unknown report.")),
    }
    .timeout_secs(120);
    let output = ctx.runner.run(&spec)?.check("Usage report")?;
    let summary = if kind == "rtk" {
        None
    } else {
        Some(ccusage::summarize(&output.stdout)?)
    };
    Ok(UsageReport {
        command: spec.display(),
        output: output.stdout.chars().take(16_000).collect(),
        summary,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use crate::process::{FakeRunner, Output};
    use crate::tasks::{NullSink, TaskManager, TaskStatus};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn ctx(home: &std::path::Path, runner: Arc<FakeRunner>) -> Ctx {
        Ctx {
            runner,
            paths: AppPaths::new(home),
            tasks: TaskManager::new(Arc::new(NullSink)),
        }
    }

    fn wait(ctx: &Ctx, id: TaskId) -> TaskStatus {
        let start = Instant::now();
        loop {
            let task = ctx.tasks.list().into_iter().find(|t| t.id == id).unwrap();
            if task.status != TaskStatus::Running {
                return task.status;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn runner(programs: &[&str]) -> Arc<FakeRunner> {
        Arc::new(FakeRunner::new().with_programs(programs).on_match(
            |_| true,
            Ok(Output::ok("{\"daily\":[{\"totalTokens\":5}]}")),
        ))
    }

    #[test]
    fn only_catalogued_installers_run() {
        let dir = tempfile::tempdir().unwrap();
        let fake = runner(&["curl", "npm", "ccusage"]);
        let ctx = ctx(dir.path(), fake.clone());
        assert!(install_agent(&ctx, "evil; rm -rf /").is_err());
        let id = install_tool(&ctx, "ccusage").unwrap();
        assert_eq!(wait(&ctx, id), TaskStatus::Succeeded);
        assert_eq!(fake.calls()[0].args, ["update", "-g", "ccusage"]);
        assert!(install_tool(&ctx, "claude-mem").is_err());
    }

    #[test]
    fn rtk_setup_backs_up_then_verifies() {
        let dir = tempfile::tempdir().unwrap();
        let fake = runner(&["rtk"]);
        let ctx = ctx(dir.path(), fake.clone());
        assert!(configure_rtk(&ctx, "copilot").is_err());
        let id = configure_rtk(&ctx, "codex").unwrap();
        assert_eq!(wait(&ctx, id), TaskStatus::Succeeded);
        assert_eq!(fake.calls()[0].args, ["init", "-g", "--codex"]);
        assert_eq!(fake.calls()[1].args, ["init", "--show"]);
        assert_eq!(backups::list(&ctx).unwrap().len(), 1);
    }

    #[test]
    fn serena_keeps_other_settings_and_needs_configuring_first() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(dir.path(), runner(&["serena"]));
        assert!(serena_opencode(&ctx, SerenaAction::Disable).is_err());
        let path = dir.path().join(".config/opencode/opencode.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{\"theme\":\"dark\"}").unwrap();
        serena_opencode(&ctx, SerenaAction::Configure).unwrap();
        serena_opencode(&ctx, SerenaAction::Disable).unwrap();
        let data: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(data["theme"], "dark");
        assert_eq!(data["mcp"]["serena"]["enabled"], false);
    }

    #[test]
    fn usage_report_falls_back_to_npx() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(dir.path(), runner(&["npx"]));
        let report = usage_report(&ctx, "daily").unwrap();
        assert!(report.command.contains("ccusage@latest"));
        assert_eq!(report.summary.unwrap().rows, 1);
        assert!(usage_report(&ctx, "yearly").is_err());
    }

    #[test]
    fn node_versions_for_claude_mem() {
        for (v, ok) in [
            ("18.19.1", false),
            ("20.18.0", false),
            ("20.19.0", true),
            ("22.11.0", false),
            ("22.12.0", true),
            ("24.1.0", true),
        ] {
            assert_eq!(node_supported_by_claude_mem(v), ok, "{v}");
        }
    }
}
