use serde::Serialize;

use super::Ctx;
use crate::adapters::binaries::{self, BinaryInfo};
use crate::adapters::{integrations, local_http};
use crate::catalog::{self, Tool};
use crate::domain::status::Health;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStatus {
    #[serde(flatten)]
    pub tool: Tool,
    pub binary: BinaryInfo,
    pub health: Health,
    pub label: String,
    /// Agents in which this tool is configured.
    pub configured_in: Vec<&'static str>,
    pub installer_available: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeMem {
    pub data_dir: String,
    pub data_present: bool,
    /// Port of a worker that answered `/api/health` with status "ok".
    pub worker_port: Option<u16>,
    pub worker_version: Option<String>,
}

/// Probe candidate ports on 127.0.0.1 only; a port is healthy only if `/api/health` says so.
pub fn probe_claude_mem(ports: &[u16]) -> Option<(u16, Option<String>)> {
    ports.iter().find_map(|port| {
        let (status, body) =
            local_http::get(*port, "/api/health", std::time::Duration::from_millis(400))?;
        let json: serde_json::Value = serde_json::from_str(&body).ok()?;
        (status == 200 && json.get("status").and_then(|s| s.as_str()) == Some("ok")).then(|| {
            (
                *port,
                json.get("version")
                    .and_then(|v| v.as_str())
                    .map(String::from),
            )
        })
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolkitSnapshot {
    pub tools: Vec<ToolStatus>,
    pub claude_mem: ClaudeMem,
    pub npx_available: bool,
}

pub fn snapshot(ctx: &Ctx) -> ToolkitSnapshot {
    let commands: Vec<&str> = catalog::TOOLS.iter().map(|t| t.command).collect();
    let found = binaries::detect_many(ctx.runner.as_ref(), &commands);
    let integrations = integrations::detect(ctx.paths.home());
    let data_dir = integrations::claude_mem_data_dir(
        ctx.paths.home(),
        std::env::var("CLAUDE_MEM_DATA_DIR").ok().as_deref(),
    );
    let worker = probe_claude_mem(&integrations::claude_mem_candidate_ports(
        &data_dir,
        std::env::var("CLAUDE_MEM_WORKER_PORT").ok().as_deref(),
    ));
    let claude_mem = ClaudeMem {
        data_present: data_dir.is_dir(),
        worker_port: worker.as_ref().map(|w| w.0),
        worker_version: worker.and_then(|w| w.1),
        data_dir: data_dir.to_string_lossy().into_owned(),
    };
    let npx_available = ctx.runner.which("npx").is_some();
    let tools = catalog::TOOLS
        .iter()
        .zip(found)
        .map(|(tool, binary)| {
            let configured_in: Vec<&'static str> = integrations
                .iter()
                .filter(|i| i.tool == tool.id && i.health == Health::Ok)
                .map(|i| i.agent)
                .collect();
            let requires = match &tool.install {
                catalog::InstallSpec::VendorScript { requires, .. }
                | catalog::InstallSpec::Argv { requires, .. }
                | catalog::InstallSpec::Interactive { requires, .. } => *requires,
            };
            let (health, label) = match tool.id {
                "ccusage" if binary.path.is_none() && npx_available => {
                    (Health::Ok, "Runs on demand via npx".to_string())
                }
                "claude-mem"
                    if binary.path.is_none()
                        && (claude_mem.data_present || !configured_in.is_empty()) =>
                {
                    (Health::Ok, "Installed (plugin)".to_string())
                }
                _ if binary.path.is_some() => (Health::Ok, "Installed".to_string()),
                _ => (Health::Missing, "Not installed".to_string()),
            };
            ToolStatus {
                installer_available: ctx.runner.which(requires).is_some(),
                tool: tool.clone(),
                binary,
                health,
                label,
                configured_in,
            }
        })
        .collect();
    ToolkitSnapshot {
        tools,
        claude_mem,
        npx_available,
    }
}
