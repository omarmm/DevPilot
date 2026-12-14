use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::Ctx;
use crate::adapters::git::{self, RepoStatus};
use crate::config::Config;
use crate::error::CoreResult;

const SKIP: &[&str] = &["node_modules", "vendor", ".venv", "venv", "__pycache__", "dist", "build", "target", "coverage", ".next", ".nuxt"];
const MAX_DEPTH: usize = 3;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub name: String,
    pub path: String,
    pub root: Option<String>,
    pub is_git: bool,
    /// Registered as a workspace in DevPilot (legacy "workspace" entry).
    pub workspace_id: Option<String>,
    pub git_profile_id: Option<String>,
    pub has_serena: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceRoot {
    pub path: String,
    pub primary: bool,
    pub exists: bool,
    pub git_profile_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectsSnapshot {
    pub roots: Vec<WorkspaceRoot>,
    pub projects: Vec<Project>,
}

/// Find Git repositories under `root` (depth-limited, not descending into repositories).
pub fn discover(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if dir != root && dir.join(".git").exists() {
            found.push(dir);
            continue;
        }
        if depth >= MAX_DEPTH {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() && !kind.is_symlink() && !name.starts_with('.') && !SKIP.contains(&name.as_str()) {
                stack.push((entry.path(), depth + 1));
            }
        }
    }
    found.sort();
    found
}

pub fn snapshot(ctx: &Ctx) -> CoreResult<ProjectsSnapshot> {
    let cfg = Config::load(&ctx.paths)?;
    let workspaces = cfg.workspaces();
    let mut root_paths = vec![cfg.workspace_root()];
    root_paths.extend(cfg.extra_workspace_roots());
    root_paths.dedup();
    let roots: Vec<WorkspaceRoot> = root_paths
        .iter()
        .enumerate()
        .map(|(i, p)| WorkspaceRoot {
            path: p.clone(),
            primary: i == 0,
            exists: Path::new(p).is_dir(),
            git_profile_id: workspaces.iter().find(|w| w.path == *p).and_then(|w| w.git_profile_id.clone()),
        })
        .collect();

    let mut projects: BTreeMap<String, Project> = BTreeMap::new();
    for root in roots.iter().filter(|r| r.exists) {
        for repo in discover(Path::new(&root.path)) {
            let path = repo.to_string_lossy().into_owned();
            projects.insert(path.clone(), Project {
                name: repo.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                has_serena: repo.join(".serena/project.yml").is_file(),
                path,
                root: Some(root.path.clone()),
                is_git: true,
                workspace_id: None,
                git_profile_id: None,
            });
        }
    }
    for w in &workspaces {
        if roots.iter().any(|r| r.path == w.path) {
            continue; // a registered root, shown under roots
        }
        let entry = projects.entry(w.path.clone()).or_insert_with(|| Project {
            name: w.name.clone(),
            path: w.path.clone(),
            root: roots.iter().find(|r| w.path.starts_with(&format!("{}/", r.path))).map(|r| r.path.clone()),
            is_git: Path::new(&w.path).join(".git").exists(),
            workspace_id: None,
            git_profile_id: None,
            has_serena: Path::new(&w.path).join(".serena/project.yml").is_file(),
        });
        entry.name = w.name.clone();
        entry.workspace_id = Some(w.id.clone());
        entry.git_profile_id = w.git_profile_id.clone();
    }
    // Projects inherit an identity from a registered parent directory (Git includeIf semantics).
    let parents: Vec<(String, String)> = workspaces.iter().filter_map(|w| w.git_profile_id.clone().map(|p| (w.path.clone(), p))).collect();
    for project in projects.values_mut() {
        if project.git_profile_id.is_none() {
            project.git_profile_id = parents
                .iter()
                .filter(|(dir, _)| project.path.starts_with(&format!("{dir}/")))
                .max_by_key(|(dir, _)| dir.len())
                .map(|(_, id)| id.clone());
        }
    }
    let mut projects: Vec<Project> = projects.into_values().collect();
    projects.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.path.cmp(&b.path)));
    Ok(ProjectsSnapshot { roots, projects })
}

pub fn details(ctx: &Ctx, path: &str) -> Option<RepoStatus> {
    git::repo_status(ctx.runner.as_ref(), Path::new(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use crate::process::FakeRunner;
    use crate::tasks::{NullSink, TaskManager};
    use std::sync::Arc;

    #[test]
    fn discovers_repositories_and_merges_registered_workspaces() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        for repo in ["personal/app/.git", "work/api/.git", "work/api/nested/.git", "node_modules/pkg/.git", "deep/a/b/c/.git"] {
            fs::create_dir_all(root.join(repo)).unwrap();
        }
        fs::create_dir_all(root.join("notes")).unwrap();
        let paths = AppPaths::new(home);
        let mut cfg = Config::load(&paths).unwrap();
        cfg.set_workspace_root(&root.to_string_lossy()).unwrap();
        cfg.set_workspaces(&[
            crate::config::Workspace { id: "w1".into(), name: "Work".into(), path: root.join("work").to_string_lossy().into(), git_profile_id: Some("p-work".into()) },
            crate::config::Workspace { id: "w2".into(), name: "Notes".into(), path: root.join("notes").to_string_lossy().into(), git_profile_id: None },
        ]).unwrap();
        cfg.save().unwrap();
        let ctx = Ctx { runner: Arc::new(FakeRunner::new()), paths, tasks: TaskManager::new(Arc::new(NullSink)) };
        let snap = snapshot(&ctx).unwrap();
        let names: Vec<_> = snap.projects.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["api", "app", "Notes", "Work"], "sorted by name; nested repos, deps and too-deep dirs are skipped");
        let api = snap.projects.iter().find(|p| p.name == "api").unwrap();
        assert_eq!(api.git_profile_id.as_deref(), Some("p-work"), "identity inherited from registered parent");
        assert!(!snap.projects.iter().find(|p| p.name == "Notes").unwrap().is_git);
    }
}
