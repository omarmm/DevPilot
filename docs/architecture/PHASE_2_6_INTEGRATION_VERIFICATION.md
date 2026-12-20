# Phase 2.6 — Integration Verification Record

Branch: `feat/platform-transformation`

## Verification evidence

| Area | Evidence | Result |
|---|---|---|
| React shell and page navigation | User desktop smoke check | Passed |
| Environment, Databases, Projects, Git & SSH, AI Agents, Developer Toolkit, Backup & Migration | User desktop smoke check against the running Tauri app | Passed |
| Frontend regression suite | User run: 13 test files, 78 tests | Passed |
| TypeScript typecheck | User run after the preceding integration changes | Passed |
| Production frontend build | User run after the preceding integration changes | Passed |
| Rust core regression suite | User run: 168 tests | Passed |
| Clippy | User run | Passed |
| Task snapshot/event race | `task-provider.test.tsx` verifies replay of events received while the initial snapshot is loading; Rust `TaskManager` tests cover lifecycle, progress, logs, cancellation and failures | Automated coverage present |
| Native task-event runtime | No Phase 2 UI workflow starts a real background task, so a task event has not yet been exercised end-to-end through a live Tauri window | Deferred to first Phase 3 task workflow |

## IPC surface audit

The Tauri command registry in `app/src-tauri/src/lib.rs` and typed API wrappers in `app/src/lib/ipc.ts` are paired:

| Command | Typed caller | Handler | Phase 2 classification |
|---|---|---|---|
| `app_info` | `api.appInfo` | `commands::app_info` | Read-only metadata |
| `ui_prefs_get` | `api.uiPrefs` | `commands::ui_prefs_get` | Read-only preference |
| `ui_prefs_set` | `api.setUiPrefs` | `commands::ui_prefs_set` | UI preference only |
| `overview_snapshot` | `api.overview` | `commands::overview_snapshot` | Read-only |
| `environment_snapshot` | `api.environment` | `commands::environment_snapshot` | Read-only |
| `databases_snapshot` | `api.databases` | `commands::databases_snapshot` | Read-only |
| `projects_snapshot` | `api.projects` | `commands::projects_snapshot` | Read-only |
| `project_details` | `api.projectDetails` | `commands::project_details` | Read-only |
| `git_snapshot` | `api.git` | `commands::git_snapshot` | Read-only |
| `ssh_diagnostics` | `api.sshDiagnostics` | `commands::ssh_diagnostics` | Explicit read-only diagnostic |
| `agents_snapshot` | `api.agents` | `commands::agents_snapshot` | Read-only |
| `toolkit_snapshot` | `api.toolkit` | `commands::toolkit_snapshot` | Read-only |
| `backups_list` | `api.backups` | `commands::backups_list` | Read-only |
| `tasks_list` | `api.tasks` | `commands::tasks_list` | Read-only task history |
| `task_cancel` | `api.cancelTask` | `commands::task_cancel` | Cancels an already-running task; no Phase 2 workflow starts mutating tasks |
| `open_path` | `api.openPath` | `commands::open_path` | Opens an existing home-contained path; no file mutation |

The task event contract is paired as `TASK_EVENT = "task://update"` on both sides. Rust's `TauriSink` emits `TaskUpdate`; React subscribes through `onTaskUpdate`. The provider subscribes before loading `tasks_list` and replays events received during the initial snapshot, preventing a late snapshot from overwriting newer events.

## Read-only boundary

The package installation command and frontend wrapper are absent from the Phase 2 command registry/API. The Environment page is discovery-only. Git profile mutation, SSH key generation, agent/tool installation or launch, integration mutation, backup creation/restore/deletion, and migration import/export are not exposed as Phase 2 workflows.

## Remaining verification boundary

The code and automated tests establish the task event lifecycle logic and command wiring, but do not prove delivery through a live Tauri event channel while a real background operation is running. Keep that as an explicit integration check in the first Phase 3 task workflow; do not claim native task-event runtime verification before then.

## Current conclusion

The Phase 2.6 desktop discovery smoke check and reported regression suites are green. Native task-event delivery under a real task remains deferred because Phase 2 intentionally exposes no mutating task-start workflow. Phase 3 must add an end-to-end task event test as part of its first task-backed action, while preserving the Phase 2 read-only boundary.

## Phase 3 follow-up: first task-backed action

Backup deletion (`backups_delete`) is the first command that starts a task. It was run against a debug desktop build with `tauri-driver` under Xvfb, using a temporary home and a non-root user. A `task://update` listener in the live webview received running updates followed by `succeeded`, the row left the UI, and only the selected directory was removed. This closes the native task-event gap noted above. The read-only boundary described above applies to Phase 2; `backups_delete` is the one Phase 3 exception so far.
