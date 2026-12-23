//! Tauri shell: a thin IPC boundary over `devpilot-core` (TARGET_ARCHITECTURE §4, §9).
//!
//! Commands deserialize identifiers and validated values, call a use case on a
//! blocking worker thread and return typed results or a structured `CoreError`.
//! The webview never supplies a command line.

mod commands;

use std::sync::Arc;

use devpilot_core::paths::AppPaths;
use devpilot_core::process::SystemRunner;
use devpilot_core::tasks::{TaskManager, TaskSink, TaskUpdate};
use devpilot_core::usecases::Ctx;
use tauri::{AppHandle, Emitter, Manager};

pub const TASK_EVENT: &str = "task://update";

struct TauriSink(AppHandle);

impl TaskSink for TauriSink {
    fn emit(&self, update: &TaskUpdate) {
        let _ = self.0.emit(TASK_EVENT, update);
    }
}

pub struct AppState {
    pub ctx: Ctx,
}

fn refuse_root() {
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } == 0 {
        eprintln!(
            "DevPilot must run as your regular user, not as root. It asks for administrator rights only for specific actions."
        );
        std::process::exit(1);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    refuse_root();
    let Some(paths) = AppPaths::from_env() else {
        eprintln!("DevPilot needs the HOME environment variable.");
        std::process::exit(1);
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            let runner = Arc::new(SystemRunner::new(paths.extra_bin_dirs()));
            let tasks = TaskManager::new(Arc::new(TauriSink(app.handle().clone())));
            app.manage(AppState {
                ctx: Ctx {
                    runner,
                    paths: paths.clone(),
                    tasks,
                },
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::ui_prefs_get,
            commands::ui_prefs_set,
            commands::overview_snapshot,
            commands::environment_snapshot,
            commands::databases_snapshot,
            commands::projects_snapshot,
            commands::project_details,
            commands::git_snapshot,
            commands::ssh_diagnostics,
            commands::agents_snapshot,
            commands::toolkit_snapshot,
            commands::backups_list,
            commands::backups_delete,
            commands::environment_install,
            commands::database_install,
            commands::database_service,
            commands::database_create_access,
            commands::workspace_set_root,
            commands::workspace_create,
            commands::workspace_register,
            commands::workspace_unregister,
            commands::workspace_assign,
            commands::project_launch_agent,
            commands::project_serena_init,
            commands::profile_save,
            commands::profile_remove,
            commands::profile_action,
            commands::gh_install,
            commands::git_apply_config,
            commands::repo_apply_identity,
            commands::agent_install,
            commands::tool_install,
            commands::claude_mem_run,
            commands::rtk_configure,
            commands::serena_opencode,
            commands::usage_report,
            commands::backups_create,
            commands::migration_export,
            commands::migration_inspect,
            commands::models_snapshot,
            commands::models_pull,
            commands::models_test,
            commands::models_try_image,
            commands::clipboard_image,
            commands::models_install_ollama,
            commands::models_remove,
            commands::models_tuning_apply,
            commands::models_tuning_reset,
            commands::models_export,
            commands::models_pack,
            commands::models_import,
            commands::stacks_snapshot,
            commands::stacks_install,
            commands::stacks_container,
            commands::stacks_set_hidden,
            commands::migration_plan,
            commands::migration_apply,
            commands::migration_import,
            commands::tasks_list,
            commands::task_cancel,
            commands::open_path,
        ])
        .run(tauri::generate_context!())
        .expect("error while running DevPilot");
}
