use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use super::Ctx;
use crate::error::{CoreError, CoreResult};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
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
}
