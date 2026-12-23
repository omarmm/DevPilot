use serde::Serialize;

use super::Ctx;
use crate::adapters::apt::{self, PackageState};
use crate::catalog;
use crate::domain::status::Health;
use crate::error::CoreResult;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupStatus {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub packages: Vec<PackageState>,
    pub health: Health,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub installed: usize,
    pub updates: usize,
    pub missing: usize,
    pub unavailable: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentSnapshot {
    pub apt_available: bool,
    pub groups: Vec<GroupStatus>,
    pub counts: Counts,
}

pub fn snapshot(ctx: &Ctx) -> CoreResult<EnvironmentSnapshot> {
    let apt_available =
        ctx.runner.which("dpkg-query").is_some() && ctx.runner.which("apt-cache").is_some();
    let states = if apt_available {
        apt::status(ctx.runner.as_ref(), &catalog::all_packages())?
    } else {
        vec![]
    };
    // Tools the user hid are neither listed nor counted.
    let hidden = super::stacks::hidden(ctx);
    let is_hidden = |id: &str| hidden.contains(&format!("group:{id}"));
    let visible_pkgs: Vec<&str> = catalog::PACKAGE_GROUPS
        .iter()
        .filter(|g| !is_hidden(g.id))
        .flat_map(|g| g.packages.iter().copied())
        .collect();
    let hidden_pkgs: Vec<&str> = catalog::PACKAGE_GROUPS
        .iter()
        .filter(|g| is_hidden(g.id))
        .flat_map(|g| g.packages.iter().copied())
        .filter(|p| !visible_pkgs.contains(p))
        .collect();
    let states: Vec<_> = states
        .into_iter()
        .filter(|s| !hidden_pkgs.contains(&s.name.as_str()))
        .collect();
    let mut counts = Counts::default();
    for s in &states {
        match s.health {
            Health::Ok => counts.installed += 1,
            Health::Attention => counts.updates += 1,
            Health::Missing => counts.missing += 1,
            _ => counts.unavailable += 1,
        }
    }
    let groups = catalog::PACKAGE_GROUPS
        .iter()
        .filter(|group| !is_hidden(group.id))
        .map(|group| {
            let packages: Vec<PackageState> = group
                .packages
                .iter()
                .filter_map(|p| states.iter().find(|s| s.name == *p).cloned())
                .collect();
            let health = packages
                .iter()
                .map(|p| p.health)
                .fold(Health::Ok, |acc, h| match h {
                    Health::Unknown => acc,
                    h => acc.worst(h),
                });
            GroupStatus {
                id: group.id,
                name: group.name,
                description: group.description,
                packages,
                health: if apt_available {
                    health
                } else {
                    Health::Unknown
                },
            }
        })
        .collect();
    Ok(EnvironmentSnapshot {
        apt_available,
        groups,
        counts,
    })
}

/// Install or upgrade catalogue packages as a background task holding the `apt` lock.
/// Only package names from the catalogue are accepted (the webview cannot name others).
pub fn install(ctx: &Ctx, packages: &[String], upgrade: bool) -> CoreResult<crate::tasks::TaskId> {
    let known = catalog::all_packages();
    let mut selected: Vec<String> = packages
        .iter()
        .filter(|p| known.contains(&p.as_str()))
        .cloned()
        .collect();
    selected.sort();
    selected.dedup();
    if selected.is_empty()
        || selected.len()
            != packages
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
    {
        return Err(crate::error::CoreError::invalid(
            "Choose one or more packages from the DevPilot catalogue.",
        ));
    }
    if ctx.runner.which("pkexec").is_none() {
        return Err(crate::error::CoreError::not_found(
            "pkexec is required for package installation.",
        )
        .with_hint("Install the policykit-1 package."));
    }
    let spec = apt::install_command(&selected, upgrade).env("DEBIAN_FRONTEND", "noninteractive");
    let title = format!(
        "{} {}",
        if upgrade { "Update" } else { "Install" },
        if selected.len() == 1 {
            selected[0].clone()
        } else {
            format!("{} packages", selected.len())
        }
    );
    let runner = ctx.runner.clone();
    ctx.tasks
        .spawn(title, "apt", Some("apt".into()), move |task| {
            task.progress(None, "Waiting for administrator authorization…");
            task.line(&format!("$ {}", spec.display()));
            let mut started = false;
            let output = runner.stream(&spec, task.cancel_token(), &mut |_, line| {
                if !started {
                    task.progress(None, "Running APT…");
                    started = true;
                }
                task.line(line);
            })?;
            match output.code {
                Some(0) => Ok(serde_json::json!({ "packages": selected })),
                Some(126) | Some(127) => Err(crate::error::CoreError::new(
                    crate::error::ErrorCode::PermissionDenied,
                    "Administrator authorization was cancelled or denied.",
                )),
                _ => Err(output
                    .check("APT")
                    .unwrap_err()
                    .with_hint("Check the log for the failing package, then retry.")),
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use crate::process::{FakeRunner, Output};
    use crate::tasks::{NullSink, TaskManager, TaskStatus};
    use std::sync::Arc;

    #[test]
    fn snapshot_json_has_a_single_packages_array_of_states() {
        let runner = FakeRunner::new()
            .with_programs(&["dpkg-query", "apt-cache"])
            .on(
                &["dpkg-query"],
                Ok(Output::ok("git\tinstall ok installed\t1\n")),
            )
            .on(&["apt-cache"], Ok(Output::ok("git:\n  Candidate: 1\n")));
        let json = serde_json::to_string(&snapshot(&ctx(runner)).unwrap()).unwrap();
        assert_eq!(
            json.matches("\"packages\":").count(),
            catalog::PACKAGE_GROUPS.len(),
            "no duplicate keys per group"
        );
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["groups"][0]["packages"][0]["name"], "git");
    }

    fn ctx(runner: FakeRunner) -> Ctx {
        Ctx {
            runner: Arc::new(runner),
            paths: AppPaths::new("/home/u"),
            tasks: TaskManager::new(Arc::new(NullSink)),
        }
    }

    #[test]
    fn installs_catalogue_packages_non_interactively_as_a_task() {
        let fake = Arc::new(FakeRunner::new().with_programs(&["pkexec"]).on(
            &["pkexec", "apt-get", "install"],
            Ok(Output::ok("Setting up jq (1.7) ...\n")),
        ));
        let c = Ctx {
            runner: fake.clone(),
            paths: AppPaths::new("/home/u"),
            tasks: TaskManager::new(Arc::new(NullSink)),
        };
        let id = install(&c, &["jq".into(), "git".into()], false).unwrap();
        let done = c.tasks.wait(id).unwrap();
        assert_eq!(done.status, TaskStatus::Succeeded);
        assert!(done.log.iter().any(|l| l.contains("Setting up jq")));
        let call = &fake.calls()[0];
        assert_eq!(
            call.argv(),
            vec!["pkexec", "apt-get", "install", "-y", "git", "jq"]
        );
        assert!(
            call.env
                .contains(&("DEBIAN_FRONTEND".into(), "noninteractive".into()))
        );
    }

    #[test]
    fn rejects_packages_outside_the_catalogue() {
        let c = ctx(FakeRunner::new().with_programs(&["pkexec"]));
        assert!(install(&c, &["jq".into(), "evil; rm -rf /".into()], false).is_err());
        assert!(install(&c, &[], false).is_err());
    }

    #[test]
    fn denied_authorization_is_reported_clearly() {
        let c = ctx(FakeRunner::new()
            .with_programs(&["pkexec"])
            .on(&["pkexec"], Ok(Output::fail(126, "Not authorized"))));
        let id = install(&c, &["jq".into()], false).unwrap();
        let done = c.tasks.wait(id).unwrap();
        assert_eq!(done.status, TaskStatus::Failed);
        assert_eq!(
            done.error.unwrap().code,
            crate::error::ErrorCode::PermissionDenied
        );
    }
}
