use serde::Serialize;

use super::Ctx;
use crate::adapters::{apt, systemd};
use crate::catalog::{self, DatabaseServer};
use crate::domain::processes::{self, UnmanagedProcess};
use crate::domain::status::Health;
use crate::error::CoreResult;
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
    let packages: Vec<&str> = catalog::DATABASE_SERVERS.iter().map(|s| s.package).collect();
    let units: Vec<&str> = catalog::DATABASE_SERVERS.iter().map(|s| s.service).collect();
    let (pkgs, units_state, ps) = std::thread::scope(|scope| {
        let a = scope.spawn(|| apt::status(runner, &packages));
        let b = scope.spawn(|| systemd::status(runner, &units));
        let c = scope.spawn(|| runner.run(&CommandSpec::new("ps").args(["-eo", "pid=,args="]).c_locale().timeout_secs(8)));
        (a.join().expect("apt"), b.join().expect("systemd"), c.join().expect("ps"))
    });
    let pkgs = pkgs.unwrap_or_default();
    let units_state = units_state?;
    let all_unmanaged = ps.map(|o| processes::parse_ps(&o.stdout)).unwrap_or_default();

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

    let managed_ports: Vec<u16> = servers.iter().filter(|s| s.active == "active").map(|s| s.server.port).collect();
    let unmanaged: Vec<UnmanagedProcess> = all_unmanaged.into_iter().filter(|p| !managed_ports.contains(&p.port)).collect();
    let snapshot_copy = servers.clone();
    for status in &mut servers {
        for conflict in status.server.conflicts {
            if let Some(other) = snapshot_copy.iter().find(|s| s.server.id == *conflict && s.installed_version.is_some()) {
                status.blockers.push(format!("{} is installed and uses the same default port.", other.server.name));
            }
        }
        if let Some(p) = unmanaged.iter().find(|p| p.port == status.server.port) {
            status.blockers.push(format!("An unmanaged {} (PID {}) is using port {}.", p.name, p.pid, p.port));
        }
        status.can_configure_access =
            status.active == "active" && status.server.clients.iter().any(|c| ctx.runner.which(c).is_some()) && ctx.runner.which("pkexec").is_some();
    }
    Ok(DatabaseSnapshot { systemd_available: units_state.is_some(), servers, unmanaged })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use crate::process::{FakeRunner, Output};
    use crate::tasks::{NullSink, TaskManager};
    use std::sync::Arc;

    #[test]
    fn reports_running_conflicts_and_unmanaged_processes() {
        let dpkg = "mysql-server\tinstall ok installed\t8.0.40\nredis-server\tinstall ok installed\t7.0\n";
        let policy = "mysql-server:\n  Candidate: 8.0.40\nmariadb-server:\n  Candidate: 10.11\npostgresql:\n  Candidate: 16\nredis-server:\n  Candidate: 7.0\n";
        let show = "LoadState=loaded\nActiveState=active\nUnitFileState=enabled\n\nLoadState=not-found\nActiveState=inactive\nUnitFileState=\n\nLoadState=not-found\nActiveState=inactive\nUnitFileState=\n\nLoadState=loaded\nActiveState=failed\nUnitFileState=enabled\n";
        let runner = FakeRunner::new()
            .with_programs(&["systemctl", "mysql", "pkexec"])
            .on(&["dpkg-query"], Ok(Output::ok(dpkg)))
            .on(&["apt-cache"], Ok(Output::ok(policy)))
            .on(&["systemctl", "show"], Ok(Output::ok(show)))
            .on(&["ps"], Ok(Output::ok("77 /opt/pg/bin/postgres -D /tmp/pg\n")));
        let ctx = Ctx { runner: Arc::new(runner), paths: AppPaths::new("/home/u"), tasks: TaskManager::new(Arc::new(NullSink)) };
        let snap = snapshot(&ctx).unwrap();
        let by = |id: &str| snap.servers.iter().find(|s| s.server.id == id).unwrap();
        assert_eq!(by("mysql").health, Health::Ok);
        assert!(by("mysql").can_configure_access);
        assert_eq!(by("redis").health, Health::Error);
        assert!(by("mariadb").blockers[0].contains("MySQL Server"));
        assert!(by("postgresql").blockers[0].contains("PID 77"));
        assert_eq!(snap.unmanaged.len(), 1);
    }
}
