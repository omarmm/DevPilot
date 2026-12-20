//! Git identity and SSH changes. Private key contents are never read.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::project_actions::new_id;
use super::{Ctx, actions, backups};
use crate::adapters::{apt, terminal};
use crate::config::{Config, GitProfile};
use crate::domain::gitconfig::{self, ProfileInput, validate_profile};
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::fsutil::{atomic_write, read_or_empty, replace_managed_block, write_preserving};
use crate::paths::{GIT_BEGIN, GIT_END, SSH_BEGIN, SSH_END};
use crate::process::{CommandSpec, shell_quote};
use crate::tasks::TaskId;

/// Per-profile actions that need the user in a terminal.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProfileAction {
    GenerateKey,
    AddToAgent,
    TestSsh,
    GhLogin,
}

pub fn profile_action(ctx: &Ctx, id: &str, action: ProfileAction) -> CoreResult<()> {
    match action {
        ProfileAction::GenerateKey => generate_key(ctx, id),
        ProfileAction::AddToAgent => add_to_agent(ctx, id),
        ProfileAction::TestSsh => test_in_terminal(ctx, id),
        ProfileAction::GhLogin => gh_login(ctx, id),
    }
}

/// Create a profile, or update the one with `id`. Returns the profile ID.
pub fn save_profile(ctx: &Ctx, id: Option<&str>, input: &ProfileInput) -> CoreResult<String> {
    let clean = validate_profile(input)?;
    let mut cfg = Config::load(&ctx.paths)?;
    let mut profiles = cfg.git_profiles();
    let index = match id {
        Some(id) => Some(
            profiles
                .iter()
                .position(|p| p.id == id)
                .ok_or_else(|| CoreError::not_found("That Git profile no longer exists."))?,
        ),
        None => None,
    };
    let mut profile = match index {
        Some(i) => profiles[i].clone(),
        None => GitProfile {
            id: new_id()?,
            name: String::new(),
            git_name: String::new(),
            email: String::new(),
            host: String::new(),
            username: String::new(),
            auth: String::new(),
            host_alias: String::new(),
            key_path: String::new(),
        },
    };
    profile.name = clean.name;
    profile.git_name = clean.git_name;
    profile.email = clean.email;
    profile.host = clean.host;
    profile.username = clean.username;
    profile.auth = clean.auth;
    // Keep an existing alias and key so renaming never orphans an SSH key.
    if profile.auth == "ssh" && (profile.host_alias.is_empty() || profile.key_path.is_empty()) {
        let taken: Vec<String> = profiles.iter().map(|p| p.host_alias.clone()).collect();
        profile.host_alias = gitconfig::make_alias(&profile.host, &profile.name, &taken);
        profile.key_path = ctx
            .paths
            .ssh_dir()
            .join(format!("id_ed25519_{}", profile.host_alias))
            .to_string_lossy()
            .into_owned();
    }
    let saved = profile.id.clone();
    match index {
        Some(i) => profiles[i] = profile,
        None => profiles.push(profile),
    }
    cfg.set_git_profiles(&profiles)?;
    cfg.save()?;
    Ok(saved)
}

/// Remove a profile and its workspace assignments. Keys and written config stay.
pub fn remove_profile(ctx: &Ctx, id: &str) -> CoreResult<()> {
    let mut cfg = Config::load(&ctx.paths)?;
    let mut profiles = cfg.git_profiles();
    let before = profiles.len();
    profiles.retain(|p| p.id != id);
    if profiles.len() == before {
        return Err(CoreError::not_found("That Git profile no longer exists."));
    }
    let mut workspaces = cfg.workspaces();
    for w in &mut workspaces {
        if w.git_profile_id.as_deref() == Some(id) {
            w.git_profile_id = None;
        }
    }
    cfg.set_git_profiles(&profiles)?;
    cfg.set_workspaces(&workspaces)?;
    cfg.save()
}

fn profile(ctx: &Ctx, id: &str, auth: &str) -> CoreResult<GitProfile> {
    let profile = Config::load(&ctx.paths)?
        .git_profiles()
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| CoreError::not_found("That Git profile no longer exists."))?;
    if profile.auth != auth {
        return Err(CoreError::invalid(format!(
            "This action needs an {} profile.",
            auth.to_uppercase()
        )));
    }
    // Stored values may have been edited by hand; validate before using them.
    validate_profile(&ProfileInput {
        name: profile.name.clone(),
        git_name: profile.git_name.clone(),
        email: profile.email.clone(),
        host: profile.host.clone(),
        username: profile.username.clone(),
        auth: profile.auth.clone(),
    })?;
    Ok(profile)
}

fn key_path(ctx: &Ctx, profile: &GitProfile) -> CoreResult<PathBuf> {
    let key = ctx.paths.expand(&profile.key_path);
    if !key.is_absolute() {
        return Err(CoreError::invalid("This profile has no SSH key path."));
    }
    Ok(key)
}

fn existing_key(ctx: &Ctx, profile: &GitProfile) -> CoreResult<PathBuf> {
    let key = key_path(ctx, profile)?;
    if !key.is_file() {
        return Err(CoreError::not_found("Generate the SSH key first."));
    }
    Ok(key)
}

fn terminal_command(ctx: &Ctx, argv: &[&str]) -> CoreResult<()> {
    let home = ctx.paths.home();
    actions::open_terminal(ctx, home, &terminal::script_in_dir(home, argv))
}

/// Generate an Ed25519 key in a terminal, where the user chooses the passphrase.
/// An existing key is never overwritten.
pub fn generate_key(ctx: &Ctx, id: &str) -> CoreResult<()> {
    let profile = profile(ctx, id, "ssh")?;
    let key = key_path(ctx, &profile)?;
    if key.symlink_metadata().is_ok() {
        return Err(CoreError::conflict(
            "A key already exists at that path and was not changed.",
        ));
    }
    let keygen = actions::require(ctx, "ssh-keygen", "Install openssh-client.")?;
    if let Some(dir) = key.parent() {
        if !dir.exists() {
            fs::create_dir_all(dir)?;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
    }
    let key = key.to_string_lossy().into_owned();
    terminal_command(
        ctx,
        &[&keygen, "-t", "ed25519", "-C", &profile.email, "-f", &key],
    )
}

/// Load the profile's key into the session's ssh-agent.
pub fn add_to_agent(ctx: &Ctx, id: &str) -> CoreResult<()> {
    let profile = profile(ctx, id, "ssh")?;
    let key = existing_key(ctx, &profile)?.to_string_lossy().into_owned();
    let ssh_add = actions::require(ctx, "ssh-add", "Install openssh-client.")?;
    terminal_command(ctx, &[&ssh_add, &key])
}

/// Connect once in a terminal so the user can verify and accept the host key.
pub fn test_in_terminal(ctx: &Ctx, id: &str) -> CoreResult<()> {
    let profile = profile(ctx, id, "ssh")?;
    if !crate::adapters::ssh::is_safe_alias(&profile.host_alias) {
        return Err(CoreError::invalid("This profile has no usable SSH alias."));
    }
    let ssh = actions::require(ctx, "ssh", "Install openssh-client.")?;
    terminal_command(ctx, &[&ssh, "-T", &format!("git@{}", profile.host_alias)])
}

/// Sign in with GitHub CLI and verify it is the account named in the profile.
pub fn gh_login(ctx: &Ctx, id: &str) -> CoreResult<()> {
    let profile = profile(ctx, id, "https")?;
    let gh = shell_quote(&actions::require(ctx, "gh", "Install GitHub CLI first.")?);
    let host = shell_quote(&profile.host);
    let user = shell_quote(&profile.username);
    let script = format!(
        "{gh} auth login --hostname {host} --git-protocol https --web && \
         login=$({gh} api user --hostname {host} --jq .login) && \
         if [ \"${{login,,}}\" != {expected} ]; then echo \"Signed in as $login, which does not match this profile.\"; false; \
         else {gh} auth setup-git --hostname {host} && echo \"Signed in as \"{user}; fi",
        expected = shell_quote(&profile.username.to_lowercase()),
    );
    actions::open_terminal(ctx, ctx.paths.home(), &script)
}

pub fn install_gh(ctx: &Ctx) -> CoreResult<TaskId> {
    let spec =
        apt::install_command(&["gh".to_string()], false).env("DEBIAN_FRONTEND", "noninteractive");
    actions::command_task(ctx, "Install GitHub CLI", "git", spec, "APT")
}

/// Write identity files, workspace `includeIf` rules and SSH host aliases.
/// Everything is rendered and validated before any file changes.
/// Returns the safety backup directory.
pub fn apply_config(ctx: &Ctx) -> CoreResult<String> {
    apply_config_with(ctx, true)
}

/// `backup: false` is for callers that already took a safety backup in the same operation.
pub fn apply_config_with(ctx: &Ctx, backup: bool) -> CoreResult<String> {
    let cfg = Config::load(&ctx.paths)?;
    let profiles = cfg.git_profiles();
    if profiles.is_empty() {
        return Err(CoreError::invalid("Add a Git profile first."));
    }
    let mut identities = Vec::new();
    for p in &profiles {
        if p.id.is_empty() || !p.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(CoreError::invalid(format!(
                "Profile “{}” has an unsafe ID.",
                p.name
            )));
        }
        identities.push((
            ctx.paths.profile_dir().join(format!("{}.gitconfig", p.id)),
            gitconfig::identity_file(&p.git_name, &p.email)?,
        ));
    }
    let mut entries = Vec::new();
    for w in cfg.workspaces() {
        let Some(id) = &w.git_profile_id else {
            continue;
        };
        if profiles.iter().any(|p| &p.id == id) {
            let include = ctx.paths.profile_dir().join(format!("{id}.gitconfig"));
            entries.push((w.path.clone(), include.to_string_lossy().into_owned()));
        }
    }
    let gitconfig_path = ctx.paths.gitconfig();
    let new_gitconfig = replace_managed_block(
        &read_or_empty(&gitconfig_path)?,
        GIT_BEGIN,
        GIT_END,
        &gitconfig::include_block(&entries)?,
    )?;
    let ssh_path = ctx.paths.ssh_config();
    // Hosts the user defined outside the managed block are theirs; do not shadow them.
    let own_hosts: std::collections::HashSet<String> = crate::domain::merge::ssh_blocks(
        &crate::domain::merge::without_ssh_block(&read_or_empty(&ssh_path)?),
    )
    .into_iter()
    .flat_map(|b| b.names)
    .map(|n| n.to_lowercase())
    .collect();
    let generated: Vec<_> = profiles
        .iter()
        .filter(|p| !own_hosts.contains(&p.host_alias.to_lowercase()))
        .cloned()
        .collect();
    let new_ssh = if generated.iter().any(|p| p.auth == "ssh") {
        let block = gitconfig::ssh_alias_block(&generated, |key| {
            ctx.paths.expand(key).to_string_lossy().into_owned()
        })?;
        Some(replace_managed_block(
            &read_or_empty(&ssh_path)?,
            SSH_BEGIN,
            SSH_END,
            &block,
        )?)
    } else {
        None
    };

    let backup = if backup {
        backups::create(ctx, &[])?
    } else {
        PathBuf::new()
    };
    for (path, content) in identities {
        atomic_write(&path, content.as_bytes(), 0o600)?;
    }
    write_preserving(&gitconfig_path, new_gitconfig.as_bytes(), 0o600)?;
    if let Some(content) = new_ssh {
        let dir = ctx.paths.ssh_dir();
        fs::create_dir_all(&dir)?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        write_preserving(&ssh_path, content.as_bytes(), 0o600)?;
    }
    Ok(backup.to_string_lossy().into_owned())
}

/// Set one repository's local `user.name`/`user.email`, verify, and restore the
/// previous config if anything fails. Returns the repository root.
pub fn apply_repo_identity(ctx: &Ctx, folder: &str, profile_id: &str) -> CoreResult<String> {
    let profile = Config::load(&ctx.paths)?
        .git_profiles()
        .into_iter()
        .find(|p| p.id == profile_id)
        .ok_or_else(|| CoreError::not_found("That Git profile no longer exists."))?;
    // Validates the values as single-line Git config strings.
    gitconfig::identity_file(&profile.git_name, &profile.email)?;
    if !Path::new(folder).is_absolute() || !Path::new(folder).is_dir() {
        return Err(CoreError::invalid("Choose an existing project folder."));
    }
    actions::require(ctx, "git", "Install git.")?;
    let git = |args: &[&str], dir: &str| {
        ctx.runner.run(
            &CommandSpec::new("git")
                .args(["-C", dir])
                .args(args.iter().copied())
                .c_locale()
                .timeout_secs(10),
        )
    };
    let top = git(&["rev-parse", "--show-toplevel"], folder)?;
    let repo = top.stdout.trim().to_string();
    if !top.success() || repo.is_empty() {
        return Err(CoreError::invalid("That folder is not a Git repository."));
    }
    let located = git(&["rev-parse", "--git-path", "config"], &repo)?
        .check("Locating the repository config")?;
    let config = Path::new(&repo).join(located.stdout.trim());
    if !config.is_file() {
        return Err(CoreError::not_found("The repository config was not found."));
    }
    let previous = fs::read(&config)?;
    backups::create(ctx, std::slice::from_ref(&config))?;

    let apply = || -> CoreResult<()> {
        for (key, value) in [
            ("user.name", &profile.git_name),
            ("user.email", &profile.email),
        ] {
            git(&["config", "--local", key, value], &repo)?.check("git config")?;
            let actual = git(&["config", "--local", "--get", key], &repo)?.check("git config")?;
            if actual.stdout.trim_end_matches('\n') != value {
                return Err(CoreError::new(
                    ErrorCode::ExternalTool,
                    "Git identity verification failed.",
                ));
            }
        }
        Ok(())
    };
    if let Err(err) = apply() {
        write_preserving(&config, &previous, 0o644)?;
        return Err(err.with_hint("The repository config was restored."));
    }
    Ok(repo)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use crate::process::{FakeRunner, Output, SystemRunner};
    use crate::tasks::{NullSink, TaskManager};
    use crate::usecases::project_actions;
    use std::sync::Arc;

    fn ctx_with(home: &Path, runner: Arc<dyn crate::process::Runner>) -> Ctx {
        Ctx {
            runner,
            paths: AppPaths::new(home),
            tasks: TaskManager::new(Arc::new(NullSink)),
        }
    }

    fn input(auth: &str) -> ProfileInput {
        ProfileInput {
            name: "Work".into(),
            git_name: "Dev \"Q\" Example".into(),
            email: "dev@example.com".into(),
            host: "github.com".into(),
            username: "DevUser".into(),
            auth: auth.into(),
        }
    }

    #[test]
    fn profile_lifecycle_keeps_alias_and_preserves_unmanaged_config() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let ctx = ctx_with(home, Arc::new(FakeRunner::new()));
        let id = save_profile(&ctx, None, &input("ssh")).unwrap();
        let alias = Config::load(&ctx.paths).unwrap().git_profiles()[0]
            .host_alias
            .clone();
        let mut renamed = input("ssh");
        renamed.name = "Office".into();
        save_profile(&ctx, Some(&id), &renamed).unwrap();
        let stored = Config::load(&ctx.paths).unwrap().git_profiles();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].host_alias, alias);

        let project = home.join("code");
        fs::create_dir_all(&project).unwrap();
        project_actions::assign_profile(&ctx, &project.to_string_lossy(), Some(&id)).unwrap();
        // A symlinked dotfile must stay a symlink.
        let real = home.join("dotfiles-gitconfig");
        fs::write(&real, "[core]\n\teditor = vim\n").unwrap();
        std::os::unix::fs::symlink(&real, ctx.paths.gitconfig()).unwrap();
        let backup = apply_config(&ctx).unwrap();
        apply_config(&ctx).unwrap();
        let written = fs::read_to_string(&real).unwrap();
        assert!(written.starts_with("[core]\n\teditor = vim\n"));
        assert_eq!(written.matches(GIT_BEGIN).count(), 1);
        assert!(written.contains("gitdir:"));
        assert!(
            ctx.paths
                .gitconfig()
                .symlink_metadata()
                .unwrap()
                .is_symlink()
        );
        assert!(
            fs::read_to_string(ctx.paths.ssh_config())
                .unwrap()
                .contains(&alias)
        );
        assert!(Path::new(&backup).join("manifest.json").is_file());

        remove_profile(&ctx, &id).unwrap();
        assert!(
            Config::load(&ctx.paths).unwrap().workspaces()[0]
                .git_profile_id
                .is_none()
        );
    }

    #[test]
    fn a_stray_marker_leaves_every_file_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_with(dir.path(), Arc::new(FakeRunner::new()));
        save_profile(&ctx, None, &input("ssh")).unwrap();
        fs::write(ctx.paths.gitconfig(), format!("{GIT_BEGIN}\n")).unwrap();
        assert!(apply_config(&ctx).is_err());
        assert!(!ctx.paths.ssh_config().exists());
        assert!(!ctx.paths.backup_dir().exists());
    }

    #[test]
    fn applies_identity_to_a_real_repository_and_backs_it_up() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let runner = Arc::new(SystemRunner::new(vec![]));
        let ctx = ctx_with(dir.path(), runner);
        let status = std::process::Command::new("git")
            .args(["init", "-q"])
            .arg(&repo)
            .status()
            .unwrap();
        assert!(status.success());
        let id = save_profile(&ctx, None, &input("https")).unwrap();
        apply_repo_identity(&ctx, &repo.to_string_lossy(), &id).unwrap();
        let config = fs::read_to_string(repo.join(".git/config")).unwrap();
        assert!(config.contains("dev@example.com"), "{config}");
        assert_eq!(crate::usecases::backups::list(&ctx).unwrap().len(), 1);
        assert!(apply_repo_identity(&ctx, &dir.path().to_string_lossy(), &id).is_err());
    }

    #[test]
    fn terminal_actions_never_overwrite_keys_and_quote_values() {
        let dir = tempfile::tempdir().unwrap();
        let runner = Arc::new(
            FakeRunner::new()
                .with_programs(&["ssh-keygen", "gh", "xfce4-terminal"])
                .on_match(|_| true, Ok(Output::ok(""))),
        );
        let ctx = ctx_with(dir.path(), runner.clone());
        let id = save_profile(&ctx, None, &input("ssh")).unwrap();
        generate_key(&ctx, &id).unwrap();
        assert!(runner.calls()[0].args.join(" ").contains("ed25519"));
        let key = Config::load(&ctx.paths).unwrap().git_profiles()[0]
            .key_path
            .clone();
        fs::write(&key, "PRIVATE").unwrap();
        assert_eq!(
            generate_key(&ctx, &id).unwrap_err().code,
            ErrorCode::Conflict
        );
        assert!(gh_login(&ctx, &id).is_err(), "ssh profile");
    }
}
