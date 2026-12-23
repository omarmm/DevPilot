use devpilot_core::adapters::systemd::ServiceAction;
use devpilot_core::config::Config;
use devpilot_core::domain::gitconfig::ProfileInput;
use devpilot_core::error::{CoreError, CoreResult};
use devpilot_core::tasks::{TaskId, TaskSnapshot};
use devpilot_core::usecases::git_actions::ProfileAction;
use devpilot_core::usecases::toolkit_actions::{ClaudeMemAction, SerenaAction};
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
pub async fn workspace_set_root(state: State<'_, AppState>, path: String) -> CoreResult<()> {
    blocking(&state, move |ctx| {
        usecases::project_actions::set_workspace_root(&ctx, &path)
    })
    .await
}

#[tauri::command]
pub async fn workspace_create(state: State<'_, AppState>, name: String) -> CoreResult<()> {
    blocking(&state, move |ctx| {
        usecases::project_actions::create_workspace(&ctx, &name)
    })
    .await
}

#[tauri::command]
pub async fn workspace_register(
    state: State<'_, AppState>,
    path: String,
    name: String,
) -> CoreResult<()> {
    blocking(&state, move |ctx| {
        usecases::project_actions::register_workspace(&ctx, &path, &name)
    })
    .await
}

#[tauri::command]
pub async fn workspace_unregister(state: State<'_, AppState>, id: String) -> CoreResult<()> {
    blocking(&state, move |ctx| {
        usecases::project_actions::unregister_workspace(&ctx, &id)
    })
    .await
}

#[tauri::command]
pub async fn workspace_assign(
    state: State<'_, AppState>,
    path: String,
    profile_id: Option<String>,
) -> CoreResult<()> {
    blocking(&state, move |ctx| {
        usecases::project_actions::assign_profile(&ctx, &path, profile_id.as_deref())
    })
    .await
}

#[tauri::command]
pub async fn project_launch_agent(
    state: State<'_, AppState>,
    path: String,
    agent_id: String,
) -> CoreResult<()> {
    blocking(&state, move |ctx| {
        usecases::project_actions::launch_agent(&ctx, &path, &agent_id)
    })
    .await
}

#[tauri::command]
pub async fn project_serena_init(state: State<'_, AppState>, path: String) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| {
        usecases::project_actions::serena_init(&ctx, &path)
    })
    .await
}

#[tauri::command]
pub async fn profile_save(
    state: State<'_, AppState>,
    id: Option<String>,
    profile: ProfileInput,
) -> CoreResult<String> {
    blocking(&state, move |ctx| {
        usecases::git_actions::save_profile(&ctx, id.as_deref(), &profile)
    })
    .await
}

#[tauri::command]
pub async fn profile_remove(state: State<'_, AppState>, id: String) -> CoreResult<()> {
    blocking(&state, move |ctx| {
        usecases::git_actions::remove_profile(&ctx, &id)
    })
    .await
}

#[tauri::command]
pub async fn profile_action(
    state: State<'_, AppState>,
    id: String,
    action: ProfileAction,
) -> CoreResult<()> {
    blocking(&state, move |ctx| {
        usecases::git_actions::profile_action(&ctx, &id, action)
    })
    .await
}

#[tauri::command]
pub async fn gh_install(state: State<'_, AppState>) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| usecases::git_actions::install_gh(&ctx)).await
}

#[tauri::command]
pub async fn git_apply_config(state: State<'_, AppState>) -> CoreResult<String> {
    blocking(&state, move |ctx| usecases::git_actions::apply_config(&ctx)).await
}

#[tauri::command]
pub async fn repo_apply_identity(
    state: State<'_, AppState>,
    path: String,
    profile_id: String,
) -> CoreResult<String> {
    blocking(&state, move |ctx| {
        usecases::git_actions::apply_repo_identity(&ctx, &path, &profile_id)
    })
    .await
}

#[tauri::command]
pub async fn agent_install(state: State<'_, AppState>, id: String) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| {
        usecases::toolkit_actions::install_agent(&ctx, &id)
    })
    .await
}

#[tauri::command]
pub async fn tool_install(state: State<'_, AppState>, id: String) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| {
        usecases::toolkit_actions::install_tool(&ctx, &id)
    })
    .await
}

#[tauri::command]
pub async fn claude_mem_run(state: State<'_, AppState>, action: ClaudeMemAction) -> CoreResult<()> {
    blocking(&state, move |ctx| {
        usecases::toolkit_actions::claude_mem(&ctx, action)
    })
    .await
}

#[tauri::command]
pub async fn rtk_configure(state: State<'_, AppState>, client: String) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| {
        usecases::toolkit_actions::configure_rtk(&ctx, &client)
    })
    .await
}

#[tauri::command]
pub async fn serena_opencode(state: State<'_, AppState>, action: SerenaAction) -> CoreResult<()> {
    blocking(&state, move |ctx| {
        usecases::toolkit_actions::serena_opencode(&ctx, action)
    })
    .await
}

#[tauri::command]
pub async fn usage_report(
    state: State<'_, AppState>,
    kind: String,
) -> CoreResult<usecases::toolkit_actions::UsageReport> {
    blocking(&state, move |ctx| {
        usecases::toolkit_actions::usage_report(&ctx, &kind)
    })
    .await
}

#[tauri::command]
pub async fn backups_create(state: State<'_, AppState>) -> CoreResult<String> {
    blocking(&state, move |ctx| {
        usecases::backups::create(&ctx, &[]).map(|p| p.to_string_lossy().into_owned())
    })
    .await
}

#[tauri::command]
pub async fn migration_export(
    state: State<'_, AppState>,
    destination: String,
    include_workspaces: bool,
) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| {
        usecases::migration::export(&ctx, &destination, include_workspaces)
    })
    .await
}

#[tauri::command]
pub async fn migration_inspect(
    state: State<'_, AppState>,
    path: String,
) -> CoreResult<usecases::migration::BundlePreview> {
    blocking(&state, move |ctx| usecases::migration::inspect(&ctx, &path)).await
}

#[tauri::command]
pub async fn models_snapshot(
    state: State<'_, AppState>,
) -> CoreResult<usecases::models::ModelsSnapshot> {
    blocking(&state, |ctx| usecases::models::snapshot(&ctx)).await
}

#[tauri::command]
pub async fn models_install_ollama(state: State<'_, AppState>) -> CoreResult<()> {
    blocking(&state, |ctx| usecases::models::install_ollama(&ctx)).await
}

#[tauri::command]
pub async fn models_try_image(
    state: State<'_, AppState>,
    name: String,
    prompt: String,
    image: String,
) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| {
        usecases::model_test::run_image(&ctx, &name, &prompt, &image)
    })
    .await
}

/// The clipboard image as a PNG data URL, read only when the user asks to paste one.
/// WebKitGTK does not expose pasted images to the page, but GTK does.
#[tauri::command]
pub async fn clipboard_image(app: tauri::AppHandle) -> CoreResult<Option<String>> {
    use base64::Engine;
    let failed = || CoreError::invalid("The clipboard could not be read.");
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).request_image(move |_, image| {
            let _ = tx.send(image.map(|i| i.save_to_bufferv("png", &[])));
        });
    })
    .map_err(|_| failed())?;
    let png = tauri::async_runtime::spawn_blocking(move || {
        rx.recv_timeout(std::time::Duration::from_secs(5))
    })
    .await
    .map_err(|_| failed())?
    .map_err(|_| failed())?;
    match png {
        None => Ok(None),
        Some(Err(_)) => Err(failed()),
        Some(Ok(bytes)) => Ok(Some(format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ))),
    }
}

#[tauri::command]
pub async fn models_test(
    state: State<'_, AppState>,
    name: String,
    kind: String,
    prompt: String,
) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| {
        usecases::model_test::run(&ctx, &name, &kind, &prompt)
    })
    .await
}

#[tauri::command]
pub async fn models_pull(state: State<'_, AppState>, name: String) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| usecases::models::pull(&ctx, &name)).await
}

#[tauri::command]
pub async fn models_export(
    state: State<'_, AppState>,
    name: String,
    dest: String,
) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| {
        usecases::model_transfer::export(&ctx, &name, &dest)
    })
    .await
}

#[tauri::command]
pub async fn models_pack(
    state: State<'_, AppState>,
    dir: String,
) -> CoreResult<Vec<usecases::model_transfer::PackModel>> {
    blocking(&state, move |ctx| {
        usecases::model_transfer::inspect_pack(&ctx, &dir)
    })
    .await
}

#[tauri::command]
pub async fn models_import(
    state: State<'_, AppState>,
    dir: String,
    names: Vec<String>,
) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| {
        usecases::model_transfer::import(&ctx, &dir, &names)
    })
    .await
}

#[tauri::command]
pub async fn models_tuning_apply(
    state: State<'_, AppState>,
    tuning: usecases::model_tuning::Tuning,
) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| {
        usecases::model_tuning::apply(&ctx, &tuning)
    })
    .await
}

#[tauri::command]
pub async fn models_tuning_reset(state: State<'_, AppState>) -> CoreResult<TaskId> {
    blocking(&state, |ctx| usecases::model_tuning::reset(&ctx)).await
}

#[tauri::command]
pub async fn models_remove(state: State<'_, AppState>, name: String) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| usecases::models::remove(&ctx, &name)).await
}

#[tauri::command]
pub async fn stacks_snapshot(
    state: State<'_, AppState>,
) -> CoreResult<usecases::stacks::StacksSnapshot> {
    blocking(&state, |ctx| usecases::stacks::snapshot(&ctx)).await
}

#[tauri::command]
pub async fn stacks_install(state: State<'_, AppState>, id: String) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| usecases::stacks::install(&ctx, &id)).await
}

#[tauri::command]
pub async fn stacks_container(
    state: State<'_, AppState>,
    id: String,
    action: usecases::stacks::ContainerAction,
) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| {
        usecases::stacks::container(&ctx, &id, action)
    })
    .await
}

#[tauri::command]
pub async fn stacks_set_hidden(
    state: State<'_, AppState>,
    id: String,
    hidden: bool,
) -> CoreResult<()> {
    blocking(&state, move |ctx| {
        usecases::stacks::set_hidden(&ctx, &id, hidden)
    })
    .await
}

#[tauri::command]
pub async fn migration_plan(
    state: State<'_, AppState>,
    path: String,
) -> CoreResult<usecases::import_plan::ImportPlan> {
    blocking(&state, move |ctx| usecases::import_plan::plan(&ctx, &path)).await
}

#[tauri::command]
pub async fn migration_apply(
    state: State<'_, AppState>,
    path: String,
    accepted: Vec<String>,
) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| {
        usecases::import_plan::apply_task(&ctx, &path, accepted)
    })
    .await
}

#[tauri::command]
pub async fn migration_import(state: State<'_, AppState>, path: String) -> CoreResult<TaskId> {
    blocking(&state, move |ctx| usecases::migration::restore(&ctx, &path)).await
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
