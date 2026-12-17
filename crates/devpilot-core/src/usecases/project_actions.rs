//! Workspace and project changes.

use std::fs;
use std::path::{Component, Path, PathBuf};

use super::{Ctx, actions, projects};
use crate::catalog;
use crate::config::{Config, Workspace};
use crate::error::{CoreError, CoreResult};
use crate::process::CommandSpec;
use crate::tasks::TaskId;

/// A random UUID from the kernel, matching the classic app's identifiers.
pub(crate) fn new_id() -> CoreResult<String> {
    Ok(fs::read_to_string("/proc/sys/kernel/random/uuid")?
        .trim()
        .to_string())
}

fn existing_dir(path: &str) -> CoreResult<PathBuf> {
    let requested = Path::new(path);
    if !requested.is_absolute() {
        return Err(CoreError::invalid("Choose an absolute folder path."));
    }
    let canonical = fs::canonicalize(requested)
        .map_err(|_| CoreError::not_found(format!("{path} does not exist.")))?;
    if !canonical.is_dir() {
        return Err(CoreError::invalid(format!("{path} is not a folder.")));
    }
    Ok(canonical)
}

fn single_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(part)), None) if part == name
    )
}

pub fn set_workspace_root(ctx: &Ctx, path: &str) -> CoreResult<()> {
    let mut cfg = Config::load(&ctx.paths)?;
    cfg.set_workspace_root(path.trim())?;
    cfg.save()
}

fn push_workspace(cfg: &mut Config, name: &str, path: &str) -> CoreResult<String> {
    let mut workspaces = cfg.workspaces();
    if workspaces.iter().any(|w| w.path == path) {
        return Err(CoreError::conflict("That folder is already registered."));
    }
    let id = new_id()?;
    workspaces.push(Workspace {
        id: id.clone(),
        name: name.to_string(),
        path: path.to_string(),
        git_profile_id: None,
    });
    cfg.set_workspaces(&workspaces)?;
    Ok(id)
}

/// Create a new folder under the primary workspace root and register it.
pub fn create_workspace(ctx: &Ctx, name: &str) -> CoreResult<()> {
    let name = name.trim();
    if !single_name(name) || name.chars().any(char::is_control) {
        return Err(CoreError::invalid("Enter a single folder name."));
    }
    let mut cfg = Config::load(&ctx.paths)?;
    let path = Path::new(&cfg.workspace_root()).join(name);
    if path.symlink_metadata().is_ok() {
        return Err(CoreError::conflict(
            "That folder already exists. Register it instead.",
        ));
    }
    push_workspace(&mut cfg, name, &path.to_string_lossy())?;
    fs::create_dir_all(&path)?;
    cfg.save()
}

pub fn register_workspace(ctx: &Ctx, path: &str, name: &str) -> CoreResult<()> {
    let dir = existing_dir(path)?;
    let fallback = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "workspace".into());
    let name = match name.trim() {
        "" => fallback,
        given => given.to_string(),
    };
    let mut cfg = Config::load(&ctx.paths)?;
    push_workspace(&mut cfg, &name, &dir.to_string_lossy())?;
    cfg.save()
}

/// Forget a registration. Files are never touched.
pub fn unregister_workspace(ctx: &Ctx, id: &str) -> CoreResult<()> {
    let mut cfg = Config::load(&ctx.paths)?;
    let mut workspaces = cfg.workspaces();
    let before = workspaces.len();
    workspaces.retain(|w| w.id != id);
    if workspaces.len() == before {
        return Err(CoreError::not_found("That workspace is not registered."));
    }
    cfg.set_workspaces(&workspaces)?;
    cfg.save()
}

/// Assign (or clear) the Git profile of a folder, registering it if needed.
pub fn assign_profile(ctx: &Ctx, path: &str, profile_id: Option<&str>) -> CoreResult<()> {
    let mut cfg = Config::load(&ctx.paths)?;
    if let Some(id) = profile_id {
        if !cfg.git_profiles().iter().any(|p| p.id == id) {
            return Err(CoreError::not_found("That Git profile no longer exists."));
        }
    }
    if !cfg.workspaces().iter().any(|w| w.path == path) {
        let dir = existing_dir(path)?;
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        push_workspace(&mut cfg, &name, path)?;
    }
    let mut workspaces = cfg.workspaces();
    for w in workspaces.iter_mut().filter(|w| w.path == path) {
        w.git_profile_id = profile_id.map(String::from);
    }
    cfg.set_workspaces(&workspaces)?;
    cfg.save()
}

/// Run `serena project generate-yml` in a known project.
pub fn serena_init(ctx: &Ctx, path: &str) -> CoreResult<TaskId> {
    let dir = existing_dir(path)?;
    if !projects::allowed_paths(ctx)?.contains(&dir) {
        return Err(CoreError::invalid(
            "Choose a discovered project or registered workspace.",
        ));
    }
    let serena = actions::require(ctx, "serena", "Install Serena from the Toolkit page.")?;
    let spec = CommandSpec::new(serena)
        .args(["project", "generate-yml"])
        .cwd(dir)
        .timeout_secs(300);
    actions::command_task(ctx, "Initialize Serena", "toolkit", spec, "Serena")
}

/// Open a coding agent in a terminal inside `path`.
pub fn launch_agent(ctx: &Ctx, path: &str, agent_id: &str) -> CoreResult<()> {
    let dir = existing_dir(path)?;
    let agent = catalog::agent(agent_id).ok_or_else(|| CoreError::invalid("Unknown agent."))?;
    let executable = actions::require(ctx, agent.command, "Install it from the AI Agents page.")?;
    let script = crate::adapters::terminal::script_in_dir(&dir, &[&executable]);
    actions::open_terminal(ctx, &dir, &script)
}
