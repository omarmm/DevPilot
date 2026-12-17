use devpilot_core::adapters::systemd::ServiceAction;
use devpilot_core::config::Config;
use devpilot_core::error::{CoreError, CoreResult};
use devpilot_core::tasks::{TaskId, TaskSnapshot};
use devpilot_core::usecases::{self, Ctx};
use serde::Serialize;
use serde_json::Value;
use tauri::State;
use tauri_plugin_opener::OpenerExt;

use crate::AppState;

/// Run blocking core work off the IPC thread.
async fn blocking<T, F>(state: &State<'_, AppState>, job: F) -> CoreResult<T>
where
    T: Send + 'static,
    F: FnOnce(Ctx) -> CoreResult<T> + Send + 'static,
{
    let ctx = state.ctx.clone();
    tauri::async_runtime::spawn_blocking(move || job(ctx))
        .await
        .map_err(|_| CoreError::invalid("Background work stopped unexpectedly."))?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    version: &'static str,
    home: String,
    config_file: String,
    backup_dir: String,
    legacy_app_present: bool,
}

#[tauri::command]
pub fn app_info(state: State<'_, AppState>) -> AppInfo {
    let paths = &state.ctx.paths;
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        home: paths.home().to_string_lossy().into(),
        config_file: paths.config_file().to_string_lossy().into(),
        backup_dir: paths.backup_dir().to_string_lossy().into(),
        legacy_app_present: paths
            .home()
            .join(".local/share/devpilot/linux_work_setup.py")
            .is_file(),
    }
}

#[tauri::command]
pub async fn ui_prefs_get(state: State<'_, AppState>) -> CoreResult<Value> {
    blocking(&state, |ctx| Ok(Config::load(&ctx.paths)?.ui())).await
}

#[tauri::command]
pub async fn ui_prefs_set(state: State<'_, AppState>, prefs: Value) -> CoreResult<()> {
    blocking(&state, move |ctx| {
        let mut cfg = Config::load(&ctx.paths)?;
        cfg.set_ui(prefs)?;
        cfg.save()
    })
    .await
}

#[tauri::command]
pub async fn overview_snapshot(
    state: State<'_, AppState>,
) -> CoreResult<usecases::overview::OverviewSnapshot> {
    blocking(&state, |ctx| usecases::overview::snapshot(&ctx)).await
}

#[tauri::command]
pub async fn environment_snapshot(
    state: State<'_, AppState>,
) -> CoreResult<usecases::environment::EnvironmentSnapshot> {
    blocking(&state, |ctx| usecases::environment::snapshot(&ctx)).await
}

#[tauri::command]
pub async fn databases_snapshot(
    state: State<'_, AppState>,
) -> CoreResult<usecases::databases::DatabaseSnapshot> {
    blocking(&state, |ctx| usecases::databases::snapshot(&ctx)).await
}

#[tauri::command]
pub async fn projects_snapshot(
    state: State<'_, AppState>,
) -> CoreResult<usecases::projects::ProjectsSnapshot> {
    blocking(&state, |ctx| usecases::projects::snapshot(&ctx)).await
}

#[tauri::command]
pub async fn project_details(
    state: State<'_, AppState>,
    path: String,
) -> CoreResult<Option<devpilot_core::adapters::git::RepoStatus>> {
    blocking(&state, move |ctx| usecases::projects::details(&ctx, &path)).await
}

#[tauri::command]
pub async fn git_snapshot(state: State<'_, AppState>) -> CoreResult<usecases::git::GitSnapshot> {
    blocking(&state, |ctx| usecases::git::snapshot(&ctx)).await
}

#[tauri::command]
pub async fn ssh_diagnostics(
    state: State<'_, AppState>,
) -> CoreResult<usecases::git::SshDiagnosticsSnapshot> {
    blocking(&state, |ctx| usecases::git::ssh_diagnostics(&ctx)).await
}

#[tauri::command]
pub async fn agents_snapshot(
    state: State<'_, AppState>,
) -> CoreResult<usecases::agents::AgentsSnapshot> {
    blocking(&state, |ctx| Ok(usecases::agents::snapshot(&ctx))).await
}

#[tauri::command]
pub async fn toolkit_snapshot(
    state: State<'_, AppState>,
) -> CoreResult<usecases::toolkit::ToolkitSnapshot> {
    blocking(&state, |ctx| Ok(usecases::toolkit::snapshot(&ctx))).await
}

#[tauri::command]
pub async fn backups_list(
    state: State<'_, AppState>,
) -> CoreResult<Vec<usecases::backups::BackupEntry>> {
    blocking(&state, |ctx| usecases::backups::list(&ctx)).await
}

/// Permanently delete one inventoried backup set as a background task.
#[tauri::command]
pub async fn backups_delete(
    state: State<'_, AppState>,
    id: String,
    confirm_latest: bool,
    acknowledge_unverified: bool,
) -> CoreResult<TaskId> {
    let request = usecases::backups::DeleteRequest {
        id,
        confirm_latest,
        acknowledge_unverified,
    };
    blocking(&state, move |ctx| usecases::backups::delete(&ctx, request)).await
}

#[tauri::command]
pub async fn environment_install(
    state: State<'_, AppState>,
    packages: Vec<String>,
    upgrade: bool,
) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| {
        usecases::environment::install(&ctx, &packages, upgrade)
    })
    .await
}

#[tauri::command]
pub async fn database_install(state: State<'_, AppState>, id: String) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| usecases::databases::install(&ctx, &id)).await
}

#[tauri::command]
pub async fn database_service(
    state: State<'_, AppState>,
    id: String,
    action: ServiceAction,
) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| {
        usecases::databases::service(&ctx, &id, action)
    })
    .await
}

#[tauri::command]
pub async fn database_create_access(
    state: State<'_, AppState>,
    server_id: String,
    username: String,
    password: String,
    scope: String,
) -> CoreResult<TaskId> {
    let request = usecases::databases::AccessRequest {
        server_id,
        username,
        password,
        scope,
    };
    blocking(&state, move |ctx| {
        usecases::databases::create_access(&ctx, request)
    })
    .await
}

#[tauri::command]
pub fn tasks_list(state: State<'_, AppState>) -> Vec<TaskSnapshot> {
    state.ctx.tasks.list()
}

#[tauri::command]
pub fn task_cancel(state: State<'_, AppState>, id: TaskId) -> CoreResult<()> {
    state.ctx.tasks.cancel(id)
}

/// Open an existing directory or file inside the user's home in the default application.
#[tauri::command]
pub fn open_path(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> CoreResult<()> {
    let target = std::path::Path::new(&path);
    let target = if target.exists() {
        target
    } else {
        target
            .parent()
            .ok_or_else(|| CoreError::not_found("Path does not exist."))?
    };
    let canonical = target
        .canonicalize()
        .map_err(|_| CoreError::not_found(format!("{path} does not exist.")))?;
    if !canonical.starts_with(state.ctx.paths.home()) {
        return Err(CoreError::invalid(
            "Only locations inside your home directory can be opened.",
        ));
    }
    app.opener()
        .open_path(canonical.to_string_lossy(), None::<&str>)
        .map_err(|e| CoreError::invalid(e.to_string()))
}
