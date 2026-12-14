//! OpenSSH probes: public-key fingerprints (`ssh-keygen -l`) and explicit,
//! user-requested, non-interactive connection tests (`ssh -T`).
//! All through the [`Runner`] abstraction — argv only, no shell, bounded
//! timeouts. Private key contents are never read here.
//!
//! There is intentionally no `ssh -G` helper: resolving an OpenSSH
//! configuration can execute commands the configuration declares
//! (`Match exec`, `ProxyCommand` during canonicalisation), so it must never
//! run as part of passive inspection.

use std::path::Path;

use crate::adapters::gh::AuthStatus;
use crate::domain::status::Health;
use crate::error::ErrorCode;
use crate::process::{CommandSpec, Runner};
use crate::redact::redact;

/// A concrete alias token safe to pass as a single argv element: no leading
/// dash (option injection), no pattern metacharacters, no `@`/`/`.
pub fn is_safe_alias(alias: &str) -> bool {
    !alias.is_empty()
        && alias.len() <= 253
        && !alias.starts_with('-')
        && alias
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// True for `Host` patterns (`*`, `?`, `[...]`, negation) rather than a
/// concrete alias that can be looked up or contacted.
pub fn is_pattern(alias: &str) -> bool {
    alias.starts_with('!') || alias.contains(['*', '?', '['])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FingerprintOutcome {
    Found(String),
    /// ssh-keygen missing, or the probe itself could not run.
    Unavailable,
    /// A public key file was present but ssh-keygen rejected it.
    Invalid,
}

/// Parse `ssh-keygen -l` output: `<bits> <fingerprint> <comment> (<type>)`.
pub fn parse_fingerprint(output: &str) -> Option<(String, String)> {
    let line = output.lines().next()?.trim();
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() < 2 || !fields[1].contains(':') {
        return None;
    }
    let kind = fields
        .last()
        .filter(|t| t.starts_with('(') && t.ends_with(')'))
        .map(|t| t.trim_matches(|c| c == '(' || c == ')').to_string())
        .unwrap_or_default();
    Some((fields[1].to_string(), kind))
}

pub fn pubkey_fingerprint(runner: &dyn Runner, path: &Path) -> FingerprintOutcome {
    if runner.which("ssh-keygen").is_none() {
        return FingerprintOutcome::Unavailable;
    }
    match runner.run(
        &CommandSpec::new("ssh-keygen")
            .args(["-l", "-f", &path.to_string_lossy()])
            .c_locale()
            .timeout_secs(5),
    ) {
        Ok(out) if out.success() => match parse_fingerprint(&out.stdout) {
            Some((fingerprint, _)) => FingerprintOutcome::Found(fingerprint),
            None => FingerprintOutcome::Invalid,
        },
        Ok(_) => FingerprintOutcome::Invalid,
        Err(_) => FingerprintOutcome::Unavailable,
    }
}

fn short_detail(combined: &str) -> String {
    let tail: Vec<&str> = combined
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .rev()
        .take(3)
        .collect();
    let joined = tail.into_iter().rev().collect::<Vec<_>>().join(" ");
    let redacted = redact(&joined);
    let count = redacted.chars().count();
    if count > 400 {
        redacted.chars().skip(count - 400).collect()
    } else {
        redacted
    }
}

fn status(health: Health, label: &str, detail: String) -> AuthStatus {
    AuthStatus {
        health,
        label: label.to_string(),
        detail,
    }
}

/// Markers that prove the attempt failed. They are checked before any
/// success phrase: a remote banner or a hostile server can print a success
/// phrase, but an error reported by the local client always wins.
const HOST_KEY_MARKERS: &[&str] = &[
    "host key verification failed",
    "remote host identification has changed",
    "no matching host key type",
    "host key for",
];
const AUTH_MARKERS: &[&str] = &[
    "permission denied",
    "too many authentication failures",
    "no supported authentication methods",
    "authentication failed",
];
const DNS_MARKERS: &[&str] = &[
    "could not resolve hostname",
    "name or service not known",
    "temporary failure in name resolution",
    "no such host",
    "nodename nor servname",
];
const TIMEOUT_MARKERS: &[&str] = &[
    "connection timed out",
    "operation timed out",
    "connection attempt timed out",
];
const NETWORK_MARKERS: &[&str] = &[
    "connection refused",
    "network is unreachable",
    "no route to host",
    "connection reset",
    "connection closed",
    "kex_exchange_identification",
    "broken pipe",
];
/// Provider greetings that prove authentication succeeded. GitHub and
/// Bitbucket exit non-zero after a successful greeting because they refuse
/// shell access; GitLab exits 0.
const SUCCESS_MARKERS: &[&str] = &[
    "successfully authenticated",
    "welcome to gitlab",
    "authenticated via ssh key",
];

fn has_any(haystack: &str, markers: &[&str]) -> bool {
    markers.iter().any(|m| haystack.contains(m))
}

/// Classify a non-interactive `ssh -T` attempt from its combined output and
/// exit status. Precedence: host-key failure, authentication rejection, DNS,
/// timeout, network; only then a provider success greeting. A bare exit 0
/// is *not* proof of authentication (e.g. a server that accepted `none` or a
/// forced command) and is reported as Unknown.
pub fn classify_connection(combined: &str, exit_ok: bool) -> AuthStatus {
    let lower = combined.to_lowercase();
    if has_any(&lower, HOST_KEY_MARKERS) {
        return status(
            Health::Error,
            "Host key unknown",
            "The host key is not trusted (unknown or changed). DevPilot does not accept host keys automatically; \
             verify the host fingerprint out-of-band, then connect once with a terminal SSH client."
                .into(),
        );
    }
    if has_any(&lower, AUTH_MARKERS) {
        return status(
            Health::Error,
            "Authentication rejected",
            "The server rejected the offered authentication. Check that the public key is registered \
             for this account/host."
                .into(),
        );
    }
    if has_any(&lower, DNS_MARKERS) {
        return status(
            Health::Error,
            "DNS failure",
            "The host name could not be resolved.".into(),
        );
    }
    if has_any(&lower, TIMEOUT_MARKERS) {
        return status(
            Health::Error,
            "Timeout",
            "The connection attempt timed out.".into(),
        );
    }
    if has_any(&lower, NETWORK_MARKERS) {
        return status(
            Health::Error,
            "Network unreachable",
            "The host could not be reached over the network.".into(),
        );
    }
    if has_any(&lower, SUCCESS_MARKERS) {
        return status(
            Health::Ok,
            "Connection verified",
            "The provider confirmed SSH authentication.".into(),
        );
    }
    let detail = short_detail(combined);
    if exit_ok {
        return status(
            Health::Unknown,
            "Unconfirmed",
            if detail.is_empty() {
                "SSH exited successfully but printed no confirmation; authentication could not be confirmed.".into()
            } else {
                format!(
                    "SSH exited successfully but authentication could not be confirmed: {detail}"
                )
            },
        );
    }
    status(
        Health::Unknown,
        "Unknown",
        if detail.is_empty() {
            "SSH produced no recognizable result.".into()
        } else {
            format!("SSH result was not recognized: {detail}")
        },
    )
}

fn is_safe_destination(destination: &str) -> bool {
    match destination.split_once('@') {
        Some((user, host)) => {
            !user.is_empty()
                && !user.starts_with('-')
                && user
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
                && is_safe_alias(host)
        }
        None => is_safe_alias(destination),
    }
}

/// One bounded, non-interactive connection attempt. Strict host-key checking
/// is always on and batch mode can never prompt, so unknown host keys fail
/// closed and `known_hosts` is not modified by acceptance.
pub fn test_connection(runner: &dyn Runner, destination: &str) -> AuthStatus {
    if runner.which("ssh").is_none() {
        return status(
            Health::Unknown,
            "SSH client missing",
            "OpenSSH client (ssh) is not installed; the check was not run.".into(),
        );
    }
    if !is_safe_destination(destination) {
        return status(
            Health::Unknown,
            "Unknown",
            "SSH destination is not a safe concrete alias; the check was not run.".into(),
        );
    }
    match runner.run(
        &CommandSpec::new("ssh")
            .args([
                "-T",
                "-o",
                "BatchMode=yes",
                "-o",
                "StrictHostKeyChecking=yes",
                "-o",
                "ConnectTimeout=5",
                // End of options: the destination can never be read as one.
                "--",
                destination,
            ])
            .c_locale()
            .timeout_secs(8),
    ) {
        Ok(out) => classify_connection(&out.combined(), out.success()),
        Err(err) if err.code == ErrorCode::Timeout => {
            status(Health::Error, "Timeout", redact(&err.message))
        }
        Err(err) => status(Health::Unknown, "Unknown", redact(&err.message)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::{FakeRunner, Output};

    #[test]
    fn classifies_connection_outcomes() {
        let cases = [
            (
                "Hi dev! You've successfully authenticated, but GitHub does not provide shell access.",
                false,
                Health::Ok,
                "Connection verified",
            ),
            (
                "Welcome to GitLab @example.com!",
                false,
                Health::Ok,
                "Connection verified",
            ),
            ("", true, Health::Unknown, "Unconfirmed"),
            (
                "logged in as dev.\n\nYou can use git to connect to Bitbucket. authenticated via ssh key.",
                false,
                Health::Ok,
                "Connection verified",
            ),
            (
                "Host key verification failed.",
                true,
                Health::Error,
                "Host key unknown",
            ),
            (
                "git@github.com: Permission denied (publickey).",
                false,
                Health::Error,
                "Authentication rejected",
            ),
            (
                "ssh: Could not resolve hostname nope.invalid: Name or service not known",
                false,
                Health::Error,
                "DNS failure",
            ),
            (
                "ssh: connect to host h port 22: Connection timed out",
                false,
                Health::Error,
                "Timeout",
            ),
            (
                "ssh: connect to host h port 22: Connection refused",
                false,
                Health::Error,
                "Network unreachable",
            ),
            ("something odd happened", false, Health::Unknown, "Unknown"),
        ];
        for (output, ok, health, label) in cases {
            let got = classify_connection(output, ok);
            assert_eq!(
                (got.health, got.label.as_str()),
                (health, label),
                "{output:?}"
            );
        }
    }

    #[test]
    fn fingerprint_parse_and_outcomes() {
        assert_eq!(
            parse_fingerprint("256 SHA256:abcDEF123 dev@example.com (ED25519)\n"),
            Some(("SHA256:abcDEF123".into(), "ED25519".into()))
        );
        assert_eq!(parse_fingerprint("garbage\n"), None);
        assert_eq!(
            parse_fingerprint("2048 MD5:aa:bb key (RSA)\n").unwrap().0,
            "MD5:aa:bb"
        );

        let missing = FakeRunner::new();
        assert_eq!(
            pubkey_fingerprint(&missing, Path::new("/home/u/.ssh/id_ed25519.pub")),
            FingerprintOutcome::Unavailable
        );
        let invalid = FakeRunner::new()
            .with_programs(&["ssh-keygen"])
            .on(&["ssh-keygen"], Ok(Output::fail(1, "invalid format")));
        assert_eq!(
            pubkey_fingerprint(&invalid, Path::new("/home/u/.ssh/bad.pub")),
            FingerprintOutcome::Invalid
        );
        let found = FakeRunner::new().with_programs(&["ssh-keygen"]).on(
            &["ssh-keygen"],
            Ok(Output::ok("3072 SHA256:xyz host (RSA)\n")),
        );
        assert_eq!(
            pubkey_fingerprint(&found, Path::new("/home/u/.ssh/id_rsa.pub")),
            FingerprintOutcome::Found("SHA256:xyz".into())
        );
    }

    #[test]
    fn unsafe_destination_is_never_executed() {
        let runner = FakeRunner::new().with_programs(&["ssh"]);
        let got = test_connection(&runner, "-oProxyCommand=evil");
        assert_eq!(got.health, Health::Unknown);
        assert!(runner.calls().is_empty());
    }

    #[test]
    fn connection_probe_uses_strict_batch_argv() {
        let runner = FakeRunner::new().with_programs(&["ssh"]).on(
            &["ssh"],
            Ok(Output::fail(
                1,
                "git@github.com: Permission denied (publickey).\n",
            )),
        );
        let got = test_connection(&runner, "git@github.com");
        assert_eq!(got.label, "Authentication rejected");
        let argv = runner.calls()[0].argv();
        assert!(argv.contains(&"StrictHostKeyChecking=yes".to_string()));
        assert!(argv.contains(&"BatchMode=yes".to_string()));
        assert!(
            !argv
                .iter()
                .any(|a| a == "-tt" || a.contains("StrictHostKeyChecking=no"))
        );
    }

    #[test]
    fn error_markers_take_precedence_over_success_phrases() {
        // Adversarial combined outputs: a banner or hostile server printing a
        // success phrase must never turn a local failure into "verified".
        let cases = [
            (
                "Hi dev! You've successfully authenticated\ngit@github.com: Permission denied (publickey).",
                true,
                Health::Error,
                "Authentication rejected",
            ),
            (
                "Welcome to GitLab, @dev!\nPermission denied (publickey,password).",
                false,
                Health::Error,
                "Authentication rejected",
            ),
            (
                "Banner: You've successfully authenticated\nHost key verification failed.",
                true,
                Health::Error,
                "Host key unknown",
            ),
            (
                "@@@@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @@@@\nHi! You've successfully authenticated",
                true,
                Health::Error,
                "Host key unknown",
            ),
            (
                "Welcome to GitLab\nssh: connect to host h port 22: Connection refused",
                true,
                Health::Error,
                "Network unreachable",
            ),
            (
                "successfully authenticated\nssh: Could not resolve hostname nope: Name or service not known",
                false,
                Health::Error,
                "DNS failure",
            ),
            (
                "Received disconnect: Too many authentication failures",
                true,
                Health::Error,
                "Authentication rejected",
            ),
        ];
        for (output, ok, health, label) in cases {
            let got = classify_connection(output, ok);
            assert_eq!(
                (got.health, got.label.as_str()),
                (health, label),
                "{output:?}"
            );
            assert_ne!(got.health, Health::Ok, "{output:?}");
        }
    }

    #[test]
    fn exit_zero_without_confirmation_is_never_verified() {
        for output in ["", "   \n", "Last login: Mon", "error: something odd"] {
            let got = classify_connection(output, true);
            assert_eq!(got.health, Health::Unknown, "{output:?}");
            assert_ne!(got.label, "Connection verified");
        }
        // Provider greeting with exit 0 (GitLab) or non-zero (GitHub) is verified.
        assert_eq!(
            classify_connection("Welcome to GitLab, @dev!", true).health,
            Health::Ok
        );
        assert_eq!(
            classify_connection(
                "Hi dev! You've successfully authenticated, but GitHub does not provide shell access.",
                false
            )
            .health,
            Health::Ok
        );
    }

    #[test]
    fn destination_user_with_leading_dash_is_rejected() {
        let runner = FakeRunner::new().with_programs(&["ssh"]);
        for destination in [
            "-oProxyCommand=x@github.com",
            "-l@host",
            "git@-host",
            "a b@host",
        ] {
            let got = test_connection(&runner, destination);
            assert_eq!(got.health, Health::Unknown, "{destination}");
        }
        assert!(runner.calls().is_empty());
        assert!(is_safe_destination("git@github.com"));
        assert!(is_safe_destination("github-personal"));
    }

    #[test]
    fn destination_follows_end_of_options_marker() {
        let runner = FakeRunner::new().with_programs(&["ssh"]).on(
            &["ssh"],
            Ok(Output::fail(1, "Hi! You've successfully authenticated")),
        );
        test_connection(&runner, "github-personal");
        let argv = runner.calls()[0].argv();
        let n = argv.len();
        assert_eq!(
            &argv[n - 2..],
            &["--".to_string(), "github-personal".to_string()]
        );
    }
}
