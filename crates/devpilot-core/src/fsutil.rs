//! File-system primitives: atomic writes and marker-delimited managed blocks.

use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

use crate::error::{CoreError, CoreResult};

/// Write via a temporary sibling + fsync + rename, then apply `mode`.
pub fn atomic_write(path: &Path, content: &[u8], mode: u32) -> CoreResult<()> {
    let parent = path
        .parent()
        .ok_or_else(|| CoreError::invalid("Path has no parent directory."))?;
    fs::create_dir_all(parent)?;
    let file_name = path
        .file_name()
        .ok_or_else(|| CoreError::invalid("Path has no file name."))?;
    let tmp = parent.join(format!(".{}.devpilot-tmp", file_name.to_string_lossy()));
    {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(mode)
            .open(&tmp)?;
        file.write_all(content)?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    Ok(())
}

/// Replace the text between `begin` and `end` markers (inclusive) with `block`,
/// or append `block` when no markers exist. Refuses to touch a file that contains
/// only one of the markers, or markers in the wrong order.
/// Write a user-owned config file. A symlinked dotfile is updated at its target
/// instead of being replaced, and an existing file keeps its permissions.
pub fn write_preserving(path: &Path, content: &[u8], default_mode: u32) -> CoreResult<()> {
    let target = match fs::canonicalize(path) {
        Ok(target) => target,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => path.to_path_buf(),
        Err(err) => return Err(err.into()),
    };
    let mode = fs::metadata(&target)
        .map(|m| m.permissions().mode() & 0o777)
        .unwrap_or(default_mode);
    atomic_write(&target, content, mode)
}

pub fn replace_managed_block(
    existing: &str,
    begin: &str,
    end: &str,
    block: &str,
) -> CoreResult<String> {
    let has_begin = existing.contains(begin);
    let has_end = existing.contains(end);
    if has_begin != has_end {
        return Err(CoreError::conflict(
            "Only one DevPilot managed marker exists in this file. It was left unchanged.",
        )
        .with_hint("Remove the stray marker line or restore the file from a DevPilot backup."));
    }
    if has_begin {
        let start = existing.find(begin).unwrap_or_default();
        let finish = existing[start..]
            .find(end)
            .map(|offset| start + offset + end.len())
            .ok_or_else(|| {
                CoreError::conflict(
                    "DevPilot managed markers are out of order. The file was left unchanged.",
                )
            })?;
        Ok(format!(
            "{}{}{}",
            &existing[..start],
            block,
            &existing[finish..]
        ))
    } else if existing.trim().is_empty() {
        Ok(format!("{block}\n"))
    } else {
        Ok(format!("{}\n\n{block}\n", existing.trim_end()))
    }
}

/// Read a file as UTF-8, treating a missing file as empty.
pub fn read_or_empty(path: &Path) -> CoreResult<String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(err) => Err(err.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: &str = "# >>> begin >>>";
    const E: &str = "# <<< end <<<";

    #[test]
    fn appends_block_preserving_existing_content() {
        let out =
            replace_managed_block("[user]\n\tname = x\n", B, E, &format!("{B}\nnew\n{E}")).unwrap();
        assert_eq!(out, format!("[user]\n\tname = x\n\n{B}\nnew\n{E}\n"));
    }

    #[test]
    fn replaces_only_the_managed_section() {
        let before = format!("top\n{B}\nold\n{E}\nbottom\n");
        let out = replace_managed_block(&before, B, E, &format!("{B}\nnew\n{E}")).unwrap();
        assert_eq!(out, format!("top\n{B}\nnew\n{E}\nbottom\n"));
    }

    #[test]
    fn refuses_inconsistent_markers() {
        assert!(replace_managed_block(&format!("{B}\nx\n"), B, E, "b").is_err());
        assert!(replace_managed_block(&format!("{E}\n{B}\n"), B, E, "b").is_err());
    }

    #[test]
    fn atomic_write_sets_mode_and_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/config");
        atomic_write(&path, b"data", 0o600).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "data");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }
}
