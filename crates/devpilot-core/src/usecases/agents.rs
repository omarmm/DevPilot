use serde::Serialize;

use super::Ctx;
use crate::adapters::binaries::{self, BinaryInfo};
use crate::adapters::integrations::{self, Integration};
use crate::catalog::{self, Agent};
use crate::domain::status::Health;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatus {
    #[serde(flatten)]
    pub agent: Agent,
    pub binary: BinaryInfo,
    pub health: Health,
    pub label: &'static str,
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
            // A command that exists but cannot report a version is a stub or a broken install.
            health: match (&binary.path, &binary.version) {
                (Some(_), Some(_)) => Health::Ok,
                (Some(_), None) => Health::Attention,
                _ => Health::Missing,
            },
            label: match (&binary.path, &binary.version) {
                (Some(_), Some(_)) => "Installed",
                (Some(_), None) => "Found, not working",
                _ => "Not installed",
            },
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
