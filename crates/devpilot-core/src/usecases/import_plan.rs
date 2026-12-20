//! Import as a reviewed plan: compare a workstation bundle with this machine,
//! recommend what to bring over, and apply only what the user accepts.
//! Nothing here depends on particular project, account or machine names.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use super::migration::{
    Bundle, CONFIG, PROFILE_DIR, open_any, read_member, reject_symlinks, restore_root,
    restored_text, zip_error,
};
use super::{Ctx, backups, git_actions};
use crate::config::{Config, GitProfile, Workspace};
use crate::domain::gitconfig::{ProfileInput, make_alias, validate_profile};
use crate::domain::merge::{self, norm};
use crate::domain::migration as rules;
use crate::domain::ssh_config;
use crate::error::CoreResult;
use crate::fsutil::{read_or_empty, write_preserving};
use crate::paths::{GIT_BEGIN, GIT_END};
use crate::tasks::TaskId;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanItem {
    pub id: String,
    pub kind: &'static str,
    pub title: String,
    /// What exactly would change, as text.
    pub detail: String,
    pub recommended: bool,
    pub reason: String,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPlan {
    pub source_home: String,
    pub created_at: String,
    pub items: Vec<PlanItem>,
    /// Differences found where DevPilot keeps what is already here.
    pub notes: Vec<String>,
    pub ignored: Vec<String>,
}

#[derive(Debug, Clone)]
enum Op {
    Profile(GitProfile),
    Workspace(Workspace),
    SshHost { names: Vec<String>, text: String },
    GitSection(String),
    TakeOver { dir: String },
    File { relative: String, text: String },
    Project(String),
    WriteConfig,
}

struct Built {
    plan: ImportPlan,
    ops: Vec<(String, Op)>,
}

fn rank(op: &Op) -> u8 {
    match op {
        Op::Profile(_) => 0,
        Op::Workspace(_) => 1,
        Op::SshHost { .. } => 2,
        Op::GitSection(_) => 3,
        Op::TakeOver { .. } => 4,
        Op::File { .. } => 5,
        Op::Project(_) => 6,
        Op::WriteConfig => 7,
    }
}

const RUNS_PROGRAMS: &[&str] = &[
    "sshcommand",
    "fsmonitor",
    "hookspath",
    "pager",
    "editor",
    "askpass",
    "program",
    "proxycommand",
    "localcommand",
    "permitlocalcommand",
];

fn runs_programs(text: &str) -> bool {
    text.lines().any(|line| {
        let lower = line.to_lowercase();
        let compact = lower.replace('=', " ");
        let key = compact.split_whitespace().next().unwrap_or_default();
        RUNS_PROGRAMS.contains(&key)
            || line
                .split_once('=')
                .is_some_and(|(_, v)| v.trim_start().starts_with('!'))
    })
}

fn identity_of(text: &str) -> (Option<String>, Option<String>) {
    (
        merge::value_of(text, "name"),
        merge::value_of(text, "email"),
    )
}

fn show_identity(name: &Option<String>, email: &Option<String>) -> String {
    format!(
        "{} <{}>",
        name.as_deref().unwrap_or("—"),
        email.as_deref().unwrap_or("—")
    )
}

struct Local {
    home: String,
    profiles: Vec<GitProfile>,
    workspaces: Vec<Workspace>,
    ssh_text: String,
    git_text: String,
}

/// Find a key and alias already on this machine that belong to the same account.
fn adopt_identity(
    ctx: &Ctx,
    p: &mut GitProfile,
    local: &Local,
    taken: &mut HashSet<String>,
) -> Option<String> {
    if p.auth != "ssh" {
        return None;
    }
    let parsed = ssh_config::parse(&local.ssh_text, "config");
    let hint = norm(&p.username);
    let name_hint = norm(&p.name);
    let mut candidates: Vec<(String, String)> = parsed
        .aliases
        .iter()
        .filter(|a| {
            !a.pattern.contains(['*', '?'])
                && a.host_name
                    .as_deref()
                    .is_some_and(|h| h.eq_ignore_ascii_case(&p.host))
                && !taken.contains(&a.pattern.to_lowercase())
        })
        .filter_map(|a| {
            let key = a.identity_files.first()?.clone();
            ctx.paths
                .expand(&key)
                .is_file()
                .then(|| (a.pattern.clone(), key))
        })
        .collect();
    if candidates.len() > 1 {
        let narrowed: Vec<_> = candidates
            .iter()
            .filter(|(alias, key)| {
                let both = norm(&format!("{alias}{key}"));
                (!hint.is_empty() && both.contains(&hint))
                    || (!name_hint.is_empty() && both.contains(&name_hint))
            })
            .cloned()
            .collect();
        candidates = narrowed;
    }
    if let [(alias, key)] = candidates.as_slice() {
        taken.insert(alias.to_lowercase());
        let note =
            format!("Uses your existing SSH host “{alias}” and key {key} instead of the bundle's.");
        p.host_alias = alias.clone();
        p.key_path = ctx.paths.expand(key).to_string_lossy().into_owned();
        return Some(note);
    }
    // No matching host entry: look for an unused key whose comment names this host or email.
    let label = norm(p.host.split('.').next().unwrap_or_default());
    let used: HashSet<PathBuf> = local
        .profiles
        .iter()
        .map(|e| ctx.paths.expand(&e.key_path))
        .chain(
            parsed
                .aliases
                .iter()
                .flat_map(|a| a.identity_files.iter().map(|f| ctx.paths.expand(f))),
        )
        .collect();
    let mut keys = Vec::new();
    if let Ok(entries) = fs::read_dir(ctx.paths.ssh_dir()) {
        for entry in entries.flatten() {
            let public = entry.path();
            if public.extension().is_none_or(|e| e != "pub") {
                continue;
            }
            let private = public.with_extension("");
            let comment = fs::read_to_string(&public)
                .ok()
                .map(|t| t.split_whitespace().skip(2).collect::<Vec<_>>().join(" "))
                .unwrap_or_default();
            let matches = (!label.is_empty() && norm(&comment).contains(&label))
                || comment.eq_ignore_ascii_case(&p.email);
            if private.is_file()
                && matches
                && !used.contains(&private)
                && !taken.contains(&private.to_string_lossy().to_lowercase())
            {
                keys.push(private);
            }
        }
    }
    if let [key] = keys.as_slice() {
        taken.insert(key.to_string_lossy().to_lowercase());
        p.key_path = key.to_string_lossy().into_owned();
        let note = format!(
            "Uses your existing key {} (its comment matches {}).",
            p.key_path, p.host
        );
        return Some(note);
    }
    None
}

fn build(ctx: &Ctx, bundle: &mut Bundle) -> CoreResult<Built> {
    let home = fs::canonicalize(ctx.paths.home())?
        .to_string_lossy()
        .into_owned();
    let src = bundle.source_home.clone();
    let rewrite = |text: &str| rules::replace_home(text, &src, &home);
    let cfg = Config::load(&ctx.paths)?;
    let local = Local {
        home: home.clone(),
        profiles: cfg.git_profiles(),
        workspaces: cfg.workspaces(),
        ssh_text: read_or_empty(&ctx.paths.ssh_config())?,
        git_text: read_or_empty(&ctx.paths.gitconfig())?,
    };
    let mut items: Vec<PlanItem> = Vec::new();
    let mut ops: Vec<(String, Op)> = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    let incoming: Option<Value> = bundle
        .config
        .iter()
        .any(|m| m == CONFIG)
        .then(|| read_member(&mut bundle.archive, &format!("home/{CONFIG}")).ok())
        .flatten()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .map(|v| rules::rewrite_home_paths(v, &src, &home));
    let list = |key: &str| {
        incoming
            .as_ref()
            .map(|v| v[key].clone())
            .unwrap_or(Value::Null)
    };
    let in_profiles: Vec<GitProfile> =
        serde_json::from_value(list("git_profiles")).unwrap_or_default();
    let in_workspaces: Vec<Workspace> =
        serde_json::from_value(list("workspaces")).unwrap_or_default();

    // Profiles
    let mut profile_ids: Vec<(String, String)> = Vec::new();
    let mut profiles_after = local.profiles.clone();
    let mut taken: HashSet<String> = local
        .profiles
        .iter()
        .flat_map(|e| [e.host_alias.to_lowercase(), e.key_path.to_lowercase()])
        .collect();
    let mut seen_aliases: Vec<String> = local
        .profiles
        .iter()
        .map(|e| e.host_alias.clone())
        .collect();
    for p in &in_profiles {
        if let Some(existing) = local.profiles.iter().find(|e| {
            e.host.eq_ignore_ascii_case(&p.host) && e.username.eq_ignore_ascii_case(&p.username)
        }) {
            profile_ids.push((p.id.clone(), existing.id.clone()));
            notes.push(format!(
                "Profile “{}” already exists here as “{}”; kept yours.",
                p.name, existing.name
            ));
            continue;
        }
        let input = ProfileInput {
            name: p.name.clone(),
            git_name: p.git_name.clone(),
            email: p.email.clone(),
            host: p.host.clone(),
            username: p.username.clone(),
            auth: p.auth.clone(),
        };
        if let Err(err) = validate_profile(&input) {
            notes.push(format!("Skipped profile “{}”: {}", p.name, err.message));
            continue;
        }
        let mut np = p.clone();
        if profiles_after.iter().any(|e| e.id == np.id) {
            np.id = super::project_actions::new_id()?;
        }
        let adopted = adopt_identity(ctx, &mut np, &local, &mut taken);
        if adopted.is_none()
            && np.auth == "ssh"
            && (np.host_alias.is_empty()
                || seen_aliases
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(&np.host_alias)))
        {
            np.host_alias = make_alias(&np.host, &np.name, &seen_aliases);
        }
        seen_aliases.push(np.host_alias.clone());
        let key_missing = np.auth == "ssh" && !ctx.paths.expand(&np.key_path).is_file();
        let mut detail = format!(
            "Git identity: {} <{}>\nAccount: {} on {} ({})",
            np.git_name, np.email, np.username, np.host, np.auth
        );
        if np.auth == "ssh" {
            detail.push_str(&format!(
                "\nSSH host: {}\nKey: {}",
                np.host_alias, np.key_path
            ));
        }
        items.push(PlanItem {
            id: format!("profile:{}", p.id),
            kind: "profile",
            title: format!("Add Git profile “{}”", np.name),
            detail,
            recommended: true,
            reason: adopted.unwrap_or_else(|| format!("You have no profile for {} on {} yet.", np.username, np.host)),
            warning: key_missing.then(|| "The SSH key file does not exist on this machine. Copy it over securely or generate a new one; DevPilot never transfers private keys.".to_string()),
        });
        profile_ids.push((p.id.clone(), np.id.clone()));
        profiles_after.push(np.clone());
        ops.push((format!("profile:{}", p.id), Op::Profile(np)));
    }
    let final_profile = |old: &Option<String>| -> Option<String> {
        let old = old.as_ref()?;
        profile_ids
            .iter()
            .find(|(from, _)| from == old)
            .map(|(_, to)| to.clone())
    };

    // Workspaces
    let mut with_profile: Vec<(String, String)> = local
        .workspaces
        .iter()
        .filter_map(|w| {
            Some((
                w.path.trim_end_matches('/').to_string(),
                w.git_profile_id.clone()?,
            ))
        })
        .collect();
    let mut registered: HashSet<String> = local
        .workspaces
        .iter()
        .map(|w| w.path.trim_end_matches('/').to_string())
        .collect();
    for w in &in_workspaces {
        let wanted = PathBuf::from(w.path.trim_end_matches('/'));
        let (target, remapped) = if wanted.is_dir() {
            (Some(wanted.clone()), false)
        } else {
            let sibling = wanted
                .parent()
                .and_then(|parent| fs::read_dir(parent).ok())
                .and_then(|entries| {
                    let wanted_name = norm(&wanted.file_name()?.to_string_lossy());
                    let mut matches: Vec<PathBuf> = entries
                        .flatten()
                        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                        .filter(|e| norm(&e.file_name().to_string_lossy()) == wanted_name)
                        .map(|e| e.path())
                        .collect();
                    (matches.len() == 1).then(|| matches.remove(0))
                });
            (sibling, true)
        };
        let profile = final_profile(&w.git_profile_id);
        let profile_name = profile
            .as_ref()
            .and_then(|id| profiles_after.iter().find(|p| &p.id == id))
            .map(|p| p.name.clone());
        let (path, recommended, reason, warning) = match &target {
            Some(t) if remapped => (
                t.to_string_lossy().into_owned(),
                true,
                format!(
                    "{} does not exist here; {} has the same name apart from punctuation.",
                    wanted.display(),
                    t.display()
                ),
                None,
            ),
            Some(t) => (
                t.to_string_lossy().into_owned(),
                true,
                "The folder exists here and is not registered yet.".into(),
                None,
            ),
            None => (
                wanted.to_string_lossy().into_owned(),
                false,
                "No folder with this name exists here.".into(),
                Some(
                    "Registering a missing folder does nothing useful until you create it."
                        .to_string(),
                ),
            ),
        };
        if registered.contains(&path) {
            notes.push(format!(
                "Workspace {path} is already registered; kept yours."
            ));
            continue;
        }
        registered.insert(path.clone());
        let mut ws = w.clone();
        ws.path = path.clone();
        ws.git_profile_id = profile.clone();
        if local.workspaces.iter().any(|e| e.id == ws.id) {
            ws.id = super::project_actions::new_id()?;
        }
        if let Some(id) = &profile {
            with_profile.push((path.clone(), id.clone()));
        }
        items.push(PlanItem {
            id: format!("workspace:{}", w.id),
            kind: "workspace",
            title: format!("Register workspace {path}"),
            detail: format!(
                "Name: {}\nGit profile: {}",
                ws.name,
                profile_name.as_deref().unwrap_or("none")
            ),
            recommended,
            reason,
            warning,
        });
        ops.push((format!("workspace:{}", w.id), Op::Workspace(ws)));
    }

    // SSH hosts that DevPilot does not generate from profiles
    if bundle.config.iter().any(|m| m == ".ssh/config") {
        if let Ok(data) = read_member(&mut bundle.archive, "home/.ssh/config") {
            let text = rewrite(&String::from_utf8_lossy(&data));
            let here: HashSet<String> = merge::ssh_blocks(&local.ssh_text)
                .into_iter()
                .flat_map(|b| b.names)
                .map(|n| n.to_lowercase())
                .collect();
            for block in merge::ssh_blocks(&merge::without_ssh_block(&text)) {
                let missing: Vec<&String> = block
                    .names
                    .iter()
                    .filter(|n| !here.contains(&n.to_lowercase()))
                    .collect();
                if missing.is_empty() {
                    continue;
                }
                let wildcard = block.names.iter().any(|n| n.contains(['*', '?', '!']));
                let programs = runs_programs(&block.text);
                let keys: Vec<String> = block
                    .text
                    .lines()
                    .filter_map(|l| {
                        let mut parts = l.trim().splitn(2, char::is_whitespace);
                        parts
                            .next()?
                            .eq_ignore_ascii_case("identityfile")
                            .then(|| parts.next().map(|v| v.trim().to_string()))?
                    })
                    .filter(|k| !ctx.paths.expand(k).is_file())
                    .collect();
                let warning = if programs {
                    Some("This block runs a command (ProxyCommand or similar). Only accept it if you wrote it.".to_string())
                } else if wildcard {
                    Some("Wildcard blocks change how many hosts connect.".to_string())
                } else if !keys.is_empty() {
                    Some(format!(
                        "Key not found on this machine: {}",
                        keys.join(", ")
                    ))
                } else {
                    None
                };
                let id = format!("ssh:{}", block.names.join(","));
                items.push(PlanItem {
                    id: id.clone(),
                    kind: "sshHost",
                    title: format!("Add SSH host {}", block.names.join(" ")),
                    detail: block.text.clone(),
                    recommended: !programs && !wildcard,
                    reason: "This host is not defined in your SSH config.".into(),
                    warning,
                });
                ops.push((
                    id,
                    Op::SshHost {
                        names: block.names.clone(),
                        text: block.text,
                    },
                ));
            }
        }
    }

    // Git sections that this machine lacks
    if bundle.config.iter().any(|m| m == ".gitconfig") {
        if let Ok(data) = read_member(&mut bundle.archive, "home/.gitconfig") {
            let text = rewrite(&String::from_utf8_lossy(&data));
            let ours = merge::git_sections(&merge::without_git_block(&local.git_text));
            for section in merge::git_sections(&merge::without_git_block(&text)) {
                if section.key.starts_with("[includeif") {
                    continue;
                }
                match ours.iter().find(|o| o.key == section.key) {
                    Some(o) if merge::changed_lines(&o.text, &section.text) > 0 => {
                        notes.push(format!(
                            "Kept your {} section; the bundle's differs.",
                            section.header
                        ));
                    }
                    Some(_) => {}
                    None => {
                        let programs = runs_programs(&section.text);
                        let id = format!("git:{}", section.key);
                        items.push(PlanItem {
                            id: id.clone(),
                            kind: "gitSection",
                            title: format!("Add {} to ~/.gitconfig", section.header),
                            detail: section.text.clone(),
                            recommended: !programs,
                            reason: if section.key.starts_with("[user") {
                                "This machine has no global Git identity.".into()
                            } else {
                                "Your ~/.gitconfig has no such section.".into()
                            },
                            warning: programs.then(|| "This section runs a program. Only accept it if you recognise it.".to_string()),
                        });
                        ops.push((id, Op::GitSection(section.text)));
                    }
                }
            }
        }
    }

    // Manual workspace includes that DevPilot can manage instead
    let managed_view = merge::without_git_block(&local.git_text);
    for section in merge::git_sections(&managed_view) {
        let Some(dir) = merge::includeif_dir(&section, &local.home) else {
            continue;
        };
        let Some((_, profile_id)) = with_profile
            .iter()
            .find(|(p, _)| p.trim_end_matches('/') == dir)
        else {
            continue;
        };
        let Some(profile) = profiles_after.iter().find(|p| &p.id == profile_id) else {
            continue;
        };
        let current = merge::value_of(&section.text, "path")
            .map(|p| ctx.paths.expand(&p))
            .and_then(|p| fs::read_to_string(p).ok())
            .map(|t| identity_of(&t));
        let wanted = (Some(profile.git_name.clone()), Some(profile.email.clone()));
        let differs = current.as_ref().is_some_and(|c| *c != wanted);
        let id = format!("takeover:{dir}");
        items.push(PlanItem {
            id: id.clone(),
            kind: "takeover",
            title: format!("Let DevPilot manage the Git identity for {dir}"),
            detail: format!(
                "Removes from ~/.gitconfig:\n{}\n\nDevPilot will write its own rule for this folder using profile “{}”: {}",
                section.text,
                profile.name,
                show_identity(&wanted.0, &wanted.1)
            ),
            recommended: true,
            reason: "A manual rule already covers this folder; keeping both would apply two includes.".into(),
            warning: differs.then(|| {
                let c = current.unwrap_or_default();
                format!("The identity currently used there is {}; the profile says {}.", show_identity(&c.0, &c.1), show_identity(&wanted.0, &wanted.1))
            }),
        });
        ops.push((id, Op::TakeOver { dir }));
    }

    // Other configuration files
    for relative in bundle.config.clone() {
        if relative == CONFIG
            || relative == ".gitconfig"
            || relative == ".ssh/config"
            || relative.starts_with(PROFILE_DIR)
        {
            continue;
        }
        let Ok(data) = read_member(&mut bundle.archive, &format!("home/{relative}")) else {
            continue;
        };
        let Ok(text) = String::from_utf8(data) else {
            continue;
        };
        let target = ctx.paths.home().join(&relative);
        let Ok(merged) = restored_text(&relative, text, &target, &src, &home) else {
            continue;
        };
        let current = read_or_empty(&target)?;
        if current.trim() == merged.trim() {
            continue;
        }
        let id = format!("file:{relative}");
        let (recommended, reason, detail) = if current.trim().is_empty() {
            (
                true,
                "This file does not exist here.".to_string(),
                format!("Create ~/{relative}"),
            )
        } else {
            (
                false,
                "You already have this file. Applying it keeps secrets that exist only on this machine.".to_string(),
                format!("~/{relative}: {} lines differ", merge::changed_lines(&current, &merged)),
            )
        };
        items.push(PlanItem {
            id: id.clone(),
            kind: "file",
            title: format!("Use the bundle's ~/{relative}"),
            detail,
            recommended,
            reason,
            warning: None,
        });
        ops.push((
            id,
            Op::File {
                relative,
                text: merged,
            },
        ));
    }

    // Project folders: never overwrite a folder that exists here
    if !bundle.projects.is_empty() {
        let root = restore_root(bundle, Path::new(&home))?;
        let mut names: Vec<String> = bundle
            .projects
            .iter()
            .filter_map(|m| m.split('/').next().map(String::from))
            .collect();
        names.sort();
        names.dedup();
        let existing: HashSet<String> = fs::read_dir(&root)
            .map(|d| {
                d.flatten()
                    .map(|e| norm(&e.file_name().to_string_lossy()))
                    .collect()
            })
            .unwrap_or_default();
        for name in names {
            let files = bundle
                .projects
                .iter()
                .filter(|m| m.starts_with(&format!("{name}/")))
                .count();
            if existing.contains(&norm(&name)) {
                notes.push(format!(
                    "Project “{name}” already exists in {}; DevPilot never overwrites projects.",
                    root.display()
                ));
                continue;
            }
            let id = format!("project:{name}");
            items.push(PlanItem {
                id: id.clone(),
                kind: "project",
                title: format!("Restore project {name}"),
                detail: format!("{files} files into {}", root.join(&name).display()),
                recommended: true,
                reason: "No project with this name exists here.".into(),
                warning: None,
            });
            ops.push((id, Op::Project(name)));
        }
    }

    if ops
        .iter()
        .any(|(_, op)| matches!(op, Op::Profile(_) | Op::Workspace(_) | Op::TakeOver { .. }))
    {
        items.push(PlanItem {
            id: "write-config".into(),
            kind: "writeConfig",
            title: "Write the Git and SSH configuration now".into(),
            detail: "Regenerates DevPilot's managed blocks in ~/.gitconfig and ~/.ssh/config and the per-profile identity files. Text outside the blocks is kept.".into(),
            recommended: true,
            reason: "Without it the new profiles and workspaces are saved in DevPilot but not yet used by Git or SSH.".into(),
            warning: None,
        });
        ops.push(("write-config".into(), Op::WriteConfig));
    }

    let order = [
        "profile",
        "workspace",
        "sshHost",
        "gitSection",
        "takeover",
        "file",
        "project",
        "writeConfig",
    ];
    items.sort_by_key(|i| order.iter().position(|k| *k == i.kind).unwrap_or(99));
    Ok(Built {
        plan: ImportPlan {
            source_home: bundle.source_home.clone(),
            created_at: bundle.created_at.clone(),
            items,
            notes,
            ignored: bundle.ignored.iter().take(50).cloned().collect(),
        },
        ops,
    })
}

pub fn plan(ctx: &Ctx, path: &str) -> CoreResult<ImportPlan> {
    let mut bundle = open_any(&super::migration::absolute(path)?)?;
    Ok(build(ctx, &mut bundle)?.plan)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyReport {
    pub safety_backup: Option<String>,
    pub applied: usize,
}

fn edit_outside_block(text: &str, edit: impl Fn(&str) -> String) -> String {
    match (text.find(GIT_BEGIN), text.find(GIT_END)) {
        (Some(start), Some(end)) if start < end => {
            let finish = end + GIT_END.len();
            format!(
                "{}{}{}",
                edit(&text[..start]),
                &text[start..finish],
                edit(&text[finish..])
            )
        }
        _ => edit(text),
    }
}

fn append_block(existing: &str, addition: &str) -> String {
    if existing.trim().is_empty() {
        format!("{}\n", addition.trim_end())
    } else {
        format!("{}\n\n{}\n", existing.trim_end(), addition.trim_end())
    }
}

pub fn apply(
    ctx: &Ctx,
    path: &Path,
    accepted: &[String],
    progress: super::migration::Progress<'_>,
) -> CoreResult<ApplyReport> {
    let mut bundle = open_any(path)?;
    let Built { ops, .. } = build(ctx, &mut bundle)?;
    let accepted: HashSet<&str> = accepted.iter().map(String::as_str).collect();
    let mut chosen: Vec<Op> = ops
        .into_iter()
        .filter(|(id, _)| accepted.contains(id.as_str()))
        .map(|(_, op)| op)
        .collect();
    if chosen.is_empty() {
        return Ok(ApplyReport {
            safety_backup: None,
            applied: 0,
        });
    }
    chosen.sort_by_key(rank);
    let home = fs::canonicalize(ctx.paths.home())?;
    let extras: Vec<PathBuf> = chosen
        .iter()
        .filter_map(|op| match op {
            Op::File { relative, .. } => Some(home.join(relative)),
            _ => None,
        })
        .collect();
    let backup = backups::create(ctx, &extras)?;
    progress("Safety backup created")?;

    let mut cfg = Config::load(&ctx.paths)?;
    let mut profiles = cfg.git_profiles();
    let mut workspaces = cfg.workspaces();
    let mut config_changed = false;
    for op in &chosen {
        match op {
            Op::Profile(p) if !profiles.iter().any(|e| e.id == p.id) => {
                profiles.push(p.clone());
                config_changed = true;
            }
            Op::Workspace(w)
                if !workspaces
                    .iter()
                    .any(|e| e.path.trim_end_matches('/') == w.path) =>
            {
                workspaces.push(w.clone());
                config_changed = true;
            }
            _ => {}
        }
    }
    for w in &mut workspaces {
        if w.git_profile_id
            .as_ref()
            .is_some_and(|id| !profiles.iter().any(|p| &p.id == id))
        {
            w.git_profile_id = None;
        }
    }
    if config_changed {
        cfg.set_git_profiles(&profiles)?;
        cfg.set_workspaces(&workspaces)?;
        cfg.save()?;
        progress("Saved profiles and workspaces")?;
    }

    let blocks: Vec<&Op> = chosen
        .iter()
        .filter(|op| matches!(op, Op::SshHost { .. }))
        .collect();
    if !blocks.is_empty() {
        let ssh_path = ctx.paths.ssh_config();
        let mut text = read_or_empty(&ssh_path)?;
        let here: HashSet<String> = merge::ssh_blocks(&text)
            .into_iter()
            .flat_map(|b| b.names)
            .map(|n| n.to_lowercase())
            .collect();
        for op in blocks {
            if let Op::SshHost { names, text: block } = op {
                if names.iter().all(|n| here.contains(&n.to_lowercase())) {
                    continue;
                }
                text = append_block(&text, block);
            }
        }
        let dir = ctx.paths.ssh_dir();
        fs::create_dir_all(&dir)?;
        std::os::unix::fs::PermissionsExt::set_mode(&mut fs::metadata(&dir)?.permissions(), 0o700);
        write_preserving(&ssh_path, text.as_bytes(), 0o600)?;
        progress("Updated SSH config")?;
    }

    let mut git = read_or_empty(&ctx.paths.gitconfig())?;
    let original = git.clone();
    let home_str = home.to_string_lossy().into_owned();
    for op in &chosen {
        if let Op::TakeOver { dir } = op {
            let covered = workspaces
                .iter()
                .any(|w| w.path.trim_end_matches('/') == dir && w.git_profile_id.is_some());
            if !covered {
                continue;
            }
            git = edit_outside_block(&git, |part| {
                let ranges: Vec<_> = merge::git_sections(part)
                    .into_iter()
                    .filter(|s| merge::includeif_dir(s, &home_str).as_deref() == Some(dir.as_str()))
                    .map(|s| s.lines)
                    .collect();
                merge::remove_lines(part, &ranges)
            });
        }
    }
    for op in &chosen {
        if let Op::GitSection(section) = op {
            git = append_block(&git, section);
        }
    }
    if git != original {
        write_preserving(&ctx.paths.gitconfig(), git.as_bytes(), 0o600)?;
        progress("Updated ~/.gitconfig")?;
    }

    for op in &chosen {
        if let Op::File { relative, text } = op {
            let target = home.join(relative);
            if let Some(dir) = target.parent() {
                fs::create_dir_all(dir)?;
            }
            write_preserving(&target, text.as_bytes(), 0o600)?;
            progress(&format!("Updated {relative}"))?;
        }
    }

    let names: Vec<&String> = chosen
        .iter()
        .filter_map(|op| {
            if let Op::Project(n) = op {
                Some(n)
            } else {
                None
            }
        })
        .collect();
    if !names.is_empty() {
        let root = restore_root(&mut bundle, &home)?;
        for relative in bundle.projects.clone() {
            let top = relative.split('/').next().unwrap_or_default();
            if !names.iter().any(|n| n.as_str() == top) {
                continue;
            }
            let target = root.join(&relative);
            reject_symlinks(&root, &target)?;
            if target.exists() {
                continue;
            }
            if let Some(dir) = target.parent() {
                fs::create_dir_all(dir)?;
            }
            let member = bundle
                .archive
                .by_name(&format!("workspaces/{relative}"))
                .map_err(zip_error)?;
            let mode = member
                .unix_mode()
                .map(|m| m & 0o777)
                .filter(|m| *m != 0)
                .unwrap_or(0o644);
            let size = member.size();
            let mut out = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)?;
            std::io::copy(&mut std::io::Read::take(member, size), &mut out)?;
            std::os::unix::fs::PermissionsExt::set_mode(
                &mut fs::metadata(&target)?.permissions(),
                mode,
            );
            fs::set_permissions(&target, std::os::unix::fs::PermissionsExt::from_mode(mode))?;
        }
        progress("Restored projects")?;
    }

    if chosen.iter().any(|op| matches!(op, Op::WriteConfig)) && !profiles.is_empty() {
        git_actions::apply_config_with(ctx, false)?;
        progress("Wrote Git and SSH configuration")?;
    }
    Ok(ApplyReport {
        safety_backup: Some(backup.to_string_lossy().into_owned()),
        applied: chosen.len(),
    })
}

pub fn apply_task(ctx: &Ctx, path: &str, accepted: Vec<String>) -> CoreResult<TaskId> {
    let path = super::migration::absolute(path)?;
    open_any(&path)?;
    let owned = ctx.clone();
    ctx.tasks.spawn(
        "Import selected changes",
        "migration",
        Some("backup".into()),
        move |task| {
            let report = apply(&owned, &path, &accepted, &mut |message| {
                task.check_cancelled()?;
                task.progress(None, message.to_string());
                Ok(())
            })?;
            task.line(&format!("Changes applied: {}", report.applied));
            if let Some(backup) = &report.safety_backup {
                task.line(&format!("Safety backup: {backup}"));
            }
            task.line("Private SSH keys are never imported; copy any missing key yourself.");
            Ok(serde_json::to_value(report)?)
        },
    )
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

    fn write(home: &Path, relative: &str, text: &str) {
        let path = home.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn profile(id: &str, name: &str, host: &str, user: &str, alias: &str, key: &str) -> GitProfile {
        GitProfile {
            id: id.into(),
            name: name.into(),
            git_name: user.into(),
            email: format!("{user}@example.com"),
            host: host.into(),
            username: user.into(),
            auth: "ssh".into(),
            host_alias: alias.into(),
            key_path: key.into(),
        }
    }

    /// Source machine: two profiles, two workspaces, an unmanaged SSH host.
    /// Target machine: different folder spelling, its own keys, manual includes.
    fn scenario() -> (tempfile::TempDir, tempfile::TempDir, PathBuf) {
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let src = fs::canonicalize(source.path()).unwrap();
        let dst = fs::canonicalize(target.path()).unwrap();
        let mut cfg = Config::load(&AppPaths::new(&src)).unwrap();
        cfg.set_git_profiles(&[
            profile(
                "p1",
                "Work",
                "git.example",
                "worker",
                "git-work",
                &format!("{}/.ssh/id_work", src.display()),
            ),
            profile(
                "p2",
                "Mine",
                "github.com",
                "me",
                "github-me",
                &format!("{}/.ssh/id_me", src.display()),
            ),
        ])
        .unwrap();
        cfg.set_workspaces(&[
            Workspace {
                id: "w1".into(),
                name: "work".into(),
                path: format!("{}/Projects/work", src.display()),
                git_profile_id: Some("p1".into()),
            },
            Workspace {
                id: "w2".into(),
                name: "mine".into(),
                path: format!("{}/Projects/mine", src.display()),
                git_profile_id: Some("p2".into()),
            },
        ])
        .unwrap();
        cfg.save().unwrap();
        write(
            &src,
            ".ssh/config",
            "Host prod\n  HostName 10.0.0.1\n  User deploy\n\nHost proxied\n  ProxyCommand nc %h %p\n",
        );
        write(
            &src,
            ".gitconfig",
            "[user]\n\tname = Source\n[core]\n\teditor = vim\n",
        );
        write(&src, ".claude/settings.json", r#"{"mode":"a"}"#);
        write(&src, "Projects/newproj/a.txt", "x");
        write(&src, "Projects/old/b.txt", "src");
        // Target
        write(&dst, "Projects/Wo-rk/readme", "x");
        write(&dst, "Projects/mine/readme", "x");
        write(&dst, "Projects/old/b.txt", "mine");
        write(&dst, ".ssh/id_github_key", "private");
        write(
            &dst,
            ".ssh/id_github_key.pub",
            "ssh-ed25519 AAAA me@example.com\n",
        );
        write(
            &dst,
            ".ssh/config",
            "Host github.com-me\n  HostName github.com\n  IdentityFile ~/.ssh/id_github_key\n",
        );
        write(
            &dst,
            ".gitconfig",
            "[user]\n\tname = Target\n[includeIf \"gitdir:~/Projects/mine/\"]\n\tpath = ~/.gitconfig-mine\n[core]\n\teditor = nano\n",
        );
        write(
            &dst,
            ".gitconfig-mine",
            "[user]\n\temail = old@example.com\n",
        );
        write(&dst, ".claude/settings.json", r#"{"mode":"b"}"#);
        let bundle = dst.join("bundle.zip");
        let mut quiet = |_: &str| Ok(());
        super::super::migration::export_bundle(&AppPaths::new(&src), &bundle, true, &mut quiet)
            .unwrap();
        (source, target, bundle)
    }

    fn item<'a>(plan: &'a ImportPlan, id: &str) -> &'a PlanItem {
        plan.items.iter().find(|i| i.id == id).unwrap_or_else(|| {
            panic!(
                "missing {id}: {:?}",
                plan.items.iter().map(|i| &i.id).collect::<Vec<_>>()
            )
        })
    }

    #[test]
    fn plan_detects_differences_and_recommends_without_writing() {
        let (_s, target, bundle) = scenario();
        let dst = fs::canonicalize(target.path()).unwrap();
        let before = fs::read_to_string(dst.join(".gitconfig")).unwrap();
        let plan = plan(&ctx(&dst), bundle.to_str().unwrap()).unwrap();

        // Profile for an account that exists locally adopts the local alias and key.
        let mine = item(&plan, "profile:p2");
        assert!(mine.reason.contains("github.com-me"), "{}", mine.reason);
        assert!(mine.detail.contains("id_github_key"));
        assert!(mine.warning.is_none());
        // The other profile has no key here: add it, but warn.
        assert!(item(&plan, "profile:p1").warning.is_some());
        // Folder spelled differently here is remapped.
        let work = item(&plan, "workspace:w1");
        assert!(work.title.ends_with("Projects/Wo-rk"), "{}", work.title);
        // Existing project is never offered; the new one is.
        assert!(plan.items.iter().any(|i| i.id == "project:newproj"));
        assert!(!plan.items.iter().any(|i| i.id == "project:old"));
        // SSH hosts: plain one recommended, command-running one not.
        assert!(item(&plan, "ssh:prod").recommended);
        let proxied = item(&plan, "ssh:proxied");
        assert!(!proxied.recommended && proxied.warning.is_some());
        // Local [user]/[core] are kept; the differing bundle versions only produce notes.
        assert!(!plan.items.iter().any(|i| i.kind == "gitSection"));
        assert!(plan.notes.iter().any(|n| n.contains("[core]")));
        // Manual include covering a managed workspace can be taken over.
        let takeover = plan.items.iter().find(|i| i.kind == "takeover").unwrap();
        assert!(takeover.detail.contains("gitconfig-mine") && takeover.warning.is_some());
        // Differing config file is offered but not recommended.
        assert!(!item(&plan, "file:.claude/settings.json").recommended);
        assert!(plan.items.iter().any(|i| i.kind == "writeConfig"));
        // Planning wrote nothing.
        assert_eq!(fs::read_to_string(dst.join(".gitconfig")).unwrap(), before);
    }

    #[test]
    fn apply_only_changes_what_was_accepted() {
        let (_s, target, bundle) = scenario();
        let dst = fs::canonicalize(target.path()).unwrap();
        let c = ctx(&dst);
        let accepted: Vec<String> = [
            "profile:p2",
            "workspace:w2",
            "ssh:prod",
            "project:newproj",
            "takeover:",
            "write-config",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let plan = plan(&c, bundle.to_str().unwrap()).unwrap();
        let takeover = plan
            .items
            .iter()
            .find(|i| i.kind == "takeover")
            .unwrap()
            .id
            .clone();
        let accepted: Vec<String> = accepted
            .into_iter()
            .map(|a| {
                if a == "takeover:" {
                    takeover.clone()
                } else {
                    a
                }
            })
            .collect();
        let mut quiet = |_: &str| Ok(());
        let report = apply(&c, &bundle, &accepted, &mut quiet).unwrap();
        assert!(report.applied >= 6 && report.safety_backup.is_some());

        let cfg = Config::load(&c.paths).unwrap();
        assert_eq!(cfg.git_profiles().len(), 1);
        assert_eq!(cfg.git_profiles()[0].host_alias, "github.com-me");
        assert_eq!(cfg.workspaces().len(), 1);
        assert!(cfg.workspaces()[0].path.ends_with("Projects/mine"));
        assert!(cfg.workspaces()[0].git_profile_id.is_some());

        let ssh = fs::read_to_string(dst.join(".ssh/config")).unwrap();
        assert!(
            ssh.contains("Host github.com-me")
                && ssh.contains("Host prod")
                && !ssh.contains("proxied")
        );
        // Existing host is not duplicated by the managed block.
        assert_eq!(ssh.matches("Host github.com-me").count(), 1, "{ssh}");

        let git = fs::read_to_string(dst.join(".gitconfig")).unwrap();
        assert!(git.contains("name = Target") && git.contains("editor = nano"));
        assert!(!git.contains("~/.gitconfig-mine"), "{git}");
        assert_eq!(git.matches("includeIf").count(), 1, "{git}");
        assert_eq!(
            fs::read_to_string(dst.join("Projects/old/b.txt")).unwrap(),
            "mine"
        );
        assert_eq!(
            fs::read_to_string(dst.join("Projects/newproj/a.txt")).unwrap(),
            "x"
        );
        assert_eq!(
            fs::read_to_string(dst.join(".claude/settings.json")).unwrap(),
            r#"{"mode":"b"}"#
        );
    }

    #[test]
    fn nothing_accepted_changes_nothing() {
        let (_s, target, bundle) = scenario();
        let dst = fs::canonicalize(target.path()).unwrap();
        let report = apply(&ctx(&dst), &bundle, &[], &mut |_: &str| Ok(())).unwrap();
        assert_eq!(report.applied, 0);
        assert!(
            !Config::load(&AppPaths::new(&dst))
                .unwrap()
                .git_profiles()
                .iter()
                .any(|_| true)
        );
    }

    #[test]
    fn safety_backup_archive_can_be_planned_and_applied() {
        let target = tempfile::tempdir().unwrap();
        let dst = fs::canonicalize(target.path()).unwrap();
        let stage = tempfile::tempdir().unwrap();
        let root = stage.path().join("20260101-000000-000001");
        fs::create_dir_all(root.join(".ssh")).unwrap();
        fs::create_dir_all(root.join(".config/linux-work-setup")).unwrap();
        fs::write(root.join("manifest.json"), r#"{"items":[]}"#).unwrap();
        fs::write(
            root.join(".ssh/config"),
            "Host old-box\n  HostName 10.1.1.1\n  User u\n",
        )
        .unwrap();
        fs::write(root.join(".config/linux-work-setup/config.json"), r#"{"schema_version":2,"settings":{"workspace_root":"/home/olduser/Projects"},"workspaces":[],"git_profiles":[]}"#).unwrap();
        let archive = dst.join("backup.tar.gz");
        let status = std::process::Command::new("tar")
            .args([
                "-czf",
                archive.to_str().unwrap(),
                "-C",
                stage.path().to_str().unwrap(),
                "20260101-000000-000001",
            ])
            .status()
            .unwrap();
        assert!(status.success());
        let c = ctx(&dst);
        let plan = plan(&c, archive.to_str().unwrap()).unwrap();
        assert_eq!(plan.source_home, "/home/olduser");
        item(&plan, "ssh:old-box");
        let mut quiet = |_: &str| Ok(());
        apply(&c, &archive, &["ssh:old-box".to_string()], &mut quiet).unwrap();
        assert!(
            fs::read_to_string(dst.join(".ssh/config"))
                .unwrap()
                .contains("Host old-box")
        );
    }
}
