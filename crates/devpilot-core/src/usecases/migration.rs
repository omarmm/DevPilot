//! Export and import of the portable workstation bundle (format v1, shared with
//! the classic app). Private keys and credential stores are never read.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::{Ctx, backups};
use crate::config::Config;
use crate::domain::migration as rules;
use crate::error::{CoreError, CoreResult};
use crate::fsutil::{read_or_empty, write_preserving};
use crate::paths::AppPaths;
use crate::tasks::TaskId;

const FORMAT: &str = "devpilot-workstation";
const VERSION: u64 = 1;
pub(super) const CONFIG: &str = ".config/linux-work-setup/config.json";
pub(super) const PROFILE_DIR: &str = ".config/linux-work-setup/git-profiles";
const FILES: &[&str] = &[
    CONFIG,
    ".gitconfig",
    ".ssh/config",
    ".config/opencode/opencode.json",
    ".claude/settings.json",
    ".codex/config.toml",
    ".config/rtk/config.toml",
];
const MAX_ENTRIES: usize = 500_000;
const MAX_BYTES: u64 = 20 * 1024 * 1024 * 1024;
const MAX_CONFIG_BYTES: u64 = 16 * 1024 * 1024;

/// Reports progress and returns an error once the user cancels.
pub type Progress<'a> = &'a mut dyn FnMut(&str) -> CoreResult<()>;

pub(super) fn zip_error(err: zip::result::ZipError) -> CoreError {
    CoreError::invalid(format!("The bundle could not be processed: {err}"))
}

fn options(mode: u32) -> SimpleFileOptions {
    SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(mode)
        .large_file(true)
}

fn workspace_root_of(home: &Path, config: Option<&Value>) -> PathBuf {
    let configured = config
        .and_then(|c| c.pointer("/settings/workspace_root"))
        .and_then(Value::as_str);
    match configured {
        Some(root) => match root.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => home.join(root),
        },
        None => home.join("Projects"),
    }
}

/// The content of one exported configuration file, redacted where needed.
fn portable(relative: &str, content: Vec<u8>) -> CoreResult<Vec<u8>> {
    let text =
        || String::from_utf8(content.clone()).map_err(|_| CoreError::invalid("Not UTF-8 text."));
    if relative.ends_with(".json") {
        let value: Value = serde_json::from_str(&text()?)?;
        Ok(serde_json::to_vec_pretty(&rules::redact_json(value))?)
    } else if relative.ends_with(".toml") {
        Ok(rules::redact_toml(&text()?).into_bytes())
    } else if relative == ".gitconfig" {
        Ok(rules::scrub_git_config(&content))
    } else {
        Ok(content)
    }
}

/// Write a bundle to `destination` and return its manifest.
pub fn export_bundle(
    paths: &AppPaths,
    destination: &Path,
    include_workspaces: bool,
    progress: Progress<'_>,
) -> CoreResult<Value> {
    let home = fs::canonicalize(paths.home())?;
    let parent = destination
        .parent()
        .ok_or_else(|| CoreError::invalid("Choose a destination file."))?;
    fs::create_dir_all(parent)?;
    if destination.symlink_metadata().is_ok() {
        return Err(CoreError::conflict(
            "That file already exists. Choose a new name.",
        ));
    }
    let mut partial = destination.as_os_str().to_owned();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)?;
    fs::set_permissions(&partial, fs::Permissions::from_mode(0o600))?;
    let result =
        write_bundle(&home, file, &partial, include_workspaces, progress).and_then(|manifest| {
            fs::rename(&partial, destination)?;
            Ok(manifest)
        });
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result
}

fn write_bundle(
    home: &Path,
    file: File,
    partial: &Path,
    include_workspaces: bool,
    progress: Progress<'_>,
) -> CoreResult<Value> {
    let saved: Option<Value> = fs::read_to_string(home.join(CONFIG))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok());
    let workspace_root = workspace_root_of(home, saved.as_ref());
    let workspace_root = fs::canonicalize(&workspace_root).unwrap_or(workspace_root);

    let mut relatives: Vec<String> = FILES.iter().map(|s| s.to_string()).collect();
    let mut profiles = Vec::new();
    if let Ok(entries) = fs::read_dir(home.join(PROFILE_DIR)) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".gitconfig") && entry.file_type().is_ok_and(|t| t.is_file()) {
                profiles.push(format!("{PROFILE_DIR}/{name}"));
            }
        }
    }
    profiles.sort();
    relatives.extend(profiles);

    let mut zip = ZipWriter::new(file);
    let mut items = Vec::new();
    for relative in &relatives {
        let source = home.join(relative);
        let member = format!("home/{relative}");
        if relative == CONFIG && saved.is_none() {
            let content = serde_json::to_vec_pretty(&json!({
                "schema_version": 2,
                "settings": {"workspace_root": workspace_root.to_string_lossy()},
                "workspaces": [],
                "git_profiles": [],
            }))?;
            zip.start_file(member, options(0o600)).map_err(zip_error)?;
            zip.write_all(&content)?;
            items.push(json!({"path": relative, "status": "included", "generated": true, "size": content.len()}));
            continue;
        }
        match source.symlink_metadata() {
            Ok(meta) if meta.file_type().is_symlink() => {
                items.push(json!({"path": relative, "status": "skipped_symlink"}));
                continue;
            }
            Ok(meta) if meta.is_file() => {}
            _ => {
                items.push(json!({"path": relative, "status": "missing"}));
                continue;
            }
        }
        match fs::read(&source)
            .map_err(CoreError::from)
            .and_then(|content| portable(relative, content))
        {
            Ok(content) => {
                zip.start_file(member, options(0o600)).map_err(zip_error)?;
                zip.write_all(&content)?;
                items.push(json!({"path": relative, "status": "included", "size": content.len()}));
            }
            Err(err) => items
                .push(json!({"path": relative, "status": "skipped", "reason": err.to_string()})),
        }
    }

    let mut workspaces = Vec::new();
    let (mut total_files, mut total_bytes) = (0u64, 0u64);
    if include_workspaces && workspace_root.is_dir() && workspace_root != home {
        let mut roots: Vec<PathBuf> = fs::read_dir(&workspace_root)?
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| !n.to_string_lossy().starts_with('.'))
            })
            .collect();
        roots.sort();
        for root in roots {
            let name = root
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let (mut files, mut bytes) = (0u64, 0u64);
            let mut pending = vec![root.clone()];
            while let Some(dir) = pending.pop() {
                progress(&format!("{name}: {files} files"))?;
                let Ok(entries) = fs::read_dir(&dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    let Ok(kind) = entry.file_type() else {
                        continue;
                    };
                    let file_name = entry.file_name().to_string_lossy().into_owned();
                    if kind.is_dir() {
                        if !rules::skipped_dir(&file_name) {
                            pending.push(path);
                        }
                        continue;
                    }
                    let relative = path.strip_prefix(&root).unwrap_or(&path);
                    if !kind.is_file() || path == partial || rules::excluded(relative) {
                        continue;
                    }
                    // Names that are not UTF-8 cannot be represented faithfully.
                    let Some(member) = path
                        .strip_prefix(&workspace_root)
                        .ok()
                        .and_then(Path::to_str)
                    else {
                        continue;
                    };
                    let member = format!("workspaces/{member}");
                    let Ok(mut source) = File::open(&path) else {
                        continue;
                    };
                    let mode = source.metadata()?.permissions().mode() & 0o777;
                    let scrub = if file_name == "config" && dir.ends_with(".git") {
                        Some(rules::scrub_git_config as fn(&[u8]) -> Vec<u8>)
                    } else if file_name == ".npmrc" {
                        Some(rules::scrub_npmrc as fn(&[u8]) -> Vec<u8>)
                    } else {
                        None
                    };
                    zip.start_file(member, options(mode)).map_err(zip_error)?;
                    let size = match scrub {
                        Some(scrub) => {
                            let mut data = Vec::new();
                            source.read_to_end(&mut data)?;
                            let data = scrub(&data);
                            zip.write_all(&data)?;
                            data.len() as u64
                        }
                        None => io::copy(&mut source, &mut zip)?,
                    };
                    files += 1;
                    bytes += size;
                }
            }
            if files > 0 {
                workspaces.push(json!({"directory": name, "files": files, "bytes": bytes}));
                total_files += files;
                total_bytes += bytes;
            }
        }
    }

    let projects_note = if include_workspaces {
        "Project folders directly under the Workspace Root are included recursively with Git history; dependencies, caches, environment files and credentials are excluded, and credentials embedded in Git remote URLs are removed. "
    } else {
        "Project folders were not included (opt-in). "
    };
    let manifest = json!({
        "format": FORMAT,
        "version": VERSION,
        "created_at": crate::usecases::backups::created_at(),
        "source_home": home.to_string_lossy(),
        "workspace_root": workspace_root.to_string_lossy(),
        "include_workspaces": include_workspaces,
        "items": items,
        "workspaces": workspaces,
        "workspace_files": total_files,
        "workspace_bytes": total_bytes,
        "excluded": ["SSH private keys", "GitHub/agent tokens and credential stores", "shell rc files (may contain exported secrets)", ".env files and credential files", "credentials embedded in Git remote URLs", "node_modules/vendor/virtual environments/build caches", "database data directories", "installed OS packages and binaries"],
        "note": format!("Workspace Root configuration is always included. {projects_note}SSH config is included; referenced private keys must be transferred separately and securely. Secret-like configuration values are replaced with a placeholder and are kept from the destination on import."),
    });
    zip.start_file("manifest.json", options(0o600))
        .map_err(zip_error)?;
    zip.write_all(serde_json::to_string_pretty(&manifest)?.as_bytes())?;
    zip.finish().map_err(zip_error)?.sync_all()?;
    Ok(manifest)
}

pub(super) struct Bundle {
    pub(super) archive: ZipArchive<File>,
    pub(super) source_home: String,
    pub(super) created_at: String,
    /// `home/` members that are part of the format.
    pub(super) config: Vec<String>,
    /// `workspaces/` members.
    pub(super) projects: Vec<String>,
    /// Members that will never be restored.
    pub(super) ignored: Vec<String>,
}

/// Only the files the format defines may be restored into the home directory,
/// so a crafted bundle cannot drop shell startup or autostart files.
fn allowed_home_member(relative: &str) -> bool {
    FILES.contains(&relative)
        || relative
            .strip_prefix(PROFILE_DIR)
            .and_then(|r| r.strip_prefix('/'))
            .is_some_and(|name| name.ends_with(".gitconfig") && !name.contains('/'))
}

fn plain_relative(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('\\')
        && !name.contains('\0')
        && Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

pub(super) fn read_member(archive: &mut ZipArchive<File>, name: &str) -> CoreResult<Vec<u8>> {
    let member = archive.by_name(name).map_err(zip_error)?;
    if member.size() > MAX_CONFIG_BYTES {
        return Err(CoreError::invalid(format!("{name} is unexpectedly large.")));
    }
    let mut data = Vec::new();
    member.take(MAX_CONFIG_BYTES).read_to_end(&mut data)?;
    Ok(data)
}

/// Validate the whole archive before anything is read from it.
pub(super) fn open_bundle(path: &Path) -> CoreResult<Bundle> {
    let file = File::open(path).map_err(|_| CoreError::not_found("The bundle was not found."))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|_| CoreError::invalid("Not a DevPilot workstation backup."))?;
    if archive.len() > MAX_ENTRIES {
        return Err(CoreError::invalid("Backup contains too many entries."));
    }
    let (mut config, mut projects, mut ignored) = (Vec::new(), Vec::new(), Vec::new());
    let mut total = 0u64;
    for index in 0..archive.len() {
        let member = archive.by_index_raw(index).map_err(zip_error)?;
        let name = member.name().to_string();
        total = total.saturating_add(member.size());
        let is_dir = name.ends_with('/');
        if !plain_relative(name.trim_end_matches('/')) {
            return Err(CoreError::invalid("Unsafe path detected in backup."));
        }
        if member.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
            return Err(CoreError::invalid(
                "Backup contains a symbolic link, which is not allowed.",
            ));
        }
        if is_dir {
            continue;
        }
        if let Some(relative) = name.strip_prefix("home/") {
            if allowed_home_member(relative) {
                config.push(relative.to_string());
            } else {
                ignored.push(name.clone());
            }
        } else if let Some(relative) = name.strip_prefix("workspaces/") {
            if relative.contains('/') && !relative.starts_with('.') {
                projects.push(relative.to_string());
            } else {
                ignored.push(name.clone());
            }
        }
    }
    if total > MAX_BYTES {
        return Err(CoreError::invalid("Backup is too large to restore safely."));
    }
    let manifest: Value = read_member(&mut archive, "manifest.json")
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .ok_or_else(|| CoreError::invalid("Not a DevPilot workstation backup."))?;
    if manifest["format"] != FORMAT || manifest["version"] != VERSION {
        return Err(CoreError::invalid("Unsupported backup format/version."));
    }
    let text = |key: &str| manifest[key].as_str().unwrap_or_default().to_string();
    Ok(Bundle {
        source_home: text("source_home"),
        created_at: text("created_at"),
        archive,
        config,
        projects,
        ignored,
    })
}

/// Whether a path looks like a safety backup archive rather than a bundle.
pub(super) fn is_safety_archive(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    name.ends_with(".tar.gz") || name.ends_with(".tgz")
}

/// The user's home directory on the machine that made a safety backup, inferred
/// from absolute paths inside its configuration.
fn infer_source_home(texts: &[String]) -> String {
    let re = regex::Regex::new(r"(/home/[^/\s\x22']+|/root|/Users/[^/\s\x22']+)").expect("valid");
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for text in texts {
        for m in re.find_iter(text) {
            *counts.entry(m.as_str().to_string()).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .map(|(home, _)| home)
        .unwrap_or_default()
}

/// Convert a DevPilot/classic safety backup (`.tar.gz`) into a temporary bundle
/// so it can go through the same reviewed import. The caller removes the file.
pub(super) fn bundle_from_safety_backup(archive_path: &Path) -> CoreResult<PathBuf> {
    let file = File::open(archive_path)
        .map_err(|_| CoreError::not_found("The backup file was not found."))?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut manifest_seen = false;
    let mut total = 0u64;
    let entries = archive
        .entries()
        .map_err(|_| CoreError::invalid("Not a DevPilot backup."))?;
    for entry in entries {
        let mut entry = entry.map_err(|_| CoreError::invalid("The backup archive is damaged."))?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry
            .path()
            .map_err(|_| CoreError::invalid("Unsafe path detected in backup."))?
            .to_string_lossy()
            .into_owned();
        // Layout: <backup id>/<relative path>
        let Some((_, relative)) = path.split_once('/') else {
            continue;
        };
        if relative == "manifest.json" {
            manifest_seen = true;
            continue;
        }
        if !plain_relative(relative) || !allowed_home_member(relative) {
            continue;
        }
        total += entry.size();
        if entry.size() > MAX_CONFIG_BYTES || total > MAX_CONFIG_BYTES * 4 {
            return Err(CoreError::invalid("Backup is too large to restore safely."));
        }
        let mut data = Vec::new();
        entry.read_to_end(&mut data)?;
        files.push((relative.to_string(), data));
    }
    if !manifest_seen {
        return Err(CoreError::invalid(
            "This archive is not a DevPilot safety backup.",
        ));
    }
    let texts: Vec<String> = files
        .iter()
        .map(|(_, d)| String::from_utf8_lossy(d).into_owned())
        .collect();
    let source_home = infer_source_home(&texts);
    let unique = format!(
        "devpilot-import-{}-{}.zip",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default()
    );
    let target = std::env::temp_dir().join(unique);
    let out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)?;
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600))?;
    let mut zip = ZipWriter::new(out);
    let mut items = Vec::new();
    for (relative, data) in files {
        match portable(&relative, data) {
            Ok(content) => {
                zip.start_file(format!("home/{relative}"), options(0o600))
                    .map_err(zip_error)?;
                zip.write_all(&content)?;
                items.push(json!({"path": relative, "status": "included"}));
            }
            Err(err) => items
                .push(json!({"path": relative, "status": "skipped", "reason": err.to_string()})),
        }
    }
    let manifest = json!({
        "format": FORMAT,
        "version": VERSION,
        "created_at": "",
        "source_home": source_home,
        "workspace_root": "",
        "include_workspaces": false,
        "items": items,
        "note": "Converted from a safety backup archive.",
    });
    zip.start_file("manifest.json", options(0o600))
        .map_err(zip_error)?;
    zip.write_all(manifest.to_string().as_bytes())?;
    zip.finish().map_err(zip_error)?.sync_all()?;
    Ok(target)
}

/// Open a bundle, accepting either a bundle zip or a safety backup archive.
pub(super) fn open_any(path: &Path) -> CoreResult<Bundle> {
    if !is_safety_archive(path) {
        return open_bundle(path);
    }
    let temp = bundle_from_safety_backup(path)?;
    let opened = open_bundle(&temp);
    let _ = fs::remove_file(&temp);
    opened
}

/// Where projects will be restored: the bundle's workspace root mapped to this home.
pub(super) fn restore_root(bundle: &mut Bundle, home: &Path) -> CoreResult<PathBuf> {
    let config = if bundle.config.iter().any(|m| m == CONFIG) {
        read_member(&mut bundle.archive, &format!("home/{CONFIG}"))
            .ok()
            .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
    } else {
        None
    };
    let config =
        config.map(|c| rules::rewrite_home_paths(c, &bundle.source_home, &home.to_string_lossy()));
    let root = workspace_root_of(home, config.as_ref());
    let normal = root
        .components()
        .all(|c| !matches!(c, Component::ParentDir));
    let hidden = root.strip_prefix(home).is_ok_and(|r| {
        r.components()
            .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
    });
    if !normal || hidden || home.starts_with(&root) {
        return Err(CoreError::invalid(format!(
            "The bundle's workspace root ({}) is not a safe place to restore projects.",
            root.display()
        )));
    }
    Ok(root)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCount {
    pub name: String,
    pub files: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BundlePreview {
    pub source_home: String,
    pub created_at: String,
    pub config: Vec<String>,
    pub projects: Vec<ProjectCount>,
    pub workspace_root: Option<String>,
    pub ignored: Vec<String>,
}

pub fn inspect(ctx: &Ctx, path: &str) -> CoreResult<BundlePreview> {
    let mut bundle = open_bundle(Path::new(path))?;
    let mut counts = BTreeMap::new();
    for member in &bundle.projects {
        let name = member.split('/').next().unwrap_or_default().to_string();
        *counts.entry(name).or_insert(0usize) += 1;
    }
    let workspace_root = if bundle.projects.is_empty() {
        None
    } else {
        Some(
            restore_root(&mut bundle, ctx.paths.home())?
                .to_string_lossy()
                .into_owned(),
        )
    };
    Ok(BundlePreview {
        source_home: bundle.source_home,
        created_at: bundle.created_at,
        config: bundle.config,
        projects: counts
            .into_iter()
            .map(|(name, files)| ProjectCount { name, files })
            .collect(),
        workspace_root,
        ignored: bundle.ignored.into_iter().take(50).collect(),
    })
}

pub(super) fn restored_text(
    relative: &str,
    text: String,
    target: &Path,
    old: &str,
    new: &str,
) -> CoreResult<String> {
    if relative.ends_with(".json") {
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            let existing: Option<Value> = serde_json::from_str(&read_or_empty(target)?).ok();
            let value = rules::rewrite_home_paths(value, old, new);
            let merged = rules::merge_json(value, existing.as_ref());
            return Ok(serde_json::to_string_pretty(&merged)?);
        }
    }
    let text = rules::replace_home(&text, old, new);
    if relative.ends_with(".toml") {
        return Ok(rules::merge_toml(&text, &read_or_empty(target)?));
    }
    Ok(text)
}

/// Fail if any existing part of `target` below `base` is a symlink.
pub(super) fn reject_symlinks(base: &Path, target: &Path) -> CoreResult<()> {
    let mut current = base.to_path_buf();
    for part in target.strip_prefix(base).unwrap_or(target).components() {
        current.push(part);
        if current
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_symlink())
        {
            return Err(CoreError::invalid(format!(
                "Unsafe destination: {} is a symbolic link.",
                current.display()
            )));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    pub safety_backup: String,
    pub restored: usize,
}

/// Restore a bundle. Every file that would be overwritten is backed up first.
pub fn restore_bundle(ctx: &Ctx, path: &Path, progress: Progress<'_>) -> CoreResult<RestoreReport> {
    let home = fs::canonicalize(ctx.paths.home())?;
    let mut bundle = open_bundle(path)?;
    let workspace_root = if bundle.projects.is_empty() {
        home.join("Projects")
    } else {
        restore_root(&mut bundle, &home)?
    };
    // Check every destination before the first write.
    let mut existing = Vec::new();
    for relative in &bundle.config {
        let target = home.join(relative);
        if let Ok(resolved) = fs::canonicalize(&target) {
            if !resolved.starts_with(&home) {
                return Err(CoreError::invalid(format!(
                    "Unsafe destination: {relative} points outside your home directory."
                )));
            }
            existing.push(target);
        }
    }
    for relative in &bundle.projects {
        reject_symlinks(&workspace_root, &workspace_root.join(relative))?;
    }
    let safety_backup = backups::create(ctx, &existing)?;
    let new_home = home.to_string_lossy().into_owned();
    let mut restored = 0usize;
    for relative in bundle.config.clone() {
        progress(&format!("Restoring {relative}"))?;
        let data = read_member(&mut bundle.archive, &format!("home/{relative}"))?;
        let text = String::from_utf8(data)
            .map_err(|_| CoreError::invalid(format!("{relative} is not UTF-8 text.")))?;
        let target = home.join(&relative);
        let text = restored_text(&relative, text, &target, &bundle.source_home, &new_home)?;
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir)?;
        }
        write_preserving(&target, text.as_bytes(), 0o600)?;
        restored += 1;
    }
    for (index, relative) in bundle.projects.clone().iter().enumerate() {
        if index % 50 == 0 {
            progress(&format!(
                "Restored {index} of {} project files",
                bundle.projects.len()
            ))?;
        }
        let target = workspace_root.join(relative);
        reject_symlinks(&workspace_root, &target)?;
        if target.is_file() {
            let saved = safety_backup.join("migration-workspaces").join(relative);
            if let Some(dir) = saved.parent() {
                fs::create_dir_all(dir)?;
            }
            fs::copy(&target, saved)?;
        }
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir)?;
        }
        let member = bundle
            .archive
            .by_name(&format!("workspaces/{relative}"))
            .map_err(zip_error)?;
        let mode = member.unix_mode().map(|m| m & 0o777).filter(|m| *m != 0);
        let size = member.size();
        // Replace rather than truncate, so read-only files (Git objects) restore too.
        if target.is_file() {
            fs::remove_file(&target)?;
        }
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        io::copy(&mut member.take(size), &mut output)?;
        fs::set_permissions(&target, fs::Permissions::from_mode(mode.unwrap_or(0o644)))?;
        restored += 1;
    }
    Ok(RestoreReport {
        safety_backup: safety_backup.to_string_lossy().into_owned(),
        restored,
    })
}

pub(super) fn absolute(path: &str) -> CoreResult<PathBuf> {
    let path = PathBuf::from(path);
    if !path.is_absolute() {
        return Err(CoreError::invalid("Choose an absolute file path."));
    }
    Ok(path)
}

pub fn export(ctx: &Ctx, destination: &str, include_workspaces: bool) -> CoreResult<TaskId> {
    let destination = absolute(destination)?;
    let paths = ctx.paths.clone();
    ctx.tasks.spawn(
        "Export workstation bundle",
        "migration",
        Some("backup".into()),
        move |task| {
            let manifest =
                export_bundle(&paths, &destination, include_workspaces, &mut |message| {
                    task.check_cancelled()?;
                    task.progress(None, message.to_string());
                    Ok(())
                })?;
            task.line(&format!("Saved {}", destination.display()));
            for item in manifest["items"].as_array().into_iter().flatten() {
                task.line(&format!(
                    "{}: {}",
                    item["status"].as_str().unwrap_or_default(),
                    item["path"].as_str().unwrap_or_default()
                ));
            }
            task.line(&format!("Project files: {}", manifest["workspace_files"]));
            Ok(json!({"path": destination.to_string_lossy()}))
        },
    )
}

pub fn restore(ctx: &Ctx, path: &str) -> CoreResult<TaskId> {
    let path = absolute(path)?;
    // Fail fast on a bad bundle, before a task is shown.
    open_bundle(&path)?;
    // Loading here surfaces a damaged config before anything is overwritten.
    Config::load(&ctx.paths)?;
    let owned = ctx.clone();
    ctx.tasks.spawn(
        "Import workstation bundle",
        "migration",
        Some("backup".into()),
        move |task| {
            let report = restore_bundle(&owned, &path, &mut |message| {
                task.check_cancelled()?;
                task.progress(None, message.to_string());
                Ok(())
            })?;
            task.line(&format!("Files restored: {}", report.restored));
            task.line(&format!("Safety backup: {}", report.safety_backup));
            task.line("Private SSH keys were not imported; transfer them separately.");
            Ok(serde_json::to_value(report)?)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::FakeRunner;
    use crate::tasks::{NullSink, TaskManager};
    use std::sync::Arc;

    fn ctx(home: &Path) -> Ctx {
        Ctx {
            runner: Arc::new(FakeRunner::new()),
            paths: AppPaths::new(home),
            tasks: TaskManager::new(Arc::new(NullSink)),
        }
    }

    fn write(home: &Path, relative: &str, text: &str) {
        let path = home.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn quiet() -> impl FnMut(&str) -> CoreResult<()> {
        |_| Ok(())
    }

    #[test]
    fn round_trip_rewrites_paths_keeps_secrets_and_backs_up() {
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let src = fs::canonicalize(source.path()).unwrap();
        let dst = fs::canonicalize(target.path()).unwrap();
        write(
            &src,
            ".gitconfig",
            &format!("[includeIf \"gitdir:{}/Projects/w/**\"]\n", src.display()),
        );
        write(
            &src,
            ".claude/settings.json",
            r#"{"apiKey":"source-secret","mode":"a"}"#,
        );
        write(&src, "Projects/app/run.sh", "#!/bin/sh\n");
        write(&src, "Projects/app/.env", "KEY=secret\n");
        fs::set_permissions(
            src.join("Projects/app/run.sh"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        write(
            &dst,
            ".claude/settings.json",
            r#"{"apiKey":"destination-secret"}"#,
        );
        write(&dst, "Projects/app/run.sh", "old\n");

        let bundle = src.join("out.devpilot.zip");
        let manifest = export_bundle(&AppPaths::new(&src), &bundle, true, &mut quiet()).unwrap();
        assert_eq!(manifest["workspace_files"], 1);
        assert_eq!(
            fs::metadata(&bundle).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(export_bundle(&AppPaths::new(&src), &bundle, true, &mut quiet()).is_err());

        let ctx = ctx(&dst);
        let preview = inspect(&ctx, &bundle.to_string_lossy()).unwrap();
        assert_eq!(preview.projects[0].name, "app");
        let report = restore_bundle(&ctx, &bundle, &mut quiet()).unwrap();
        let settings = fs::read_to_string(dst.join(".claude/settings.json")).unwrap();
        assert!(settings.contains("destination-secret") && !settings.contains("source-secret"));
        assert!(
            fs::read_to_string(dst.join(".gitconfig"))
                .unwrap()
                .contains(&format!("gitdir:{}/", dst.display()))
        );
        let mode = fs::metadata(dst.join("Projects/app/run.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
        let saved = Path::new(&report.safety_backup).join("migration-workspaces/app/run.sh");
        assert_eq!(fs::read_to_string(saved).unwrap(), "old\n");
        assert!(!dst.join("Projects/app/.env").exists());
    }

    fn crafted(dir: &Path, members: &[(&str, u32)]) -> PathBuf {
        let path = dir.join("evil.zip");
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        zip.start_file("manifest.json", options(0o600)).unwrap();
        zip.write_all(format!("{{\"format\":\"{FORMAT}\",\"version\":1}}").as_bytes())
            .unwrap();
        for (name, mode) in members {
            if *mode == 0o120000 {
                zip.add_symlink(*name, "/etc/passwd", options(0o777))
                    .unwrap();
            } else {
                zip.start_file(*name, options(*mode)).unwrap();
                zip.write_all(b"x").unwrap();
            }
        }
        zip.finish().unwrap();
        path
    }

    #[test]
    fn hostile_bundles_cannot_escape_or_plant_startup_files() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        fs::create_dir_all(&home).unwrap();
        let ctx = ctx(&home);
        for members in [
            [("home/../../etc/passwd", 0o644)],
            [("home/.gitconfig", 0o120000)],
        ] {
            let bundle = crafted(dir.path(), &members);
            assert!(inspect(&ctx, &bundle.to_string_lossy()).is_err());
        }
        let bundle = crafted(
            dir.path(),
            &[("home/.bashrc", 0o644), ("workspaces/.config/x", 0o644)],
        );
        let preview = inspect(&ctx, &bundle.to_string_lossy()).unwrap();
        assert_eq!(preview.ignored.len(), 2);
        restore_bundle(&ctx, &bundle, &mut quiet()).unwrap();
        assert!(!home.join(".bashrc").exists() && !home.join("Projects/.config").exists());

        let outside = dir.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(home.join("Projects")).unwrap();
        std::os::unix::fs::symlink(&outside, home.join("Projects/app")).unwrap();
        let bundle = crafted(dir.path(), &[("workspaces/app/file", 0o644)]);
        assert!(restore_bundle(&ctx, &bundle, &mut quiet()).is_err());
        assert!(!outside.join("file").exists());
    }
}
