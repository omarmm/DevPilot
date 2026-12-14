use std::path::PathBuf;

use serde::Serialize;

use super::Ctx;
use crate::adapters::gh::{self, AuthStatus};
use crate::config::Config;
use crate::domain::status::Health;
use crate::error::CoreResult;
use crate::fsutil::read_or_empty;
use crate::paths::{GIT_BEGIN, SSH_BEGIN};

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
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitSnapshot {
    pub git_available: bool,
    pub gh_available: bool,
    pub profiles: Vec<ProfileStatus>,
    pub managed_gitconfig: bool,
    pub managed_ssh_config: bool,
    pub global_user_name: Option<String>,
    pub global_user_email: Option<String>,
}

pub fn snapshot(ctx: &Ctx) -> CoreResult<GitSnapshot> {
    let cfg = Config::load(&ctx.paths)?;
    let workspaces = cfg.workspaces();
    let profiles = cfg.git_profiles();
    let runner = ctx.runner.as_ref();
    let statuses: Vec<ProfileStatus> = std::thread::scope(|scope| {
        let handles: Vec<_> = profiles
            .iter()
            .map(|p| {
                let workspaces = &workspaces;
                let paths = &ctx.paths;
                scope.spawn(move || {
                    let (key, private_present, public_key, auth) = if p.auth == "ssh" {
                        let key = (!p.key_path.is_empty()).then(|| paths.expand(&p.key_path));
                        let private_present = key.as_ref().is_some_and(|k| k.is_file());
                        let public_key = key
                            .as_ref()
                            .and_then(|k| {
                                std::fs::read_to_string(format!("{}.pub", k.display())).ok()
                            })
                            .map(|s| s.trim().to_string());
                        let auth = match (private_present, public_key.is_some()) {
                            (true, true) => AuthStatus {
                                health: Health::Ok,
                                label: "SSH key ready".into(),
                                detail:
                                    "Key pair present. Use Test connection to verify registration."
                                        .into(),
                            },
                            (true, false) => AuthStatus {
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
                &crate::process::CommandSpec::new("git")
                    .args(["config", "--global", "--get", key])
                    .timeout_secs(5),
            )
            .ok()
            .filter(|o| o.success())
            .map(|o| o.stdout.trim().to_string())
    };
    Ok(GitSnapshot {
        git_available: runner.which("git").is_some(),
        gh_available: runner.which("gh").is_some(),
        profiles: statuses,
        managed_gitconfig: read_or_empty(&ctx.paths.gitconfig())?.contains(GIT_BEGIN),
        managed_ssh_config: read_or_empty(&ctx.paths.ssh_config())?.contains(SSH_BEGIN),
        global_user_name: global("user.name"),
        global_user_email: global("user.email"),
    })
}
