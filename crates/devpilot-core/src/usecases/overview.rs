//! Aggregated machine health for the Overview screen.

use serde::Serialize;

use super::{Ctx, agents, databases, environment, git, projects, toolkit};
use crate::domain::status::Health;
use crate::error::{CoreError, CoreResult};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionHealth {
    pub section: &'static str,
    pub health: Health,
    pub headline: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttentionItem {
    pub section: &'static str,
    pub health: Health,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverviewSnapshot {
    pub sections: Vec<SectionHealth>,
    pub attention: Vec<AttentionItem>,
    pub host: HostInfo,
}

#[cfg(test)]
mod tests {
    #[test]
    fn pluralises_irregular_words() {
        assert_eq!(super::plural(2, "process"), "2 processes");
        assert_eq!(super::plural(3, "identity"), "3 identities");
        assert_eq!(super::plural(1, "identity"), "1 identity");
        assert_eq!(super::plural(0, "key"), "0 keys");
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostInfo {
    pub os: String,
    pub kernel: String,
    pub hostname: String,
}

fn host_info() -> HostInfo {
    let os_release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let os = os_release
        .lines()
        .find_map(|l| l.strip_prefix("PRETTY_NAME="))
        .map(|v| v.trim_matches('"').to_string())
        .unwrap_or_else(|| std::env::consts::OS.into());
    let read = |p: &str| {
        std::fs::read_to_string(p)
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    HostInfo {
        os,
        kernel: read("/proc/sys/kernel/osrelease"),
        hostname: read("/proc/sys/kernel/hostname"),
    }
}

fn plural(n: usize, word: &str) -> String {
    let many = match word {
        w if w.ends_with("ss") => format!("{w}es"),
        w if w.ends_with('y') && !w.ends_with("ey") => format!("{}ies", &w[..w.len() - 1]),
        w => format!("{w}s"),
    };
    format!("{n} {}", if n == 1 { word.to_string() } else { many })
}

pub fn snapshot(ctx: &Ctx) -> CoreResult<OverviewSnapshot> {
    let (env, dbs, ags, tools, gits, projs) = std::thread::scope(|s| {
        let env = s.spawn(|| environment::snapshot(ctx));
        let dbs = s.spawn(|| databases::snapshot(ctx));
        let ags = s.spawn(|| agents::snapshot(ctx));
        let tools = s.spawn(|| toolkit::snapshot(ctx));
        let gits = s.spawn(|| git::snapshot(ctx));
        let projs = s.spawn(|| projects::snapshot(ctx));
        (
            env.join(),
            dbs.join(),
            ags.join(),
            tools.join(),
            gits.join(),
            projs.join(),
        )
    });
    let panic = |_| CoreError::invalid("A status check stopped unexpectedly.");
    let (env, dbs, ags, tools, gits, projs) = (
        env.map_err(panic)?,
        dbs.map_err(panic)?,
        ags.map_err(panic)?,
        tools.map_err(panic)?,
        gits.map_err(panic)?,
        projs.map_err(panic)?,
    );

    let mut sections = Vec::new();
    let mut attention = Vec::new();

    match env {
        Ok(env) => {
            let c = &env.counts;
            let health = if !env.apt_available {
                Health::Unknown
            } else if c.updates > 0 {
                Health::Attention
            } else {
                Health::Ok
            };
            sections.push(SectionHealth {
                section: "environment",
                health,
                headline: format!("{} installed", c.installed),
                detail: format!("{} · {} missing", plural(c.updates, "update"), c.missing),
            });
            if c.updates > 0 {
                attention.push(AttentionItem {
                    section: "environment",
                    health: Health::Attention,
                    title: format!("{} available", plural(c.updates, "package update")),
                    detail: "Review and update from Environment.".into(),
                });
            }
        }
        Err(err) => sections.push(SectionHealth {
            section: "environment",
            health: Health::Error,
            headline: "Check failed".into(),
            detail: err.message,
        }),
    }
    match dbs {
        Ok(dbs) => {
            let installed: Vec<_> = dbs
                .servers
                .iter()
                .filter(|s| s.installed_version.is_some())
                .collect();
            let running = installed.iter().filter(|s| s.active == "active").count();
            let worst = installed
                .iter()
                .map(|s| s.health)
                .fold(Health::Ok, Health::worst);
            sections.push(SectionHealth {
                section: "databases",
                health: if installed.is_empty() {
                    Health::Missing
                } else {
                    worst
                },
                headline: format!("{running} of {} running", installed.len()),
                detail: plural(dbs.unmanaged.len(), "unmanaged process"),
            });
            for s in installed.iter().filter(|s| s.health == Health::Error) {
                attention.push(AttentionItem {
                    section: "databases",
                    health: Health::Error,
                    title: format!("{} has failed", s.server.name),
                    detail: "Inspect the service and restart it from Databases.".into(),
                });
            }
        }
        Err(err) => sections.push(SectionHealth {
            section: "databases",
            health: Health::Error,
            headline: "Check failed".into(),
            detail: err.message,
        }),
    }
    match gits {
        Ok(g) => {
            let worst = g
                .profiles
                .iter()
                .map(|p| p.auth_status.health)
                .fold(Health::Ok, Health::worst);
            let ready = g
                .profiles
                .iter()
                .filter(|p| p.auth_status.health == Health::Ok)
                .count();
            sections.push(SectionHealth {
                section: "git",
                health: if g.profiles.is_empty() {
                    Health::Missing
                } else {
                    worst
                },
                headline: plural(g.profiles.len(), "identity"),
                detail: format!("{ready} ready to authenticate"),
            });
            for p in g
                .profiles
                .iter()
                .filter(|p| p.auth_status.health != Health::Ok)
            {
                attention.push(AttentionItem {
                    section: "git",
                    health: p.auth_status.health.max(Health::Attention),
                    title: format!("{}: {}", p.name, p.auth_status.label),
                    detail: p.auth_status.detail.clone(),
                });
            }
        }
        Err(err) => sections.push(SectionHealth {
            section: "git",
            health: Health::Error,
            headline: "Check failed".into(),
            detail: err.message,
        }),
    }
    if let Ok(p) = projs {
        let git_count = p.projects.iter().filter(|x| x.is_git).count();
        let missing_root = p.roots.iter().filter(|r| !r.exists).count();
        sections.push(SectionHealth {
            section: "projects",
            health: if missing_root > 0 {
                Health::Attention
            } else {
                Health::Ok
            },
            headline: plural(p.projects.len(), "project"),
            detail: format!(
                "{git_count} Git repositories · {}",
                plural(p.roots.len(), "root")
            ),
        });
        for r in p.roots.iter().filter(|r| !r.exists) {
            attention.push(AttentionItem {
                section: "projects",
                health: Health::Attention,
                title: "Workspace root not found".into(),
                detail: r.path.clone(),
            });
        }
    }
    let installed_agents = ags.agents.iter().filter(|a| a.health == Health::Ok).count();
    for a in ags.agents.iter().filter(|a| a.health == Health::Attention) {
        attention.push(AttentionItem {
            section: "agents",
            health: Health::Attention,
            title: format!("{}: {}", a.agent.name, a.label),
            detail: format!(
                "`{}` is on PATH but did not report a version. Reinstall it from AI Agents.",
                a.agent.command
            ),
        });
    }
    sections.push(SectionHealth {
        section: "agents",
        health: if installed_agents == 0 {
            Health::Missing
        } else {
            Health::Ok
        },
        headline: format!("{installed_agents} of {} installed", ags.agents.len()),
        detail: plural(
            ags.agents
                .iter()
                .flat_map(|a| &a.integrations)
                .filter(|i| i.health == Health::Ok)
                .count(),
            "integration",
        ),
    });
    let ready_tools = tools
        .tools
        .iter()
        .filter(|t| t.health == Health::Ok)
        .count();
    sections.push(SectionHealth {
        section: "toolkit",
        health: if ready_tools == tools.tools.len() {
            Health::Ok
        } else {
            Health::Missing
        },
        headline: format!("{ready_tools} of {} ready", tools.tools.len()),
        detail: match tools.claude_mem.worker_port {
            Some(p) => format!("claude-mem worker healthy on port {p}"),
            None => "claude-mem worker not responding".into(),
        },
    });

    attention.sort_by_key(|a| std::cmp::Reverse(a.health));
    Ok(OverviewSnapshot {
        sections,
        attention,
        host: host_info(),
    })
}
