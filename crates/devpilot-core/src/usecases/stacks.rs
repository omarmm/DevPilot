//! Stacks: detect what projects need, show what is missing, install it on request.
//! Nothing is installed or removed without an explicit action.

use std::collections::BTreeSet;
use std::fs;
use std::net::TcpListener;
use std::path::Path;

use serde::Serialize;

use super::{Ctx, actions, projects};
use crate::adapters::apt;
use crate::catalog;
use crate::config::Config;
use crate::domain::stack::{self, Component, Install, ProjectFacts};
use crate::error::{CoreError, CoreResult};
use crate::process::CommandSpec;
use crate::tasks::TaskId;

const MAX_FILE: u64 = 1024 * 1024;
const CATALOG_FILE: &str = ".config/devpilot/stacks.json";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectNeed {
    pub name: String,
    pub path: String,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentStatus {
    pub id: String,
    pub name: String,
    pub description: String,
    /// `installed`, `running`, `stopped` (container) or `missing`.
    pub state: &'static str,
    pub method: &'static str,
    /// Exactly what will run when the user confirms, or the manual link.
    pub preview: String,
    pub port: Option<u16>,
    pub note: Option<String>,
    pub warning: Option<String>,
    pub projects: Vec<ProjectNeed>,
    pub hidden: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultTool {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
    pub hidden: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StacksSnapshot {
    pub components: Vec<ComponentStatus>,
    pub defaults: Vec<DefaultTool>,
    pub catalog_path: String,
    pub catalog_errors: Vec<String>,
    pub projects_scanned: usize,
    pub docker_ready: bool,
}

fn user_catalog(ctx: &Ctx) -> Option<String> {
    let path = ctx.paths.home().join(CATALOG_FILE);
    let meta = fs::metadata(&path).ok()?;
    (meta.is_file() && meta.len() <= 256 * 1024)
        .then(|| fs::read_to_string(path).ok())
        .flatten()
}

fn read_small(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    (meta.is_file() && meta.len() <= MAX_FILE)
        .then(|| fs::read_to_string(path).ok())
        .flatten()
}

fn facts_of(dir: &Path, wanted_files: &BTreeSet<String>) -> ProjectFacts {
    let mut facts = ProjectFacts::default();
    if let Some(t) = read_small(&dir.join("package.json")) {
        facts.npm.extend(stack::parse_package_json(&t));
    }
    if let Some(t) = read_small(&dir.join("composer.json")) {
        facts.composer.extend(stack::parse_composer_json(&t));
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !entry.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let lower = name.to_lowercase();
            if (lower.starts_with("requirements") && lower.ends_with(".txt"))
                || lower == "pyproject.toml"
            {
                if let Some(t) = read_small(&entry.path()) {
                    facts.python.extend(stack::parse_python(&t));
                }
            }
            let compose = lower.starts_with("docker-compose") || lower.starts_with("compose.");
            if lower.starts_with(".env") || compose {
                if let Some(t) = read_small(&entry.path()) {
                    facts.text.push_str(&t.to_lowercase());
                    facts.text.push('\n');
                }
            }
        }
    }
    for f in wanted_files {
        if dir.join(f).exists() {
            facts.files.insert(f.clone());
        }
    }
    facts
}

pub fn hidden(ctx: &Ctx) -> BTreeSet<String> {
    Config::load(&ctx.paths)
        .ok()
        .and_then(|c| c.ui().get("hiddenTools").cloned())
        .and_then(|v| serde_json::from_value::<Vec<String>>(v).ok())
        .unwrap_or_default()
        .into_iter()
        .collect()
}

pub fn set_hidden(ctx: &Ctx, id: &str, hide: bool) -> CoreResult<()> {
    let known = id
        .strip_prefix("group:")
        .is_some_and(|g| catalog::PACKAGE_GROUPS.iter().any(|x| x.id == g))
        || id
            .strip_prefix("db:")
            .is_some_and(|d| catalog::DATABASE_SERVERS.iter().any(|x| x.id == d))
        || id.strip_prefix("stack:").is_some_and(|s| {
            stack::merge(user_catalog(ctx).as_deref())
                .components
                .iter()
                .any(|c| c.id == s)
        });
    if !known {
        return Err(CoreError::invalid("Unknown tool."));
    }
    let mut set = hidden(ctx);
    if hide {
        set.insert(id.to_string());
    } else {
        set.remove(id);
    }
    let mut cfg = Config::load(&ctx.paths)?;
    cfg.set_ui(serde_json::json!({ "hiddenTools": set.into_iter().collect::<Vec<_>>() }))?;
    cfg.save()
}

fn container_name(id: &str) -> String {
    format!("devpilot-{id}")
}

fn free_port(wanted: u16) -> Option<u16> {
    (wanted..=wanted.saturating_add(20)).find(|p| TcpListener::bind(("127.0.0.1", *p)).is_ok())
}

fn docker_args(c: &Component, host_port: u16) -> Option<Vec<String>> {
    let Install::Docker {
        image,
        port,
        volume,
        env,
    } = &c.install
    else {
        return None;
    };
    let name = container_name(&c.id);
    let mut args: Vec<String> = [
        "run",
        "-d",
        "--name",
        &name,
        "--restart",
        "unless-stopped",
        "-p",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    args.push(format!("127.0.0.1:{host_port}:{port}"));
    if let Some(v) = volume {
        args.push("-v".into());
        args.push(format!("{name}-data:{v}"));
    }
    for (k, v) in env {
        args.push("-e".into());
        args.push(format!("{k}={v}"));
    }
    args.push(image.clone());
    Some(args)
}

/// Container state for `devpilot-<id>`: `running`, `stopped` or none.
fn container_state(ctx: &Ctx, id: &str) -> Option<&'static str> {
    ctx.runner.which("docker")?;
    let out = ctx
        .runner
        .run(
            &CommandSpec::new("docker")
                .args([
                    "ps",
                    "-a",
                    "--filter",
                    &format!("name=^{}$", container_name(id)),
                    "--format",
                    "{{.State}}",
                ])
                .timeout_secs(8),
        )
        .ok()?;
    let state = out.stdout.lines().next()?.trim().to_string();
    match state.as_str() {
        "" => None,
        "running" => Some("running"),
        _ => Some("stopped"),
    }
}

pub fn snapshot(ctx: &Ctx) -> CoreResult<StacksSnapshot> {
    let merged = stack::merge(user_catalog(ctx).as_deref());
    let hidden_set = hidden(ctx);
    let wanted_files: BTreeSet<String> = merged
        .components
        .iter()
        .flat_map(|c| c.detect.files.iter().cloned())
        .collect();
    let mut needs: Vec<Vec<ProjectNeed>> = vec![Vec::new(); merged.components.len()];
    let snap = projects::snapshot(ctx)?;
    let mut scanned = BTreeSet::new();
    for project in &snap.projects {
        if !scanned.insert(project.path.clone()) {
            continue;
        }
        let facts = facts_of(Path::new(&project.path), &wanted_files);
        for (i, c) in merged.components.iter().enumerate() {
            let reasons = stack::reasons(c, &facts);
            if !reasons.is_empty() {
                needs[i].push(ProjectNeed {
                    name: project.name.clone(),
                    path: project.path.clone(),
                    reasons,
                });
            }
        }
    }
    let packages: Vec<&str> = merged
        .components
        .iter()
        .flat_map(|c| c.installed_if.packages.iter().map(String::as_str))
        .collect();
    let installed_pkgs: BTreeSet<String> =
        if packages.is_empty() || ctx.runner.which("dpkg-query").is_none() {
            BTreeSet::new()
        } else {
            apt::status(ctx.runner.as_ref(), &packages)
                .map(|s| {
                    s.into_iter()
                        .filter(|p| p.installed.is_some())
                        .map(|p| p.name)
                        .collect()
                })
                .unwrap_or_default()
        };
    let docker_ready = ctx.runner.which("docker").is_some();
    let components = merged
        .components
        .iter()
        .zip(needs)
        .map(|(c, projects)| {
            let container = c
                .installed_if
                .container
                .then(|| container_state(ctx, &c.id))
                .flatten();
            let present = c
                .installed_if
                .commands
                .iter()
                .any(|cmd| ctx.runner.which(cmd).is_some())
                || c.installed_if
                    .packages
                    .iter()
                    .any(|p| installed_pkgs.contains(p));
            let state = match (container, present) {
                (Some(s), _) => s,
                (None, true) => "installed",
                _ => "missing",
            };
            let (method, preview, port, warning) = match &c.install {
                Install::Apt { packages } => (
                    "apt",
                    format!("pkexec apt-get install -y {}", packages.join(" ")),
                    None,
                    None,
                ),
                Install::Docker { port, .. } => {
                    let host = free_port(*port);
                    let preview = host
                        .and_then(|h| docker_args(c, h))
                        .map(|a| format!("docker {}", a.join(" ")))
                        .unwrap_or_default();
                    let warning = match host {
                        None => Some(format!(
                            "Ports {port}-{} are all in use.",
                            port.saturating_add(20)
                        )),
                        Some(h) if h != *port => Some(format!(
                            "Port {port} is in use, so it will listen on {h} instead."
                        )),
                        _ if !docker_ready => Some(
                            "Docker is not installed. Install the Docker component first.".into(),
                        ),
                        _ => None,
                    };
                    ("docker", preview, host, warning)
                }
                Install::Manual { url } => ("manual", url.clone(), None, None),
            };
            ComponentStatus {
                id: c.id.clone(),
                name: c.name.clone(),
                description: c.description.clone(),
                state,
                method,
                preview,
                port,
                note: c.note.clone(),
                warning,
                projects,
                hidden: hidden_set.contains(&format!("stack:{}", c.id)),
            }
        })
        .collect();
    let defaults = catalog::PACKAGE_GROUPS
        .iter()
        .map(|g| DefaultTool {
            id: format!("group:{}", g.id),
            name: g.name.to_string(),
            kind: "Packages",
            hidden: hidden_set.contains(&format!("group:{}", g.id)),
        })
        .chain(catalog::DATABASE_SERVERS.iter().map(|d| DefaultTool {
            id: format!("db:{}", d.id),
            name: d.name.to_string(),
            kind: "Database server",
            hidden: hidden_set.contains(&format!("db:{}", d.id)),
        }))
        .collect();
    Ok(StacksSnapshot {
        components,
        defaults,
        catalog_path: ctx
            .paths
            .home()
            .join(CATALOG_FILE)
            .to_string_lossy()
            .into_owned(),
        catalog_errors: merged.errors,
        projects_scanned: scanned.len(),
        docker_ready,
    })
}

fn find(ctx: &Ctx, id: &str) -> CoreResult<Component> {
    stack::merge(user_catalog(ctx).as_deref())
        .components
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| CoreError::not_found("Unknown stack component."))
}

pub fn install(ctx: &Ctx, id: &str) -> CoreResult<TaskId> {
    let c = find(ctx, id)?;
    match &c.install {
        Install::Apt { packages } => {
            actions::require(ctx, "pkexec", "Install the policykit-1 package.")?;
            let spec =
                apt::install_command(packages, false).env("DEBIAN_FRONTEND", "noninteractive");
            actions::command_task(ctx, format!("Install {}", c.name), "apt", spec, "APT")
        }
        Install::Docker { port, .. } => {
            actions::require(
                ctx,
                "docker",
                "Install the Docker component first, then log in again so your user can use it.",
            )?;
            if container_state(ctx, &c.id).is_some() {
                return Err(CoreError::conflict(
                    "A DevPilot container for this component already exists. Start it instead.",
                ));
            }
            let host = free_port(*port).ok_or_else(|| {
                CoreError::conflict("No free port was found near the default one.")
            })?;
            let args = docker_args(&c, host)
                .ok_or_else(|| CoreError::invalid("Not a Docker component."))?;
            let spec = CommandSpec::new("docker").args(args).timeout_secs(900);
            actions::command_task(
                ctx,
                format!("Run {} in Docker", c.name),
                "stack",
                spec,
                "Docker",
            )
        }
        Install::Manual { .. } => Err(CoreError::invalid(
            "This component is installed manually. Open its link instead.",
        )),
    }
}

#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContainerAction {
    Start,
    Stop,
    /// Removes the container; its data volume is kept.
    Remove,
}

pub fn container(ctx: &Ctx, id: &str, action: ContainerAction) -> CoreResult<TaskId> {
    let c = find(ctx, id)?;
    actions::require(ctx, "docker", "Docker is not installed.")?;
    if container_state(ctx, &c.id).is_none() {
        return Err(CoreError::not_found(
            "There is no DevPilot container for this component.",
        ));
    }
    let name = container_name(&c.id);
    let (verb, args): (&str, Vec<&str>) = match action {
        ContainerAction::Start => ("Start", vec!["start", &name]),
        ContainerAction::Stop => ("Stop", vec!["stop", &name]),
        ContainerAction::Remove => ("Remove", vec!["rm", "-f", &name]),
    };
    let spec = CommandSpec::new("docker").args(args).timeout_secs(60);
    actions::command_task(ctx, format!("{verb} {}", c.name), "stack", spec, "Docker")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use crate::process::{FakeRunner, Output};
    use crate::tasks::{NullSink, TaskManager, TaskStatus};
    use std::sync::Arc;

    fn ctx(home: &Path, fake: FakeRunner) -> (Ctx, Arc<FakeRunner>) {
        let fake = Arc::new(fake);
        (
            Ctx {
                runner: fake.clone(),
                paths: AppPaths::new(home),
                tasks: TaskManager::new(Arc::new(NullSink)),
            },
            fake,
        )
    }

    fn project(home: &Path) {
        let dir = home.join("Projects/shop");
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::write(
            dir.join("package.json"),
            r#"{"dependencies":{"mongoose":"8","redis":"4"}}"#,
        )
        .unwrap();
        fs::write(
            dir.join(".env"),
            "MONGO_URL=mongodb://user:secret@localhost/app\n",
        )
        .unwrap();
    }

    #[test]
    fn scan_reports_needs_without_leaking_values() {
        let home = tempfile::tempdir().unwrap();
        let h = fs::canonicalize(home.path()).unwrap();
        project(&h);
        let (c, _) = ctx(&h, FakeRunner::new().with_programs(&["node"]));
        let snap = snapshot(&c).unwrap();
        let mongo = snap.components.iter().find(|x| x.id == "mongodb").unwrap();
        assert_eq!(mongo.state, "missing");
        assert_eq!(mongo.projects.len(), 1);
        assert!(mongo.projects[0].reasons.len() >= 2);
        let json = serde_json::to_string(&snap).unwrap();
        assert!(!json.contains("secret"));
        assert!(
            snap.components
                .iter()
                .find(|x| x.id == "node")
                .unwrap()
                .state
                == "installed"
        );
        assert!(
            snap.components
                .iter()
                .find(|x| x.id == "php")
                .unwrap()
                .projects
                .is_empty()
        );
        assert!(
            mongo
                .preview
                .starts_with("docker run -d --name devpilot-mongodb")
        );
        assert!(mongo.preview.contains("127.0.0.1:"));
        assert!(
            mongo
                .warning
                .as_deref()
                .is_some_and(|w| w.contains("Docker is not installed"))
        );
    }

    #[test]
    fn a_database_client_does_not_count_as_the_server() {
        // Only `psql` (the client) is on PATH: the Databases page says "not installed",
        // so Stacks must agree.
        let home = tempfile::tempdir().unwrap();
        let h = fs::canonicalize(home.path()).unwrap();
        let (c, _) = ctx(
            &h,
            FakeRunner::new().with_programs(&["psql", "mysql", "redis-cli"]),
        );
        let snap = snapshot(&c).unwrap();
        for id in ["postgresql", "mysql", "redis"] {
            let component = snap.components.iter().find(|x| x.id == id).unwrap();
            assert_eq!(component.state, "missing", "{id}");
        }
    }

    #[test]
    fn docker_install_runs_the_previewed_command() {
        let home = tempfile::tempdir().unwrap();
        let h = fs::canonicalize(home.path()).unwrap();
        let (c, fake) = ctx(
            &h,
            FakeRunner::new()
                .with_programs(&["docker"])
                .on(&["docker", "ps"], Ok(Output::ok("")))
                .on(&["docker", "run"], Ok(Output::ok("abc123\n"))),
        );
        let id = install(&c, "mongodb").unwrap();
        assert_eq!(c.tasks.wait(id).unwrap().status, TaskStatus::Succeeded);
        let run = fake
            .calls()
            .into_iter()
            .find(|call| call.argv().get(1).is_some_and(|a| a == "run"))
            .unwrap();
        let argv = run.argv();
        assert!(
            argv.contains(&"devpilot-mongodb".to_string()) && argv.contains(&"mongo:7".to_string())
        );
        assert!(argv.iter().any(|a| a.starts_with("127.0.0.1:")));
        assert!(argv.contains(&"devpilot-mongodb-data:/data/db".to_string()));
        assert!(install(&c, "nope").is_err());
    }

    #[test]
    fn hiding_defaults_is_stored_and_validated() {
        let home = tempfile::tempdir().unwrap();
        let h = fs::canonicalize(home.path()).unwrap();
        let (c, _) = ctx(&h, FakeRunner::new());
        set_hidden(&c, "group:php", true).unwrap();
        set_hidden(&c, "db:mysql", true).unwrap();
        assert!(hidden(&c).contains("group:php"));
        set_hidden(&c, "group:php", false).unwrap();
        assert!(!hidden(&c).contains("group:php") && hidden(&c).contains("db:mysql"));
        assert!(set_hidden(&c, "group:nothing", true).is_err());
    }
}
