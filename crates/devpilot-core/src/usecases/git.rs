use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::Ctx;
use crate::adapters::gh::{self, AuthStatus};
use crate::adapters::ssh;
use crate::config::{Config, GitProfile};
use crate::domain::gitconfig::{ProfileInput, validate_profile};
use crate::domain::ssh_config::{self, IncludeDirective, ParsedConfig};
use crate::domain::ssh_pubkey::{PublicKeyLine, parse_public_key_file};
use crate::domain::status::Health;
use crate::error::CoreResult;
use crate::fsutil::read_or_empty;
use crate::paths::{AppPaths, GIT_BEGIN, SSH_BEGIN};
use crate::process::{CommandSpec, Runner};
use crate::redact::redact;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileStatus {
    pub id: String,
    pub name: String,
    pub git_name: String,
    pub email: String,
    pub host: String,
    pub username: String,
    pub auth: String,
    pub host_alias: String,
    pub key_path: String,
    pub key_path_expanded: Option<PathBuf>,
    pub private_key_present: bool,
    pub public_key: Option<String>,
    pub auth_status: AuthStatus,
    pub assigned_workspaces: Vec<String>,
    /// Semantic validation problems with the stored profile definition.
    pub validation_errors: Vec<String>,
    /// Legacy per-profile `<id>.gitconfig` file (never written here).
    pub config_file: Option<PathBuf>,
    pub config_file_exists: bool,
    pub config_file_readable: bool,
    /// Identity actually present in `config_file`, when readable.
    pub file_user_name: Option<String>,
    pub file_user_email: Option<String>,
    pub is_duplicate_identity: bool,
    /// Combined health: validation, profile file, duplicates, then auth.
    pub health: Health,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshIdentityRef {
    pub path: String,
    pub exists: bool,
    pub is_symlink: bool,
    pub permissions: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshAliasStatus {
    pub alias: String,
    pub host_name: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity_files: Vec<SshIdentityRef>,
    pub proxy_jump: Option<String>,
    pub source: String,
    pub is_pattern: bool,
    /// Always `"parsed"`: values are as written in this Host block, never an
    /// OpenSSH-resolved effective configuration (see `limitations`).
    pub values_source: String,
    /// The block declares a `ProxyCommand` (its value is never exposed).
    /// Connection checks for this alias would execute that command.
    pub has_proxy_command: bool,
    /// The block's Host line also excludes hosts with `!pattern`.
    pub has_negated_patterns: bool,
    /// Entry comes from a file included inside this Host block; it applies
    /// only when that block matches.
    pub include_condition: Option<String>,
    pub health: Health,
    pub label: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigStatus {
    pub present: bool,
    pub readable: bool,
    pub health: Health,
    pub label: String,
    pub detail: String,
    pub aliases: Vec<SshAliasStatus>,
    /// At most `MAX_WARNINGS` messages; `omitted_warnings` counts the rest.
    pub warnings: Vec<String>,
    pub omitted_warnings: usize,
    /// Options written outside any Host block, as `Keyword value (source)`.
    /// They apply to every host and take precedence over later blocks.
    pub global_options: Vec<String>,
    /// What DevPilot does not resolve; shown to users with the aliases.
    pub limitations: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshPublicKeyStatus {
    pub filename: String,
    pub key_type: Option<String>,
    pub fingerprint: Option<String>,
    pub comment: Option<String>,
    pub permissions: Option<u32>,
    pub referenced_by_ssh_config: bool,
    pub private_key_present: bool,
    pub health: Health,
    pub label: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitIncludeStatus {
    pub condition: String,
    pub include_path: String,
    pub profile_id: Option<String>,
    pub exists: bool,
    pub readable: bool,
    pub user_name: Option<String>,
    pub user_email: Option<String>,
    pub health: Health,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshDiagnosticStatus {
    pub alias: String,
    pub host_name: Option<String>,
    pub status: AuthStatus,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshDiagnosticsSnapshot {
    pub ssh_available: bool,
    pub attempted: usize,
    /// Concrete aliases that could be checked; only the first `limit` are.
    pub eligible: usize,
    pub limit: usize,
    pub diagnostics: Vec<SshDiagnosticStatus>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitSnapshot {
    pub git_available: bool,
    pub gh_available: bool,
    pub ssh_available: bool,
    pub ssh_keygen_available: bool,
    pub profiles: Vec<ProfileStatus>,
    /// `git_profiles` entries in config.json that failed to deserialize and
    /// are therefore not represented in `profiles` at all.
    pub invalid_profile_entries: usize,
    pub managed_gitconfig: bool,
    pub managed_ssh_config: bool,
    pub global_user_name: Option<String>,
    pub global_user_email: Option<String>,
    pub global_includes: Vec<GitIncludeStatus>,
    pub ssh_config: SshConfigStatus,
    pub ssh_keys: Vec<SshPublicKeyStatus>,
}

const MAX_TEXT_BYTES: u64 = 256 * 1024;
const MAX_PUBKEY_BYTES: u64 = 16 * 1024;
const MAX_SSH_FILES: usize = 8;
const MAX_SSH_ENTRIES: usize = 512;
/// Include directives considered per inspection (across all files).
const MAX_INCLUDE_DIRECTIVES: usize = 64;
/// Warnings returned in a snapshot; the remainder is only counted.
const MAX_WARNINGS: usize = 20;
const MAX_DIAGNOSTIC_ATTEMPTS: usize = 16;

fn is_safe_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 253
        && !value.starts_with('-')
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn display_home_path(paths: &AppPaths, path: &Path) -> String {
    match path.strip_prefix(paths.home()) {
        Ok(rest) if !rest.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

#[derive(Clone, Default)]
struct MetaInfo {
    exists: bool,
    is_symlink: bool,
    permissions: Option<u32>,
    /// Regular file, not a symlink, with the owner-read bit set.
    readable: bool,
}

fn metadata_info(path: &Path) -> MetaInfo {
    match fs::symlink_metadata(path) {
        Ok(md) => {
            let is_symlink = md.file_type().is_symlink();
            let mode = md.permissions().mode() & 0o777;
            MetaInfo {
                exists: true,
                is_symlink,
                permissions: if is_symlink { None } else { Some(mode) },
                readable: md.is_file() && !is_symlink && mode & 0o400 != 0,
            }
        }
        Err(_) => MetaInfo::default(),
    }
}

/// A key file is "present" only if it resolves to a regular file. A
/// dangling symlink is not a usable key. Metadata only: never read.
fn key_file_present(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|md| md.is_file())
}

/// Why a path could not be used under the home-scope policy.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ScopeError {
    Missing,
    /// The canonical path (after resolving every symlink, including parent
    /// directories such as a symlinked `~/.ssh`) lies outside home.
    OutsideHome,
    NotRegular,
    Denied(String),
}

/// Resolve `path` to a canonical regular file inside the canonical home.
/// Canonicalisation is unconditional, so a symlinked *directory* anywhere in
/// the path cannot smuggle an outside file past the check. Every scoped read
/// and every path handed to an external process goes through this.
fn resolve_scoped(paths: &AppPaths, path: &Path) -> Result<PathBuf, ScopeError> {
    match fs::symlink_metadata(path) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(ScopeError::Missing),
        Err(_) => return Err(ScopeError::Denied("metadata could not be read".into())),
    }
    let canonical = match fs::canonicalize(path) {
        Ok(c) => c,
        // Dangling symlink or a vanished parent.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(ScopeError::Missing),
        Err(_) => return Err(ScopeError::Denied("path could not be resolved".into())),
    };
    let home = fs::canonicalize(paths.home())
        .map_err(|_| ScopeError::Denied("home directory could not be resolved".into()))?;
    if !canonical.starts_with(&home) {
        return Err(ScopeError::OutsideHome);
    }
    match fs::metadata(&canonical) {
        Ok(md) if md.is_file() => Ok(canonical),
        Ok(_) => Err(ScopeError::NotRegular),
        Err(_) => Err(ScopeError::Denied("metadata could not be read".into())),
    }
}

enum ScopedText {
    Text(String, PathBuf),
    Missing,
    Denied(String),
    OutsideHome,
    TooLarge,
}

/// Read a text file confined to the user's home (see [`resolve_scoped`]),
/// refusing non-regular and oversized files. The resolved target is opened
/// without following a final symlink and without blocking (FIFOs), then
/// re-checked through the open handle and read through a hard byte limit.
/// Residual TOCTOU race: between canonicalisation and open, a concurrent
/// writer with access to the same directories could substitute another
/// regular file inside home (or repoint an intermediate directory). The
/// handle re-checks bound type/size, and callers validate content (e.g.
/// public-key parsing), but this does not claim the race is eliminated;
/// a descriptor-relative `openat2(RESOLVE_BENEATH)` walk would be needed
/// for that guarantee and is not available portably through `std`.
fn read_scoped_text(paths: &AppPaths, path: &Path, max_bytes: u64) -> ScopedText {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let target = match resolve_scoped(paths, path) {
        Ok(t) => t,
        Err(ScopeError::Missing) => return ScopedText::Missing,
        Err(ScopeError::OutsideHome) => return ScopedText::OutsideHome,
        Err(ScopeError::NotRegular) => return ScopedText::Denied("not a regular file".into()),
        Err(ScopeError::Denied(reason)) => return ScopedText::Denied(reason),
    };
    let file = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&target)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return ScopedText::Missing,
        Err(_) => return ScopedText::Denied("file could not be opened".into()),
    };
    match file.metadata() {
        Ok(md) if md.is_file() => {
            if md.len() > max_bytes {
                return ScopedText::TooLarge;
            }
        }
        Ok(_) => return ScopedText::Denied("not a regular file".into()),
        Err(_) => return ScopedText::Denied("metadata could not be read".into()),
    }
    let mut bytes = Vec::new();
    if file.take(max_bytes + 1).read_to_end(&mut bytes).is_err() {
        return ScopedText::Denied("file could not be read".into());
    }
    if bytes.len() as u64 > max_bytes {
        return ScopedText::TooLarge;
    }
    match String::from_utf8(bytes) {
        Ok(text) => ScopedText::Text(text, target),
        Err(_) => ScopedText::Denied("file is not valid UTF-8 text".into()),
    }
}

/// Outcome of reading a `.pub` file under the scoped-read policy.
enum PublicKeyRead {
    Valid(PublicKeyLine, PathBuf),
    Missing,
    /// Readable but not exactly one well-formed public key line (this is
    /// what a `.pub` symlink to a private key produces).
    Invalid,
    Unsafe(&'static str),
}

/// The only way public key text leaves this module: scoped (canonical,
/// inside home, regular file, 16 KiB cap) and validated as a single public
/// key line. Callers receive the re-serialised validated line, never the
/// raw file contents.
fn read_public_key(paths: &AppPaths, path: &Path) -> PublicKeyRead {
    // A final-component symlink is always rejected for public keys, even
    // when its target is a valid key inside home: a `.pub` path must be a
    // regular file. (Content validation below is defense in depth.)
    if fs::symlink_metadata(path).is_ok_and(|md| md.file_type().is_symlink()) {
        return PublicKeyRead::Unsafe("is a symbolic link");
    }
    match read_scoped_text(paths, path, MAX_PUBKEY_BYTES) {
        ScopedText::Text(text, target) => match parse_public_key_file(&text) {
            Some(line) => PublicKeyRead::Valid(line, target),
            None => PublicKeyRead::Invalid,
        },
        ScopedText::Missing => PublicKeyRead::Missing,
        ScopedText::OutsideHome => PublicKeyRead::Unsafe("resolves outside your home directory"),
        ScopedText::TooLarge => PublicKeyRead::Unsafe("exceeds the 16 KiB public key size limit"),
        ScopedText::Denied(_) => PublicKeyRead::Unsafe("could not be read safely"),
    }
}

fn pub_path_for(private: &Path) -> PathBuf {
    let mut os = private.as_os_str().to_os_string();
    os.push(".pub");
    PathBuf::from(os)
}

/// Identity (user.name/user.email) from a standalone gitconfig file via
/// `git config --file … --no-includes --list`. `include.path` directives in
/// the file are deliberately not followed, so the identity is attributed to
/// this file only. `None` means the command failed (invalid syntax, missing
/// git) as opposed to a successful list missing the keys.
type FileIdentity = Option<(Option<String>, Option<String>)>;

fn git_file_identity(runner: &dyn Runner, path: &Path) -> FileIdentity {
    let out = runner
        .run(
            &CommandSpec::new("git")
                .args([
                    "config",
                    "--file",
                    &path.to_string_lossy(),
                    "--no-includes",
                    "--list",
                ])
                .c_locale()
                .timeout_secs(5),
        )
        .ok()?;
    if !out.success() {
        return None;
    }
    let (mut name, mut email) = (None, None);
    for line in out.stdout.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim().to_lowercase().as_str() {
            "user.name" => name = Some(value.trim().to_string()),
            "user.email" => email = Some(value.trim().to_string()),
            _ => {}
        }
    }
    Some((name, email))
}

fn profile_file_for(paths: &AppPaths, profile_id: &str) -> Option<PathBuf> {
    // The profile id comes from config and becomes a file name: only a
    // plain token is safe to join (no traversal out of the profile dir).
    if is_safe_token(profile_id) && profile_id != "." && profile_id != ".." {
        Some(paths.profile_dir().join(format!("{profile_id}.gitconfig")))
    } else {
        None
    }
}

fn profile_validation_errors(profile: &GitProfile, id_uses: usize) -> Vec<String> {
    let mut errors = Vec::new();
    let input = ProfileInput {
        name: profile.name.clone(),
        git_name: profile.git_name.clone(),
        email: profile.email.clone(),
        host: profile.host.clone(),
        username: profile.username.clone(),
        auth: profile.auth.clone(),
    };
    if let Err(err) = validate_profile(&input) {
        errors.push(err.message);
    }
    if profile.auth.eq_ignore_ascii_case("ssh") {
        if !is_safe_token(&profile.host_alias) {
            errors.push("SSH host alias is missing or invalid.".into());
        }
        if profile.key_path.trim().is_empty() {
            errors.push("SSH key path is required for SSH profiles.".into());
        }
    }
    if !is_safe_token(&profile.id) || profile.id == "." || profile.id == ".." {
        errors.push("Profile ID is not a safe file-name token.".into());
    }
    if id_uses > 1 {
        errors.push(format!(
            "Profile ID `{}` is used by {id_uses} profiles; IDs must be unique.",
            profile.id
        ));
    }
    errors
}

fn expand_include_value(paths: &AppPaths, raw: &str) -> PathBuf {
    if raw == "~" || raw.starts_with("~/") {
        paths.expand(raw)
    } else if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        paths.home().join(raw)
    }
}

fn global_includes(
    ctx: &Ctx,
    profile_ids: &HashSet<String>,
    git_available: bool,
) -> Vec<GitIncludeStatus> {
    if !git_available {
        return Vec::new();
    }
    let runner = ctx.runner.as_ref();
    let out = match runner.run(
        &CommandSpec::new("git")
            .args([
                "config",
                "--global",
                "--no-includes",
                "-z",
                "--get-regexp",
                r"^includeIf\..*\.path$",
            ])
            .c_locale()
            .timeout_secs(5),
    ) {
        Ok(out) if out.success() => out,
        _ => return Vec::new(),
    };
    // -z entries are NUL-separated `key\nvalue` pairs.
    let mut entries: Vec<GitIncludeStatus> = Vec::new();
    let mut expanded_paths: Vec<PathBuf> = Vec::new();
    for chunk in out.stdout.split('\0') {
        let Some((key, value)) = chunk.split_once('\n') else {
            continue;
        };
        let Some(condition) = key
            .strip_prefix("includeif.")
            .and_then(|rest| rest.strip_suffix(".path"))
        else {
            continue;
        };
        let raw_path = value.trim();
        if raw_path.is_empty() {
            continue;
        }
        let expanded = expand_include_value(&ctx.paths, raw_path);
        // Attribute an include to a profile only when it points at exactly
        // that profile's managed file, not at any file with the same stem.
        let profile_id = profile_ids
            .iter()
            .find(|id| profile_file_for(&ctx.paths, id).as_deref() == Some(expanded.as_path()))
            .cloned();
        entries.push(GitIncludeStatus {
            condition: condition.to_string(),
            include_path: display_home_path(&ctx.paths, &expanded),
            profile_id,
            exists: false,
            readable: false,
            user_name: None,
            user_email: None,
            health: Health::Unknown,
            label: String::new(),
        });
        expanded_paths.push(expanded);
    }

    // Only canonical, in-home regular files are handed to git.
    let resolved: Vec<Option<PathBuf>> = expanded_paths
        .iter()
        .map(|p| {
            let meta = metadata_info(p);
            if meta.is_symlink || !meta.readable {
                return None;
            }
            resolve_scoped(&ctx.paths, p).ok()
        })
        .collect();
    let identities: HashMap<usize, FileIdentity> = std::thread::scope(|scope| {
        let handles: Vec<_> = resolved
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.as_ref().map(|p| (i, p)))
            .map(|(i, path)| scope.spawn(move || (i, git_file_identity(runner, path))))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("include identity"))
            .collect()
    });

    for (idx, (entry, expanded)) in entries.iter_mut().zip(&expanded_paths).enumerate() {
        let meta = metadata_info(expanded);
        entry.exists = meta.exists;
        if !meta.exists {
            entry.health = Health::Missing;
            entry.label = "Include file missing".into();
        } else if meta.is_symlink {
            entry.health = Health::Error;
            entry.label = "Symbolic link not followed".into();
        } else if matches!(
            resolve_scoped(&ctx.paths, expanded),
            Err(ScopeError::OutsideHome)
        ) {
            entry.health = Health::Unknown;
            entry.label = "Outside inspected scope".into();
        } else if !meta.readable || resolved[idx].is_none() {
            entry.health = Health::Error;
            entry.label = "Include file unreadable".into();
        } else {
            entry.readable = true;
            match identities.get(&idx) {
                Some(Some((name, email))) => {
                    entry.user_name = name.clone();
                    entry.user_email = email.clone();
                    entry.health = Health::Ok;
                    entry.label = "Include readable".into();
                }
                _ => {
                    entry.health = Health::Error;
                    entry.label = "Include configuration invalid".into();
                }
            }
        }
    }
    entries
}

struct DiscoveredSsh {
    status: SshConfigStatus,
    referenced_identities: Vec<PathBuf>,
}

fn glob_match(pattern: &[char], text: &[char]) -> bool {
    if pattern.is_empty() {
        return text.is_empty();
    }
    match pattern[0] {
        '*' => (0..=text.len()).any(|skip| glob_match(&pattern[1..], &text[skip..])),
        '?' => !text.is_empty() && glob_match(&pattern[1..], &text[1..]),
        c => !text.is_empty() && text[0] == c && glob_match(&pattern[1..], &text[1..]),
    }
}

/// Bounded warning collector: keeps the first `MAX_WARNINGS`, counts the
/// rest, and emits each "limit reached" message at most once.
#[derive(Default)]
struct Warnings {
    items: Vec<String>,
    omitted: usize,
    file_limit_noted: bool,
    directive_limit_noted: bool,
}

impl Warnings {
    fn push(&mut self, message: String) {
        if self.items.len() < MAX_WARNINGS {
            self.items.push(message);
        } else {
            self.omitted += 1;
        }
    }
    fn omit(&mut self, count: usize) {
        self.omitted += count;
    }
}

/// Expand one Include target. Directory listings for glob patterns are
/// cached per parent directory (bounded to `MAX_SSH_ENTRIES` entries), so
/// repeated patterns never rescan the same directory.
fn expand_include_candidates(
    paths: &AppPaths,
    raw: &str,
    dir_cache: &mut HashMap<PathBuf, Vec<PathBuf>>,
) -> Vec<PathBuf> {
    let joined = if raw == "~" || raw.starts_with("~/") {
        paths.expand(raw)
    } else if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        paths.ssh_dir().join(raw)
    };
    if !joined.to_string_lossy().contains(['*', '?']) {
        return vec![joined];
    }
    let Some(parent) = joined.parent().map(Path::to_path_buf) else {
        return Vec::new();
    };
    let Some(pattern_os) = joined.file_name() else {
        return Vec::new();
    };
    let pattern: Vec<char> = pattern_os.to_string_lossy().chars().collect();
    let listing = dir_cache.entry(parent.clone()).or_insert_with(|| {
        // Directories outside home are never listed.
        let in_scope = fs::canonicalize(&parent)
            .ok()
            .zip(fs::canonicalize(paths.home()).ok());
        match in_scope {
            Some((dir, home)) if dir.starts_with(&home) => fs::read_dir(&parent)
                .map(|rd| {
                    let mut v: Vec<PathBuf> = rd
                        .flatten()
                        .take(MAX_SSH_ENTRIES)
                        .map(|e| e.path())
                        .collect();
                    v.sort();
                    v
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    });
    listing
        .iter()
        .filter(|p| {
            let name: Vec<char> = p
                .file_name()
                .map(|n| n.to_string_lossy().chars().collect())
                .unwrap_or_default();
            glob_match(&pattern, &name)
        })
        .cloned()
        .collect()
}

fn ssh_config_unavailable(present: bool, label: &str, detail: String) -> DiscoveredSsh {
    DiscoveredSsh {
        status: SshConfigStatus {
            present,
            readable: false,
            health: if present {
                Health::Error
            } else {
                Health::Missing
            },
            label: label.to_string(),
            detail: detail.clone(),
            aliases: Vec::new(),
            warnings: vec![detail],
            omitted_warnings: 0,
            global_options: Vec::new(),
            limitations: Vec::new(),
        },
        referenced_identities: Vec::new(),
    }
}

fn describe_globals(globals: &ssh_config::GlobalOptions) -> Vec<String> {
    let source = globals.source.as_deref().unwrap_or("configuration");
    let mut out = Vec::new();
    if let Some(v) = &globals.host_name {
        out.push(format!("HostName {v} ({source})"));
    }
    if let Some(v) = &globals.user {
        out.push(format!("User {v} ({source})"));
    }
    if let Some(v) = globals.port {
        out.push(format!("Port {v} ({source})"));
    }
    for v in &globals.identity_files {
        out.push(format!("IdentityFile {v} ({source})"));
    }
    if let Some(v) = &globals.proxy_jump {
        out.push(format!("ProxyJump {} ({source})", redact(v)));
    }
    if globals.has_proxy_command {
        out.push(format!("ProxyCommand (value hidden) ({source})"));
    }
    out
}

/// Inspect `~/.ssh/config` and its includes **by parsing only**. No external
/// process is started here: resolving an OpenSSH configuration (`ssh -G`)
/// can execute commands it declares, so regular snapshots never do it.
fn gather_ssh_config(ctx: &Ctx) -> DiscoveredSsh {
    let paths = &ctx.paths;
    let main_path = paths.ssh_config();
    if fs::symlink_metadata(&main_path).is_err() {
        return ssh_config_unavailable(
            false,
            "No SSH configuration found",
            "No ~/.ssh/config file exists on this machine.".into(),
        );
    }
    let main_text = match read_scoped_text(paths, &main_path, MAX_TEXT_BYTES) {
        ScopedText::Text(text, _) => text,
        ScopedText::Missing => {
            return ssh_config_unavailable(
                false,
                "No SSH configuration found",
                "No ~/.ssh/config file exists on this machine.".into(),
            );
        }
        ScopedText::OutsideHome => {
            return ssh_config_unavailable(
                true,
                "SSH configuration could not be inspected",
                "~/.ssh/config is a symbolic link (or inside a symlinked directory) that resolves outside your home directory and was not followed."
                    .into(),
            );
        }
        ScopedText::TooLarge => {
            return ssh_config_unavailable(
                true,
                "SSH configuration could not be inspected",
                "~/.ssh/config exceeds the inspection size limit.".into(),
            );
        }
        ScopedText::Denied(reason) => {
            return ssh_config_unavailable(
                true,
                "SSH configuration could not be inspected",
                format!("~/.ssh/config could not be read ({reason})."),
            );
        }
    };

    let main_display = display_home_path(paths, &main_path);
    let mut total: ParsedConfig = ssh_config::parse(&main_text, &main_display);
    let mut warnings = Warnings::default();
    let mut queue: VecDeque<IncludeDirective> = total.includes.drain(..).collect();
    let ssh_canon = fs::canonicalize(paths.ssh_dir()).ok();
    let mut visited: HashSet<PathBuf> = HashSet::new();
    if let Ok(c) = fs::canonicalize(&main_path) {
        visited.insert(c);
    }
    // (target, condition) pairs already expanded: cycles and repeats are
    // skipped without rescanning or re-warning.
    let mut seen_directives: HashSet<(String, Option<String>)> = HashSet::new();
    let mut dir_cache: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    let mut directives = 0usize;
    let mut processed = 1usize;
    while let Some(directive) = queue.pop_front() {
        if directive.in_match {
            warnings.push(format!(
                "Include `{}` inside a Match block was not inspected (Match blocks are not evaluated).",
                directive.target
            ));
            continue;
        }
        if !seen_directives.insert((directive.target.clone(), directive.condition.clone())) {
            continue;
        }
        directives += 1;
        if directives > MAX_INCLUDE_DIRECTIVES {
            if !warnings.directive_limit_noted {
                warnings.directive_limit_noted = true;
                warnings.push(format!(
                    "More than {MAX_INCLUDE_DIRECTIVES} Include directives; the rest were not inspected."
                ));
            }
            break;
        }
        let candidates = expand_include_candidates(paths, &directive.target, &mut dir_cache);
        if candidates.is_empty() {
            warnings.push(format!(
                "Include pattern `{}` matched no files.",
                directive.target
            ));
            continue;
        }
        for candidate in candidates {
            if processed >= MAX_SSH_FILES {
                if !warnings.file_limit_noted {
                    warnings.file_limit_noted = true;
                    warnings.push(format!(
                        "SSH config include limit ({MAX_SSH_FILES} files) reached; further files were not inspected."
                    ));
                }
                break;
            }
            let Some(canon) = fs::canonicalize(&candidate).ok() else {
                warnings.push(format!(
                    "Include file {} was not found.",
                    display_home_path(paths, &candidate)
                ));
                continue;
            };
            if visited.contains(&canon) {
                continue;
            }
            if !ssh_canon.as_ref().is_some_and(|dir| canon.starts_with(dir)) {
                let name = candidate
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "file".into());
                warnings.push(format!("Include file {name} skipped: outside ~/.ssh."));
                continue;
            }
            match read_scoped_text(paths, &candidate, MAX_TEXT_BYTES) {
                ScopedText::Text(text, _) => {
                    visited.insert(canon);
                    processed += 1;
                    let mut parsed =
                        ssh_config::parse(&text, &display_home_path(paths, &candidate));
                    // Entries of a conditionally included file only apply when
                    // the including Host block matches; nested includes inherit.
                    if let Some(condition) = &directive.condition {
                        for alias in &mut parsed.aliases {
                            alias.condition.get_or_insert_with(|| condition.clone());
                        }
                        for nested in &mut parsed.includes {
                            if !nested.in_match {
                                nested.condition.get_or_insert_with(|| condition.clone());
                            }
                        }
                        if !parsed.globals.is_empty() {
                            warnings.push(format!(
                                "Options outside Host blocks in {} apply only under `{condition}`; they are not shown as global options.",
                                display_home_path(paths, &candidate)
                            ));
                            parsed.globals = Default::default();
                        }
                    }
                    queue.extend(parsed.includes.drain(..));
                    ssh_config::merge_into(&mut total, parsed);
                }
                ScopedText::Missing => warnings.push(format!(
                    "Include file {} was not found.",
                    display_home_path(paths, &candidate)
                )),
                ScopedText::OutsideHome => warnings.push(format!(
                    "Include file {} resolves outside your home directory and was not followed.",
                    display_home_path(paths, &candidate)
                )),
                ScopedText::TooLarge => warnings.push(format!(
                    "Include file {} exceeds the inspection size limit.",
                    display_home_path(paths, &candidate)
                )),
                ScopedText::Denied(reason) => warnings.push(format!(
                    "Include file {} could not be read ({reason}).",
                    display_home_path(paths, &candidate)
                )),
            }
        }
        if warnings.file_limit_noted {
            // Nothing further can be read; stop expanding directives.
            break;
        }
    }

    let mut referenced: Vec<PathBuf> = Vec::new();
    let mut aliases: Vec<SshAliasStatus> = Vec::new();
    for parsed in &total.aliases {
        let mut identity_refs: Vec<SshIdentityRef> = Vec::new();
        for raw_identity in &parsed.identity_files {
            let mut expanded_raw = raw_identity.clone();
            expanded_raw = expanded_raw.replace("%d", &paths.home().to_string_lossy());
            expanded_raw = expanded_raw.replace("%r", parsed.user.as_deref().unwrap_or(""));
            expanded_raw =
                expanded_raw.replace("%h", parsed.host_name.as_deref().unwrap_or(&parsed.pattern));
            let expanded_path = paths.expand(&expanded_raw);
            // OpenSSH resolves relative IdentityFile paths under ~/.ssh,
            // not the process working directory.
            let expanded_path = if expanded_path.is_relative() {
                paths.ssh_dir().join(&expanded_path)
            } else {
                expanded_path
            };
            referenced.push(expanded_path.clone());
            let meta = metadata_info(&expanded_path);
            identity_refs.push(SshIdentityRef {
                path: display_home_path(paths, &expanded_path),
                // A dangling symlink is not an existing identity file.
                exists: key_file_present(&expanded_path),
                is_symlink: meta.is_symlink,
                permissions: meta.permissions,
            });
        }
        let is_pattern = ssh::is_pattern(&parsed.pattern);
        let (health, label, detail) = if is_pattern {
            (
                Health::Unknown,
                "Wildcard pattern".to_string(),
                "Pattern entry, not a concrete host; its options apply to every matching host."
                    .to_string(),
            )
        } else if let Some(missing) = identity_refs.iter().find(|r| !r.exists) {
            (
                Health::Attention,
                "Identity file missing".to_string(),
                format!("Referenced identity file {} was not found.", missing.path),
            )
        } else {
            (
                Health::Ok,
                "Parsed".to_string(),
                "Values as written in this Host block. OpenSSH's effective configuration was not resolved; global options, wildcard blocks and Match blocks may change what applies."
                    .to_string(),
            )
        };
        aliases.push(SshAliasStatus {
            alias: parsed.pattern.clone(),
            host_name: parsed.host_name.clone(),
            user: parsed.user.clone(),
            port: parsed.port,
            identity_files: identity_refs,
            proxy_jump: parsed.proxy_jump.as_deref().map(redact),
            source: parsed.source.clone(),
            is_pattern,
            values_source: "parsed".into(),
            has_proxy_command: parsed.has_proxy_command,
            has_negated_patterns: parsed.has_negated_patterns,
            include_condition: parsed.condition.clone(),
            health,
            label,
            detail,
        });
    }

    // Final list: parse errors, parse warnings, then inspection warnings;
    // capped, with everything beyond the cap counted.
    let error_count = total.error_count;
    let mut all = Warnings::default();
    for e in &total.errors {
        all.push(redact(e));
    }
    all.omit(total.error_count - total.errors.len());
    for w in &total.warnings {
        all.push(redact(w));
    }
    all.omit(total.warning_count - total.warnings.len());
    for w in &warnings.items {
        all.push(redact(w));
    }
    all.omit(warnings.omitted);
    let total_warnings = all.items.len() + all.omitted;

    let (health, label, detail) = if error_count > 0 {
        (
            Health::Error,
            "Configuration errors".to_string(),
            format!(
                "{error_count} parse error(s); first: {}",
                redact(&total.errors[0])
            ),
        )
    } else if aliases.is_empty() {
        if main_text.trim().is_empty() {
            (
                Health::Missing,
                "SSH configuration is empty".to_string(),
                "The configuration file contains no host entries.".to_string(),
            )
        } else {
            (
                Health::Missing,
                "No host aliases found".to_string(),
                "The configuration contains no Host entries.".to_string(),
            )
        }
    } else if total_warnings > 0 {
        (
            Health::Attention,
            "Configuration warnings".to_string(),
            format!("{total_warnings} warning(s); first: {}", all.items[0]),
        )
    } else {
        (
            Health::Ok,
            "Configuration readable".to_string(),
            format!(
                "{} host entr{} found (parsed, not resolved by OpenSSH).",
                aliases.len(),
                if aliases.len() == 1 { "y" } else { "ies" }
            ),
        )
    };

    let mut limitations: Vec<String> = ssh_config::LIMITATIONS
        .iter()
        .map(|s| s.to_string())
        .collect();
    if aliases.iter().any(|a| a.include_condition.is_some()) {
        limitations.push(
            "Some entries come from files included inside a Host block; they apply only when that block matches.".into(),
        );
    }

    DiscoveredSsh {
        status: SshConfigStatus {
            present: true,
            readable: true,
            health,
            label,
            detail,
            aliases,
            warnings: all.items,
            omitted_warnings: all.omitted,
            global_options: describe_globals(&total.globals),
            limitations,
        },
        referenced_identities: referenced,
    }
}

struct KeyPrelim {
    filename: String,
    key_type: Option<String>,
    comment: Option<String>,
    permissions: Option<u32>,
    referenced: bool,
    private_present: bool,
    private_permissions: Option<u32>,
    fingerprint_path: Option<PathBuf>,
    inspected: bool,
    invalid_text: bool,
}

fn gather_ssh_keys(ctx: &Ctx, referenced: &[PathBuf]) -> (Vec<SshPublicKeyStatus>, Option<String>) {
    let paths = &ctx.paths;
    let runner = ctx.runner.as_ref();
    let dir = paths.ssh_dir();
    // The directory itself must resolve inside home (it may be a symlink).
    let home = fs::canonicalize(paths.home()).ok();
    match (fs::canonicalize(&dir).ok(), home) {
        (Some(canon), Some(home)) if canon.starts_with(&home) => {}
        (None, _) if fs::symlink_metadata(&dir).is_err() => {
            return (
                Vec::new(),
                Some("The ~/.ssh directory could not be listed.".into()),
            );
        }
        _ => {
            return (
                Vec::new(),
                Some("The ~/.ssh directory resolves outside your home directory and was not followed.".into()),
            );
        }
    }
    let read_dir = match fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(_) => {
            return (
                Vec::new(),
                Some("The ~/.ssh directory could not be listed.".into()),
            );
        }
    };
    let mut names: Vec<String> = read_dir
        .flatten()
        .take(MAX_SSH_ENTRIES)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| name.ends_with(".pub"))
        .collect();
    names.sort();

    let mut prelims: Vec<KeyPrelim> = Vec::new();
    for filename in names {
        let pub_path = dir.join(&filename);
        let meta = metadata_info(&pub_path);
        let private_name = filename
            .strip_suffix(".pub")
            .unwrap_or(&filename)
            .to_string();
        let private_path = dir.join(&private_name);
        let private_meta = metadata_info(&private_path);
        let (key_type, comment, inspected, invalid_text, fingerprint_path) =
            match read_public_key(paths, &pub_path) {
                // Only validated public keys are passed to ssh-keygen.
                PublicKeyRead::Valid(line, target) => {
                    (Some(line.key_type), line.comment, true, false, Some(target))
                }
                PublicKeyRead::Invalid => (None, None, true, true, None),
                PublicKeyRead::Missing | PublicKeyRead::Unsafe(_) => {
                    (None, None, false, false, None)
                }
            };
        prelims.push(KeyPrelim {
            filename,
            key_type,
            comment,
            permissions: meta.permissions,
            referenced: referenced
                .iter()
                .any(|p| p == &pub_path || p == &private_path),
            private_present: key_file_present(&private_path),
            private_permissions: private_meta.permissions,
            fingerprint_path,
            inspected,
            invalid_text,
        });
    }

    // Fingerprints in parallel (ssh-keygen is a local, bounded probe).
    let fingerprint_idx: Vec<usize> = prelims
        .iter()
        .enumerate()
        .filter(|(_, k)| k.fingerprint_path.is_some())
        .map(|(i, _)| i)
        .collect();
    let fingerprints: HashMap<usize, ssh::FingerprintOutcome> = std::thread::scope(|scope| {
        let handles: Vec<_> = fingerprint_idx
            .iter()
            .map(|&i| {
                let path = prelims[i]
                    .fingerprint_path
                    .clone()
                    .expect("fingerprint path");
                scope.spawn(move || (i, ssh::pubkey_fingerprint(runner, &path)))
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("ssh-keygen"))
            .collect()
    });
    let mut counts: HashMap<String, usize> = HashMap::new();
    for outcome in fingerprints.values() {
        if let ssh::FingerprintOutcome::Found(fp) = outcome {
            *counts.entry(fp.clone()).or_default() += 1;
        }
    }

    let mut keys: Vec<SshPublicKeyStatus> = Vec::new();
    for (i, prelim) in prelims.into_iter().enumerate() {
        let outcome = fingerprints.get(&i);
        let fingerprint = match outcome {
            Some(ssh::FingerprintOutcome::Found(fp)) => Some(fp.clone()),
            _ => None,
        };
        let is_duplicate = fingerprint
            .as_ref()
            .and_then(|fp| counts.get(fp))
            .is_some_and(|n| *n > 1);
        let pub_too_open = prelim.permissions.is_some_and(|mode| mode & 0o022 != 0);
        let private_too_open = prelim
            .private_permissions
            .is_some_and(|mode| mode & 0o077 != 0);
        let (health, label, detail) = if !prelim.inspected {
            (
                Health::Error,
                "Public key could not be inspected".to_string(),
                "The public key file could not be read safely (missing, unreadable, a symbolic link, resolves outside home, or oversized).".to_string(),
            )
        } else if prelim.invalid_text || matches!(outcome, Some(ssh::FingerprintOutcome::Invalid)) {
            (
                Health::Error,
                "Invalid public key".to_string(),
                "The file is not a single well-formed public key line.".to_string(),
            )
        } else if is_duplicate {
            (
                Health::Attention,
                "Duplicate fingerprint".to_string(),
                "Another public key file has the same fingerprint.".to_string(),
            )
        } else if !prelim.private_present {
            (
                Health::Attention,
                "Private key missing".to_string(),
                "No matching private key file exists next to this public key (a dangling symbolic link counts as missing).".to_string(),
            )
        } else if pub_too_open {
            (
                Health::Attention,
                "Permissions too open".to_string(),
                "The public key file is group/world writable.".to_string(),
            )
        } else if private_too_open {
            (
                Health::Attention,
                "Private key permissions too open".to_string(),
                "The matching private key file is accessible by group/others; restrict it to owner-only."
                    .to_string(),
            )
        } else if matches!(outcome, Some(ssh::FingerprintOutcome::Unavailable) | None) {
            (
                Health::Unknown,
                "Fingerprint unavailable".to_string(),
                "ssh-keygen is unavailable or could not be run; the fingerprint was not computed."
                    .to_string(),
            )
        } else {
            (
                Health::Ok,
                "Public key valid".to_string(),
                "Public key parsed successfully.".to_string(),
            )
        };
        keys.push(SshPublicKeyStatus {
            filename: prelim.filename,
            key_type: prelim.key_type,
            fingerprint,
            comment: prelim.comment,
            permissions: prelim.permissions,
            referenced_by_ssh_config: prelim.referenced,
            private_key_present: prelim.private_present,
            health,
            label,
            detail,
        });
    }
    (keys, None)
}

fn identity_key(profile: &GitProfile) -> String {
    format!(
        "{}|{}|{}",
        profile.email.trim().to_lowercase(),
        profile.host.trim().to_lowercase(),
        profile.username.trim().to_lowercase()
    )
}

pub fn snapshot(ctx: &Ctx) -> CoreResult<GitSnapshot> {
    let cfg = Config::load(&ctx.paths)?;
    let workspaces = cfg.workspaces();
    let profiles = cfg.git_profiles();
    let runner = ctx.runner.as_ref();
    let git_available = runner.which("git").is_some();
    let gh_available = runner.which("gh").is_some();
    let ssh_available = runner.which("ssh").is_some();
    let ssh_keygen_available = runner.which("ssh-keygen").is_some();
    let raw_profile_count = cfg
        .raw()
        .get("git_profiles")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    let invalid_profile_entries = raw_profile_count.saturating_sub(profiles.len());
    let profile_ids: HashSet<String> = profiles.iter().map(|p| p.id.clone()).collect();
    let mut id_counts: HashMap<String, usize> = HashMap::new();
    for p in &profiles {
        *id_counts.entry(p.id.clone()).or_default() += 1;
    }
    let mut dup_counts: HashMap<String, usize> = HashMap::new();
    for p in &profiles {
        *dup_counts.entry(identity_key(p)).or_default() += 1;
    }

    let statuses: Vec<ProfileStatus> = std::thread::scope(|scope| {
        let handles: Vec<_> = profiles
            .iter()
            .map(|p| {
                let workspaces = &workspaces;
                let paths = &ctx.paths;
                let dup_counts = &dup_counts;
                let id_counts = &id_counts;
                scope.spawn(move || {
                    let (key, private_present, public_key, auth) = if p.auth == "ssh" {
                        let key = (!p.key_path.is_empty()).then(|| paths.expand(&p.key_path));
                        // Presence is metadata-only; a dangling symlink is absent.
                        let private_present = key.as_deref().is_some_and(key_file_present);
                        // The public key is scoped, size-capped and validated;
                        // only a re-serialised public key line is returned.
                        let pub_read = key
                            .as_deref()
                            .map(|k| read_public_key(paths, &pub_path_for(k)));
                        let (public_key, pub_problem) = match pub_read {
                            Some(PublicKeyRead::Valid(line, _)) => (Some(line.to_line()), None),
                            Some(PublicKeyRead::Invalid) => (
                                None,
                                Some("The .pub file next to this key is not a valid public key.".to_string()),
                            ),
                            Some(PublicKeyRead::Unsafe(reason)) => (
                                None,
                                Some(format!("The .pub file next to this key {reason} and was not read.")),
                            ),
                            Some(PublicKeyRead::Missing) | None => (None, None),
                        };
                        let auth = match (private_present, public_key.is_some(), pub_problem) {
                            (true, true, _) => AuthStatus {
                                health: Health::Ok,
                                label: "SSH key ready".into(),
                                detail:
                                    "Key pair present. Run the SSH checks to verify registration."
                                        .into(),
                            },
                            (_, false, Some(problem)) => AuthStatus {
                                health: Health::Attention,
                                label: "Public key unusable".into(),
                                detail: problem,
                            },
                            (true, false, None) => AuthStatus {
                                health: Health::Attention,
                                label: "Public key missing".into(),
                                detail: "Regenerate the .pub file with ssh-keygen -y.".into(),
                            },
                            _ => AuthStatus {
                                health: Health::Missing,
                                label: "No SSH key".into(),
                                detail: "Generate a key in the SSH setup steps.".into(),
                            },
                        };
                        (key, private_present, public_key, auth)
                    } else {
                        (None, false, None, gh::status(runner, &p.host, &p.username))
                    };

                    let id_uses = id_counts.get(&p.id).copied().unwrap_or(0);
                    let mut validation_errors = profile_validation_errors(p, id_uses);
                    // With a duplicated id the profile file is ambiguous: do
                    // not attribute it to either profile.
                    let config_file = if id_uses > 1 {
                        None
                    } else {
                        profile_file_for(paths, &p.id)
                    };
                    let mut config_file_exists = false;
                    let mut config_file_readable = false;
                    let mut file_user_name: Option<String> = None;
                    let mut file_user_email: Option<String> = None;
                    if let Some(file) = &config_file {
                        let meta = metadata_info(file);
                        config_file_exists = meta.exists;
                        if meta.is_symlink {
                            validation_errors.push(
                                "Profile configuration is a symbolic link and was not followed."
                                    .into(),
                            );
                        } else if meta.exists {
                            match resolve_scoped(paths, file) {
                                Err(ScopeError::OutsideHome) => validation_errors.push(
                                    "Profile configuration resolves outside your home directory (symlinked directory) and was not read."
                                        .into(),
                                ),
                                Err(_) => validation_errors
                                    .push("Profile configuration file is not readable.".into()),
                                Ok(_) if !meta.readable => validation_errors
                                    .push("Profile configuration file is not readable.".into()),
                                Ok(canonical) => {
                                    config_file_readable = true;
                                    if !git_available {
                                        validation_errors.push(
                                            "Git is not available to read the profile configuration file."
                                                .into(),
                                        );
                                    } else {
                                        match git_file_identity(runner, &canonical) {
                                            Some((name, email)) => {
                                                if name.is_none() {
                                                    validation_errors.push(
                                                        "Profile Git configuration has no user.name."
                                                            .into(),
                                                    );
                                                }
                                                if email.is_none() {
                                                    validation_errors.push(
                                                        "Profile Git configuration has no user.email."
                                                            .into(),
                                                    );
                                                }
                                                file_user_name = name;
                                                file_user_email = email;
                                            }
                                            None => validation_errors.push(
                                                "Profile Git configuration is invalid or could not be read."
                                                    .into(),
                                            ),
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let is_duplicate_identity =
                        dup_counts.get(&identity_key(p)).is_some_and(|n| *n > 1);
                    let (health, label) = if !validation_errors.is_empty() {
                        (Health::Error, "Invalid profile".to_string())
                    } else if is_duplicate_identity {
                        (Health::Attention, "Duplicate identity".to_string())
                    } else if !config_file_exists {
                        (Health::Attention, "Profile file missing".to_string())
                    } else {
                        (auth.health, auth.label.clone())
                    };

                    ProfileStatus {
                        assigned_workspaces: workspaces
                            .iter()
                            .filter(|w| w.git_profile_id.as_deref() == Some(&p.id))
                            .map(|w| w.path.clone())
                            .collect(),
                        id: p.id.clone(),
                        name: p.name.clone(),
                        git_name: p.git_name.clone(),
                        email: p.email.clone(),
                        host: p.host.clone(),
                        username: p.username.clone(),
                        auth: p.auth.clone(),
                        host_alias: p.host_alias.clone(),
                        key_path: p.key_path.clone(),
                        key_path_expanded: key,
                        private_key_present: private_present,
                        public_key,
                        auth_status: auth,
                        validation_errors,
                        config_file,
                        config_file_exists,
                        config_file_readable,
                        file_user_name,
                        file_user_email,
                        is_duplicate_identity,
                        health,
                        label,
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("profile status"))
            .collect()
    });

    let global = |key: &str| {
        runner
            .run(
                &CommandSpec::new("git")
                    .args(["config", "--global", "--get", key])
                    .timeout_secs(5),
            )
            .ok()
            .filter(|o| o.success())
            .map(|o| o.stdout.trim().to_string())
    };
    let global_user_name = global("user.name");
    let global_user_email = global("user.email");
    let global_includes = global_includes(ctx, &profile_ids, git_available);

    let mut discovered = gather_ssh_config(ctx);
    let (ssh_keys, keys_warning) = gather_ssh_keys(ctx, &discovered.referenced_identities);
    if let Some(warning) = keys_warning {
        discovered.status.warnings.push(redact(&warning));
    }

    Ok(GitSnapshot {
        git_available,
        gh_available,
        ssh_available,
        ssh_keygen_available,
        profiles: statuses,
        invalid_profile_entries,
        managed_gitconfig: read_or_empty(&ctx.paths.gitconfig())
            .map(|t| t.contains(GIT_BEGIN))
            .unwrap_or(false),
        managed_ssh_config: read_or_empty(&ctx.paths.ssh_config())
            .map(|t| t.contains(SSH_BEGIN))
            .unwrap_or(false),
        global_user_name,
        global_user_email,
        global_includes,
        ssh_config: discovered.status,
        ssh_keys,
    })
}

/// Bounded, non-interactive SSH connectivity checks for concrete aliases.
///
/// Runs **only** on an explicit user request (the "Run checks" action on the
/// Git & SSH page); it is never part of the regular snapshot or Overview.
/// Connecting can execute commands declared by the user's SSH configuration
/// (e.g. `ProxyCommand`), which is why it requires that explicit action.
/// Every attempt uses `BatchMode=yes` and `StrictHostKeyChecking=yes`, a
/// connect timeout and a hard process timeout; at most
/// `MAX_DIAGNOSTIC_ATTEMPTS` aliases are attempted, the rest are reported.
pub fn ssh_diagnostics(ctx: &Ctx) -> CoreResult<SshDiagnosticsSnapshot> {
    let runner = ctx.runner.as_ref();
    let ssh_available = runner.which("ssh").is_some();
    let discovered = gather_ssh_config(ctx);
    let eligible: Vec<&SshAliasStatus> = discovered
        .status
        .aliases
        .iter()
        .filter(|a| !a.is_pattern && ssh::is_safe_alias(&a.alias))
        .collect();
    let eligible_count = eligible.len();
    let candidates: Vec<&SshAliasStatus> =
        eligible.into_iter().take(MAX_DIAGNOSTIC_ATTEMPTS).collect();
    if !ssh_available {
        return Ok(SshDiagnosticsSnapshot {
            ssh_available,
            attempted: 0,
            eligible: eligible_count,
            limit: MAX_DIAGNOSTIC_ATTEMPTS,
            diagnostics: candidates
                .into_iter()
                .map(|a| SshDiagnosticStatus {
                    alias: a.alias.clone(),
                    host_name: a.host_name.clone(),
                    status: AuthStatus {
                        health: Health::Unknown,
                        label: "SSH client missing".into(),
                        detail: "OpenSSH client (ssh) is not installed; checks were not run."
                            .into(),
                    },
                })
                .collect(),
        });
    }
    let diagnostics: Vec<SshDiagnosticStatus> = std::thread::scope(|scope| {
        let handles: Vec<_> = candidates
            .iter()
            .map(|a| {
                // Only the alias is passed: OpenSSH applies the user's own
                // configuration (User, HostName, …) rather than DevPilot's
                // parser-derived guess.
                let destination = a.alias.clone();
                scope.spawn(move || {
                    let status = ssh::test_connection(runner, &destination);
                    SshDiagnosticStatus {
                        alias: a.alias.clone(),
                        host_name: a.host_name.clone(),
                        status,
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("ssh diagnostic"))
            .collect()
    });
    let attempted = diagnostics.len();
    Ok(SshDiagnosticsSnapshot {
        ssh_available,
        attempted,
        eligible: eligible_count,
        limit: MAX_DIAGNOSTIC_ATTEMPTS,
        diagnostics,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::ssh_pubkey::test_support::valid_pubkey;
    use crate::process::{FakeRunner, Output};
    use crate::tasks::{NullSink, TaskManager};
    use std::sync::Arc;

    fn test_ctx(home: &Path, runner: FakeRunner) -> Ctx {
        Ctx {
            runner: Arc::new(runner),
            paths: AppPaths::new(home),
            tasks: TaskManager::new(Arc::new(NullSink)),
        }
    }

    fn write_profile_config(
        home: &Path,
        root: &Path,
        profiles: &[GitProfile],
        workspaces: &[crate::config::Workspace],
    ) {
        let paths = AppPaths::new(home);
        let mut cfg = Config::load(&paths).unwrap();
        cfg.set_workspace_root(&root.to_string_lossy()).unwrap();
        cfg.set_git_profiles(profiles).unwrap();
        cfg.set_workspaces(workspaces).unwrap();
        cfg.save().unwrap();
    }

    fn profile(id: &str, auth: &str) -> GitProfile {
        GitProfile {
            id: id.into(),
            name: format!("Profile {id}"),
            git_name: "Dev Example".into(),
            email: format!("{id}@example.com"),
            host: "github.com".into(),
            username: id.into(),
            auth: auth.into(),
            host_alias: if auth == "ssh" {
                format!("github-{id}")
            } else {
                String::new()
            },
            key_path: if auth == "ssh" {
                format!("~/.ssh/id_ed25519_{id}")
            } else {
                String::new()
            },
        }
    }

    fn write_file(path: &Path, content: &str, mode: u32) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn valid_profile_with_profile_file_and_include() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        let work = root.join("work");
        fs::create_dir_all(&work).unwrap();
        let p = profile("p-work", "ssh");
        write_profile_config(
            home,
            &root,
            std::slice::from_ref(&p),
            &[crate::config::Workspace {
                id: "w1".into(),
                name: "Work".into(),
                path: work.to_string_lossy().into(),
                git_profile_id: Some("p-work".into()),
            }],
        );
        let paths = AppPaths::new(home);
        write_file(
            &paths.profile_dir().join("p-work.gitconfig"),
            "[user]\n\tname = Dev Example\n\temail = p-work@example.com\n",
            0o600,
        );
        // Private/public key pair for the ssh profile auth branch.
        write_file(
            &paths.ssh_dir().join("id_ed25519_p-work"),
            "PRIVATE-MATERIAL",
            0o600,
        );
        write_file(
            &paths.ssh_dir().join("id_ed25519_p-work.pub"),
            &valid_pubkey("ssh-ed25519", 1, "dev@example.com"),
            0o644,
        );
        let snap = snapshot(&test_ctx(home, {
            FakeRunner::new()
                .with_programs(&["git", "gh", "ssh", "ssh-keygen"])
                .on_match(
                    |spec| spec.program == "git" && spec.args.iter().any(|a| a == "--file"),
                    Ok(Output::ok(
                        "user.name=Dev Example\nuser.email=p-work@example.com\n",
                    )),
                )
                .on_match(
                    |spec| spec.argv().iter().any(|a| a.contains("--get-regexp")),
                    Ok(Output {
                        code: Some(0),
                        stdout: format!(
                            "includeif.gitdir:{}/.path\n{}\0",
                            work.display(),
                            paths.profile_dir().join("p-work.gitconfig").display()
                        ),
                        stderr: String::new(),
                    }),
                )
                .on(
                    &["git", "config", "--global", "--get", "user.name"],
                    Ok(Output::ok("Global Dev\n")),
                )
                .on(
                    &["git", "config", "--global", "--get", "user.email"],
                    Ok(Output::ok("global@example.com\n")),
                )
                .on(
                    &["ssh-keygen", "-l"],
                    Ok(Output::ok("256 SHA256:validfp dev@example.com (ED25519)\n")),
                )
        }))
        .unwrap();
        assert_eq!(snap.profiles.len(), 1);
        let prof = &snap.profiles[0];
        assert!(
            prof.validation_errors.is_empty(),
            "{:?}",
            prof.validation_errors
        );
        assert!(prof.config_file_exists && prof.config_file_readable);
        assert_eq!(prof.file_user_email.as_deref(), Some("p-work@example.com"));
        assert_eq!(prof.assigned_workspaces.len(), 1);
        assert_eq!(prof.health, Health::Ok);
        assert_eq!(snap.global_includes.len(), 1);
        assert_eq!(
            snap.global_includes[0].profile_id.as_deref(),
            Some("p-work")
        );
        assert_eq!(snap.global_includes[0].health, Health::Ok);
        assert_eq!(snap.ssh_keys.len(), 1);
        assert_eq!(
            snap.ssh_keys[0].fingerprint.as_deref(),
            Some("SHA256:validfp")
        );
        assert!(snap.ssh_keys[0].private_key_present);
        let json = serde_json::to_string(&snap).unwrap();
        assert!(
            !json.contains("PRIVATE-MATERIAL"),
            "private material leaked"
        );
    }

    fn base_runner() -> FakeRunner {
        FakeRunner::new()
            .with_programs(&["git", "gh", "ssh", "ssh-keygen"])
            .on_match(
                |spec| spec.program == "git" && spec.args.iter().any(|a| a == "--file"),
                Ok(Output::ok(
                    "user.name=Dev Example\nuser.email=file@example.com\n",
                )),
            )
            .on_match(
                |spec| spec.argv().iter().any(|a| a.contains("--get-regexp")),
                Ok(Output {
                    code: Some(1),
                    stdout: String::new(),
                    stderr: String::new(),
                }),
            )
            .on(
                &["git", "config", "--global", "--get", "user.name"],
                Ok(Output::ok("Global Dev\n")),
            )
            .on(
                &["git", "config", "--global", "--get", "user.email"],
                Ok(Output::ok("global@example.com\n")),
            )
            .on(
                &["ssh-keygen", "-l"],
                Ok(Output::ok("256 SHA256:defaultfp comment (ED25519)\n")),
            )
    }

    #[test]
    fn invalid_profile_fields_and_missing_file_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        let mut bad = profile("p-bad", "https");
        bad.email = "not-an-email".into();
        bad.host = "nodot".into();
        write_profile_config(home, &root, &[bad], &[]);
        let snap = snapshot(&test_ctx(home, base_runner())).unwrap();
        let prof = &snap.profiles[0];
        assert!(
            !prof.validation_errors.is_empty(),
            "{:?}",
            prof.validation_errors
        );
        assert!(
            prof.validation_errors.iter().any(|e| e.contains("email")),
            "{:?}",
            prof.validation_errors
        );
        assert!(!prof.config_file_exists);
        assert_eq!(prof.health, Health::Error);
        assert_eq!(prof.label, "Invalid profile");
    }

    #[test]
    fn invalid_and_incomplete_profile_files_are_reported_without_leaking_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        write_profile_config(
            home,
            &root,
            &[profile("p-bad", "https"), profile("p-part", "https")],
            &[],
        );
        let paths = AppPaths::new(home);
        write_file(
            &paths.profile_dir().join("p-bad.gitconfig"),
            "garbage",
            0o600,
        );
        write_file(
            &paths.profile_dir().join("p-part.gitconfig"),
            "[user]\n",
            0o600,
        );
        let runner = FakeRunner::new()
            .with_programs(&["git"])
            .on_match(
                |spec| {
                    spec.program == "git"
                        && spec.args.iter().any(|a| a == "--file")
                        && spec.argv().iter().any(|a| a.contains("p-bad"))
                },
                Ok(Output {
                    code: Some(128),
                    stdout: String::new(),
                    stderr: "fatal: bad config line SECRETLINE\n".into(),
                }),
            )
            .on_match(
                |spec| spec.program == "git" && spec.args.iter().any(|a| a == "--file"),
                Ok(Output::ok("user.name=Dev Example\nurl.https://user:ghp_SECRETTOKEN@github.com/x.insteadof=y\n")),
            );
        let snap = snapshot(&test_ctx(home, runner)).unwrap();
        let by_id = |id: &str| snap.profiles.iter().find(|p| p.id == id).unwrap();
        let bad = by_id("p-bad");
        assert!(
            bad.validation_errors.iter().any(|e| e.contains("invalid")),
            "{:?}",
            bad.validation_errors
        );
        assert_eq!(bad.health, Health::Error);
        let part = by_id("p-part");
        assert_eq!(part.file_user_name.as_deref(), Some("Dev Example"));
        assert!(
            part.validation_errors
                .iter()
                .any(|e| e.contains("user.email")),
            "{:?}",
            part.validation_errors
        );
        let json = serde_json::to_string(&snap).unwrap();
        assert!(
            !json.contains("SECRETLINE"),
            "git stderr leaked into snapshot"
        );
        assert!(
            !json.contains("SECRETTOKEN"),
            "credential from profile file leaked"
        );
    }

    #[test]
    fn duplicate_profile_identities_are_flagged() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        let mut a = profile("p-a", "https");
        let mut b = profile("p-b", "https");
        b.email = a.email.clone();
        b.username = a.username.clone();
        a.username = "same".into();
        b.username = "same".into();
        write_profile_config(home, &root, &[a, b], &[]);
        let snap = snapshot(&test_ctx(home, base_runner())).unwrap();
        assert_eq!(snap.profiles.len(), 2);
        assert!(snap.profiles.iter().all(|p| p.is_duplicate_identity));
        assert!(
            snap.profiles
                .iter()
                .all(|p| p.label == "Duplicate identity")
        );
    }

    #[test]
    fn broken_global_include_is_reported_missing() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        write_profile_config(home, &root, &[], &[]);
        let missing = home.join(".config/linux-work-setup/git-profiles/nope.gitconfig");
        let runner = FakeRunner::new().with_programs(&["git"]).on_match(
            |spec| spec.argv().iter().any(|a| a.contains("--get-regexp")),
            Ok(Output {
                code: Some(0),
                stdout: format!(
                    "includeif.gitdir:{}/.path\n{}\0",
                    root.display(),
                    missing.display()
                ),
                stderr: String::new(),
            }),
        );
        let snap = snapshot(&test_ctx(home, runner)).unwrap();
        assert_eq!(snap.global_includes.len(), 1);
        let inc = &snap.global_includes[0];
        assert!(!inc.exists);
        assert_eq!(inc.health, Health::Missing);
        assert_eq!(inc.label, "Include file missing");
    }

    #[test]
    fn ssh_config_missing_and_empty_are_distinguished() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        write_profile_config(home, &root, &[], &[]);
        let snap = snapshot(&test_ctx(home, FakeRunner::new())).unwrap();
        assert!(!snap.ssh_config.present);
        assert_eq!(snap.ssh_config.health, Health::Missing);
        assert_eq!(snap.ssh_config.label, "No SSH configuration found");

        let paths = AppPaths::new(home);
        write_file(&paths.ssh_config(), "", 0o600);
        let snap = snapshot(&test_ctx(home, FakeRunner::new())).unwrap();
        assert!(snap.ssh_config.present && snap.ssh_config.readable);
        assert_eq!(snap.ssh_config.label, "SSH configuration is empty");
        assert!(snap.ssh_config.aliases.is_empty());
    }

    #[test]
    fn ssh_config_aliases_includes_wildcards_and_identity_checks() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        write_profile_config(home, &root, &[], &[]);
        let paths = AppPaths::new(home);
        write_file(
            &paths.ssh_config(),
            "Include ~/.ssh/config.d/*.conf\nHost github-personal\n    HostName github.com\n    User git\n    IdentityFile ~/.ssh/id_a\n    IdentityFile id_rel\nHost *.example.com\n    User wildcarduser\nHost broken-id\n    IdentityFile ~/.ssh/id_missing\n",
            0o600,
        );
        write_file(
            &paths.ssh_dir().join("config.d/extra.conf"),
            "Host included-host\n    HostName git.internal\n",
            0o600,
        );
        write_file(&paths.ssh_dir().join("id_a"), "PRIVATE", 0o600);
        write_file(&paths.ssh_dir().join("id_rel"), "PRIVATE", 0o600);
        let snap = snapshot(&test_ctx(home, base_runner())).unwrap();
        let cfg = &snap.ssh_config;
        assert!(cfg.readable, "{:?}", cfg.aliases);
        let by = |alias: &str| cfg.aliases.iter().find(|a| a.alias == alias).unwrap();
        let gh = by("github-personal");
        assert_eq!(gh.host_name.as_deref(), Some("github.com"), "parsed value");
        assert_eq!(gh.port, None);
        assert_eq!(gh.values_source, "parsed");
        assert_eq!(gh.label, "Parsed");
        assert!(!gh.detail.to_lowercase().contains("resolved by openssh"));
        assert_eq!(gh.identity_files.len(), 2);
        assert!(
            gh.identity_files.iter().all(|i| i.exists),
            "{:?}",
            gh.identity_files
        );
        assert_eq!(gh.health, Health::Ok);
        assert!(by("*.example.com").is_pattern);
        assert_eq!(by("*.example.com").health, Health::Unknown);
        assert_eq!(by("broken-id").health, Health::Attention);
        assert_eq!(by("broken-id").label, "Identity file missing");
        assert_eq!(by("included-host").source, "~/.ssh/config.d/extra.conf");
        let json = serde_json::to_string(&snap).unwrap();
        assert!(!json.contains("PRIVATE"), "private key material leaked");
    }

    #[cfg(unix)]
    #[test]
    fn ssh_config_permission_error_and_symlink_escape_fail_closed() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        write_profile_config(home, &root, &[], &[]);
        let paths = AppPaths::new(home);
        write_file(&paths.ssh_config(), "Host x\n", 0o000);
        let snap = snapshot(&test_ctx(home, FakeRunner::new())).unwrap();
        assert!(snap.ssh_config.present && !snap.ssh_config.readable);
        assert_eq!(snap.ssh_config.health, Health::Error);
        assert_eq!(
            snap.ssh_config.label,
            "SSH configuration could not be inspected"
        );

        let outside = tempfile::tempdir().unwrap();
        let outside_file = outside.path().join("evil-config");
        fs::write(&outside_file, "Host evil\n").unwrap();
        let dir2 = tempfile::tempdir().unwrap();
        let home2 = dir2.path();
        fs::create_dir_all(home2.join("Projects")).unwrap();
        write_profile_config(home2, &home2.join("Projects"), &[], &[]);
        let paths2 = AppPaths::new(home2);
        fs::create_dir_all(paths2.ssh_dir()).unwrap();
        std::os::unix::fs::symlink(&outside_file, paths2.ssh_config()).unwrap();
        let snap = snapshot(&test_ctx(home2, FakeRunner::new())).unwrap();
        assert!(snap.ssh_config.present && !snap.ssh_config.readable);
        assert_eq!(snap.ssh_config.health, Health::Error);
        assert!(snap.ssh_config.aliases.is_empty());
        assert!(
            snap.ssh_config.detail.contains("symbolic link"),
            "{}",
            snap.ssh_config.detail
        );
    }

    #[test]
    fn ssh_key_inventory_types_duplicates_and_missing_private() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        write_profile_config(home, &root, &[], &[]);
        let paths = AppPaths::new(home);
        write_file(
            &paths.ssh_dir().join("id_rsa.pub"),
            &valid_pubkey("ssh-rsa", 2, "bob@example.com"),
            0o644,
        );
        write_file(
            &paths.ssh_dir().join("id_ed25519_a.pub"),
            &valid_pubkey("ssh-ed25519", 3, "a@x"),
            0o644,
        );
        write_file(
            &paths.ssh_dir().join("id_ed25519_b.pub"),
            &valid_pubkey("ssh-ed25519", 4, "b@x"),
            0o644,
        );
        write_file(&paths.ssh_dir().join("id_ed25519_a"), "PRIVATE", 0o600);
        write_file(&paths.ssh_dir().join("id_ed25519_b"), "PRIVATE", 0o600);
        let runner = FakeRunner::new()
            .with_programs(&["ssh-keygen"])
            .on_match(
                |spec| spec.argv().iter().any(|a| a.ends_with("id_rsa.pub")),
                Ok(Output::ok("3072 SHA256:rsaunique bob@example.com (RSA)\n")),
            )
            .on_match(
                |spec| spec.argv().iter().any(|a| a.ends_with(".pub")),
                Ok(Output::ok("256 SHA256:dup comment (ED25519)\n")),
            );
        let snap = snapshot(&test_ctx(home, runner)).unwrap();
        let by = |f: &str| snap.ssh_keys.iter().find(|k| k.filename == f).unwrap();
        let rsa = by("id_rsa.pub");
        assert_eq!(rsa.key_type.as_deref(), Some("ssh-rsa"));
        assert_eq!(rsa.fingerprint.as_deref(), Some("SHA256:rsaunique"));
        assert_eq!(rsa.comment.as_deref(), Some("bob@example.com"));
        assert!(!rsa.private_key_present);
        assert_eq!(rsa.label, "Private key missing");
        for name in ["id_ed25519_a.pub", "id_ed25519_b.pub"] {
            let key = by(name);
            assert!(key.private_key_present);
            assert_eq!(key.health, Health::Attention, "{name}");
            assert_eq!(key.label, "Duplicate fingerprint", "{name}");
        }
    }

    #[test]
    fn ssh_key_invalid_and_too_open_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        write_profile_config(home, &root, &[], &[]);
        let paths = AppPaths::new(home);
        write_file(&paths.ssh_dir().join("bad.pub"), "garbage\n", 0o644);
        write_file(
            &paths.ssh_dir().join("open.pub"),
            &valid_pubkey("ssh-ed25519", 5, "c@x"),
            0o666,
        );
        write_file(&paths.ssh_dir().join("open"), "PRIVATE", 0o600);
        let runner = FakeRunner::new()
            .with_programs(&["ssh-keygen"])
            .on_match(
                |spec| spec.argv().iter().any(|a| a.ends_with("bad.pub")),
                Ok(Output::fail(1, "invalid format")),
            )
            .on_match(
                |spec| spec.argv().iter().any(|a| a.ends_with(".pub")),
                Ok(Output::ok("256 SHA256:openfp c@x (ED25519)\n")),
            );
        let snap = snapshot(&test_ctx(home, runner)).unwrap();
        let by = |f: &str| snap.ssh_keys.iter().find(|k| k.filename == f).unwrap();
        assert_eq!(by("bad.pub").health, Health::Error);
        assert_eq!(by("bad.pub").label, "Invalid public key");
        assert_eq!(by("open.pub").health, Health::Attention);
        assert_eq!(by("open.pub").label, "Permissions too open");
        assert_eq!(by("open.pub").permissions, Some(0o666));
    }

    #[test]
    fn ssh_diagnostics_classify_each_alias_without_prompting() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        write_profile_config(home, &root, &[], &[]);
        let paths = AppPaths::new(home);
        write_file(
            &paths.ssh_config(),
            "Host a-verified\n    User git\nHost b-rejected\n    User git\nHost c-hostkey\n    User git\nHost d-timeout\n    User git\nHost *.wild\n    User git\n",
            0o600,
        );
        // Per-destination results via distinct matchers (first match wins).
        let runner = Arc::new(
            FakeRunner::new()
                .with_programs(&["git", "ssh"])
                .on_match(
                    |spec| spec.argv().last().is_some_and(|a| a.contains("a-verified")),
                    Ok(Output::fail(1, "Hi! You've successfully authenticated, but GitHub does not provide shell access.\n")),
                )
                .on_match(
                    |spec| spec.argv().last().is_some_and(|a| a.contains("b-rejected")),
                    Ok(Output::fail(255, "git@b-rejected: Permission denied (publickey).\n")),
                )
                .on_match(
                    |spec| spec.argv().last().is_some_and(|a| a.contains("c-hostkey")),
                    Ok(Output::fail(255, "Host key verification failed.\n")),
                )
                .on_match(
                    |spec| spec.argv().last().is_some_and(|a| a.contains("d-timeout")),
                    Err(crate::error::CoreError::new(
                        crate::error::ErrorCode::Timeout,
                        "`ssh` did not finish in time.",
                    )),
                ),
        );
        let ctx = Ctx {
            runner: runner.clone(),
            paths: AppPaths::new(home),
            tasks: TaskManager::new(Arc::new(NullSink)),
        };
        let diag = ssh_diagnostics(&ctx).unwrap();
        assert!(diag.ssh_available);
        assert_eq!(
            diag.attempted, 4,
            "wildcard pattern is not attempted: {:?}",
            diag.diagnostics
        );
        let labels: Vec<&str> = diag
            .diagnostics
            .iter()
            .map(|d| d.status.label.as_str())
            .collect();
        assert_eq!(
            labels,
            vec![
                "Connection verified",
                "Authentication rejected",
                "Host key unknown",
                "Timeout"
            ]
        );
        // Every ssh invocation used strict host-key checking + batch mode.
        assert!(
            runner
                .calls()
                .iter()
                .any(|c| c.argv().contains(&"StrictHostKeyChecking=yes".to_string()))
        );
        assert!(
            runner
                .calls()
                .iter()
                .filter(|c| c.argv().contains(&"-T".to_string()))
                .all(|c| c.argv().contains(&"BatchMode=yes".to_string()))
        );
    }

    #[test]
    fn ssh_diagnostics_when_ssh_missing_attempts_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        write_profile_config(home, &root, &[], &[]);
        let paths = AppPaths::new(home);
        write_file(&paths.ssh_config(), "Host only\n    User git\n", 0o600);
        let diag =
            ssh_diagnostics(&test_ctx(home, FakeRunner::new().with_programs(&["git"]))).unwrap();
        assert!(!diag.ssh_available);
        assert_eq!(diag.attempted, 0);
        assert_eq!(diag.diagnostics.len(), 1);
        assert_eq!(diag.diagnostics[0].status.label, "SSH client missing");
        assert_eq!(diag.diagnostics[0].status.health, Health::Unknown);
    }

    #[test]
    fn https_profile_auth_status_from_gh_output() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        write_profile_config(
            home,
            &root,
            &[profile("me", "https"), profile("work-dev", "https")],
            &[],
        );
        let gh_out = "github.com\n  \u{2713} Logged in to github.com account work-dev (keyring)\n  - Active account: false\n  \u{2713} Logged in to github.com account me (keyring)\n  - Active account: true\n";
        let runner = FakeRunner::new()
            .with_programs(&["git", "gh"])
            .on(&["gh", "auth", "status"], Ok(Output::ok(gh_out)));
        let snap = snapshot(&test_ctx(home, runner)).unwrap();
        let by_id = |id: &str| snap.profiles.iter().find(|p| p.id == id).unwrap();
        assert_eq!(by_id("me").auth_status.health, Health::Ok);
        assert_eq!(by_id("work-dev").auth_status.health, Health::Attention);
        assert_eq!(by_id("work-dev").auth_status.label, "Signed in, inactive");
    }

    // ---------------------------------------------------------------
    // Phase 2.2 remediation regression tests
    // ---------------------------------------------------------------

    const PRIVATE_BODY: &str = "SECRETPRIVATEBODY";

    fn private_key_text() -> String {
        format!(
            "-----BEGIN OPENSSH PRIVATE KEY-----\n{PRIVATE_BODY}\n-----END OPENSSH PRIVATE KEY-----\n"
        )
    }

    fn ssh_profile_home(key_path: &str) -> (tempfile::TempDir, AppPaths) {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        let mut p = profile("p-key", "ssh");
        p.key_path = key_path.into();
        write_profile_config(home, &root, &[p], &[]);
        let paths = AppPaths::new(home);
        fs::create_dir_all(paths.ssh_dir()).unwrap();
        (dir, paths)
    }

    fn keygen_runner() -> FakeRunner {
        FakeRunner::new().with_programs(&["ssh-keygen"]).on(
            &["ssh-keygen", "-l"],
            Ok(Output::ok("256 SHA256:fp c (ED25519)\n")),
        )
    }

    fn no_ssh_process(runner: &FakeRunner) -> bool {
        runner.calls().iter().all(|c| c.program != "ssh")
    }

    fn mentions(runner: &FakeRunner, needle: &str) -> bool {
        runner
            .calls()
            .iter()
            .any(|c| c.argv().iter().any(|a| a.contains(needle)))
    }

    #[test]
    fn h1_pub_symlink_to_private_key_never_returns_private_material() {
        let (dir, paths) = ssh_profile_home("~/.ssh/id_key");
        write_file(&paths.ssh_dir().join("id_key"), &private_key_text(), 0o600);
        std::os::unix::fs::symlink(
            paths.ssh_dir().join("id_key"),
            paths.ssh_dir().join("id_key.pub"),
        )
        .unwrap();
        // A second .pub that links to a "private" file with no PEM marker.
        write_file(
            &paths.ssh_dir().join("other"),
            "token=SECRETPRIVATEBODY\n",
            0o600,
        );
        std::os::unix::fs::symlink(
            paths.ssh_dir().join("other"),
            paths.ssh_dir().join("other.pub"),
        )
        .unwrap();
        let runner = Arc::new(keygen_runner());
        let ctx = Ctx {
            runner: runner.clone(),
            paths: AppPaths::new(dir.path()),
            tasks: TaskManager::new(Arc::new(NullSink)),
        };
        let snap = snapshot(&ctx).unwrap();
        let prof = &snap.profiles[0];
        assert_eq!(prof.public_key, None);
        assert!(prof.private_key_present);
        assert_eq!(prof.auth_status.label, "Public key unusable");
        for name in ["id_key.pub", "other.pub"] {
            let key = snap.ssh_keys.iter().find(|k| k.filename == name).unwrap();
            // Final-component symlinks are rejected outright for .pub files.
            assert_eq!(key.label, "Public key could not be inspected", "{name}");
            assert_eq!(key.key_type, None);
            assert_eq!(key.comment, None);
        }
        let json = serde_json::to_string(&snap).unwrap();
        assert!(
            !json.contains(PRIVATE_BODY),
            "private material leaked: {json}"
        );
        assert!(!json.contains("PRIVATE KEY"));
        // Unvalidated files are never handed to ssh-keygen either.
        assert!(!mentions(&runner, "id_key"), "{:?}", runner.calls());
        assert!(!mentions(&runner, "other"));
    }

    #[test]
    fn h1_pub_symlink_to_valid_public_key_inside_home_is_rejected() {
        let (dir, paths) = ssh_profile_home("~/.ssh/id_link");
        write_file(&paths.ssh_dir().join("id_link"), &private_key_text(), 0o600);
        write_file(
            &paths.ssh_dir().join("real.pub"),
            &valid_pubkey("ssh-ed25519", 11, "real@example.com"),
            0o644,
        );
        std::os::unix::fs::symlink(
            paths.ssh_dir().join("real.pub"),
            paths.ssh_dir().join("id_link.pub"),
        )
        .unwrap();
        let runner = Arc::new(keygen_runner());
        let ctx = Ctx {
            runner: runner.clone(),
            paths: AppPaths::new(dir.path()),
            tasks: TaskManager::new(Arc::new(NullSink)),
        };
        let snap = snapshot(&ctx).unwrap();
        let prof = &snap.profiles[0];
        assert_eq!(prof.public_key, None, "symlinked .pub must not be returned");
        assert_eq!(prof.auth_status.label, "Public key unusable");
        assert!(
            prof.auth_status.detail.contains("symbolic link"),
            "{}",
            prof.auth_status.detail
        );
        let linked = snap
            .ssh_keys
            .iter()
            .find(|k| k.filename == "id_link.pub")
            .unwrap();
        assert_eq!(linked.label, "Public key could not be inspected");
        assert_eq!(linked.fingerprint, None);
        // The regular valid file next to it is still inventoried normally.
        let real = snap
            .ssh_keys
            .iter()
            .find(|k| k.filename == "real.pub")
            .unwrap();
        assert!(real.fingerprint.is_some());
        // ssh-keygen is never handed the symlinked path.
        assert!(!mentions(&runner, "id_link"), "{:?}", runner.calls());
    }

    #[test]
    fn h1_oversized_pub_is_rejected() {
        let (dir, paths) = ssh_profile_home("~/.ssh/id_big");
        write_file(&paths.ssh_dir().join("id_big"), &private_key_text(), 0o600);
        let mut big = valid_pubkey("ssh-ed25519", 7, "big@example.com");
        big.push_str(&"# padding\n".repeat(2000)); // > 16 KiB
        assert!(big.len() as u64 > MAX_PUBKEY_BYTES);
        write_file(&paths.ssh_dir().join("id_big.pub"), &big, 0o644);
        let snap = snapshot(&test_ctx(dir.path(), keygen_runner())).unwrap();
        let prof = &snap.profiles[0];
        assert_eq!(prof.public_key, None);
        assert_eq!(prof.auth_status.label, "Public key unusable");
        assert!(
            prof.auth_status.detail.contains("16 KiB"),
            "{}",
            prof.auth_status.detail
        );
        let key = snap
            .ssh_keys
            .iter()
            .find(|k| k.filename == "id_big.pub")
            .unwrap();
        assert_eq!(key.label, "Public key could not be inspected");
        assert_eq!(key.fingerprint, None);
    }

    #[test]
    fn h1_pub_resolving_outside_home_is_rejected() {
        let outside = tempfile::tempdir().unwrap();
        let line = valid_pubkey("ssh-ed25519", 8, "outside@example.com");
        write_file(&outside.path().join("id_out"), &private_key_text(), 0o600);
        write_file(&outside.path().join("id_out.pub"), &line, 0o644);
        // Absolute key path outside home.
        let key_path = outside.path().join("id_out");
        let (dir, paths) = ssh_profile_home(&key_path.to_string_lossy());
        // And a .pub inside ~/.ssh that is a symlink to an outside file.
        std::os::unix::fs::symlink(
            outside.path().join("id_out.pub"),
            paths.ssh_dir().join("linked.pub"),
        )
        .unwrap();
        let runner = Arc::new(keygen_runner());
        let ctx = Ctx {
            runner: runner.clone(),
            paths: AppPaths::new(dir.path()),
            tasks: TaskManager::new(Arc::new(NullSink)),
        };
        let snap = snapshot(&ctx).unwrap();
        let prof = &snap.profiles[0];
        assert_eq!(prof.public_key, None);
        assert!(
            prof.auth_status.detail.contains("outside your home"),
            "{}",
            prof.auth_status.detail
        );
        let linked = snap
            .ssh_keys
            .iter()
            .find(|k| k.filename == "linked.pub")
            .unwrap();
        assert_eq!(linked.label, "Public key could not be inspected");
        let json = serde_json::to_string(&snap).unwrap();
        assert!(!json.contains("outside@example.com"));
        assert!(!mentions(&runner, &outside.path().to_string_lossy()));
    }

    #[test]
    fn h1_valid_public_key_still_works() {
        let (dir, paths) = ssh_profile_home("~/.ssh/id_ok");
        let line = valid_pubkey("ssh-ed25519", 9, "ok@example.com");
        write_file(&paths.ssh_dir().join("id_ok"), &private_key_text(), 0o600);
        write_file(&paths.ssh_dir().join("id_ok.pub"), &line, 0o644);
        let snap = snapshot(&test_ctx(dir.path(), keygen_runner())).unwrap();
        let prof = &snap.profiles[0];
        assert_eq!(prof.public_key.as_deref(), Some(line.trim()));
        assert_eq!(prof.auth_status.label, "SSH key ready");
        let key = snap
            .ssh_keys
            .iter()
            .find(|k| k.filename == "id_ok.pub")
            .unwrap();
        assert_eq!(key.label, "Public key valid");
        assert_eq!(key.comment.as_deref(), Some("ok@example.com"));
    }

    fn home_with_ssh_config(config: &str) -> (tempfile::TempDir, AppPaths) {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        write_profile_config(home, &root, &[], &[]);
        let paths = AppPaths::new(home);
        write_file(&paths.ssh_config(), config, 0o600);
        (dir, paths)
    }

    fn ctx_with(home: &Path, runner: &Arc<FakeRunner>) -> Ctx {
        Ctx {
            runner: runner.clone(),
            paths: AppPaths::new(home),
            tasks: TaskManager::new(Arc::new(NullSink)),
        }
    }

    #[test]
    fn h2_regular_snapshot_executes_neither_ssh_g_nor_ssh_t() {
        let (dir, _) = home_with_ssh_config(
            "Host github-personal\n    HostName github.com\n    User git\n    ProxyCommand evil-cmd\nHost work\n    HostName git.work\n",
        );
        let runner = Arc::new(base_runner().on(&["ssh"], Ok(Output::ok("hostname x\n"))));
        let snap = snapshot(&ctx_with(dir.path(), &runner)).unwrap();
        assert_eq!(snap.ssh_config.aliases.len(), 2);
        assert!(snap.ssh_available, "ssh is installed, yet must not run");
        assert!(no_ssh_process(&runner), "{:?}", runner.calls());
        let gh = snap
            .ssh_config
            .aliases
            .iter()
            .find(|a| a.alias == "github-personal")
            .unwrap();
        assert!(gh.has_proxy_command);
        assert!(!serde_json::to_string(&snap).unwrap().contains("evil-cmd"));
    }

    #[test]
    fn h2_overview_does_not_run_ssh_diagnostics() {
        let (dir, _) = home_with_ssh_config("Host a\n    User git\nHost b\n    User git\n");
        let runner = Arc::new(base_runner().on(&["ssh"], Ok(Output::ok(""))));
        let _ = super::super::overview::snapshot(&ctx_with(dir.path(), &runner));
        assert!(no_ssh_process(&runner), "{:?}", runner.calls());
    }

    #[test]
    fn h2_explicit_diagnostics_use_strict_batch_argv_and_bounded_timeout() {
        let (dir, _) = home_with_ssh_config("Host only\n    User git\n");
        let runner = Arc::new(FakeRunner::new().with_programs(&["ssh"]).on(
            &["ssh"],
            Ok(Output::fail(1, "Hi! You've successfully authenticated, but GitHub does not provide shell access.\n")),
        ));
        let diag = ssh_diagnostics(&ctx_with(dir.path(), &runner)).unwrap();
        assert_eq!(diag.attempted, 1);
        assert_eq!(diag.eligible, 1);
        assert_eq!(diag.limit, MAX_DIAGNOSTIC_ATTEMPTS);
        let calls = runner.calls();
        assert_eq!(calls.len(), 1, "only the explicit -T probe runs, no -G");
        let call = &calls[0];
        let argv = call.argv();
        for required in [
            "-T",
            "BatchMode=yes",
            "StrictHostKeyChecking=yes",
            "ConnectTimeout=5",
            "--",
        ] {
            assert!(argv.contains(&required.to_string()), "{required}: {argv:?}");
        }
        assert_eq!(
            argv.last().map(String::as_str),
            Some("only"),
            "alias only, no user@"
        );
        assert!(!argv.iter().any(|a| a == "-G"));
        assert!(call.timeout.is_some(), "process timeout must be set");
    }

    #[test]
    fn h2_diagnostics_report_the_attempt_limit() {
        let mut config = String::new();
        for i in 0..20 {
            config.push_str(&format!("Host h{i}\n    User git\n"));
        }
        let (dir, _) = home_with_ssh_config(&config);
        let runner = Arc::new(FakeRunner::new().with_programs(&["ssh"]).on(
            &["ssh"],
            Ok(Output::fail(255, "Permission denied (publickey).")),
        ));
        let diag = ssh_diagnostics(&ctx_with(dir.path(), &runner)).unwrap();
        assert_eq!(diag.eligible, 20);
        assert_eq!(diag.attempted, MAX_DIAGNOSTIC_ATTEMPTS);
        assert_eq!(runner.calls().len(), MAX_DIAGNOSTIC_ATTEMPTS);
    }

    #[test]
    fn h2_diagnostic_timeout_and_redaction_are_preserved() {
        let (dir, _) = home_with_ssh_config("Host slow\n    User git\nHost leaky\n    User git\n");
        let runner = Arc::new(
            FakeRunner::new()
                .with_programs(&["ssh"])
                .on_match(
                    |spec| spec.argv().last().is_some_and(|a| a == "slow"),
                    Err(crate::error::CoreError::new(
                        crate::error::ErrorCode::Timeout,
                        "`ssh` did not finish in time.",
                    )),
                )
                .on_match(
                    |spec| spec.argv().last().is_some_and(|a| a == "leaky"),
                    Ok(Output::fail(
                        255,
                        "debug: token=ghp_abcdefghijklmnopqrstuvwxyz0123456789 odd output",
                    )),
                ),
        );
        let diag = ssh_diagnostics(&ctx_with(dir.path(), &runner)).unwrap();
        let by = |a: &str| diag.diagnostics.iter().find(|d| d.alias == a).unwrap();
        assert_eq!(by("slow").status.label, "Timeout");
        assert_eq!(by("leaky").status.health, Health::Unknown);
        assert!(
            !serde_json::to_string(&diag)
                .unwrap()
                .contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789")
        );
    }

    #[test]
    fn m2_symlinked_ssh_directory_outside_home_is_not_read() {
        let outside = tempfile::tempdir().unwrap();
        write_file(
            &outside.path().join("config"),
            "Host evil\n    HostName evil.example\n",
            0o600,
        );
        write_file(
            &outside.path().join("id_evil.pub"),
            &valid_pubkey("ssh-ed25519", 10, "evil@example.com"),
            0o644,
        );
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        fs::create_dir_all(home.join("Projects")).unwrap();
        write_profile_config(home, &home.join("Projects"), &[], &[]);
        std::os::unix::fs::symlink(outside.path(), home.join(".ssh")).unwrap();
        let runner = Arc::new(base_runner());
        let snap = snapshot(&ctx_with(home, &runner)).unwrap();
        assert!(snap.ssh_config.present && !snap.ssh_config.readable);
        assert!(snap.ssh_config.aliases.is_empty());
        assert!(
            snap.ssh_config.detail.contains("outside your home"),
            "{}",
            snap.ssh_config.detail
        );
        assert!(snap.ssh_keys.is_empty());
        let json = serde_json::to_string(&snap).unwrap();
        assert!(!json.contains("evil.example") && !json.contains("evil@example.com"));
        assert!(!mentions(&runner, &outside.path().to_string_lossy()));
        // Explicit diagnostics have nothing to contact either.
        let diag = ssh_diagnostics(&ctx_with(home, &runner)).unwrap();
        assert_eq!(diag.attempted, 0);
    }

    #[test]
    fn m2_symlinked_profile_directory_outside_home_is_not_read() {
        let outside = tempfile::tempdir().unwrap();
        write_file(
            &outside.path().join("p-out.gitconfig"),
            "[user]\n\tname = Outside\n\temail = outside@example.com\n",
            0o600,
        );
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        write_profile_config(home, &root, &[profile("p-out", "https")], &[]);
        let paths = AppPaths::new(home);
        std::os::unix::fs::symlink(outside.path(), paths.profile_dir()).unwrap();
        let runner = Arc::new(base_runner());
        let snap = snapshot(&ctx_with(home, &runner)).unwrap();
        let prof = &snap.profiles[0];
        assert!(!prof.config_file_readable);
        assert!(
            prof.validation_errors
                .iter()
                .any(|e| e.contains("outside your home")),
            "{:?}",
            prof.validation_errors
        );
        assert_eq!(prof.file_user_email, None);
        assert!(
            !mentions(&runner, &outside.path().to_string_lossy()),
            "{:?}",
            runner.calls()
        );
    }

    #[test]
    fn m2_in_home_symlinked_directories_still_work() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        write_profile_config(home, &root, &[], &[]);
        // ~/.ssh -> ~/dotfiles/ssh (inside home) is a legitimate setup.
        let real = home.join("dotfiles/ssh");
        write_file(
            &real.join("config"),
            "Host dot\n    HostName dot.example\n",
            0o600,
        );
        write_file(
            &real.join("id_dot.pub"),
            &valid_pubkey("ssh-ed25519", 11, "dot@x"),
            0o644,
        );
        std::os::unix::fs::symlink(&real, home.join(".ssh")).unwrap();
        let snap = snapshot(&test_ctx(home, keygen_runner())).unwrap();
        assert!(snap.ssh_config.readable);
        assert_eq!(snap.ssh_config.aliases[0].alias, "dot");
        assert_eq!(snap.ssh_keys.len(), 1);
        assert_eq!(snap.ssh_keys[0].comment.as_deref(), Some("dot@x"));
    }

    #[test]
    fn m3_warnings_are_capped_and_counted() {
        let mut config = String::from("Host a\n");
        for i in 0..100 {
            config.push_str(&format!("    Unknown{i} yes\n"));
        }
        let (dir, _) = home_with_ssh_config(&config);
        let snap = snapshot(&test_ctx(dir.path(), FakeRunner::new())).unwrap();
        assert_eq!(snap.ssh_config.warnings.len(), MAX_WARNINGS);
        assert_eq!(snap.ssh_config.omitted_warnings, 80);
        assert!(
            snap.ssh_config.detail.starts_with("100 warning(s)"),
            "{}",
            snap.ssh_config.detail
        );
    }

    #[test]
    fn m3_include_cycles_terminate_without_repeated_warnings() {
        let (dir, paths) = home_with_ssh_config("Include config\nInclude a.conf\nHost main\n");
        write_file(
            &paths.ssh_dir().join("a.conf"),
            "Include a.conf\nInclude config\nInclude a.conf\nHost from-a\n",
            0o600,
        );
        let snap = snapshot(&test_ctx(dir.path(), FakeRunner::new())).unwrap();
        let names: Vec<&str> = snap
            .ssh_config
            .aliases
            .iter()
            .map(|a| a.alias.as_str())
            .collect();
        assert_eq!(names, vec!["main", "from-a"]);
        assert!(
            snap.ssh_config.warnings.is_empty(),
            "{:?}",
            snap.ssh_config.warnings
        );
    }

    #[test]
    fn m3_include_file_limit_warns_once_and_stops() {
        let mut config = String::from("Include config.d/*.conf\nInclude config.d/*.conf\n");
        for i in 0..10 {
            config.push_str(&format!("Include missing-{i}.conf\n"));
        }
        let (dir, paths) = home_with_ssh_config(&config);
        for i in 0..12 {
            write_file(
                &paths.ssh_dir().join(format!("config.d/f{i:02}.conf")),
                &format!("Host inc{i}\nInclude config.d/*.conf\n"),
                0o600,
            );
        }
        let snap = snapshot(&test_ctx(dir.path(), FakeRunner::new())).unwrap();
        let included = snap
            .ssh_config
            .aliases
            .iter()
            .filter(|a| a.alias.starts_with("inc"))
            .count();
        assert_eq!(included, MAX_SSH_FILES - 1, "main file + 7 includes");
        assert_eq!(
            snap.ssh_config.warnings,
            vec![format!(
                "SSH config include limit ({MAX_SSH_FILES} files) reached; further files were not inspected."
            )],
            "exactly one limit warning, nothing inspected after it"
        );
        assert_eq!(snap.ssh_config.omitted_warnings, 0);
    }

    #[test]
    fn m3_include_directive_limit_warns_once_and_caps_warnings() {
        let mut config = String::new();
        for i in 0..80 {
            config.push_str(&format!("Include missing-{i}.conf\n"));
        }
        // Repeats of the same directive are expanded once.
        for _ in 0..50 {
            config.push_str("Include missing-0.conf\n");
        }
        let (dir, _) = home_with_ssh_config(&config);
        let snap = snapshot(&test_ctx(dir.path(), FakeRunner::new())).unwrap();
        let cfg = &snap.ssh_config;
        assert_eq!(cfg.warnings.len(), MAX_WARNINGS);
        // 64 "not found" + 1 directive-limit warning in total.
        assert_eq!(
            cfg.warnings.len() + cfg.omitted_warnings,
            MAX_INCLUDE_DIRECTIVES + 1
        );
        let shown_limit = cfg
            .warnings
            .iter()
            .filter(|w| w.contains("Include directives"))
            .count();
        assert!(shown_limit <= 1);
    }

    #[test]
    fn m4_negated_globals_conditional_and_match_includes_are_disclosed() {
        let (dir, paths) = home_with_ssh_config(
            "User global-user\nIdentityFile ~/.ssh/id_global\nHost * !bastion\n    ServerAliveInterval 30\nHost github-*\n    Include gh.conf\nMatch exec \"true\"\n    Include match.conf\n",
        );
        write_file(
            &paths.ssh_dir().join("gh.conf"),
            "Host github-work\n    HostName github.com\n",
            0o600,
        );
        write_file(
            &paths.ssh_dir().join("match.conf"),
            "Host from-match\n",
            0o600,
        );
        let snap = snapshot(&test_ctx(dir.path(), FakeRunner::new())).unwrap();
        let cfg = &snap.ssh_config;
        let names: Vec<&str> = cfg.aliases.iter().map(|a| a.alias.as_str()).collect();
        assert!(!names.iter().any(|n| n.starts_with('!')), "{names:?}");
        assert!(
            !names.contains(&"from-match"),
            "Match includes are not read"
        );
        assert!(
            cfg.aliases
                .iter()
                .find(|a| a.alias == "*")
                .unwrap()
                .has_negated_patterns
        );
        let work = cfg
            .aliases
            .iter()
            .find(|a| a.alias == "github-work")
            .unwrap();
        assert_eq!(work.include_condition.as_deref(), Some("Host github-*"));
        assert!(
            cfg.global_options
                .iter()
                .any(|o| o.starts_with("User global-user")),
            "{:?}",
            cfg.global_options
        );
        assert!(
            cfg.global_options
                .iter()
                .any(|o| o.starts_with("IdentityFile"))
        );
        assert!(
            cfg.warnings
                .iter()
                .any(|w| w.contains("inside a Match block")),
            "{:?}",
            cfg.warnings
        );
        assert!(
            cfg.limitations
                .iter()
                .any(|l| l.contains("does not run OpenSSH"))
        );
        assert!(
            cfg.limitations
                .iter()
                .any(|l| l.contains("included inside a Host block"))
        );
    }

    #[test]
    fn l2_include_attribution_requires_the_exact_profile_file() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        write_profile_config(home, &root, &[profile("p-work", "https")], &[]);
        let stray = home.join("random/p-work.gitconfig");
        write_file(&stray, "[user]\n\temail = stray@example.com\n", 0o600);
        let runner2 = Arc::new(
            FakeRunner::new()
                .with_programs(&["git"])
                .on_match(
                    |spec| spec.argv().iter().any(|a| a.contains("--get-regexp")),
                    Ok(Output {
                        code: Some(0),
                        stdout: format!("includeif.gitdir:/x/.path\n{}\0", stray.display()),
                        stderr: String::new(),
                    }),
                )
                .on_match(
                    |spec| spec.args.iter().any(|a| a == "--file"),
                    Ok(Output::ok("user.email=stray@example.com\n")),
                ),
        );
        let snap = snapshot(&ctx_with(home, &runner2)).unwrap();
        assert_eq!(snap.global_includes.len(), 1);
        assert_eq!(
            snap.global_includes[0].profile_id, None,
            "same stem, wrong file"
        );
        // Every git config read disables include.path following.
        for call in runner2
            .calls()
            .iter()
            .filter(|c| c.program == "git" && c.args.iter().any(|a| a == "config"))
        {
            if call
                .args
                .iter()
                .any(|a| a == "--file" || a == "--get-regexp")
            {
                assert!(
                    call.args.iter().any(|a| a == "--no-includes"),
                    "{:?}",
                    call.argv()
                );
            }
        }
    }

    #[test]
    fn l3_dangling_private_key_symlink_is_not_present() {
        let (dir, paths) = ssh_profile_home("~/.ssh/id_dangling");
        std::os::unix::fs::symlink(
            paths.ssh_dir().join("gone"),
            paths.ssh_dir().join("id_dangling"),
        )
        .unwrap();
        write_file(
            &paths.ssh_dir().join("id_dangling.pub"),
            &valid_pubkey("ssh-ed25519", 12, "d@x"),
            0o644,
        );
        let snap = snapshot(&test_ctx(dir.path(), keygen_runner())).unwrap();
        assert!(!snap.profiles[0].private_key_present);
        let key = snap
            .ssh_keys
            .iter()
            .find(|k| k.filename == "id_dangling.pub")
            .unwrap();
        assert!(!key.private_key_present);
        assert_eq!(key.label, "Private key missing");
    }

    #[test]
    fn l4_duplicate_profile_ids_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        fs::create_dir_all(&root).unwrap();
        let a = profile("p-same", "https");
        let mut b = profile("p-same", "https");
        b.email = "other@example.com".into();
        write_profile_config(home, &root, &[a, b], &[]);
        let snap = snapshot(&test_ctx(home, base_runner())).unwrap();
        assert_eq!(snap.profiles.len(), 2);
        for p in &snap.profiles {
            assert!(
                p.validation_errors
                    .iter()
                    .any(|e| e.contains("used by 2 profiles")),
                "{:?}",
                p.validation_errors
            );
            assert_eq!(
                p.config_file, None,
                "ambiguous profile file is not attributed"
            );
            assert_eq!(p.health, Health::Error);
        }
    }
}
