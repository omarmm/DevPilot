use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};

use super::Ctx;
use crate::error::{CoreError, CoreResult};
use crate::fsutil::atomic_write;
use crate::tasks::{TaskContext, TaskId};

const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupEntry {
    pub id: String,
    pub path: String,
    /// None means the manifest could not be safely read, so a count is unknown.
    pub files: Option<usize>,
    pub items: Vec<String>,
    pub manifest_status: &'static str,
}

/// Local backup sets, newest first. Directory names are timestamps (`%Y%m%d-%H%M%S-%f`).
///
/// Missing backup storage is a valid empty inventory. Other directory errors are
/// surfaced so the UI cannot mistake permission or filesystem failures for no backups.
pub fn list(ctx: &Ctx) -> CoreResult<Vec<BackupEntry>> {
    let dir = ctx.paths.backup_dir();
    match fs::symlink_metadata(&dir) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(CoreError::invalid(
                "The backup directory is a symbolic link and was not followed.",
            ));
        }
        Ok(meta) if !meta.is_dir() => {
            return Err(CoreError::invalid(
                "The backup location exists but is not a directory.",
            ));
        }
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(err) => return Err(err.into()),
    }

    let entries = fs::read_dir(&dir)?;
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry?;
        let kind = entry.file_type()?;
        if !kind.is_dir() || kind.is_symlink() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let (files, items, manifest_status) = read_manifest(&path.join("manifest.json"))?;
        out.push(BackupEntry {
            id,
            path: path.to_string_lossy().into_owned(),
            files,
            items,
            manifest_status,
        });
    }
    out.sort_by(|a, b| b.id.cmp(&a.id));
    Ok(out)
}

fn read_manifest(path: &Path) -> CoreResult<(Option<usize>, Vec<String>, &'static str)> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => return Ok((None, vec![], "symlink")),
        Ok(meta) if !meta.is_file() => return Ok((None, vec![], "invalid")),
        Ok(meta) if meta.len() > MAX_MANIFEST_BYTES => return Ok((None, vec![], "tooLarge")),
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok((None, vec![], "missing"));
        }
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            return Ok((None, vec![], "unreadable"));
        }
        Err(err) => return Err(err.into()),
    };

    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            return Ok((None, vec![], "unreadable"));
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok((None, vec![], "missing"));
        }
        Err(err) if err.kind() == std::io::ErrorKind::InvalidInput => {
            return Ok((None, vec![], "symlink"));
        }
        Err(err) => return Err(err.into()),
    };
    let opened = file.metadata()?;
    if !opened.is_file() || opened.ino() != metadata.ino() || opened.dev() != metadata.dev() {
        return Ok((None, vec![], "invalid"));
    }
    if opened.len() > MAX_MANIFEST_BYTES {
        return Ok((None, vec![], "tooLarge"));
    }
    let mut text = String::new();
    file.take(MAX_MANIFEST_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_MANIFEST_BYTES {
        return Ok((None, vec![], "tooLarge"));
    }
    let manifest: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(_) => return Ok((None, vec![], "invalid")),
    };
    let Some(items) = manifest.get("items").and_then(Value::as_array) else {
        return Ok((None, vec![], "invalid"));
    };
    let copied: Vec<String> = items
        .iter()
        .filter(|item| item.get("copied").and_then(Value::as_bool).unwrap_or(false))
        .filter_map(|item| item.get("path").and_then(Value::as_str).map(String::from))
        .collect();
    let count = copied.len();
    Ok((Some(count), copied, "valid"))
}

/// Files every safety backup covers, relative to the home directory.
const SAFETY_TARGETS: &[&str] = &[
    ".gitconfig",
    ".ssh/config",
    ".bashrc",
    ".zshrc",
    ".config/linux-work-setup/config.json",
];

/// Current local time in ISO 8601, for bundle manifests.
pub(crate) fn created_at() -> String {
    let id = timestamp_id();
    format!(
        "{}-{}-{}T{}:{}:{}",
        &id[0..4],
        &id[4..6],
        &id[6..8],
        &id[9..11],
        &id[11..13],
        &id[13..15]
    )
}

/// Local time as `%Y%m%d-%H%M%S-%f`, the classic app's backup directory name.
fn timestamp_id() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let seconds = now.as_secs() as libc::time_t;
    // SAFETY: an all-zero `tm` is valid and `localtime_r` only writes to it.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&seconds, &mut tm);
        tm
    };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}-{:06}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec,
        now.subsec_micros()
    )
}

fn copy_private(source: &Path, target: &Path) -> CoreResult<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(target, b"")?;
    fs::set_permissions(target, fs::Permissions::from_mode(0o600))?;
    fs::write(target, fs::read(source)?)?;
    Ok(())
}

/// Snapshot the files DevPilot may change, plus `extra` absolute paths, in the
/// classic app's format. Returns the backup directory.
pub fn create(ctx: &Ctx, extra: &[PathBuf]) -> CoreResult<PathBuf> {
    let root = ctx.paths.backup_dir();
    fs::create_dir_all(&root)?;
    let dest = root.join(timestamp_id());
    fs::create_dir(&dest)?;
    fs::set_permissions(&dest, fs::Permissions::from_mode(0o700))?;
    let mut items = Vec::new();
    for rel in SAFETY_TARGETS {
        let source = ctx.paths.home().join(rel);
        let exists = source.is_file();
        let mut item = json!({"path": rel, "exists": exists, "copied": false});
        if exists {
            copy_private(&source, &dest.join(rel))?;
            item["copied"] = json!(true);
            item["backup_path"] = json!(rel);
        }
        items.push(item);
    }
    for (index, source) in extra.iter().enumerate() {
        let exists = source.is_file();
        let mut item = json!({"path": source.to_string_lossy(), "exists": exists, "copied": false});
        if let (true, Some(name)) = (exists, source.file_name()) {
            let rel = format!("extra/{index}-{}", name.to_string_lossy());
            copy_private(source, &dest.join(&rel))?;
            item["copied"] = json!(true);
            item["backup_path"] = json!(rel);
        }
        items.push(item);
    }
    let manifest = serde_json::to_string_pretty(&json!({ "items": items }))?;
    atomic_write(&dest.join("manifest.json"), manifest.as_bytes(), 0o600)?;
    Ok(dest)
}

/// Task kind and resource key shared by every operation that writes to backups.
const BACKUP_TASK: &str = "backup";
/// A set without a manifest that changed this recently may still be being written
/// by the classic app, which writes the manifest last.
const WRITE_GRACE: Duration = Duration::from_secs(5 * 60);

/// Delete one inventory entry. The UI sends an ID, never a path.
#[derive(Debug, Clone)]
pub struct DeleteRequest {
    pub id: String,
    /// Required when the entry is the newest recovery point.
    pub confirm_latest: bool,
    /// Required when the manifest could not be read as valid.
    pub acknowledge_unverified: bool,
}

/// Validate the request, then delete the backup set as a background task.
/// Deletion is permanent and only ever happens for this explicit request.
pub fn delete(ctx: &Ctx, request: DeleteRequest) -> CoreResult<TaskId> {
    // Fail fast so the caller gets a direct error instead of a failed task.
    check_deletable(ctx, &request)?;
    let worker = ctx.clone();
    ctx.tasks.spawn(
        format!("Delete backup {}", request.id),
        BACKUP_TASK,
        Some(BACKUP_TASK.to_string()),
        move |task| {
            // Checked again: the filesystem may have changed since the request.
            let target = check_deletable(&worker, &request)?;
            remove_backup_set(task, &target)?;
            task.line(&format!("Deleted {}", target.display()));
            Ok(json!({ "id": request.id }))
        },
    )
}

/// Returns the canonical directory to delete, or why it must not be deleted.
fn check_deletable(ctx: &Ctx, request: &DeleteRequest) -> CoreResult<PathBuf> {
    let mut parts = Path::new(&request.id).components();
    let single_name = matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(name)), None) if name == request.id.as_str()
    );
    if !single_name {
        return Err(CoreError::invalid("That is not a backup ID."));
    }

    // `list` rejects a symlinked or non-directory backup root and skips symlinked sets.
    let entries = list(ctx)?;
    let Some(position) = entries.iter().position(|e| e.id == request.id) else {
        return Err(CoreError::not_found(
            "That backup is no longer in the inventory.",
        ));
    };
    if position == 0 && !request.confirm_latest {
        return Err(CoreError::invalid(
            "This is the newest recovery point and needs an extra confirmation.",
        ));
    }
    let status = entries[position].manifest_status;
    if status != "valid" && !request.acknowledge_unverified {
        return Err(CoreError::invalid(
            "The contents of this backup cannot be verified and need an extra acknowledgement.",
        ));
    }

    let root = ctx.paths.backup_dir().canonicalize()?;
    let target = root.join(&request.id);
    let meta = fs::symlink_metadata(&target)?;
    if !meta.is_dir() || target.canonicalize()?.parent() != Some(root.as_path()) {
        return Err(CoreError::invalid(
            "The selected backup is not a directory directly inside the backup root.",
        ));
    }
    if status == "missing"
        && meta
            .modified()?
            .elapsed()
            .map_or(true, |age| age < WRITE_GRACE)
    {
        return Err(CoreError::conflict(
            "This backup has no manifest and changed very recently, so it may still be being written.",
        )
        .with_hint("Try again in a few minutes."));
    }
    reject_links_and_mounts(&target, meta.dev())?;
    Ok(target)
}

/// Refuse the whole set if anything inside is a symlink or on another filesystem.
fn reject_links_and_mounts(dir: &Path, device: u64) -> CoreResult<()> {
    let mut pending = vec![dir.to_path_buf()];
    while let Some(current) = pending.pop() {
        for entry in fs::read_dir(&current)? {
            let path = entry?.path();
            let meta = fs::symlink_metadata(&path)?;
            if meta.file_type().is_symlink() {
                return Err(CoreError::invalid(
                    "This backup contains a symbolic link and was not deleted.",
                )
                .with_detail(path.to_string_lossy()));
            }
            if meta.dev() != device {
                return Err(CoreError::invalid(
                    "This backup contains a mounted filesystem and was not deleted.",
                )
                .with_detail(path.to_string_lossy()));
            }
            if meta.is_dir() {
                pending.push(path);
            }
        }
    }
    Ok(())
}

/// The manifest goes last, so a partial failure keeps the entry identifiable.
/// `remove_dir_all` never follows symlinks.
fn remove_backup_set(task: &TaskContext, target: &Path) -> CoreResult<()> {
    let remove = || -> std::io::Result<()> {
        let manifest = target.join("manifest.json");
        for entry in fs::read_dir(target)? {
            let entry = entry?;
            if entry.path() == manifest {
                continue;
            }
            if entry.file_type()?.is_dir() {
                fs::remove_dir_all(entry.path())?;
            } else {
                fs::remove_file(entry.path())?;
            }
        }
        if fs::symlink_metadata(&manifest).is_ok_and(|m| !m.is_dir()) {
            fs::remove_file(&manifest)?;
        }
        // Fails on anything unexpected that is left; never removes the root.
        fs::remove_dir(target)
    };
    task.progress(None, "Deleting backup files");
    remove().map_err(|err| {
        let mut failure = CoreError::from(err);
        failure.detail = Some(failure.message);
        failure.message = "The backup could not be fully deleted.".into();
        failure.with_hint("Some files may already be gone. Check permissions, then refresh.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use crate::process::FakeRunner;
    use crate::tasks::{NullSink, TaskManager, TaskSink, TaskStatus, TaskUpdate};
    use std::sync::Arc;

    fn ctx(home: &Path) -> Ctx {
        Ctx {
            runner: Arc::new(FakeRunner::new()),
            paths: AppPaths::new(home),
            tasks: TaskManager::new(Arc::new(NullSink)),
        }
    }

    #[test]
    fn missing_backup_directory_is_an_empty_inventory() {
        let dir = tempfile::tempdir().unwrap();
        assert!(list(&ctx(dir.path())).unwrap().is_empty());
    }

    #[test]
    fn lists_valid_manifests_newest_first_and_counts_only_copied_items() {
        let dir = tempfile::tempdir().unwrap();
        let backups = AppPaths::new(dir.path()).backup_dir();
        let old = backups.join("20261201-010101-000001");
        let new = backups.join("20261202-010101-000001");
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        fs::write(
            old.join("manifest.json"),
            r#"{"items":[{"path":".bashrc","copied":true}]}"#,
        )
        .unwrap();
        fs::write(new.join("manifest.json"), r#"{"items":[{"path":".gitconfig","copied":true},{"path":".ssh/config","copied":false},{"path":".bashrc","copied":true}]}"#).unwrap();

        let entries = list(&ctx(dir.path())).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].id, "20261202-010101-000001");
        assert_eq!(entries[0].files, Some(2));
        assert_eq!(entries[0].manifest_status, "valid");
        assert_eq!(entries[1].files, Some(1));
    }

    #[test]
    fn invalid_or_missing_manifests_have_unknown_counts_not_zero() {
        let dir = tempfile::tempdir().unwrap();
        let backups = AppPaths::new(dir.path()).backup_dir();
        let invalid = backups.join("20261202-invalid");
        let missing = backups.join("20261201-missing");
        fs::create_dir_all(&invalid).unwrap();
        fs::create_dir_all(&missing).unwrap();
        fs::write(invalid.join("manifest.json"), "{broken").unwrap();

        let entries = list(&ctx(dir.path())).unwrap();
        assert_eq!(entries[0].manifest_status, "invalid");
        assert_eq!(entries[0].files, None);
        assert_eq!(entries[1].manifest_status, "missing");
        assert_eq!(entries[1].files, None);
    }

    #[cfg(unix)]
    #[test]
    fn does_not_follow_backup_directory_or_manifest_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let external = dir.path().join("external");
        fs::create_dir_all(&external).unwrap();
        fs::write(
            external.join("manifest.json"),
            r#"{"items":[{"path":"secret","copied":true}]}"#,
        )
        .unwrap();
        let backup_root = AppPaths::new(dir.path()).backup_dir();
        let backup = backup_root.join("20261202-link-manifest");
        fs::create_dir_all(&backup).unwrap();
        std::os::unix::fs::symlink(external.join("manifest.json"), backup.join("manifest.json"))
            .unwrap();
        let entries = list(&ctx(dir.path())).unwrap();
        assert_eq!(entries[0].manifest_status, "symlink");
        assert_eq!(entries[0].files, None);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_a_backup_directory_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let external = dir.path().join("external-backups");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&external).unwrap();
        let backup_root = AppPaths::new(&home).backup_dir();
        fs::create_dir_all(backup_root.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&external, &backup_root).unwrap();
        let err = list(&ctx(&home)).unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::Invalid);
    }

    #[test]
    fn backup_location_that_is_a_file_is_an_error_not_an_empty_inventory() {
        let dir = tempfile::tempdir().unwrap();
        let backup_root = AppPaths::new(dir.path()).backup_dir();
        fs::create_dir_all(backup_root.parent().unwrap()).unwrap();
        fs::write(&backup_root, "not a directory").unwrap();
        assert!(list(&ctx(dir.path())).is_err());
    }

    const OLD: &str = "20261201-010101-000001";
    const NEW: &str = "20261202-010101-000001";

    fn two_backups(home: &Path) -> PathBuf {
        let root = AppPaths::new(home).backup_dir();
        for id in [OLD, NEW] {
            fs::create_dir_all(root.join(id).join(".ssh")).unwrap();
            fs::write(root.join(id).join(".ssh/config"), "Host x").unwrap();
            fs::write(root.join(id).join("manifest.json"), r#"{"items":[]}"#).unwrap();
        }
        root
    }

    fn request(id: &str) -> DeleteRequest {
        DeleteRequest {
            id: id.into(),
            confirm_latest: false,
            acknowledge_unverified: false,
        }
    }

    #[test]
    fn deletes_only_the_selected_backup_and_reports_task_events() {
        struct Collect(std::sync::Mutex<Vec<TaskUpdate>>);
        impl TaskSink for Collect {
            fn emit(&self, update: &TaskUpdate) {
                self.0.lock().unwrap().push(update.clone());
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let root = two_backups(dir.path());
        fs::write(root.join("unrelated.txt"), "keep").unwrap();
        let sink = Arc::new(Collect(Default::default()));
        let mut ctx = ctx(dir.path());
        ctx.tasks = TaskManager::new(sink.clone());

        let id = delete(&ctx, request(OLD)).unwrap();
        let done = ctx.tasks.wait(id).unwrap();
        assert_eq!(done.status, TaskStatus::Succeeded);
        assert_eq!(done.kind, "backup");
        assert!(!root.join(OLD).exists());
        assert!(root.join(NEW).join(".ssh/config").exists());
        assert!(root.join("unrelated.txt").exists());
        assert_eq!(list(&ctx).unwrap().len(), 1);
        let updates = sink.0.lock().unwrap();
        assert_eq!(updates.first().unwrap().task.status, TaskStatus::Running);
        assert_eq!(updates.last().unwrap().task.status, TaskStatus::Succeeded);
    }

    #[test]
    fn newest_backup_needs_the_stronger_confirmation() {
        let dir = tempfile::tempdir().unwrap();
        let root = two_backups(dir.path());
        let ctx = ctx(dir.path());
        assert!(delete(&ctx, request(NEW)).is_err());
        assert!(root.join(NEW).exists());
        let id = delete(
            &ctx,
            DeleteRequest {
                confirm_latest: true,
                ..request(NEW)
            },
        )
        .unwrap();
        assert_eq!(ctx.tasks.wait(id).unwrap().status, TaskStatus::Succeeded);
        assert!(!root.join(NEW).exists() && root.join(OLD).exists() && root.exists());
    }

    #[test]
    fn rejects_paths_and_ids_outside_the_inventory() {
        let dir = tempfile::tempdir().unwrap();
        let root = two_backups(dir.path());
        let ctx = ctx(dir.path());
        let absolute = root.join(OLD).to_string_lossy().into_owned();
        let trailing = format!("{OLD}/");
        for id in [
            "",
            ".",
            "..",
            "../backups",
            "a/b",
            "2026",
            &absolute,
            &trailing,
        ] {
            let confirmed = DeleteRequest {
                confirm_latest: true,
                acknowledge_unverified: true,
                ..request(id)
            };
            assert!(delete(&ctx, confirmed).is_err(), "accepted {id:?}");
        }
        assert!(root.join(OLD).exists() && root.join(NEW).exists());
        assert!(ctx.tasks.list().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_sets_that_contain_or_are_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let root = two_backups(dir.path());
        let outside = dir.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("keep"), "keep").unwrap();
        std::os::unix::fs::symlink(&outside, root.join(OLD).join(".ssh/link")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("20261130-link")).unwrap();
        let ctx = ctx(dir.path());
        assert!(delete(&ctx, request(OLD)).is_err());
        assert!(delete(&ctx, request("20261130-link")).is_err());
        assert!(root.join(OLD).join("manifest.json").exists());
        assert!(outside.join("keep").exists());
    }

    #[test]
    fn unverifiable_contents_need_acknowledgement() {
        let dir = tempfile::tempdir().unwrap();
        let root = two_backups(dir.path());
        fs::write(root.join(OLD).join("manifest.json"), "{broken").unwrap();
        let ctx = ctx(dir.path());
        assert!(delete(&ctx, request(OLD)).is_err());
        let acknowledged = DeleteRequest {
            acknowledge_unverified: true,
            ..request(OLD)
        };
        let id = delete(&ctx, acknowledged).unwrap();
        assert_eq!(ctx.tasks.wait(id).unwrap().status, TaskStatus::Succeeded);
    }

    #[test]
    fn refuses_a_recent_set_that_may_still_be_being_written() {
        let dir = tempfile::tempdir().unwrap();
        let root = two_backups(dir.path());
        fs::remove_file(root.join(OLD).join("manifest.json")).unwrap();
        let acknowledged = DeleteRequest {
            acknowledge_unverified: true,
            ..request(OLD)
        };
        let err = delete(&ctx(dir.path()), acknowledged).unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::Conflict);
        assert!(root.join(OLD).exists());
    }

    #[cfg(unix)]
    #[test]
    fn permission_failures_are_not_reported_as_success() {
        use std::os::unix::fs::PermissionsExt;
        // Root ignores directory permissions, so there is nothing to observe.
        // SAFETY: geteuid has no preconditions.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = two_backups(dir.path());
        let locked = root.join(OLD).join(".ssh");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();
        let ctx = ctx(dir.path());
        let id = delete(&ctx, request(OLD)).unwrap();
        let done = ctx.tasks.wait(id).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(done.status, TaskStatus::Failed);
        assert!(root.join(OLD).join("manifest.json").exists());
    }
}
