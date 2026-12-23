//! Orchestration and policy. Use cases take a [`Ctx`] so they run identically
//! under the Tauri shell, tests (FakeRunner + temp home) or a future CLI.

use std::sync::Arc;

use crate::paths::AppPaths;
use crate::process::Runner;
use crate::tasks::TaskManager;

pub(crate) mod actions;
pub mod agents;
pub mod backups;
pub mod databases;
pub mod environment;
pub mod git;
pub mod git_actions;
pub mod import_plan;
pub mod migration;
pub mod model_test;
pub mod model_transfer;
pub mod model_tuning;
pub mod models;
pub mod overview;
pub mod project_actions;
pub mod projects;
pub mod stacks;
pub mod toolkit;
pub mod toolkit_actions;

#[derive(Clone)]
pub struct Ctx {
    pub runner: Arc<dyn Runner>,
    pub paths: AppPaths,
    pub tasks: TaskManager,
}
