//! Pure parser for OpenSSH client configuration text.
//!
//! This only *enumerates* what is written in the files: `Host` blocks (one
//! entry per positive pattern, first-value-wins merging for repeated blocks),
//! scalar options, identity files, `ProxyJump`, `Include` directives, options
//! written outside any block (globals), and syntax problems.
//!
//! It deliberately does **not** compute OpenSSH's effective configuration.
//! DevPilot never runs `ssh -G` during regular inspection, because resolving
//! a configuration can execute commands it declares (`Match exec`, and
//! `ProxyCommand` via canonicalisation). Known, intentionally unsupported
//! semantics — surfaced to users through `LIMITATIONS`:
//! - options in global context or in other matching `Host` blocks
//!   (including wildcards) are not merged into each alias;
//! - `Match` blocks are skipped (their options and `Include`s are not read);
//! - negated patterns (`!host`) are not listed and are not evaluated;
//! - an `Include` inside a `Host` block is read, but its entries only apply
//!   when that block matches; they are tagged with the condition;
//! - `%` tokens other than `%d`, `%h`, `%r` are not expanded, and system-wide
//!   configuration (`/etc/ssh/ssh_config`) and defaults are not included.

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedAlias {
    pub pattern: String,
    pub host_name: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity_files: Vec<String>,
    pub proxy_jump: Option<String>,
    /// A `ProxyCommand` exists in the block. Its value is never retained:
    /// it is a command line and may carry secrets.
    pub has_proxy_command: bool,
    /// The declaring `Host` line also had negated patterns (`!host`), which
    /// exclude some hosts from this block; they are not evaluated here.
    pub has_negated_patterns: bool,
    /// Set when this entry came from a file included inside a `Host` block:
    /// it only applies when that condition matches (e.g. `Host github-*`).
    pub condition: Option<String>,
    pub source: String,
}

/// User-facing statement of what this parser does not resolve.
pub const LIMITATIONS: &[&str] = &[
    "Values are read from the configuration files as written; DevPilot does not run OpenSSH to resolve the effective configuration.",
    "Options from other matching Host blocks (including wildcards such as `Host *`), global options and system-wide defaults may change the values that actually apply.",
    "Match blocks, and files they include, are not evaluated.",
    "Negated patterns (`!host`) are not listed as hosts and are not evaluated.",
];

/// Options written before any `Host`/`Match` line. In OpenSSH they apply to
/// every host and, being earlier, take precedence (first value wins).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlobalOptions {
    pub host_name: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity_files: Vec<String>,
    pub proxy_jump: Option<String>,
    pub has_proxy_command: bool,
    pub source: Option<String>,
}

impl GlobalOptions {
    pub fn is_empty(&self) -> bool {
        self.host_name.is_none()
            && self.user.is_none()
            && self.port.is_none()
            && self.identity_files.is_empty()
            && self.proxy_jump.is_none()
            && !self.has_proxy_command
    }
}

/// An `Include` directive and the block it appeared in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncludeDirective {
    pub target: String,
    /// `None` = unconditional (global context). `Some("Host a b")` = inside
    /// a Host block. Includes inside `Match` blocks are recorded with
    /// `in_match = true` and are never followed.
    pub condition: Option<String>,
    pub in_match: bool,
}

/// Errors and warnings stored per parse: at most this many of each are
/// retained, the rest are only counted.
pub const MAX_NOTES: usize = 20;

#[derive(Debug, Clone, Default)]
pub struct ParsedConfig {
    pub aliases: Vec<ParsedAlias>,
    pub globals: GlobalOptions,
    pub includes: Vec<IncludeDirective>,
    /// First `MAX_NOTES` errors; `error_count` is the true total.
    pub errors: Vec<String>,
    pub error_count: usize,
    /// First `MAX_NOTES` warnings; `warning_count` is the true total.
    pub warnings: Vec<String>,
    pub warning_count: usize,
}

fn push_note(list: &mut Vec<String>, count: &mut usize, message: String) {
    *count += 1;
    if list.len() < MAX_NOTES {
        list.push(message);
    }
}

impl ParsedConfig {
    fn error(&mut self, message: String) {
        push_note(&mut self.errors, &mut self.error_count, message);
    }
    fn warning(&mut self, message: String) {
        push_note(&mut self.warnings, &mut self.warning_count, message);
    }
}

/// Merge `other` into `self` (e.g. an included file parsed later): aliases
/// merge by pattern with first-value-wins scalars and appended identity
/// files; globals merge first-value-wins; includes are concatenated and
/// notes are concatenated up to the cap while totals keep counting.
pub fn merge_into(base: &mut ParsedConfig, other: ParsedConfig) {
    for alias in other.aliases {
        match base.aliases.iter_mut().find(|a| a.pattern == alias.pattern) {
            Some(existing) => {
                if existing.host_name.is_none() {
                    existing.host_name = alias.host_name;
                }
                if existing.user.is_none() {
                    existing.user = alias.user;
                }
                if existing.port.is_none() {
                    existing.port = alias.port;
                }
                if existing.proxy_jump.is_none() {
                    existing.proxy_jump = alias.proxy_jump;
                }
                existing.has_proxy_command = existing.has_proxy_command || alias.has_proxy_command;
                existing.has_negated_patterns =
                    existing.has_negated_patterns || alias.has_negated_patterns;
                existing.identity_files.extend(alias.identity_files);
            }
            None => base.aliases.push(alias),
        }
    }
    let g = other.globals;
    let bg = &mut base.globals;
    if bg.host_name.is_none() {
        bg.host_name = g.host_name;
    }
    if bg.user.is_none() {
        bg.user = g.user;
    }
    if bg.port.is_none() {
        bg.port = g.port;
    }
    if bg.proxy_jump.is_none() {
        bg.proxy_jump = g.proxy_jump;
    }
    bg.has_proxy_command = bg.has_proxy_command || g.has_proxy_command;
    bg.identity_files.extend(g.identity_files);
    if bg.source.is_none() {
        bg.source = g.source;
    }
    base.includes.extend(other.includes);
    for e in other.errors {
        if base.errors.len() < MAX_NOTES {
            base.errors.push(e);
        }
    }
    for w in other.warnings {
        if base.warnings.len() < MAX_NOTES {
            base.warnings.push(w);
        }
    }
    base.error_count += other.error_count;
    base.warning_count += other.warning_count;
}

const KNOWN_OPTIONS: &[&str] = &[
    "hostname",
    "user",
    "port",
    "identityfile",
    "proxyjump",
    "proxycommand",
    "identitiesonly",
    "stricthostkeychecking",
    "userknownhostsfile",
    "globalknownhostsfile",
    "hostkeyalias",
    "preferredauthentications",
    "pubkeyauthentication",
    "passwordauthentication",
    "kbdinteractiveauthentication",
    "numberofpasswordprompts",
    "connectionattempts",
    "connecttimeout",
    "serveraliveinterval",
    "serveralivecountmax",
    "tcpkeepalive",
    "compression",
    "forwardagent",
    "forwardx11",
    "batchmode",
    "canonicalizehostname",
    "checkhostip",
    "hashknownhosts",
    "hostkeyalgorithms",
    "kexalgorithms",
    "ciphers",
    "macs",
    "verifyhostkeydns",
    "updatehostkeys",
    "gssapiauthentication",
    "identitiesonly",
];

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut prev = ' ';
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes && (prev == ' ' || prev == '\t') => {
                return line[..i].trim_end();
            }
            _ => {}
        }
        prev = c;
    }
    line
}

/// Split a value into whitespace-separated tokens, honouring double quotes
/// (quotes removed, `\"`/`\\` unescaped) so quoted identity paths survive.
fn split_tokens(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut chars = value.chars().peekable();
    let mut started = false;
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
                started = true;
            }
            '\\' if in_quotes => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
                started = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if started {
                    out.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(current);
    }
    out
}

fn split_keyword_value(line: &str) -> Option<(&str, &str)> {
    let keyword_end = line
        .find(|c: char| !(c.is_ascii_alphanumeric()))
        .unwrap_or(line.len());
    if keyword_end == 0 {
        return None;
    }
    let keyword = &line[..keyword_end];
    let rest = line[keyword_end..].trim_start();
    let value = rest.strip_prefix('=').map(str::trim_start).unwrap_or(rest);
    Some((keyword, value.trim()))
}

pub fn parse(text: &str, source: &str) -> ParsedConfig {
    let mut out = ParsedConfig::default();
    // Patterns of the current Host block; None = global context,
    // empty + in_match = inside a Match block (options ignored).
    let mut current: Option<Vec<String>> = None;
    let mut in_match = false;
    // The full `Host …` line of the current block, for conditional includes.
    let mut block_label: Option<String> = None;

    fn alias_mut<'a>(
        out: &'a mut ParsedConfig,
        pattern: &str,
        source: &str,
    ) -> &'a mut ParsedAlias {
        let idx = out
            .aliases
            .iter()
            .position(|a| a.pattern == pattern)
            .unwrap_or_else(|| {
                out.aliases.push(ParsedAlias {
                    pattern: pattern.to_string(),
                    source: source.to_string(),
                    ..Default::default()
                });
                out.aliases.len() - 1
            });
        &mut out.aliases[idx]
    }

    for (index, raw_line) in text.lines().enumerate() {
        let line_no = index + 1;
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        let Some((keyword, value)) = split_keyword_value(line) else {
            out.error(format!("{source}:{line_no}: cannot parse line"));
            continue;
        };
        let key = keyword.to_lowercase();
        match key.as_str() {
            "host" => {
                let all = split_tokens(value);
                if all.is_empty() {
                    out.error(format!("{source}:{line_no}: Host without patterns"));
                    // Options until the next block belong to no host.
                    current = Some(Vec::new());
                    block_label = None;
                } else {
                    // Negated patterns only exclude hosts; they are never
                    // listed as aliases of their own.
                    let negated = all.iter().any(|p| p.starts_with('!'));
                    let patterns: Vec<String> = all
                        .iter()
                        .filter(|p| !p.starts_with('!'))
                        .cloned()
                        .collect();
                    for pattern in &patterns {
                        let alias = alias_mut(&mut out, pattern, source);
                        alias.has_negated_patterns |= negated;
                    }
                    block_label = Some(format!("Host {}", all.join(" ")));
                    current = Some(patterns);
                }
                in_match = false;
            }
            "match" => {
                current = None;
                block_label = None;
                in_match = true;
            }
            "include" => {
                let targets = split_tokens(value);
                if targets.is_empty() {
                    out.error(format!("{source}:{line_no}: Include without a path"));
                }
                // OpenSSH accepts several paths on one Include line.
                for target in targets {
                    out.includes.push(IncludeDirective {
                        target,
                        condition: if in_match {
                            Some("Match".into())
                        } else {
                            block_label.clone()
                        },
                        in_match,
                    });
                }
            }
            _ => {
                if in_match {
                    continue;
                }
                if value.is_empty() {
                    out.error(format!(
                        "{source}:{line_no}: option `{keyword}` requires a value"
                    ));
                    continue;
                }
                if !KNOWN_OPTIONS.contains(&key.as_str()) {
                    out.warning(format!(
                        "{source}:{line_no}: unsupported option `{keyword}` ignored"
                    ));
                    continue;
                }
                if key == "port" {
                    let raw = split_tokens(value).into_iter().next().unwrap_or_default();
                    match raw.parse::<u16>() {
                        Ok(port) if port > 0 => match &current {
                            Some(patterns) => {
                                for pattern in patterns.clone() {
                                    let alias = alias_mut(&mut out, &pattern, source);
                                    if alias.port.is_none() {
                                        alias.port = Some(port);
                                    }
                                }
                            }
                            None => {
                                if out.globals.port.is_none() {
                                    out.globals.port = Some(port);
                                }
                                out.globals.source.get_or_insert_with(|| source.to_string());
                            }
                        },
                        _ => out.error(format!("{source}:{line_no}: invalid Port value")),
                    }
                    continue;
                }
                if current.is_none() {
                    // Global context (before any Host/Match line).
                    let g = &mut out.globals;
                    let first = || split_tokens(value).into_iter().next();
                    match key.as_str() {
                        "hostname" if g.host_name.is_none() => g.host_name = first(),
                        "user" if g.user.is_none() => g.user = first(),
                        "identityfile" => g.identity_files.extend(split_tokens(value)),
                        "proxyjump" if g.proxy_jump.is_none() => g.proxy_jump = first(),
                        "proxycommand" => g.has_proxy_command = true,
                        _ => {}
                    }
                    g.source.get_or_insert_with(|| source.to_string());
                    continue;
                }
                if let Some(patterns) = &current {
                    let patterns = patterns.clone();
                    for pattern in &patterns {
                        let alias = alias_mut(&mut out, pattern, source);
                        match key.as_str() {
                            "hostname" => {
                                if alias.host_name.is_none() {
                                    alias.host_name = split_tokens(value).into_iter().next();
                                }
                            }
                            "user" => {
                                if alias.user.is_none() {
                                    alias.user = split_tokens(value).into_iter().next();
                                }
                            }
                            "identityfile" => {
                                alias.identity_files.extend(split_tokens(value));
                            }
                            "proxyjump" => {
                                if alias.proxy_jump.is_none() {
                                    alias.proxy_jump = split_tokens(value).into_iter().next();
                                }
                            }
                            "proxycommand" => alias.has_proxy_command = true,
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multiple_aliases_comments_and_equals_separator() {
        let text = "\
# top comment
Host github-personal # inline comment
    HostName github.com
    User git
    IdentityFile ~/.ssh/id_personal

Host gitlab-work
    HostName=gitlab.example.com
    Port 2222
    IdentityFile ~/.ssh/id_work
";
        let parsed = parse(text, "~/.ssh/config");
        assert_eq!(parsed.aliases.len(), 2);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        let gh = &parsed.aliases[0];
        assert_eq!(gh.host_name.as_deref(), Some("github.com"));
        assert_eq!(gh.user.as_deref(), Some("git"));
        assert_eq!(gh.identity_files, vec!["~/.ssh/id_personal"]);
        let gl = &parsed.aliases[1];
        assert_eq!(gl.host_name.as_deref(), Some("gitlab.example.com"));
        assert_eq!(gl.port, Some(2222));
    }

    #[test]
    fn wildcard_patterns_and_first_value_wins_merging() {
        let text = "\
Host *.example.com web
    User first
Host web
    User second
    HostName web.internal
Host *.example.com
    User other
";
        let parsed = parse(text, "cfg");
        let by = |p: &str| parsed.aliases.iter().find(|a| a.pattern == p).unwrap();
        assert_eq!(by("web").user.as_deref(), Some("first"), "first block wins");
        assert_eq!(by("web").host_name.as_deref(), Some("web.internal"));
        assert_eq!(by("*.example.com").user.as_deref(), Some("first"));
        assert_eq!(parsed.aliases.len(), 2);
    }

    #[test]
    fn collects_includes_and_reports_invalid_port() {
        let text = "\
Include ~/.ssh/config.d/*.conf
Host broken
    Port not-a-port
    Port 99999
";
        let parsed = parse(text, "cfg");
        assert_eq!(
            parsed.includes,
            vec![IncludeDirective {
                target: "~/.ssh/config.d/*.conf".into(),
                condition: None,
                in_match: false,
            }]
        );
        assert_eq!(parsed.errors.len(), 2, "{:?}", parsed.errors);
        assert!(parsed.errors[0].contains("cfg:3"));
    }

    #[test]
    fn match_blocks_are_skipped_and_proxy_command_value_not_retained() {
        let text = "\
Host real
    ProxyCommand secret-cmd-with-token
    ProxyJump bastion
Match user bob
    HostName wrong.example.com
Host after
    User carol
";
        let parsed = parse(text, "cfg");
        let by = |p: &str| parsed.aliases.iter().find(|a| a.pattern == p).unwrap();
        assert!(by("real").has_proxy_command);
        assert_eq!(by("real").proxy_jump.as_deref(), Some("bastion"));
        assert_eq!(by("real").host_name, None);
        assert_eq!(by("after").user.as_deref(), Some("carol"));
        assert!(!format!("{parsed:?}").contains("secret-cmd-with-token"));
    }

    #[test]
    fn quoted_identity_paths_and_unknown_options() {
        let text = "\
Host spaced
    IdentityFile \"/home/u/my keys/id one\"
    Frobnicate yes
";
        let parsed = parse(text, "cfg");
        assert_eq!(
            parsed.aliases[0].identity_files,
            vec!["/home/u/my keys/id one"]
        );
        assert_eq!(parsed.warnings.len(), 1, "{:?}", parsed.warnings);
        assert!(parsed.warnings[0].contains("Frobnicate"));
    }

    #[test]
    fn merge_combines_included_files_first_wins() {
        let mut base = parse("Host a\n    User first\n", "main");
        let extra = parse(
            "Host a\n    HostName a.internal\n    IdentityFile ~/.ssh/id_a\nHost b\n    User bee\n",
            "extra",
        );
        merge_into(&mut base, extra);
        assert_eq!(base.aliases.len(), 2);
        let a = &base.aliases[0];
        assert_eq!(a.user.as_deref(), Some("first"));
        assert_eq!(a.host_name.as_deref(), Some("a.internal"));
        assert_eq!(a.identity_files, vec!["~/.ssh/id_a"]);
        assert_eq!(a.source, "main");
    }

    #[test]
    fn negated_patterns_are_not_listed_as_aliases() {
        let text = "Host * !bastion\n    User everyone\nHost web !web-legacy\n    HostName web.internal\nHost !only-negated\n    User nobody\n";
        let parsed = parse(text, "cfg");
        let names: Vec<&str> = parsed.aliases.iter().map(|a| a.pattern.as_str()).collect();
        assert_eq!(names, vec!["*", "web"]);
        assert!(parsed.aliases.iter().all(|a| a.has_negated_patterns));
        assert!(
            !format!("{parsed:?}").contains("nobody"),
            "options of an all-negated block apply to no listed alias"
        );
    }

    #[test]
    fn global_options_are_preserved_separately() {
        let text = "User global-user\nPort 2200\nIdentityFile ~/.ssh/id_global\nProxyCommand secret-global-cmd\nHost a\n    User a-user\n";
        let parsed = parse(text, "cfg");
        assert_eq!(parsed.globals.user.as_deref(), Some("global-user"));
        assert_eq!(parsed.globals.port, Some(2200));
        assert_eq!(parsed.globals.identity_files, vec!["~/.ssh/id_global"]);
        assert!(parsed.globals.has_proxy_command);
        assert!(!format!("{parsed:?}").contains("secret-global-cmd"));
        // The alias keeps what its own block says; it is not silently merged.
        assert_eq!(parsed.aliases[0].user.as_deref(), Some("a-user"));
        assert_eq!(parsed.aliases[0].port, None);
    }

    #[test]
    fn includes_record_their_block_context() {
        let text = "Include common.conf\nHost github-*\n    Include gh.conf other.conf\nMatch exec \"true\"\n    Include match.conf\n";
        let parsed = parse(text, "cfg");
        let summary: Vec<(&str, Option<&str>, bool)> = parsed
            .includes
            .iter()
            .map(|i| (i.target.as_str(), i.condition.as_deref(), i.in_match))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("common.conf", None, false),
                ("gh.conf", Some("Host github-*"), false),
                ("other.conf", Some("Host github-*"), false),
                ("match.conf", Some("Match"), true),
            ]
        );
    }

    #[test]
    fn stored_notes_are_capped_but_counted() {
        let mut text = String::from("Host a\n");
        for i in 0..200 {
            text.push_str(&format!("    Unknown{i} yes\n    Port bad{i}\n"));
        }
        let parsed = parse(&text, "cfg");
        assert_eq!(parsed.warnings.len(), MAX_NOTES);
        assert_eq!(parsed.warning_count, 200);
        assert_eq!(parsed.errors.len(), MAX_NOTES);
        assert_eq!(parsed.error_count, 200);

        let mut base = parse(&text, "a");
        merge_into(&mut base, parse(&text, "b"));
        assert_eq!(base.warnings.len(), MAX_NOTES);
        assert_eq!(base.warning_count, 400);
        assert_eq!(base.error_count, 400);
    }
}
