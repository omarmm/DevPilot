import type {
  AgentsSnapshot,
  AppInfo,
  BackupEntry,
  CoreErrorShape,
  DatabaseSnapshot,
  EnvironmentSnapshot,
  GitSnapshot,
  OverviewSnapshot,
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
