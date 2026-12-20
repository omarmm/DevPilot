# Target Architecture

**Status:** Accepted · **Date:** 2026-12-14 · **Related:** [Stack evaluation](TECH_STACK_EVALUATION.md), [ADR-0002](../adr/0002-adopt-tauri-rust-react.md), [ADR-0003](../adr/0003-config-compatibility.md), [ADR-0004](../adr/0004-process-execution-policy.md), [ADR-0005](../adr/0005-migration-bundle-security.md)

## 1. Overview

```
┌──────────────────────────────────────────────────────────────────────────┐
│ Presentation — React + TypeScript (app/src)                              │
│  shell (sidebar, command palette, activity drawer, toasts)               │
│  features/<area>/  screens, view models (hooks)                          │
│  design/  tokens.css + component library (Button, Card, Table, Dialog…)  │
│  lib/ipc.ts  typed wrappers around invoke() + task event subscription     │
└───────────────▲──────────────────────────────────┬───────────────────────┘
                │ events: task://update             │ invoke(command, typed args)
                │ (progress, log lines, result)     │ ids + validated values only
┌───────────────┴──────────────────────────────────▼───────────────────────┐
│ IPC boundary — Tauri commands (app/src-tauri/src/commands/*.rs)           │
│  thin: deserialize → call use case → map CoreError → serialize            │
│  capabilities/*.json allow-list exactly these commands for the main window│
└───────────────▲──────────────────────────────────┬───────────────────────┘
                │                                   │
┌───────────────┴──────────────────────────────────▼───────────────────────┐
│ devpilot-core (crates/devpilot-core) — no GUI dependencies                │
│                                                                           │
│  usecases/     environment, databases, projects, git, agents, toolkit,    │
│                migration, overview (health aggregation)                   │
│  domain/       typed models + pure rules (status enums, SQL/RESP builders,│
│                gitconfig/ssh-config renderers, redaction, path rewriting) │
│  adapters/     apt, systemd, ps, git, ssh, gh, terminal, agents, rtk,     │
│                serena, ccusage, claude_mem, desktop                       │
│  infra/        process (Runner trait), fs (atomic write, managed blocks), │
│                config store (+migrations), backup store, paths, logging   │
│  tasks/        TaskManager: spawn, progress, log, cancel, history         │
│  error.rs      CoreError { code, message, hint, detail }                  │
└───────────────────────────────────┬──────────────────────────────────────┘
                                    │ argv-only, timeouts, env allow-list
                                    ▼
                    OS: apt/dpkg, systemctl, pkexec, git, ssh, gh, npx,
                        terminal emulators, files under $HOME
```

### Dependency rule
`presentation → ipc → usecases → (domain, adapters) → infra`. `domain` depends on nothing but `std`/`serde`. Adapters depend on `infra::process::Runner` (a trait), **never** on `std::process` directly. Tests inject a fake runner. The frontend never sees a command line it could alter: it sends identifiers (`"mysql"`, `ServiceAction::Restart`, a profile id), and Rust builds argv from its own catalogue.

## 2. Repository layout

```
DevPilot/
├── Cargo.toml                    # workspace: crates/devpilot-core, app/src-tauri
├── crates/devpilot-core/         # all logic; `cargo test -p devpilot-core` runs headless
├── app/
│   ├── package.json, vite.config.ts, tsconfig.json, index.html
│   ├── src/                      # React UI
│   └── src-tauri/                # Tauri shell: main.rs, commands/, capabilities/, icons/
├── linux_work_setup.py           # legacy Tk app — kept working until parity (see matrix)
├── tests/                        # legacy Python tests
└── docs/ (audit, architecture, adr, specs, guides)
```

## 3. Module boundaries

| Module | Owns | Must not |
|---|---|---|
| `infra::process` | `CommandSpec { program, args, env, cwd, stdin, timeout, privilege }`, `Runner` trait, `SystemRunner`, `FakeRunner`, output capture, streaming, cancellation, redaction of argv in logs | accept a shell string; inherit an unbounded environment |
| `infra::fs` | atomic write (tmp + fsync + rename + mode), managed-block replace with marker-conflict detection, safe path joins | follow symlinks out of `$HOME` on restore |
| `infra::config` | load/save `config.json`, schema migrations, defaults; preserves unknown keys | store secrets |
| `infra::backup` | timestamped backup sets with manifest, retention policy, listing | copy private keys |
| `adapters::*` | one external tool each: detect, version, parse output, build its argv | decide policy, show UI text |
| `domain::*` | pure types and rules (renderers, validators, parsers) | perform I/O |
| `usecases::*` | orchestration and policy: preconditions, conflicts, backups before writes, verification after writes | know about Tauri or React |
| `tasks` | long-running work: id, title, status, progress, bounded log, result, cancellation | block the IPC thread |
| `src-tauri::commands` | (de)serialisation and the event bridge | contain logic |
| `app/src/features/*` | screens and view state | compute system state or build commands |

## 4. Frontend–backend communication

- **Queries** (fast, idempotent): `invoke("environment_status")` returns a typed snapshot. Each query runs in `spawn_blocking`, and probes inside it run in parallel (`std::thread::scope`). Example: package status is **one** `dpkg-query -W` call for every package plus **one** `apt-cache policy` call, instead of 64 serial processes.
- **Actions** (slow, side effects): `invoke("databases_service_action", {serverId, action})` returns a `TaskId` immediately. Progress arrives as `task://update` events `{id, status, progress?, line?, result?, error?}`. The UI shows it inline on the triggering control and in the **Activity drawer**. `invoke("task_cancel", {id})` stops it.
- **Types:** Rust structs derive `serde::Serialize` with `camelCase`. TypeScript mirrors live in `app/src/lib/types.ts`. A contract test serialises fixture structs and checks that the keys match.

## 5. Persistence strategy

| Data | Store | Notes |
|---|---|---|
| Profiles, workspace roots, projects, assignments | `~/.config/linux-work-setup/config.json` (schema v2, **additive** keys) | Legacy and new app coexist ([ADR-0003](../adr/0003-config-compatibility.md)). Unknown keys are preserved by both. |
| UI preferences (theme, sidebar, last screen) | Same file, under `"ui"` | Non-sensitive. |
| Backups | `~/.local/share/linux-work-setup/backups/<ts>/manifest.json` | Same format as legacy. Adds retention (keep last N=20 automatic, never delete manual). |
| Task history | In memory (last 200); summaries appended to `~/.local/state/devpilot/activity.jsonl` | No command output containing secrets is persisted (redaction). |
| Logs | `~/.local/state/devpilot/logs/devpilot.log` (rotating, 5 × 1 MB) | `tracing` with an argv redaction layer. |
| Credentials | **Never** in DevPilot files. Delegated to `ssh-agent`, `gh`'s store and the agents' own logins. If DevPilot ever must store one, it uses the Secret Service / Windows Credential Manager via the `keyring` crate. | |

The config location keeps its legacy name until the Tk app is retired. A later migration moves it to `~/.config/devpilot/`, leaving a compatibility symlink.

## 6. Integration and plugin architecture

"Plugins" start as **declarative catalogue entries**, not loaded code. This deliberately avoids over-engineering.

```rust
pub struct ToolSpec {
    id: &'static str, name: &'static str, category: Category,   // Agent | Toolkit | Runtime | Database
    binary: &'static str, version_args: &'static [&'static str],
    install: InstallSpec,        // Apt{pkg} | VendorScript{url, shell} | Npm{pkg} | UvTool{pkg} | Interactive{argv}
    docs: &'static str,
    integrations: &'static [IntegrationSpec],  // e.g. RTK→Claude Code: argv + detection rule
}
```

Agents, toolkit tools, package groups and database servers are all catalogue data. The UI renders them generically, with per-tool panels only where behaviour is genuinely special (ccusage reports, the claude-mem worker, DB access dialogs).

**Future step (documented, not built):** load additional `ToolSpec`s from signed TOML files in `~/.config/devpilot/catalog.d/`. These are data only: detection and installs still go through the same argv policy, so a catalogue file cannot run arbitrary code without the same confirmation flow that built-ins use.

## 7. Background task execution

```
UI click ─▶ command ─▶ usecase.validate() ─▶ TaskManager::spawn(title, kind, job)
                                              │ std::thread, CancelToken
                                              ▼
                       job(ctx): ctx.progress(0.3) / ctx.line("…") / ctx.check_cancel()?
                                              │
                                              └─▶ emits task://update (throttled to 20 Hz)
```

- One task per resource lock: a `ResourceKey` such as `apt` or `systemd:mysql` serialises conflicting operations (only one APT task at a time). This replaces the four ad-hoc busy flags.
- Cancellation sends SIGTERM to the child's process group, then SIGKILL after 3 s. `pkexec` children are cancelled the same way.
- A finished task stores `{status, duration, exit code, last 200 lines}`. The Activity drawer lists them.

## 8. Errors and logging

```rust
pub struct CoreError { pub code: ErrorCode, pub message: String, pub hint: Option<String>, pub detail: Option<String> }
// ErrorCode: NotFound | Invalid | Conflict | PermissionDenied | Cancelled | Timeout | ExternalTool | Io | Unsupported
```

- `message` is user-facing and short. `hint` says what to do next. `detail` holds sanitised tool output (truncated, redacted).
- The UI maps codes to presentation: `Cancelled` means a neutral toast, `Conflict` means an inline warning, anything else means an error callout with "Copy details".
- Every task and every write is logged with argv redacted (values after `--password`, URL userinfo and `Authorization`-like tokens are masked).

## 9. Security boundaries

1. **Webview → Rust:** only registered commands, allowed by `capabilities/main.json`. No `shell:allow-execute` or `fs:` plugin permissions are granted to the webview. Strict CSP; no remote content loaded.
2. **Rust → OS:** argv-only `CommandSpec`; programs resolved from the catalogue or `PATH`; environment allow-list; mandatory timeouts for probes. Shell is used only for vendor installers that are *defined* as shell pipelines. Their text is a constant from the catalogue, shown verbatim in the confirmation dialog, and never interpolated with user input.
3. **Privilege:** `pkexec` per action, built from enumerated actions. DevPilot never runs as root and refuses to start as root.
4. **Data → config injection:** Git and SSH config are rendered through validators that reject control characters and newlines, plus `git config --file` for identity files (ADR-0004).
5. **Portable bundles:** redaction by *placeholder*, credential scrubbing of `.git/config` remotes, TOML redaction, merge-on-import that keeps destination secrets, size limits ([ADR-0005](../adr/0005-migration-bundle-security.md)).

## 10. Packaging and updates

| Channel | Artefact | Notes |
|---|---|---|
| Linux primary | `.deb` (Depends: `libwebkit2gtk-4.1-0, libgtk-3-0, policykit-1`) | Installs the menu entry and icon properly, replacing the self-copy launcher. |
| Linux portable | AppImage | Bundles WebKit, so it is larger. For non-Debian distros. |
| Updates | `tauri-plugin-updater` with a signed `latest.json` on GitHub Releases | Phase 4. Opt-in check; never auto-installs without consent. |
| Windows (future) | MSI/NSIS | Requires the Windows adapters (winget, services). |
| Source | `npm run tauri dev` | Contributors. |

## 11. Windows path

Platform-specific behaviour is confined to adapters behind traits: `PackageManager` (apt → winget), `ServiceManager` (systemd → SCM), `Privilege` (pkexec → UAC elevation), `Terminal` (x-terminal-emulator → Windows Terminal). Use cases and UI stay unchanged. Linux-only screens show a clear "Not available on this platform" state instead of failing.
