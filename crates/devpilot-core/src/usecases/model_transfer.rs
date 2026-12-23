//! Move one Ollama model between computers through a folder (for example a USB drive).
//!
//! Ollama keeps `manifests/<host>/<namespace>/<model>/<tag>` (JSON) and content-addressed
//! `blobs/sha256-<hex>`. A pack folder uses the same layout, so it can also be copied by hand.
//! Every blob is checked against the SHA-256 in its file name before it is accepted.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::models::models_dir;
use super::{Ctx, actions};
use crate::adapters::hardware;
use crate::domain::models::valid_name;
use crate::error::{CoreError, CoreResult};
use crate::process::{CommandSpec, Runner};
use crate::tasks::{TaskContext, TaskId};

pub const PACK_DIR: &str = "DevPilot-Ollama-Models";
const DEFAULT_HOST: &str = "registry.ollama.ai";
const CHUNK: usize = 4 * 1024 * 1024;

/// Runs as root with fixed text; every value arrives as a positional argument, never as script text.
const ADMIN_SCRIPT: &str = r#"set -e
src="$1"; dst="$2"; uid="$3"; gid="$4"; shift 4
for rel in "$@"; do
  mkdir -p "$dst/$(dirname "$rel")"
  [ -e "$dst/$rel" ] || cp "$src/$rel" "$dst/$rel"
  chown "$uid:$gid" "$dst/$rel"
done
chown "$uid:$gid" "$dst" "$dst/blobs" 2>/dev/null || true
chown -R "$uid:$gid" "$dst/manifests""#;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackModel {
    pub name: String,
    pub size_mb: u64,
    pub installed: bool,
    /// False when a file of the model is missing or has the wrong size.
    pub complete: bool,
}

#[derive(Debug)]
struct Blob {
    rel: String,
    hex: String,
    size: u64,
}

#[derive(Debug)]
struct ModelFiles {
    manifest_rel: String,
    blobs: Vec<Blob>,
}

impl ModelFiles {
    fn total(&self) -> u64 {
        self.blobs.iter().map(|b| b.size).sum()
    }
}

fn safe_component(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && part.len() <= 128
        && part
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:-".contains(c))
}

/// `qwen3:8b` -> `manifests/registry.ollama.ai/library/qwen3/8b`.
fn name_to_manifest_rel(name: &str) -> Option<String> {
    if !valid_name(name) {
        return None;
    }
    let (path, tag) = match name.rsplit_once(':') {
        Some((p, t)) if !t.contains('/') => (p, t),
        _ => (name, "latest"),
    };
    let parts: Vec<&str> = path.split('/').collect();
    let (host, ns, model) = match parts.as_slice() {
        [m] => (DEFAULT_HOST, "library", *m),
        [n, m] => (DEFAULT_HOST, *n, *m),
        [h, n, m] => (*h, *n, *m),
        _ => return None,
    };
    [host, ns, model, tag]
        .iter()
        .all(|p| safe_component(p))
        .then(|| format!("manifests/{host}/{ns}/{model}/{tag}"))
}

fn manifest_rel_to_name(rel: &str) -> Option<String> {
    let parts: Vec<&str> = rel.strip_prefix("manifests/")?.split('/').collect();
    let [host, ns, model, tag] = parts.as_slice() else {
        return None;
    };
    Some(match (*host == DEFAULT_HOST, *ns == "library") {
        (true, true) => format!("{model}:{tag}"),
        (true, false) => format!("{ns}/{model}:{tag}"),
        _ => format!("{host}/{ns}/{model}:{tag}"),
    })
}

fn blob_rel(digest: &str) -> Option<(String, String)> {
    let hex = digest.strip_prefix("sha256:")?;
    (hex.len() == 64 && hex.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')))
        .then(|| (format!("blobs/sha256-{hex}"), hex.to_string()))
}

/// Read a manifest and list the blobs it needs. `size` is what the manifest declares.
fn read_model(root: &Path, manifest_rel: &str) -> CoreResult<ModelFiles> {
    let text = fs::read_to_string(root.join(manifest_rel))
        .map_err(|_| CoreError::not_found("That model is not in this folder."))?;
    let manifest: Value = serde_json::from_str(&text)
        .map_err(|_| CoreError::invalid("The model's manifest is damaged."))?;
    let mut blobs: Vec<Blob> = Vec::new();
    let layers = manifest["layers"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    for item in std::iter::once(&manifest["config"]).chain(layers) {
        let Some(digest) = item["digest"].as_str() else {
            continue;
        };
        let (rel, hex) = blob_rel(digest)
            .ok_or_else(|| CoreError::invalid("The model's manifest lists an unexpected file."))?;
        if blobs.iter().any(|b| b.rel == rel) {
            continue;
        }
        blobs.push(Blob {
            rel,
            hex,
            size: item["size"].as_u64().unwrap_or(0),
        });
    }
    if blobs.is_empty() {
        return Err(CoreError::invalid("The model's manifest lists no files."));
    }
    Ok(ModelFiles {
        manifest_rel: manifest_rel.to_string(),
        blobs,
    })
}

fn has_blob(root: &Path, blob: &Blob) -> bool {
    fs::metadata(root.join(&blob.rel)).is_ok_and(|m| m.is_file() && m.len() == blob.size)
}

fn list_manifests(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, rel: String, depth: usize, out: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !safe_component(&name) {
                continue;
            }
            let path = entry.path();
            let rel = format!("{rel}/{name}");
            if depth == 4 {
                if path.is_file() {
                    out.push(rel);
                }
            } else if path.is_dir() {
                walk(&path, rel, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(&root.join("manifests"), "manifests".into(), 1, &mut out);
    out.sort();
    out
}

fn pack_root(dir: &Path) -> CoreResult<PathBuf> {
    [dir.to_path_buf(), dir.join(PACK_DIR)]
        .into_iter()
        .find(|p| p.join("manifests").is_dir())
        .ok_or_else(|| CoreError::not_found("No exported Ollama models were found in that folder."))
}

/// What a folder holds: models available to import and whether each is already installed here.
pub fn inspect_pack(ctx: &Ctx, dir: &str) -> CoreResult<Vec<PackModel>> {
    inspect_pack_in(&models_dir(ctx), dir)
}

fn inspect_pack_in(models: &Path, dir: &str) -> CoreResult<Vec<PackModel>> {
    let root = pack_root(Path::new(dir))?;
    Ok(list_manifests(&root)
        .into_iter()
        .filter_map(|rel| {
            let name = manifest_rel_to_name(&rel)?;
            let files = read_model(&root, &rel).ok()?;
            Some(PackModel {
                size_mb: files.total() / (1024 * 1024),
                installed: models.join(&rel).is_file(),
                complete: files.blobs.iter().all(|b| has_blob(&root, b)),
                name,
            })
        })
        .collect())
}

struct Progress<'a> {
    task: &'a TaskContext,
    total: u64,
    done: u64,
    last: Instant,
}

impl Progress<'_> {
    fn advance(&mut self, bytes: u64, what: &str) {
        self.done += bytes;
        if self.last.elapsed() >= Duration::from_millis(250) || self.done >= self.total {
            self.last = Instant::now();
            let fraction = if self.total == 0 {
                1.0
            } else {
                self.done as f32 / self.total as f32
            };
            self.task.progress(
                Some(fraction),
                format!(
                    "{what} ({} of {} MB)",
                    self.done / 1_048_576,
                    self.total / 1_048_576
                ),
            );
        }
    }
}

fn hash_error(rel: &str) -> CoreError {
    CoreError::new(
        crate::error::ErrorCode::Io,
        format!("{rel} is damaged (its checksum does not match). Nothing was imported from it."),
    )
}

/// Copy `src` to `dst` through a `.partial` file, hashing on the way. The result replaces `dst` only when the hash matches.
fn copy_verified(
    src: &Path,
    dst: &Path,
    blob: &Blob,
    progress: &mut Progress,
    what: &str,
) -> CoreResult<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let partial = dst.with_extension("partial");
    let result = (|| -> CoreResult<()> {
        let mut input = fs::File::open(src)?;
        let mut output = fs::File::create(&partial)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; CHUNK];
        loop {
            progress.task.check_cancelled()?;
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            output.write_all(&buf[..n])?;
            progress.advance(n as u64, what);
        }
        output.sync_all()?;
        if format!("{:x}", hasher.finalize()) != blob.hex {
            return Err(hash_error(&blob.rel));
        }
        fs::rename(&partial, dst)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result
}

fn verify_only(src: &Path, blob: &Blob, progress: &mut Progress, what: &str) -> CoreResult<()> {
    let mut input = fs::File::open(src)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        progress.task.check_cancelled()?;
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        progress.advance(n as u64, what);
    }
    if format!("{:x}", hasher.finalize()) == blob.hex {
        Ok(())
    } else {
        Err(hash_error(&blob.rel))
    }
}

fn free_mb(runner: &dyn Runner, dir: &Path) -> Option<u64> {
    hardware::disk_free_mb(runner, dir)
}

fn need_space(runner: &dyn Runner, dir: &Path, bytes: u64, what: &str) -> CoreResult<()> {
    let needed_mb = bytes / (1024 * 1024) + 64;
    match free_mb(runner, dir) {
        Some(free) if free < needed_mb => Err(CoreError::conflict(format!(
            "Not enough free space {what}: {needed_mb} MB needed, {free} MB free."
        ))),
        _ => Ok(()),
    }
}

/// Copy one installed model into `<dest>/DevPilot-Ollama-Models`.
pub fn export(ctx: &Ctx, name: &str, dest: &str) -> CoreResult<TaskId> {
    export_from(ctx, &models_dir(ctx), name, dest)
}

fn export_from(ctx: &Ctx, root: &Path, name: &str, dest: &str) -> CoreResult<TaskId> {
    let rel = name_to_manifest_rel(name)
        .ok_or_else(|| CoreError::invalid("That is not a valid model name."))?;
    let dest = PathBuf::from(dest);
    if !dest.is_absolute() || !dest.is_dir() {
        return Err(CoreError::invalid(
            "Choose an existing folder as the destination.",
        ));
    }
    let files =
        read_model(root, &rel).map_err(|_| CoreError::not_found("That model is not installed."))?;
    if let Some(missing) = files.blobs.iter().find(|b| !has_blob(root, b)) {
        return Err(
            CoreError::conflict("A file of this model is missing or unreadable.").with_hint(
                format!("Download the model again. Missing: {}", missing.rel),
            ),
        );
    }
    let pack = dest.join(PACK_DIR);
    let pending: u64 = files
        .blobs
        .iter()
        .filter(|b| !has_blob(&pack, b))
        .map(|b| b.size)
        .sum();
    need_space(ctx.runner.as_ref(), &dest, pending, "on the destination")?;
    let root = root.to_path_buf();
    let title = format!("Export {name}");
    ctx.tasks
        .spawn(title, "models", Some("models-copy".into()), move |task| {
            let mut progress = Progress {
                task,
                total: pending,
                done: 0,
                last: Instant::now(),
            };
            for blob in &files.blobs {
                if has_blob(&pack, blob) {
                    continue;
                }
                copy_verified(
                    &root.join(&blob.rel),
                    &pack.join(&blob.rel),
                    blob,
                    &mut progress,
                    "Copying",
                )?;
            }
            let manifest_dst = pack.join(&files.manifest_rel);
            if let Some(parent) = manifest_dst.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(root.join(&files.manifest_rel), &manifest_dst)?;
            task.line(&format!("Saved to {}", pack.display()));
            Ok(json!({ "path": pack.to_string_lossy() }))
        })
}

/// Bring models from a pack folder into this computer's Ollama store.
pub fn import(ctx: &Ctx, dir: &str, names: &[String]) -> CoreResult<TaskId> {
    let root = models_dir(ctx);
    let admin = if writable(&root) {
        None
    } else {
        Some(owner_of(&root))
    };
    import_into(ctx, Path::new(dir), &root, names, admin)
}

/// Can the current user create files in `root` (or the nearest existing parent)?
fn writable(root: &Path) -> bool {
    let mut target = root;
    while !target.exists() {
        match target.parent() {
            Some(p) => target = p,
            None => return false,
        }
    }
    let Ok(c) = std::ffi::CString::new(target.to_string_lossy().as_bytes()) else {
        return false;
    };
    // SAFETY: `c` is a valid NUL-terminated path for the duration of the call.
    unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

fn owner_of(root: &Path) -> (u32, u32) {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(root)
        .map(|m| (m.uid(), m.gid()))
        .unwrap_or((0, 0))
}

fn import_into(
    ctx: &Ctx,
    dir: &Path,
    root: &Path,
    names: &[String],
    admin: Option<(u32, u32)>,
) -> CoreResult<TaskId> {
    if names.is_empty() {
        return Err(CoreError::invalid("Choose at least one model."));
    }
    let pack = pack_root(dir)?;
    let mut plan: Vec<ModelFiles> = Vec::new();
    for name in names {
        let rel = name_to_manifest_rel(name)
            .ok_or_else(|| CoreError::invalid(format!("{name} is not a valid model name.")))?;
        if root.join(&rel).is_file() {
            continue; // Already installed: never overwritten.
        }
        let files = read_model(&pack, &rel)?;
        if let Some(bad) = files.blobs.iter().find(|b| !has_blob(&pack, b)) {
            return Err(
                CoreError::conflict(format!("{name} is incomplete in that folder."))
                    .with_hint(format!("Missing or wrong size: {}", bad.rel)),
            );
        }
        plan.push(files);
    }
    if plan.is_empty() {
        return Err(CoreError::conflict("These models are already installed."));
    }
    // Blobs shared between models (or already present) are copied once.
    let mut blobs: Vec<&Blob> = Vec::new();
    for b in plan.iter().flat_map(|f| &f.blobs) {
        if !has_blob(root, b) && !blobs.iter().any(|x| x.rel == b.rel) {
            blobs.push(b);
        }
    }
    let bytes: u64 = blobs.iter().map(|b| b.size).sum();
    need_space(ctx.runner.as_ref(), root, bytes, "on this computer")?;
    if admin.is_some() {
        actions::require(ctx, "pkexec", "Install the policykit-1 package.")?;
    }
    let runner = ctx.runner.clone();
    let root = root.to_path_buf();
    let title = if plan.len() == 1 {
        format!("Import {}", names[0])
    } else {
        format!("Import {} models", plan.len())
    };
    let blobs: Vec<(String, String, u64)> = blobs
        .iter()
        .map(|b| (b.rel.clone(), b.hex.clone(), b.size))
        .collect();
    let manifests: Vec<String> = plan.iter().map(|f| f.manifest_rel.clone()).collect();
    ctx.tasks
        .spawn(title, "models", Some("models-copy".into()), move |task| {
            let mut progress = Progress {
                task,
                total: bytes,
                done: 0,
                last: Instant::now(),
            };
            let blob_of = |rel: &str, hex: &str, size: u64| Blob {
                rel: rel.to_string(),
                hex: hex.to_string(),
                size,
            };
            match admin {
                None => {
                    for (rel, hex, size) in &blobs {
                        copy_verified(
                            &pack.join(rel),
                            &root.join(rel),
                            &blob_of(rel, hex, *size),
                            &mut progress,
                            "Importing",
                        )?;
                    }
                    for rel in &manifests {
                        let dst = root.join(rel);
                        if let Some(parent) = dst.parent() {
                            fs::create_dir_all(parent)?;
                        }
                        fs::copy(pack.join(rel), dst)?;
                    }
                }
                Some((uid, gid)) => {
                    // Check every file first, so root never copies something damaged.
                    for (rel, hex, size) in &blobs {
                        verify_only(
                            &pack.join(rel),
                            &blob_of(rel, hex, *size),
                            &mut progress,
                            "Checking",
                        )?;
                    }
                    task.progress(None, "Waiting for administrator permission");
                    let mut spec = CommandSpec::new("sh")
                        .args(["-c", ADMIN_SCRIPT, "devpilot-import"])
                        .arg(pack.to_string_lossy())
                        .arg(root.to_string_lossy())
                        .arg(uid.to_string())
                        .arg(gid.to_string())
                        .timeout_secs(4 * 3600)
                        .admin();
                    for rel in blobs.iter().map(|b| &b.0).chain(manifests.iter()) {
                        spec = spec.arg(rel.clone());
                    }
                    actions::run_logged(task, runner.as_ref(), &spec, "Import")?;
                }
            }
            Ok(Value::Null)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use crate::process::{FakeRunner, Output};
    use crate::tasks::{NullSink, TaskManager, TaskStatus};
    use std::sync::Arc;

    fn ctx(fake: FakeRunner) -> (Ctx, tempfile::TempDir, Arc<FakeRunner>) {
        let home = tempfile::tempdir().unwrap();
        let fake = Arc::new(fake);
        (
            Ctx {
                runner: fake.clone(),
                paths: AppPaths::new(home.path()),
                tasks: TaskManager::new(Arc::new(NullSink)),
            },
            home,
            fake,
        )
    }

    /// Build a tiny Ollama store holding `qwen3:8b` with two blobs.
    fn store(dir: &Path, corrupt_second: bool) -> (Vec<u8>, Vec<u8>) {
        let a = b"model weights".to_vec();
        let b = b"template".to_vec();
        let hex = |d: &[u8]| format!("{:x}", Sha256::digest(d));
        fs::create_dir_all(dir.join("blobs")).unwrap();
        fs::create_dir_all(dir.join("manifests/registry.ollama.ai/library/qwen3")).unwrap();
        fs::write(dir.join(format!("blobs/sha256-{}", hex(&a))), &a).unwrap();
        let stored_b = if corrupt_second {
            b"templatX".to_vec()
        } else {
            b.clone()
        };
        fs::write(dir.join(format!("blobs/sha256-{}", hex(&b))), stored_b).unwrap();
        let manifest = json!({"config":{"digest":format!("sha256:{}", hex(&a)),"size":a.len()},"layers":[{"digest":format!("sha256:{}", hex(&b)),"size":b.len()}]});
        fs::write(
            dir.join("manifests/registry.ollama.ai/library/qwen3/8b"),
            manifest.to_string(),
        )
        .unwrap();
        (a, b)
    }

    #[test]
    fn maps_names_to_manifest_paths_and_back() {
        assert_eq!(
            name_to_manifest_rel("qwen3:8b").unwrap(),
            "manifests/registry.ollama.ai/library/qwen3/8b"
        );
        assert_eq!(
            name_to_manifest_rel("llama3").unwrap(),
            "manifests/registry.ollama.ai/library/llama3/latest"
        );
        assert_eq!(
            name_to_manifest_rel("someone/tool:q4").unwrap(),
            "manifests/registry.ollama.ai/someone/tool/q4"
        );
        assert_eq!(
            manifest_rel_to_name("manifests/registry.ollama.ai/library/qwen3/8b").unwrap(),
            "qwen3:8b"
        );
        assert_eq!(
            manifest_rel_to_name("manifests/registry.ollama.ai/someone/tool/q4").unwrap(),
            "someone/tool:q4"
        );
        assert!(name_to_manifest_rel("../etc:passwd").is_none());
        assert!(name_to_manifest_rel("a/b/c/d:1").is_none());
        assert!(!safe_component(".."));
    }

    #[test]
    fn exports_then_imports_with_checksums() {
        let (c, home, _) = ctx(FakeRunner::new().on(&["df"], Ok(Output::ok("Filesystem 1024-blocks Used Available Capacity Mounted\n/dev/x 100000000 1 99999999 1% /\n"))));
        let source = home.path().join("src-store");
        store(&source, false);
        let usb = home.path().join("usb");
        fs::create_dir_all(&usb).unwrap();
        assert!(export_from(&c, &source, "missing:1b", usb.to_str().unwrap()).is_err());
        let id = export_from(&c, &source, "qwen3:8b", usb.to_str().unwrap()).unwrap();
        assert_eq!(c.tasks.wait(id).unwrap().status, TaskStatus::Succeeded);
        assert!(
            usb.join(PACK_DIR)
                .join("manifests/registry.ollama.ai/library/qwen3/8b")
                .is_file()
        );

        let target = home.path().join("dst-store");
        let found = inspect_pack_in(&target, usb.to_str().unwrap()).unwrap();
        assert_eq!(found.len(), 1);
        assert!(found[0].complete && !found[0].installed && found[0].name == "qwen3:8b");
        let id = import_into(&c, &usb, &target, &["qwen3:8b".to_string()], None).unwrap();
        assert_eq!(c.tasks.wait(id).unwrap().status, TaskStatus::Succeeded);
        assert_eq!(
            list_manifests(&target),
            ["manifests/registry.ollama.ai/library/qwen3/8b"]
        );
        assert!(
            read_model(&target, &list_manifests(&target)[0])
                .unwrap()
                .blobs
                .iter()
                .all(|b| has_blob(&target, b))
        );
        // Already installed: never overwritten.
        assert!(import_into(&c, &usb, &target, &["qwen3:8b".to_string()], None).is_err());
        assert!(inspect_pack_in(&target, usb.to_str().unwrap()).unwrap()[0].installed);
    }

    #[test]
    fn rejects_damaged_files_and_leaves_nothing_behind() {
        let (c, home, _) = ctx(FakeRunner::new());
        let pack = home.path().join("pack");
        store(&pack, true);
        let target = home.path().join("dst");
        let id = import_into(&c, &pack, &target, &["qwen3:8b".to_string()], None).unwrap();
        let done = c.tasks.wait(id).unwrap();
        assert_eq!(done.status, TaskStatus::Failed);
        assert!(done.error.unwrap().message.contains("damaged"));
        assert!(!target.join("manifests").exists());
        let leftovers = fs::read_dir(target.join("blobs"))
            .map(|d| {
                d.flatten()
                    .filter(|e| e.path().extension().is_some_and(|x| x == "partial"))
                    .count()
            })
            .unwrap_or(0);
        assert_eq!(leftovers, 0);
    }

    #[test]
    fn privileged_import_is_one_pkexec_call_with_fixed_script() {
        let (c, home, fake) = ctx(FakeRunner::new()
            .with_programs(&["pkexec"])
            .on(&["pkexec"], Ok(Output::ok(""))));
        let pack = home.path().join("pack");
        store(&pack, false);
        let target = home.path().join("system-store");
        let id = import_into(
            &c,
            &pack,
            &target,
            &["qwen3:8b".to_string()],
            Some((998, 998)),
        )
        .unwrap();
        assert_eq!(c.tasks.wait(id).unwrap().status, TaskStatus::Succeeded);
        let calls: Vec<Vec<String>> = fake
            .calls()
            .iter()
            .map(|c| c.argv())
            .filter(|a| a.first().is_some_and(|p| p == "pkexec"))
            .collect();
        assert_eq!(calls.len(), 1);
        let argv = &calls[0];
        assert_eq!(argv[1], "sh");
        assert_eq!(argv[3], ADMIN_SCRIPT);
        assert!(argv.contains(&"998".to_string()));
        assert!(
            argv.iter()
                .any(|a| a == "manifests/registry.ollama.ai/library/qwen3/8b")
        );
        assert_eq!(
            argv.iter()
                .filter(|a| a.starts_with("blobs/sha256-"))
                .count(),
            2
        );
    }
}
