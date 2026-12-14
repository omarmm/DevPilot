use serde::Serialize;

use super::Ctx;
use crate::adapters::{apt, systemd};
use crate::catalog::{self, DatabaseServer};
use crate::domain::processes::{self, UnmanagedProcess};
use crate::domain::status::Health;
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::process::CommandSpec;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    #[serde(flatten)]
    pub server: DatabaseServer,
    pub installed_version: Option<String>,
    pub candidate_version: Option<String>,
    pub unit_loaded: bool,
    pub active: String,
    pub enabled: String,
    pub health: Health,
    pub label: String,
    /// Why install/start would be refused right now, if anything.
    pub blockers: Vec<String>,
    pub can_configure_access: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseSnapshot {
    pub systemd_available: bool,
    pub servers: Vec<ServerStatus>,
    pub unmanaged: Vec<UnmanagedProcess>,
}

pub fn snapshot(ctx: &Ctx) -> CoreResult<DatabaseSnapshot> {
    let runner = ctx.runner.as_ref();
    let packages: Vec<&str> = catalog::DATABASE_SERVERS
        .iter()
        .map(|s| s.package)
        .collect();
    let units: Vec<&str> = catalog::DATABASE_SERVERS
        .iter()
        .map(|s| s.service)
        .collect();
    let (pkgs, units_state, ps) = std::thread::scope(|scope| {
        let a = scope.spawn(|| apt::status(runner, &packages));
        let b = scope.spawn(|| systemd::status(runner, &units));
        let c = scope.spawn(|| {
            runner.run(
                &CommandSpec::new("ps")
                    .args(["-eo", "pid=,args="])
                    .c_locale()
                    .timeout_secs(8),
            )
        });
        (
            a.join().expect("apt"),
            b.join().expect("systemd"),
            c.join().expect("ps"),
        )
    });
    // A failed APT probe is an error, not an empty catalogue: defaulting it
    // would report every server as "Not installed" and hide the real failure.
    // Propagating keeps the existing CoreResult contract (Overview already
    // renders this as a failed check); the frontend shows the error state.
    let pkgs = pkgs?;
    let units_state = units_state?;
    // Propagate ps probe failures (missing binary, timeout, ...) instead of
    // reporting an empty unmanaged list. A non-zero exit that still produced
    // parseable processes keeps its partial results; a non-zero exit with no
    // output at all is a genuine failure, not "no unmanaged processes".
    let ps_output = ps?;
    let all_unmanaged = processes::parse_ps(&ps_output.stdout);
    if !ps_output.success() && all_unmanaged.is_empty() {
        let code = ps_output
            .code
            .map_or_else(|| "signal".to_string(), |c| c.to_string());
        return Err(
            CoreError::new(ErrorCode::ExternalTool, format!("ps failed (exit {code})."))
                .with_detail(ps_output.combined()),
        );
    }

    let mut servers: Vec<ServerStatus> = catalog::DATABASE_SERVERS
        .iter()
        .map(|server| {
            let pkg = pkgs.iter().find(|p| p.name == server.package);
            let installed_version = pkg.and_then(|p| p.installed.clone());
            let unit = units_state.as_ref().and_then(|m| m.get(server.service));
            let (unit_loaded, active, enabled) = match (unit, &installed_version) {
                (Some(u), Some(_)) if u.loaded => (true, u.active.clone(), u.enabled.clone()),
                (_, Some(_)) => (false, "unit not found".into(), "—".into()),
                _ => (false, "not installed".into(), "—".into()),
            };
            let (health, label) = match (&installed_version, active.as_str()) {
                (None, _) => (Health::Missing, "Not installed".to_string()),
                (Some(_), "active") => (Health::Ok, "Running".to_string()),
                (Some(_), "failed") => (Health::Error, "Failed".to_string()),
                (Some(_), "unit not found") => (Health::Attention, "No systemd unit".to_string()),
                (Some(_), _) => (Health::Attention, "Stopped".to_string()),
            };
            ServerStatus {
                server: server.clone(),
                candidate_version: pkg.and_then(|p| p.candidate.clone()),
                installed_version,
                unit_loaded,
                active,
                enabled,
                health,
                label,
                blockers: vec![],
                can_configure_access: false,
            }
        })
        .collect();

    let managed_ports: Vec<u16> = servers
        .iter()
        .filter(|s| s.active == "active")
        .map(|s| s.server.port)
        .collect();
    let unmanaged: Vec<UnmanagedProcess> = all_unmanaged
        .into_iter()
        .filter(|p| !managed_ports.contains(&p.port))
        .collect();
    let snapshot_copy = servers.clone();
    for status in &mut servers {
        for conflict in status.server.conflicts {
            if let Some(other) = snapshot_copy
                .iter()
                .find(|s| s.server.id == *conflict && s.installed_version.is_some())
            {
                status.blockers.push(format!(
                    "{} is installed and uses the same default port.",
                    other.server.name
                ));
            }
        }
        if let Some(p) = unmanaged.iter().find(|p| p.port == status.server.port) {
            status.blockers.push(format!(
                "An unmanaged {} (PID {}) is using port {}.",
                p.name, p.pid, p.port
            ));
        }
        status.can_configure_access = status.active == "active"
            && status
                .server
                .clients
                .iter()
                .any(|c| ctx.runner.which(c).is_some())
            && ctx.runner.which("pkexec").is_some();
    }
    Ok(DatabaseSnapshot {
        systemd_available: units_state.is_some(),
        servers,
        unmanaged,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{CoreError, ErrorCode};
    use crate::paths::AppPaths;
    use crate::process::{FakeRunner, Output};
    use crate::tasks::{NullSink, TaskManager};
    use std::sync::Arc;

    #[test]
    fn reports_running_conflicts_and_unmanaged_processes() {
        let dpkg =
            "mysql-server\tinstall ok installed\t8.0.40\nredis-server\tinstall ok installed\t7.0\n";
        let policy = "mysql-server:\n  Candidate: 8.0.40\nmariadb-server:\n  Candidate: 10.11\npostgresql:\n  Candidate: 16\nredis-server:\n  Candidate: 7.0\n";
        let show = "LoadState=loaded\nActiveState=active\nUnitFileState=enabled\n\nLoadState=not-found\nActiveState=inactive\nUnitFileState=\n\nLoadState=not-found\nActiveState=inactive\nUnitFileState=\n\nLoadState=loaded\nActiveState=failed\nUnitFileState=enabled\n";
        let runner = FakeRunner::new()
            .with_programs(&["systemctl", "mysql", "pkexec"])
            .on(&["dpkg-query"], Ok(Output::ok(dpkg)))
            .on(&["apt-cache"], Ok(Output::ok(policy)))
            .on(&["systemctl", "show"], Ok(Output::ok(show)))
            .on(
                &["ps"],
                Ok(Output::ok("77 /opt/pg/bin/postgres -D /tmp/pg\n")),
            );
        let ctx = Ctx {
            runner: Arc::new(runner),
            paths: AppPaths::new("/home/u"),
            tasks: TaskManager::new(Arc::new(NullSink)),
        };
        let snap = snapshot(&ctx).unwrap();
        let by = |id: &str| snap.servers.iter().find(|s| s.server.id == id).unwrap();
        assert_eq!(by("mysql").health, Health::Ok);
        assert!(by("mysql").can_configure_access);
        assert_eq!(by("redis").health, Health::Error);
        assert!(by("mariadb").blockers[0].contains("MySQL Server"));
        assert!(by("postgresql").blockers[0].contains("PID 77"));
        assert_eq!(snap.unmanaged.len(), 1);
    }

    fn ctx(runner: FakeRunner) -> Ctx {
        Ctx {
            runner: Arc::new(runner),
            paths: AppPaths::new("/home/u"),
            tasks: TaskManager::new(Arc::new(NullSink)),
        }
    }

    #[test]
    fn failed_dpkg_probe_is_an_error_not_all_uninstalled() {
        let runner = FakeRunner::new()
            .with_programs(&["systemctl"])
            .on(
                &["dpkg-query"],
                Err(CoreError::new(ErrorCode::ExternalTool, "dpkg-query failed")),
            )
            .on(&["systemctl", "show"], Ok(Output::ok("")))
            .on(&["ps"], Ok(Output::ok("")));
        let err = snapshot(&ctx(runner)).unwrap_err();
        assert_eq!(err.code, ErrorCode::ExternalTool);
        assert!(err.message.contains("dpkg-query"));
    }

    #[test]
    fn failed_apt_cache_probe_is_an_error_not_all_uninstalled() {
        let runner = FakeRunner::new()
            .with_programs(&["systemctl"])
            .on(
                &["dpkg-query"],
                Ok(Output::ok("mysql-server\tinstall ok installed\t8.0.40\n")),
            )
            .on(
                &["apt-cache"],
                Err(CoreError::new(ErrorCode::ExternalTool, "apt-cache failed")),
            )
            .on(&["systemctl", "show"], Ok(Output::ok("")))
            .on(&["ps"], Ok(Output::ok("")));
        let err = snapshot(&ctx(runner)).unwrap_err();
        assert_eq!(err.code, ErrorCode::ExternalTool);
        assert!(err.message.contains("apt-cache"));
    }

    #[test]
    fn dpkg_exit_code_failure_is_an_error_not_all_uninstalled() {
        // Runner-level success (process ran) but a genuine dpkg exit-code
        // failure with no recognizable results: the adapter error must
        // surface instead of every server reading "Not installed".
        let runner = FakeRunner::new()
            .with_programs(&["systemctl"])
            .on(
                &["dpkg-query"],
                Ok(Output {
                    code: Some(1),
                    stdout: String::new(),
                    stderr: "dpkg-query: error: unable to open dpkg database\n".into(),
                }),
            )
            .on(
                &["apt-cache"],
                Ok(Output::ok("mysql-server:\n  Candidate: 8.0.40\n")),
            )
            .on(&["systemctl", "show"], Ok(Output::ok("")))
            .on(&["ps"], Ok(Output::ok("")));
        let err = snapshot(&ctx(runner)).unwrap_err();
        assert_eq!(err.code, ErrorCode::ExternalTool);
        assert!(err.message.contains("dpkg-query"), "{}", err.message);
    }

    fn runner_with_ps(ps_result: CoreResult<Output>) -> FakeRunner {
        let dpkg =
            "mysql-server\tinstall ok installed\t8.0.40\nredis-server\tinstall ok installed\t7.0\n";
        let policy = "mysql-server:\n  Candidate: 8.0.40\nmariadb-server:\n  Candidate: 10.11\npostgresql:\n  Candidate: 16\nredis-server:\n  Candidate: 7.0\n";
        let show = "LoadState=loaded\nActiveState=active\nUnitFileState=enabled\n\nLoadState=not-found\nActiveState=inactive\nUnitFileState=\n\nLoadState=not-found\nActiveState=inactive\nUnitFileState=\n\nLoadState=loaded\nActiveState=failed\nUnitFileState=enabled\n";
        FakeRunner::new()
            .with_programs(&["systemctl"])
            .on(&["dpkg-query"], Ok(Output::ok(dpkg)))
            .on(&["apt-cache"], Ok(Output::ok(policy)))
            .on(&["systemctl", "show"], Ok(Output::ok(show)))
            .on(&["ps"], ps_result)
    }

    #[test]
    fn failed_ps_probe_is_an_error_not_an_empty_unmanaged_list() {
        let runner = runner_with_ps(Err(CoreError::new(
            ErrorCode::Timeout,
            "`ps` did not finish in time.",
        )));
        let err = snapshot(&ctx(runner)).unwrap_err();
        assert_eq!(err.code, ErrorCode::Timeout);
        assert!(err.message.contains("ps"), "{}", err.message);
    }

    #[test]
    fn ps_nonzero_exit_with_no_output_is_an_error() {
        let runner = runner_with_ps(Ok(Output {
            code: Some(1),
            stdout: String::new(),
            stderr: "ps: error while loading shared libraries\n".into(),
        }));
        let err = snapshot(&ctx(runner)).unwrap_err();
        assert_eq!(err.code, ErrorCode::ExternalTool);
        assert!(
            err.message.contains("ps failed (exit 1)"),
            "{}",
            err.message
        );
        assert!(
            err.detail
                .as_deref()
                .unwrap_or("")
                .contains("shared libraries"),
            "stderr detail preserved: {:?}",
            err.detail
        );
    }

    #[test]
    fn ps_nonzero_exit_with_output_preserves_unmanaged_processes() {
        let runner = runner_with_ps(Ok(Output {
            code: Some(1),
            stdout: "77 /opt/pg/bin/postgres -D /tmp/pg\n".into(),
            stderr: "ps: warning\n".into(),
        }));
        let snap = snapshot(&ctx(runner)).unwrap();
        assert_eq!(snap.unmanaged.len(), 1);
        assert_eq!(snap.unmanaged[0].pid, 77);
    }
}
