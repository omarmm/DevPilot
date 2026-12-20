use std::collections::BTreeMap;

use serde::Serialize;

use crate::domain::status::Health;
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::process::{CommandSpec, Output, Runner};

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
            current = Some(
                line.trim_end_matches(':')
                    .split(':')
                    .next()
                    .unwrap_or_default()
                    .to_string(),
            );
        } else if let (Some(name), Some(value)) = (&current, line.trim().strip_prefix("Candidate:"))
        {
            let value = value.trim();
            out.insert(
                name.clone(),
                (value != "(none)" && !value.is_empty()).then(|| value.to_string()),
            );
        }
    }
    out
}

pub fn combine(
    packages: &[&str],
    dpkg: &BTreeMap<String, Option<String>>,
    policy: &BTreeMap<String, Option<String>>,
) -> Vec<PackageState> {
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
            PackageState {
                name: name.to_string(),
                installed,
                candidate,
                health,
                label,
            }
        })
        .collect()
}

fn recognized_count(packages: &[&str], parsed: &BTreeMap<String, Option<String>>) -> usize {
    packages
        .iter()
        .filter(|name| parsed.contains_key(**name))
        .count()
}

fn exit_label(output: &Output) -> String {
    output
        .code
        .map_or_else(|| "signal".to_string(), |c| c.to_string())
}

/// `dpkg-query` exits 1 for packages it does not know (never-installed or
/// nonexistent) while still printing lines for the known ones, so a non-zero
/// exit alone is not a failure. It is a hard failure only when nothing was
/// recognized and stderr is not exhausted by per-package "no packages found
/// matching" notices (the C locale is forced, so that wording is stable).
/// Empty stderr, a genuine error line, or signal termination therefore fail,
/// while expected all-unmatched results keep flowing through as "not
/// installed"/"unavailable" classifications.
fn dpkg_hard_failure(output: &Output, recognized: usize) -> bool {
    if output.success() || recognized > 0 {
        return false;
    }
    if output.code.is_none() {
        return true; // terminated by a signal
    }
    let lines: Vec<&str> = output
        .stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    !(!lines.is_empty()
        && lines
            .iter()
            .all(|line| line.contains("no packages found matching ")))
}

/// `apt-cache policy` exits 0 even for unknown names (printing nothing), so
/// a non-zero exit with no recognized package blocks is a hard failure. The
/// caller decides whether that is fatal: if dpkg already produced results
/// the candidates simply degrade to "unknown", preserving valid partial
/// installed/candidate data from whichever probe succeeded.
fn apt_cache_hard_failure(output: &Output, recognized: usize) -> bool {
    !output.success() && recognized == 0
}

/// Two processes for any number of packages. Expected missing-package
/// behaviour (non-zero exits with useful partial output, or dpkg's
/// per-package unmatched notices) is preserved; genuine probe failures —
/// nothing recognized from a failing probe, for the reasons above — become
/// structured errors instead of an all-missing snapshot.
pub fn status(runner: &dyn Runner, packages: &[&str]) -> CoreResult<Vec<PackageState>> {
    let dpkg = runner.run(
        &CommandSpec::new("dpkg-query")
            .arg("-W")
            .arg("-f=${Package}\t${Status}\t${Version}\n")
            .args(packages.iter().copied())
            .c_locale()
            .timeout_secs(15),
    )?;
    let policy = runner.run(
        &CommandSpec::new("apt-cache")
            .arg("policy")
            .args(packages.iter().copied())
            .c_locale()
            .timeout_secs(30),
    )?;
    let dpkg_map = parse_dpkg(&dpkg.stdout);
    let policy_map = parse_policy(&policy.stdout);
    let dpkg_recognized = recognized_count(packages, &dpkg_map);
    if dpkg_hard_failure(&dpkg, dpkg_recognized) {
        return Err(CoreError::new(
            ErrorCode::ExternalTool,
            format!("dpkg-query failed (exit {}).", exit_label(&dpkg)),
        )
        .with_detail(dpkg.combined()));
    }
    // apt-cache candidates are secondary to dpkg's installed state: only
    // fail when its hard failure leaves no recognized data from either probe.
    if apt_cache_hard_failure(&policy, recognized_count(packages, &policy_map))
        && dpkg_recognized == 0
    {
        return Err(CoreError::new(
            ErrorCode::ExternalTool,
            format!("apt-cache failed (exit {}).", exit_label(&policy)),
        )
        .with_detail(policy.combined()));
    }
    Ok(combine(packages, &dpkg_map, &policy_map))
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
        let states = combine(
            &["git", "curl", "htop", "mysql-client"],
            &parse_dpkg(DPKG),
            &parse_policy(POLICY),
        );
        let labels: Vec<_> = states.iter().map(|s| (s.name.as_str(), s.health)).collect();
        assert_eq!(
            labels,
            vec![
                ("git", Health::Ok),
                ("curl", Health::Attention),
                ("htop", Health::Missing),
                ("mysql-client", Health::Unknown)
            ]
        );
    }

    #[test]
    fn status_uses_two_batched_processes_with_c_locale() {
        let runner = FakeRunner::new()
            .on(
                &["dpkg-query"],
                Ok(Output {
                    code: Some(1),
                    stdout: DPKG.into(),
                    stderr: "no packages found matching x".into(),
                }),
            )
            .on(&["apt-cache", "policy"], Ok(Output::ok(POLICY)));
        let states = status(&runner, &["git", "curl", "htop"]).unwrap();
        assert_eq!(states.len(), 3);
        let calls = runner.calls();
        assert_eq!(calls.len(), 2);
        assert!(
            calls
                .iter()
                .all(|c| c.env.iter().any(|(k, v)| k == "LC_ALL" && v == "C.UTF-8"))
        );
    }

    fn out(code: Option<i32>, stdout: &str, stderr: &str) -> Output {
        Output {
            code,
            stdout: stdout.into(),
            stderr: stderr.into(),
        }
    }

    #[test]
    fn dpkg_nonzero_with_only_unmatched_notices_is_expected_not_a_failure() {
        // dpkg exits 1 for known-but-not-installed (mariadb-server) and for
        // bogus names alike; with every stderr line an unmatched notice the
        // probe worked and simply found nothing installed.
        let runner = FakeRunner::new()
            .on(
                &["dpkg-query"],
                Ok(out(
                    Some(1),
                    "",
                    "dpkg-query: no packages found matching git\ndpkg-query: no packages found matching htop\n",
                )),
            )
            .on(&["apt-cache", "policy"], Ok(Output::ok(POLICY)));
        let states = status(&runner, &["git", "htop"]).unwrap();
        let by = |n: &str| states.iter().find(|s| s.name == n).unwrap();
        assert_eq!(by("git").health, Health::Missing);
        assert_eq!(by("git").candidate.as_deref(), Some("1:2.43.0-1"));
        assert_eq!(by("htop").health, Health::Missing);
    }

    #[test]
    fn dpkg_nonzero_with_genuine_error_and_no_results_is_a_failure() {
        let runner = FakeRunner::new()
            .on(
                &["dpkg-query"],
                Ok(out(
                    Some(1),
                    "",
                    "dpkg-query: error: unable to open dpkg database\n",
                )),
            )
            .on(&["apt-cache", "policy"], Ok(Output::ok(POLICY)));
        let err = status(&runner, &["git", "curl"]).unwrap_err();
        assert_eq!(err.code, ErrorCode::ExternalTool);
        assert!(err.message.contains("dpkg-query"), "{}", err.message);
        assert!(
            err.detail
                .as_deref()
                .unwrap_or("")
                .contains("unable to open"),
            "stderr detail preserved: {:?}",
            err.detail
        );
    }

    #[test]
    fn dpkg_nonzero_with_empty_stderr_and_no_results_is_a_failure() {
        let runner = FakeRunner::new()
            .on(&["dpkg-query"], Ok(out(Some(1), "", "")))
            .on(&["apt-cache", "policy"], Ok(Output::ok(POLICY)));
        let err = status(&runner, &["git"]).unwrap_err();
        assert_eq!(err.code, ErrorCode::ExternalTool);
        assert!(err.message.contains("dpkg-query"));
    }

    #[test]
    fn dpkg_signal_termination_with_no_results_is_a_failure() {
        let runner = FakeRunner::new()
            .on(&["dpkg-query"], Ok(out(None, "", "")))
            .on(&["apt-cache", "policy"], Ok(Output::ok(POLICY)));
        let err = status(&runner, &["git"]).unwrap_err();
        assert_eq!(err.code, ErrorCode::ExternalTool);
        assert!(err.message.contains("signal"), "{}", err.message);
    }

    #[test]
    fn dpkg_partial_results_are_preserved_despite_nonzero_exit() {
        // Recognized lines win over both the exit code and error-looking
        // stderr: partial installed data stays valid.
        let runner = FakeRunner::new()
            .on(
                &["dpkg-query"],
                Ok(out(
                    Some(1),
                    DPKG,
                    "dpkg-query: error: something later went wrong\n",
                )),
            )
            .on(&["apt-cache", "policy"], Ok(Output::ok(POLICY)));
        let states = status(&runner, &["git", "curl", "htop"]).unwrap();
        assert_eq!(states[0].installed.as_deref(), Some("1:2.43.0-1"));
    }

    #[test]
    fn apt_cache_failure_preserves_dpkg_installed_results() {
        let runner = FakeRunner::new()
            .on(&["dpkg-query"], Ok(Output::ok(DPKG)))
            .on(
                &["apt-cache", "policy"],
                Ok(out(Some(100), "", "E: Encountered a sectional fault\n")),
            );
        let states = status(&runner, &["git", "curl", "htop"]).unwrap();
        let by = |n: &str| states.iter().find(|s| s.name == n).unwrap();
        assert_eq!(by("git").installed.as_deref(), Some("1:2.43.0-1"));
        assert_eq!(by("git").candidate, None, "candidates degrade to unknown");
        assert_eq!(by("htop").health, Health::Unknown);
    }

    #[test]
    fn apt_cache_failure_with_no_recognized_data_from_either_probe_is_a_failure() {
        let runner = FakeRunner::new()
            .on(
                &["dpkg-query"],
                Ok(out(
                    Some(1),
                    "",
                    "dpkg-query: no packages found matching git\n",
                )),
            )
            .on(
                &["apt-cache", "policy"],
                Ok(out(Some(100), "", "E: Encountered a sectional fault\n")),
            );
        let err = status(&runner, &["git"]).unwrap_err();
        assert_eq!(err.code, ErrorCode::ExternalTool);
        assert!(err.message.contains("apt-cache"), "{}", err.message);
        assert!(
            err.detail
                .as_deref()
                .unwrap_or("")
                .contains("sectional fault"),
            "stderr detail preserved: {:?}",
            err.detail
        );
    }

    #[test]
    fn apt_cache_nonzero_with_partial_policy_preserves_candidates() {
        let runner = FakeRunner::new()
            .on(&["dpkg-query"], Ok(Output::ok(DPKG)))
            .on(
                &["apt-cache", "policy"],
                Ok(out(Some(1), POLICY, "W: some warning\n")),
            );
        let states = status(&runner, &["git", "curl", "htop"]).unwrap();
        assert_eq!(states[0].candidate.as_deref(), Some("1:2.43.0-1"));
    }

    #[test]
    fn install_command_is_privileged_argv() {
        let spec = install_command(&["git".into(), "jq".into()], true);
        assert_eq!(
            spec.argv(),
            vec![
                "pkexec",
                "apt-get",
                "install",
                "-y",
                "--only-upgrade",
                "git",
                "jq"
            ]
        );
    }
}
