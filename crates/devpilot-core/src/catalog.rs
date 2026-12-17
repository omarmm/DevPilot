//! Declarative catalogues of everything DevPilot manages (TARGET_ARCHITECTURE §6).
//!
//! Screens render these generically. Adding a tool means adding an entry here,
//! not editing UI code. Shell pipelines appear only as vendor installer constants
//! (ADR-0004): they are shown verbatim before the user confirms and are never
//! interpolated with user input.

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageGroup {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub packages: &'static [&'static str],
}

pub const PACKAGE_GROUPS: &[PackageGroup] = &[
    PackageGroup {
        id: "essentials",
        name: "Essentials",
        description: "Version control, downloads, compilers and archive tools.",
        packages: &[
            "git",
            "curl",
            "wget",
            "build-essential",
            "ca-certificates",
            "gnupg",
            "unzip",
        ],
    },
    PackageGroup {
        id: "php",
        name: "PHP / Laravel",
        description: "PHP runtime, common extensions and Composer.",
        packages: &[
            // php-cli is the installable runtime package; the generic "php"
            // metapackage is not installed on every Debian/Ubuntu system.
            "php-cli",
            "php-common",
            "php-mysql",
            "php-xml",
            "php-curl",
            "php-mbstring",
            "php-zip",
            "composer",
        ],
    },
    PackageGroup {
        id: "python",
        name: "Python / FastAPI / AI",
        description: "Python 3 with pip, venv, headers and pipx.",
        packages: &[
            "python3",
            "python3-pip",
            "python3-venv",
            "python3-dev",
            "pipx",
        ],
    },
    PackageGroup {
        id: "node",
        name: "Node.js",
        description: "Distribution Node.js and npm.",
        packages: &["nodejs", "npm"],
    },
    PackageGroup {
        id: "db-clients",
        name: "Database clients",
        description: "Command-line clients for MySQL, SQLite and PostgreSQL.",
        packages: &[
            // Ubuntu installs the default client through this metapackage.
            "default-mysql-client",
            "sqlite3",
            "postgresql-client",
        ],
    },
    PackageGroup {
        id: "docker",
        name: "Docker",
        description: "Docker Engine and the Compose v2 plugin.",
        packages: &["docker.io", "docker-compose-v2"],
    },
    PackageGroup {
        id: "utilities",
        name: "Utilities",
        description: "Process viewer, tree, jq and the OpenSSH client.",
        packages: &["htop", "tree", "jq", "openssh-client"],
    },
];

pub fn all_packages() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = PACKAGE_GROUPS
        .iter()
        .flat_map(|g| g.packages.iter().copied())
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DbEngine {
    Mysql,
    Mariadb,
    Postgresql,
    Redis,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseServer {
    pub id: &'static str,
    pub name: &'static str,
    pub engine: DbEngine,
    pub package: &'static str,
    pub service: &'static str,
    pub port: u16,
    pub conflicts: &'static [&'static str],
    /// Client executables usable for access administration, in preference order.
    pub clients: &'static [&'static str],
}

pub const DATABASE_SERVERS: &[DatabaseServer] = &[
    DatabaseServer {
        id: "mysql",
        name: "MySQL Server",
        engine: DbEngine::Mysql,
        package: "mysql-server",
        service: "mysql",
        port: 3306,
        conflicts: &["mariadb"],
        clients: &["mysql"],
    },
    DatabaseServer {
        id: "mariadb",
        name: "MariaDB Server",
        engine: DbEngine::Mariadb,
        package: "mariadb-server",
        service: "mariadb",
        port: 3306,
        conflicts: &["mysql"],
        clients: &["mariadb", "mysql"],
    },
    DatabaseServer {
        id: "postgresql",
        name: "PostgreSQL Server",
        engine: DbEngine::Postgresql,
        package: "postgresql",
        service: "postgresql",
        port: 5432,
        conflicts: &[],
        clients: &["psql"],
    },
    DatabaseServer {
        id: "redis",
        name: "Redis Server",
        engine: DbEngine::Redis,
        package: "redis-server",
        service: "redis-server",
        port: 6379,
        conflicts: &[],
        clients: &["redis-cli"],
    },
];

pub fn database(id: &str) -> Option<&'static DatabaseServer> {
    DATABASE_SERVERS.iter().find(|s| s.id == id)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    pub id: &'static str,
    pub name: &'static str,
    pub vendor: &'static str,
    pub command: &'static str,
    /// Vendor-published installer pipeline, shown verbatim before running.
    pub install_command: &'static str,
    pub docs: &'static str,
    pub note: Option<&'static str>,
}

pub const AGENTS: &[Agent] = &[
    Agent {
        id: "claude",
        name: "Claude Code",
        vendor: "Anthropic",
        command: "claude",
        install_command: "curl -fsSL https://claude.ai/install.sh | bash",
        docs: "https://code.claude.com/docs/en/getting-started",
        note: None,
    },
    Agent {
        id: "opencode",
        name: "OpenCode",
        vendor: "SST",
        command: "opencode",
        install_command: "curl -fsSL https://opencode.ai/v2/install | bash",
        docs: "https://opencode.ai/docs/",
        note: None,
    },
    Agent {
        id: "codex",
        name: "Codex CLI",
        vendor: "OpenAI",
        command: "codex",
        install_command: "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
        docs: "https://learn.chatgpt.com/docs/cli",
        note: None,
    },
    Agent {
        id: "copilot",
        name: "GitHub Copilot CLI",
        vendor: "GitHub",
        command: "copilot",
        install_command: "curl -fsSL https://gh.io/copilot-install | bash",
        docs: "https://docs.github.com/en/copilot/how-tos/copilot-cli/set-up-copilot-cli/install-copilot-cli",
        note: Some("Requires an eligible Copilot subscription."),
    },
];

pub fn agent(id: &str) -> Option<&'static Agent> {
    AGENTS.iter().find(|a| a.id == id)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum InstallSpec {
    /// Vendor shell pipeline (requires curl), run as the current user.
    VendorScript {
        command: &'static str,
        requires: &'static str,
    },
    /// argv install / upgrade commands run as the current user.
    Argv {
        install: &'static [&'static str],
        upgrade: &'static [&'static str],
        requires: &'static str,
    },
    /// Interactive installer that needs a visible terminal.
    Interactive {
        argv: &'static [&'static str],
        requires: &'static str,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tool {
    pub id: &'static str,
    pub name: &'static str,
    pub purpose: &'static str,
    pub command: &'static str,
    pub install: InstallSpec,
    pub docs: &'static str,
}

pub const TOOLS: &[Tool] = &[
    Tool {
        id: "rtk",
        name: "RTK",
        purpose: "Compresses command output for coding agents and reports token savings.",
        command: "rtk",
        install: InstallSpec::VendorScript {
            command: "curl -fsSL https://raw.githubusercontent.com/rtk-ai/rtk/refs/heads/master/install.sh | sh",
            requires: "curl",
        },
        docs: "https://github.com/rtk-ai/rtk",
    },
    Tool {
        id: "serena",
        name: "Serena",
        purpose: "Semantic code navigation and project context over MCP.",
        command: "serena",
        install: InstallSpec::Argv {
            install: &["uv", "tool", "install", "-p", "3.13", "serena-agent"],
            upgrade: &["uv", "tool", "upgrade", "serena-agent"],
            requires: "uv",
        },
        docs: "https://github.com/oraios/serena",
    },
    Tool {
        id: "ccusage",
        name: "ccusage",
        purpose: "Local token and cost analytics for coding agents.",
        command: "ccusage",
        install: InstallSpec::Argv {
            install: &["npm", "install", "-g", "ccusage"],
            upgrade: &["npm", "update", "-g", "ccusage"],
            requires: "npm",
        },
        docs: "https://github.com/ryoppippi/ccusage",
    },
    Tool {
        id: "claude-mem",
        name: "claude-mem",
        purpose: "Persistent cross-session memory for coding agents (local by default).",
        command: "claude-mem",
        install: InstallSpec::Interactive {
            argv: &["npx", "--yes", "claude-mem", "install"],
            requires: "npx",
        },
        docs: "https://github.com/thedotmack/claude-mem",
    },
];

pub fn tool(id: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_and_packages_are_unique() {
        for ids in [
            PACKAGE_GROUPS.iter().map(|g| g.id).collect::<Vec<_>>(),
            DATABASE_SERVERS.iter().map(|s| s.id).collect(),
            DATABASE_SERVERS.iter().map(|s| s.package).collect(),
            AGENTS.iter().map(|a| a.id).collect(),
            AGENTS.iter().map(|a| a.command).collect(),
            TOOLS.iter().map(|t| t.id).collect(),
        ] {
            let set: HashSet<_> = ids.iter().collect();
            assert_eq!(set.len(), ids.len(), "duplicate in {ids:?}");
        }
    }

    #[test]
    fn database_conflicts_are_symmetric_and_resolvable() {
        for server in DATABASE_SERVERS {
            for other in server.conflicts {
                let other = database(other).expect("conflict refers to a known server");
                assert!(other.conflicts.contains(&server.id));
                assert_eq!(other.port, server.port);
            }
        }
    }

    #[test]
    fn agent_installers_use_https_vendor_urls_without_sudo() {
        for agent in AGENTS {
            assert!(
                agent.install_command.starts_with("curl -fsSL https://"),
                "{}",
                agent.id
            );
            assert!(!agent.install_command.contains("sudo"));
            assert!(agent.docs.starts_with("https://"));
        }
    }

    #[test]
    fn environment_catalogue_uses_installable_runtime_and_client_packages() {
        let php = PACKAGE_GROUPS.iter().find(|g| g.id == "php").unwrap();
        assert!(php.packages.contains(&"php-cli"));
        assert!(!php.packages.contains(&"php"));
        let clients = PACKAGE_GROUPS
            .iter()
            .find(|g| g.id == "db-clients")
            .unwrap();
        assert!(clients.packages.contains(&"default-mysql-client"));
        assert!(!clients.packages.contains(&"mysql-client"));
    }

    #[test]
    fn package_catalogue_has_expected_unique_entries() {
        assert_eq!(all_packages().len(), 31);
    }
}
