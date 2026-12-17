use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::Ctx;
use crate::adapters::git::{self, RepoStatus};
use crate::config::Config;
use crate::error::{CoreError, CoreResult, ErrorCode};

const SKIP: &[&str] = &[
    "node_modules",
    "vendor",
    ".venv",
    "venv",
    "__pycache__",
    "dist",
    "build",
    "target",
    "coverage",
    ".next",
    ".nuxt",
];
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
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir()
                && !kind.is_symlink()
                && !name.starts_with('.')
                && !SKIP.contains(&name.as_str())
            {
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
            git_profile_id: workspaces
                .iter()
                .find(|w| w.path == *p)
                .and_then(|w| w.git_profile_id.clone()),
        })
        .collect();

    let mut projects: BTreeMap<String, Project> = BTreeMap::new();
    for root in roots.iter().filter(|r| r.exists) {
        for repo in discover(Path::new(&root.path)) {
            let path = repo.to_string_lossy().into_owned();
            projects.insert(
                path.clone(),
                Project {
                    name: repo
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    has_serena: repo.join(".serena/project.yml").is_file(),
                    path,
                    root: Some(root.path.clone()),
                    is_git: true,
                    workspace_id: None,
                    git_profile_id: None,
                },
            );
        }
    }
    for w in &workspaces {
        if roots.iter().any(|r| r.path == w.path) {
            continue; // a registered root, shown under roots
        }
        let entry = projects.entry(w.path.clone()).or_insert_with(|| Project {
            name: w.name.clone(),
            path: w.path.clone(),
            root: roots
                .iter()
                .find(|r| w.path.starts_with(&format!("{}/", r.path)))
                .map(|r| r.path.clone()),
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
    let parents: Vec<(String, String)> = workspaces
        .iter()
        .filter_map(|w| w.git_profile_id.clone().map(|p| (w.path.clone(), p)))
        .collect();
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
    projects.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok(ProjectsSnapshot { roots, projects })
}

fn push_canonical(allowed: &mut Vec<PathBuf>, raw: &str) {
    if let Ok(canonical) = fs::canonicalize(raw) {
        if !allowed.contains(&canonical) {
            allowed.push(canonical);
        }
    }
}

/// Canonical paths Git details may be read for: discovered projects plus every
/// registered workspace (including a workspace that is also a root, which
/// `snapshot` lists under roots rather than projects, and workspaces outside
/// the primary root). Entries that no longer exist are skipped.
pub(crate) fn allowed_paths(ctx: &Ctx) -> CoreResult<Vec<PathBuf>> {
    let snap = snapshot(ctx)?;
    let cfg = Config::load(&ctx.paths)?;
    let mut allowed = Vec::new();
    for project in &snap.projects {
        push_canonical(&mut allowed, &project.path);
    }
    for workspace in cfg.workspaces() {
        push_canonical(&mut allowed, &workspace.path);
    }
    Ok(allowed)
}

pub fn details(ctx: &Ctx, path: &str) -> CoreResult<Option<RepoStatus>> {
    let requested = Path::new(path);
    if !requested.is_absolute() {
        return Err(CoreError::invalid("Project path must be absolute."));
    }
    let canonical = fs::canonicalize(requested)
        .map_err(|_| CoreError::not_found("Project path does not exist."))?;
    // Exact canonical-path equality — never string-prefix matching, so sibling
    // lookalikes (…/work-evil for …/work), subdirectories of a project, `..`
    // escapes and symlinks pointing outside the allowed set are all rejected.
    // The validated canonical path (not the caller's spelling) is handed to Git.
    if !allowed_paths(ctx)?.contains(&canonical) {
        return Err(CoreError::new(
            ErrorCode::Invalid,
            "Project path is not a discovered project or registered workspace.",
        )
        .with_hint("Open a project listed on the Projects page."));
    }
    Ok(git::repo_status(ctx.runner.as_ref(), &canonical))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use crate::process::{FakeRunner, Output};
    use crate::tasks::{NullSink, TaskManager};
    use std::sync::Arc;

    fn str_path(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    fn workspace(id: &str, name: &str, path: &Path) -> crate::config::Workspace {
        crate::config::Workspace {
            id: id.into(),
            name: name.into(),
            path: str_path(path),
            git_profile_id: None,
        }
    }

    fn details_ctx(
        home: &Path,
        root: &Path,
        workspaces: &[crate::config::Workspace],
        runner: Arc<FakeRunner>,
    ) -> Ctx {
        let paths = AppPaths::new(home);
        let mut cfg = Config::load(&paths).unwrap();
        cfg.set_workspace_root(&str_path(root)).unwrap();
        cfg.set_workspaces(workspaces).unwrap();
        cfg.save().unwrap();
        Ctx {
            runner,
            paths,
            tasks: TaskManager::new(Arc::new(NullSink)),
        }
    }

    fn git_runner(repo: &Path) -> FakeRunner {
        let dir = str_path(&fs::canonicalize(repo).unwrap());
        FakeRunner::new()
            .on(
                &["git", "-C", dir.as_str(), "status"],
                Ok(Output::ok("# branch.head main\n# branch.upstream origin/main\n# branch.ab +1 -2\n1 .M N... 100644 100644 100644 a b src/x.rs\n? new.txt\n")),
            )
            .on(&["git", "-C", dir.as_str(), "config", "--get", "user.name"], Ok(Output::ok("Dev Example\n")))
            .on(&["git", "-C", dir.as_str(), "config", "--get", "user.email"], Ok(Output::ok("dev@example.com\n")))
    }

    fn assert_no_git_calls(runner: &FakeRunner) {
        assert!(
            runner.calls().is_empty(),
            "Git must not run for a rejected path: {:?}",
            runner.calls().iter().map(|c| c.argv()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn discovers_repositories_and_merges_registered_workspaces() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join("Projects");
        for repo in [
            "personal/app/.git",
            "work/api/.git",
            "work/api/nested/.git",
            "node_modules/pkg/.git",
            "deep/a/b/c/.git",
        ] {
            fs::create_dir_all(root.join(repo)).unwrap();
        }
        fs::create_dir_all(root.join("notes")).unwrap();
        let paths = AppPaths::new(home);
        let mut cfg = Config::load(&paths).unwrap();
        cfg.set_workspace_root(&root.to_string_lossy()).unwrap();
        cfg.set_workspaces(&[
            crate::config::Workspace {
                id: "w1".into(),
                name: "Work".into(),
                path: root.join("work").to_string_lossy().into(),
                git_profile_id: Some("p-work".into()),
            },
            crate::config::Workspace {
                id: "w2".into(),
                name: "Notes".into(),
                path: root.join("notes").to_string_lossy().into(),
                git_profile_id: None,
            },
        ])
        .unwrap();
        cfg.save().unwrap();
        let ctx = Ctx {
            runner: Arc::new(FakeRunner::new()),
            paths,
            tasks: TaskManager::new(Arc::new(NullSink)),
        };
        let snap = snapshot(&ctx).unwrap();
        let names: Vec<_> = snap.projects.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["api", "app", "Notes", "Work"],
            "sorted by name; nested repos, deps and too-deep dirs are skipped"
        );
        let api = snap.projects.iter().find(|p| p.name == "api").unwrap();
        assert_eq!(
            api.git_profile_id.as_deref(),
            Some("p-work"),
            "identity inherited from registered parent"
        );
        assert!(
            !snap
                .projects
                .iter()
                .find(|p| p.name == "Notes")
                .unwrap()
                .is_git
        );
    }

    #[test]
    fn details_allows_a_discovered_repository() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Projects");
        let repo = root.join("personal/app");
        fs::create_dir_all(repo.join(".git")).unwrap();
        let runner = Arc::new(git_runner(&repo));
        let ctx = details_ctx(dir.path(), &root, &[], runner.clone());
        let status = details(&ctx, &str_path(&repo))
            .unwrap()
            .expect("git status");
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert_eq!(status.upstream.as_deref(), Some("origin/main"));
        assert_eq!(
            (
                status.ahead,
                status.behind,
                status.changed,
                status.untracked
            ),
            (1, 2, 1, 1)
        );
        assert_eq!(status.user_name.as_deref(), Some("Dev Example"));
        assert_eq!(status.user_email.as_deref(), Some("dev@example.com"));
        let canonical = str_path(&fs::canonicalize(&repo).unwrap());
        assert!(
            runner.calls().iter().all(|c| c.argv()[2] == canonical),
            "Git runs on the canonical path"
        );
    }

    #[test]
    fn details_allows_a_registered_workspace_outside_the_primary_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Projects");
        fs::create_dir_all(&root).unwrap();
        let repo = dir.path().join("Elsewhere/remote-repo");
        fs::create_dir_all(repo.join(".git")).unwrap();
        let runner = Arc::new(git_runner(&repo));
        let ctx = details_ctx(
            dir.path(),
            &root,
            &[workspace("w-out", "Remote", &repo)],
            runner.clone(),
        );
        let status = details(&ctx, &str_path(&repo))
            .unwrap()
            .expect("git status");
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert!(!runner.calls().is_empty());
    }

    #[test]
    fn details_allows_a_registered_workspace_that_is_also_a_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Projects");
        fs::create_dir_all(root.join(".git")).unwrap();
        let runner = Arc::new(git_runner(&root));
        let ctx = details_ctx(
            dir.path(),
            &root,
            &[workspace("w-root", "Projects", &root)],
            runner.clone(),
        );
        // snapshot() lists this workspace under roots, not projects, but it is
        // still a registered workspace and must remain readable.
        assert!(details(&ctx, &str_path(&root)).unwrap().is_some());
    }

    #[test]
    fn details_rejects_an_arbitrary_path_outside_configured_roots() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Projects");
        let repo = root.join("app");
        fs::create_dir_all(repo.join(".git")).unwrap();
        let outside = dir.path().join("outside/secret-repo");
        fs::create_dir_all(outside.join(".git")).unwrap();
        let runner = Arc::new(FakeRunner::new());
        let ctx = details_ctx(dir.path(), &root, &[], runner.clone());
        let err = details(&ctx, &str_path(&outside)).unwrap_err();
        assert_eq!(err.code, ErrorCode::Invalid);
        assert_no_git_calls(&runner);
    }

    #[test]
    fn details_rejects_prefix_collisions_and_project_subdirectories() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Projects");
        let repo = root.join("app");
        fs::create_dir_all(repo.join(".git")).unwrap();
        let subdir = repo.join("src/nested");
        fs::create_dir_all(&subdir).unwrap();
        let work = root.join("work");
        fs::create_dir_all(&work).unwrap();
        // Shares the string prefix "…/work" but is neither the registered
        // workspace …/work nor a discovered repository.
        let evil = root.join("work-evil");
        fs::create_dir_all(&evil).unwrap();
        let runner = Arc::new(FakeRunner::new());
        let ctx = details_ctx(
            dir.path(),
            &root,
            &[workspace("w1", "Work", &work)],
            runner.clone(),
        );
        for rejected in [
            str_path(&evil),
            str_path(&subdir),
            format!("{}/../work-evil", str_path(&repo)),
        ] {
            let err = details(&ctx, &rejected).unwrap_err();
            assert_eq!(err.code, ErrorCode::Invalid, "{rejected}");
        }
        assert_no_git_calls(&runner);
    }

    #[test]
    fn details_rejects_nonexistent_and_relative_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Projects");
        let repo = root.join("app");
        fs::create_dir_all(repo.join(".git")).unwrap();
        let runner = Arc::new(FakeRunner::new());
        let ctx = details_ctx(dir.path(), &root, &[], runner.clone());
        let err = details(&ctx, &str_path(&root.join("ghost"))).unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound);
        let err = details(&ctx, "Projects/app").unwrap_err();
        assert_eq!(err.code, ErrorCode::Invalid);
        let err = details(&ctx, "").unwrap_err();
        assert_eq!(err.code, ErrorCode::Invalid);
        assert_no_git_calls(&runner);
    }

    #[cfg(unix)]
    #[test]
    fn details_resolves_a_symlink_to_a_discovered_repository() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Projects");
        let repo = root.join("personal/app");
        fs::create_dir_all(repo.join(".git")).unwrap();
        let link = root.join("app-link");
        std::os::unix::fs::symlink(&repo, &link).unwrap();
        let runner = Arc::new(git_runner(&repo));
        let ctx = details_ctx(dir.path(), &root, &[], runner.clone());
        let status = details(&ctx, &str_path(&link))
            .unwrap()
            .expect("git status");
        assert_eq!(status.branch.as_deref(), Some("main"));
        let canonical = str_path(&fs::canonicalize(&repo).unwrap());
        assert!(
            runner.calls().iter().all(|c| c.argv()[2] == canonical),
            "Git runs on the canonical target, not the symlink"
        );
    }

    #[cfg(unix)]
    #[test]
    fn details_rejects_a_symlink_pointing_outside_the_allowed_set() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Projects");
        fs::create_dir_all(&root).unwrap();
        let outside = dir.path().join("outside/secret-repo");
        fs::create_dir_all(outside.join(".git")).unwrap();
        let escape = root.join("escape");
        std::os::unix::fs::symlink(&outside, &escape).unwrap();
        let runner = Arc::new(FakeRunner::new());
        let ctx = details_ctx(dir.path(), &root, &[], runner.clone());
        let err = details(&ctx, &str_path(&escape)).unwrap_err();
        assert_eq!(err.code, ErrorCode::Invalid);
        assert_no_git_calls(&runner);
    }
}
