import type {
  AgentsSnapshot,
  AppInfo,
  BackupEntry,
  BundlePreview,
  StacksSnapshot,
  ModelsSnapshot,
  PackModel,
  Tuning,
  ImportPlan,
  ClaudeMemAction,
  SerenaAction,
  UsageReport,
  CoreErrorShape,
  DatabaseSnapshot,
  EnvironmentSnapshot,
  GitSnapshot,
  OverviewSnapshot,
  ProfileAction,
  ProfileInput,
  ProjectsSnapshot,
  RepoStatus,
  ServiceAction,
  SshDiagnosticsSnapshot,
  TaskSnapshot,
  TaskUpdate,
  ToolkitSnapshot,
  UiPrefs,
} from "./types";

/** Error raised for any failed backend call; mirrors CoreError. */
export class AppError extends Error implements CoreErrorShape {
  code: CoreErrorShape["code"];
  hint: string | null;
  detail: string | null;

  constructor(shape: CoreErrorShape) {
    super(shape.message);
    this.code = shape.code;
    this.hint = shape.hint;
    this.detail = shape.detail;
  }

  static from(err: unknown): AppError {
    if (err instanceof AppError) return err;
    if (err && typeof err === "object" && "code" in err && "message" in err) {
      return new AppError(err as CoreErrorShape);
    }
    return new AppError({ code: "io", message: err instanceof Error ? err.message : String(err), hint: null, detail: null });
  }
}

export interface Backend {
  invoke<T>(command: string, args?: Record<string, unknown>): Promise<T>;
  listen(event: string, handler: (payload: unknown) => void): Promise<() => void>;
  /** True only for the real Tauri backend. */
  readonly native: boolean;
}

export const TASK_EVENT = "task://update";

function tauriBackend(): Backend {
  return {
    native: true,
    async invoke<T>(command: string, args?: Record<string, unknown>) {
      const { invoke } = await import("@tauri-apps/api/core");
      return invoke<T>(command, args);
    },
    async listen(event, handler) {
      const { listen } = await import("@tauri-apps/api/event");
      return listen(event, (e) => handler(e.payload));
    },
  };
}

let backend: Promise<Backend> | null = null;

export function isNative(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/**
 * Resolve the backend once. The promise itself is cached so concurrent first
 * calls (e.g. the task listener and the first query) share one instance.
 */
export function getBackend(): Promise<Backend> {
  backend ??= isNative() ? Promise.resolve(tauriBackend()) : import("./mock").then((m) => m.createMockBackend());
  return backend;
}

/** Tests inject a backend explicitly. */
export function setBackend(next: Backend | null) {
  backend = next ? Promise.resolve(next) : null;
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const b = await getBackend();
  try {
    return await b.invoke<T>(command, args);
  } catch (err) {
    throw AppError.from(err);
  }
}

export async function onTaskUpdate(handler: (update: TaskUpdate) => void): Promise<() => void> {
  const b = await getBackend();
  return b.listen(TASK_EVENT, (payload) => handler(payload as TaskUpdate));
}

export const api = {
  appInfo: () => call<AppInfo>("app_info"),
  uiPrefs: () => call<UiPrefs>("ui_prefs_get"),
  setUiPrefs: (prefs: UiPrefs) => call<void>("ui_prefs_set", { prefs }),
  overview: () => call<OverviewSnapshot>("overview_snapshot"),
  environment: () => call<EnvironmentSnapshot>("environment_snapshot"),
  databases: () => call<DatabaseSnapshot>("databases_snapshot"),
  projects: () => call<ProjectsSnapshot>("projects_snapshot"),
  projectDetails: (path: string) => call<RepoStatus | null>("project_details", { path }),
  git: () => call<GitSnapshot>("git_snapshot"),
  sshDiagnostics: () => call<SshDiagnosticsSnapshot>("ssh_diagnostics"),
  agents: () => call<AgentsSnapshot>("agents_snapshot"),
  toolkit: () => call<ToolkitSnapshot>("toolkit_snapshot"),
  backups: () => call<BackupEntry[]>("backups_list"),
  deleteBackup: (id: string, confirmLatest: boolean, acknowledgeUnverified: boolean) =>
    call<number>("backups_delete", { id, confirmLatest, acknowledgeUnverified }),
  installPackages: (packages: string[], upgrade: boolean) => call<number>("environment_install", { packages, upgrade }),
  installDatabase: (id: string) => call<number>("database_install", { id }),
  databaseService: (id: string, action: ServiceAction) => call<number>("database_service", { id, action }),
  createDatabaseAccess: (serverId: string, username: string, password: string, scope: string) =>
    call<number>("database_create_access", { serverId, username, password, scope }),
  setWorkspaceRoot: (path: string) => call<void>("workspace_set_root", { path }),
  createWorkspace: (name: string) => call<void>("workspace_create", { name }),
  registerWorkspace: (path: string, name: string) => call<void>("workspace_register", { path, name }),
  unregisterWorkspace: (id: string) => call<void>("workspace_unregister", { id }),
  assignProfile: (path: string, profileId: string | null) => call<void>("workspace_assign", { path, profileId }),
  launchAgent: (path: string, agentId: string) => call<void>("project_launch_agent", { path, agentId }),
  serenaInit: (path: string) => call<number>("project_serena_init", { path }),
  saveProfile: (id: string | null, profile: ProfileInput) => call<string>("profile_save", { id, profile }),
  removeProfile: (id: string) => call<void>("profile_remove", { id }),
  profileAction: (id: string, action: ProfileAction) => call<void>("profile_action", { id, action }),
  installGh: () => call<number>("gh_install"),
  applyGitConfig: () => call<string>("git_apply_config"),
  applyRepoIdentity: (path: string, profileId: string) => call<string>("repo_apply_identity", { path, profileId }),
  installAgent: (id: string) => call<number>("agent_install", { id }),
  installTool: (id: string) => call<number>("tool_install", { id }),
  claudeMem: (action: ClaudeMemAction) => call<void>("claude_mem_run", { action }),
  configureRtk: (client: string) => call<number>("rtk_configure", { client }),
  serenaOpencode: (action: SerenaAction) => call<void>("serena_opencode", { action }),
  usageReport: (kind: string) => call<UsageReport>("usage_report", { kind }),
  createBackup: () => call<string>("backups_create"),
  exportBundle: (destination: string, includeWorkspaces: boolean) => call<number>("migration_export", { destination, includeWorkspaces }),
  inspectBundle: (path: string) => call<BundlePreview>("migration_inspect", { path }),
  models: () => call<ModelsSnapshot>("models_snapshot"),
  testModel: (name: string, kind: "chat" | "tools" | "vision", prompt: string) => call<number>("models_test", { name, kind, prompt }),
  /** The clipboard image as a PNG data URL, or null. Native, because WebKitGTK hides pasted images. */
  clipboardImage: () => call<string | null>("clipboard_image"),
  /** `image` is a PNG or JPEG data URL. */
  tryImage: (name: string, prompt: string, image: string) => call<number>("models_try_image", { name, prompt, image: image.slice(image.indexOf(",") + 1) }),
  installOllama: () => call<void>("models_install_ollama"),
  pullModel: (name: string) => call<number>("models_pull", { name }),
  removeModel: (name: string) => call<number>("models_remove", { name }),
  applyTuning: (tuning: Tuning) => call<number>("models_tuning_apply", { tuning }),
  resetTuning: () => call<number>("models_tuning_reset"),
  exportModel: (name: string, dest: string) => call<number>("models_export", { name, dest }),
  modelPack: (dir: string) => call<PackModel[]>("models_pack", { dir }),
  importModels: (dir: string, names: string[]) => call<number>("models_import", { dir, names }),
  async chooseFolder(): Promise<string | null> {
    if (!isNative()) return "/media/usb";
    const { open } = await import("@tauri-apps/plugin-dialog");
    return open({ multiple: false, directory: true });
  },
  stacks: () => call<StacksSnapshot>("stacks_snapshot"),
  installStack: (id: string) => call<number>("stacks_install", { id }),
  stackContainer: (id: string, action: "start" | "stop" | "remove") => call<number>("stacks_container", { id, action }),
  setToolHidden: (id: string, hidden: boolean) => call<void>("stacks_set_hidden", { id, hidden }),
  planImport: (path: string) => call<ImportPlan>("migration_plan", { path }),
  applyImport: (path: string, accepted: string[]) => call<number>("migration_apply", { path, accepted }),
  importBundle: (path: string) => call<number>("migration_import", { path }),
  /** Native save dialog. Outside the desktop app the suggested path is used. */
  async chooseSavePath(suggested: string): Promise<string | null> {
    if (!isNative()) return suggested;
    const { save } = await import("@tauri-apps/plugin-dialog");
    return save({ defaultPath: suggested, filters: [{ name: "Bundle or safety backup (.zip, .tar.gz)", extensions: ["zip", "gz", "tgz"] }, { name: "All files", extensions: ["*"] }] });
  },
  async chooseBundle(): Promise<string | null> {
    if (!isNative()) return "/home/dev/devpilot-workstation.devpilot.zip";
    const { open } = await import("@tauri-apps/plugin-dialog");
    return open({ multiple: false, directory: false, filters: [{ name: "Bundle or safety backup (.zip, .tar.gz)", extensions: ["zip", "gz", "tgz"] }, { name: "All files", extensions: ["*"] }] });
  },
  tasks: () => call<TaskSnapshot[]>("tasks_list"),
  cancelTask: (id: number) => call<void>("task_cancel", { id }),
  openPath: (path: string) => call<void>("open_path", { path }),
  async openUrl(url: string) {
    if (!/^https:\/\//.test(url)) throw new AppError({ code: "invalid", message: "Only https links can be opened.", hint: null, detail: null });
    if (isNative()) {
      const { openUrl } = await import("@tauri-apps/plugin-opener");
      await openUrl(url);
    } else {
      window.open(url, "_blank", "noopener");
    }
  },
};
