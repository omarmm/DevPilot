use std::collections::BTreeMap;

use serde::Serialize;

use crate::domain::status::Health;
use crate::error::CoreResult;
use crate::process::{CommandSpec, Runner};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageState {
    pub name: String,
    pub installed: Option<String>,
    pub candidate: Option<String>,
    pub health: Health,
    pub label: &'static str,
}

/// Parse `dpkg-query -W -f='${Package}\t${Status}\t${Version}\n'`.
pub fn parse_dpkg(output: &str) -> BTreeMap<String, Option<String>> {
    output
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let name = parts.next()?.split(':').next()?.to_string();
            let status = parts.next()?;
            let version = parts.next().unwrap_or_default().trim();
            let installed = status.ends_with("install ok installed") && !version.is_empty();
            Some((name, installed.then(|| version.to_string())))
        })
        .collect()
}

/// Parse `apt-cache policy a b c` (C locale) into package → candidate version.
pub fn parse_policy(output: &str) -> BTreeMap<String, Option<String>> {
    let mut out = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in output.lines() {
        if !line.starts_with(' ') && line.ends_with(':') {
            current = Some(line.trim_end_matches(':').split(':').next().unwrap_or_default().to_string());
        } else if let (Some(name), Some(value)) = (&current, line.trim().strip_prefix("Candidate:")) {
            let value = value.trim();
            out.insert(name.clone(), (value != "(none)" && !value.is_empty()).then(|| value.to_string()));
        }
    }
    out
}

pub fn combine(packages: &[&str], dpkg: &BTreeMap<String, Option<String>>, policy: &BTreeMap<String, Option<String>>) -> Vec<PackageState> {
    packages
        .iter()
        .map(|name| {
            let installed = dpkg.get(*name).cloned().flatten();
            let candidate = policy.get(*name).cloned().flatten();
            let (health, label) = match (&installed, &candidate) {
                (Some(i), Some(c)) if i != c => (Health::Attention, "Update available"),
                (Some(_), _) => (Health::Ok, "Installed"),
                (None, Some(_)) => (Health::Missing, "Not installed"),
                (None, None) => (Health::Unknown, "Unavailable in APT sources"),
            };
            PackageState { name: name.to_string(), installed, candidate, health, label }
        })
        .collect()
}

/// Two processes for any number of packages. Unknown packages make both tools exit
/// non-zero while still reporting the known ones, so exit codes are not treated as errors.
pub fn status(runner: &dyn Runner, packages: &[&str]) -> CoreResult<Vec<PackageState>> {
    let dpkg = runner.run(
        &CommandSpec::new("dpkg-query").arg("-W").arg("-f=${Package}\t${Status}\t${Version}\n").args(packages.iter().copied()).c_locale().timeout_secs(15),
    )?;
    let policy = runner.run(&CommandSpec::new("apt-cache").arg("policy").args(packages.iter().copied()).c_locale().timeout_secs(30))?;
    Ok(combine(packages, &parse_dpkg(&dpkg.stdout), &parse_policy(&policy.stdout)))
}

/// `pkexec apt-get install -y …` — non-interactive so debconf cannot hang a GUI task.
pub fn install_command(packages: &[String], only_upgrade: bool) -> CommandSpec {
    let mut spec = CommandSpec::new("apt-get").arg("install").arg("-y");
    if only_upgrade {
        spec = spec.arg("--only-upgrade");
    }
    spec.args(packages.iter().cloned()).admin()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::{FakeRunner, Output};

    const DPKG: &str = "git\tinstall ok installed\t1:2.43.0-1\ncurl\tinstall ok installed\t8.5.0-2\nhtop\tdeinstall ok config-files\t3.3.0-4\n";
    const POLICY: &str = "git:\n  Installed: 1:2.43.0-1\n  Candidate: 1:2.43.0-1\n  Version table:\ncurl:\n  Installed: 8.5.0-2\n  Candidate: 8.5.0-3\nhtop:\n  Installed: (none)\n  Candidate: 3.3.0-4\nmysql-client:amd64:\n  Installed: (none)\n  Candidate: (none)\n";

    #[test]
    fn classifies_installed_updates_missing_and_unavailable() {
        let states = combine(&["git", "curl", "htop", "mysql-client"], &parse_dpkg(DPKG), &parse_policy(POLICY));
        let labels: Vec<_> = states.iter().map(|s| (s.name.as_str(), s.health)).collect();
        assert_eq!(labels, vec![("git", Health::Ok), ("curl", Health::Attention), ("htop", Health::Missing), ("mysql-client", Health::Unknown)]);
    }

    #[test]
    fn status_uses_two_batched_processes_with_c_locale() {
        let runner = FakeRunner::new()
            .on(&["dpkg-query"], Ok(Output { code: Some(1), stdout: DPKG.into(), stderr: "no packages found matching x".into() }))
            .on(&["apt-cache", "policy"], Ok(Output::ok(POLICY)));
        let states = status(&runner, &["git", "curl", "htop"]).unwrap();
        assert_eq!(states.len(), 3);
        let calls = runner.calls();
        assert_eq!(calls.len(), 2);
        assert!(calls.iter().all(|c| c.env.iter().any(|(k, v)| k == "LC_ALL" && v == "C.UTF-8")));
    }

    #[test]
    fn install_command_is_privileged_argv() {
        let spec = install_command(&["git".into(), "jq".into()], true);
        assert_eq!(spec.argv(), vec!["pkexec", "apt-get", "install", "-y", "--only-upgrade", "git", "jq"]);
    }
}
