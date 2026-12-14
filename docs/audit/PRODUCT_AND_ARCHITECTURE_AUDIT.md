# DevPilot — Product & Architecture Audit

| | |
|---|---|
| **Audited revision** | `main` @ `356228c` (version `0.5.3-preview`) |
| **Date** | 2026-12-14 |
| **Scope** | Every line of `linux_work_setup.py` (2,098 lines), all 8 test modules (59 tests), CI workflow, README, CHANGELOG, CONTRIBUTING, SECURITY, packaging/launcher code |
| **Method** | Full source read, execution of the test suite, targeted probes that ran the real functions against temporary home directories, and timing of startup work on the reference machine (Linux Mint 22.3, 8 cores, 7.7 GiB RAM) |

All line numbers refer to `linux_work_setup.py` at the audited revision. Findings marked **Verified** were reproduced by running code. Findings marked **Code reading** were not run.

---

## 1. Executive summary

DevPilot already does useful, non-trivial things well. Its safety instincts are good: managed config blocks with conflict detection, atomic writes, backups before edits, credentials passed over stdin, `pkexec` instead of running as root, and honest messages such as "cost unavailable, not zero". The pure helper functions are small and mostly tested.

The product has outgrown its shape, though:

1. **One 2,098-line file and one 1,466-line `App(tk.Tk)` class** hold UI, business rules, subprocess orchestration and persistence together. At least 34 of `App`'s 90 methods call both widget or dialog APIs *and* subprocess or filesystem side effects (measured with an AST scan). The tests compensate by parsing the source with `ast` and checking that strings appear in it (`tests/test_git_identity_flow.py`, `tests/test_desktop_launcher.py`). Those tests check the wording of the code, not its behaviour.
2. **The UI thread does about 5.5 s of blocking subprocess work before the first paint** (Verified: 32 packages × `dpkg-query` + `apt-cache policy` = 2.68 s; database probes = 0.57 s; 8 × `--version` = 2.26 s; plus up to 10 s per HTTPS profile for `gh auth status`). Export and import of workstation bundles, which can contain gigabytes of project files, also run on the UI thread (l. 1946, 1960).
3. **The workstation migration feature, which the product leans on most, has correctness and security defects.** One of them breaks the headline guarantee that "Workspace Root configuration must always be included" (the repository's own test fails on `main`).
4. **Information architecture is organised around implementation, not tasks.** Seven top-level tabs plus three nested tabs, ~70 always-visible buttons, and actions that only work when a row is selected *in a different tab*.
5. **Tkinter has hit its ceiling** for the product the brief describes: no real theming or dark mode, poor HiDPI, no async model, no component reuse, and no route to the quality bar set by VS Code, Linear or Raycast.

The audit recommends a staged move to **Tauri 2 + a Rust core + React/TypeScript** (justified in `docs/architecture/TECH_STACK_EVALUATION.md`). The legacy app stays runnable throughout, and its critical defects are fixed first because it remains the shipping product until the new one reaches parity.

---

## 2. Current architecture

### 2.1 Shape

```
linux_work_setup.py
├── constants: GROUPS, DATABASE_SERVERS, AI_AGENTS, markers, paths      l.11–42
├── infra helpers: run(), atomic_write()                                 l.45–56
├── Config (JSON at ~/.config/linux-work-setup/config.json)              l.58–68
├── SafeConfigEditor (managed-marker block replace)                      l.70–81
├── Backup (timestamped copy of fixed targets + extras)                  l.83–109
├── Workstation migration: create/inspect/restore bundle                  l.111–243
├── APT / systemd / ps parsing                                            l.245–316
├── SQL / RESP builders for DB access                                     l.319–418
├── github_cli_auth_status                                                l.421–446
├── install_desktop_shortcuts                                             l.449–525
├── Toolkit helpers (OpenCode JSON merge, ccusage parse, claude-mem)      l.527–627
└── class App(tk.Tk)  — 90 methods                                       l.630–2095
    ├── 7 tab builders (_dev_ui, _db_ui, _ws_ui, _git_ui, _agents_ui, _toolkit_ui, _backup_ui)
    ├── 4 independent "run command, stream log, progress bar" implementations
    ├── 3 copies of terminal-emulator launch logic
    └── modal dialogs built inline with tk.Toplevel + grab_set + wait_window
```

### 2.2 Entry point and lifecycle

`App.__init__` (l. 631–642) runs in this order:

1. `install_desktop_shortcuts()` **on every launch** (l. 635). It copies the script into `~/.local/share/devpilot/`, deletes and re-copies `assets/`, rewrites the menu entry and **recreates `~/Desktop/DevPilot.desktop` even if the user deleted it**.
2. It loads `Config`. A corrupt JSON file or an unknown schema raises an uncaught exception, and the app dies with a terminal traceback and no window (l. 63–64).
3. It builds all seven tabs eagerly.
4. It runs six synchronous refreshes on the UI thread (l. 642). See §6.

There is no logging, no crash handler, no single-instance guard, no `--version`/`--help`, and no clean shutdown of background threads. All threads are daemons and die mid-write on exit.

### 2.3 Persistence

| Data | Location | Notes |
|---|---|---|
| App config (profiles, workspaces, root) | `~/.config/linux-work-setup/config.json`, mode 0600 | Legacy name kept for compatibility. `schema_version` 2, but the only "migration" is `setdefault`. |
| Per-profile identity include files | `~/.config/linux-work-setup/git-profiles/<uuid>.gitconfig` | **Not exported** by workstation migration (see M-3). |
| Managed blocks | `~/.gitconfig`, `~/.ssh/config` | Marker strings still say "Linux Work Setup". |
| Backups | `~/.local/share/linux-work-setup/backups/<timestamp>/` | No retention policy, no index, no UI to browse or restore. |
| Installed copy | `$XDG_DATA_HOME/devpilot/` | Self-copy on every launch. |

Secrets are not written to config, which is good. HTTPS profiles hold only metadata, DB passwords go over stdin and are never saved, and `gh` keeps its own tokens.

---

## 3. Feature inventory (what exists today)

The full feature-by-feature migration table is in `docs/architecture/FEATURE_MIGRATION_MATRIX.md`. In summary:

| Area (current tab) | Capabilities found in code |
|---|---|
| **Development Setup** | 7 hard-coded APT groups / 32 packages; status (installed, missing, update available); install missing; update selected; streamed APT log |
| **Database Servers** | MySQL, MariaDB, PostgreSQL, Redis: package state, version, systemd active/enabled; install/upgrade; start/stop/restart/enable/disable; read-only detection of manually launched servers via `ps`; port and MySQL↔MariaDB conflict checks; per-engine scoped account creation (SQL / Redis ACL) via `pkexec` and stdin |
| **Project Workspaces** | Workspace root; create a folder; register an existing folder; assign a Git profile; apply `includeIf` for all assignments |
| **Git Accounts & SSH** | Profile CRUD; Ed25519 key generation (no overwrite); 6-step SSH wizard (generate, copy pub, open provider page, ssh-agent, apply alias, test); apply identity to the launch repo or a picked repo with backup, verification and rollback; HTTPS via `gh auth login --web` with account-match verification; `gh` auto-install; per-profile auth status |
| **AI Agents** | OpenCode, Claude Code, Codex, Copilot: detect and version; install/update via vendor `curl \| sh` with the command shown; launch in a terminal at a chosen directory |
| **Developer Toolkit** | RTK, Serena, ccusage, claude-mem: detect and version; install/update; RTK `init` per client; Serena MCP merge into OpenCode JSON plus enable/disable; Serena `project generate-yml`; ccusage daily/weekly/session JSON summary; RTK gain; claude-mem interactive installer, worker `/api/health`, telemetry disable; integration detection matrix (6 rows) |
| **Backup & Recovery** | Manual local backup; portable `.devpilot.zip` export (config + optional project folders); import with preview, safety backup and home-path rewriting |
| **Shell** | Desktop and menu launcher creation |

---

## 4. Defects found (correctness)

Ordered by user impact.

| ID | Defect | Evidence | Status |
|---|---|---|---|
| **M-1** | **Workspace Root is not exported when DevPilot has never saved its config.** A fresh install that never pressed "Save root" produces a bundle with *no* workspace-root setting, which breaks the documented guarantee. | `create_workstation_bundle` only exports `config.json` if the file exists (l. 154–157). The repo's own test `test_workstation_bundle_skips_projects_by_default` **fails on main** for this reason. | **Verified** (CI red) |
| **M-2** | **Import crashes for any bundle that contains project folders.** The preview runs `Path(name).relative_to("home")` on every member, including `workspaces/...`, and raises `ValueError`. The user sees "Import failed". The 0.5.1 changelog entry "Preview workspace files during import" has never worked in the UI. | l. 1958 | **Verified** |
| **M-3** | **Migrated Git identities silently stop working.** The exported `~/.gitconfig` contains `includeIf … path = ~/.config/linux-work-setup/git-profiles/<uuid>.gitconfig`, but the `git-profiles/` directory is not in `MIGRATION_FILES`. Non-JSON files are also never path-rewritten, so `includeIf gitdir:` paths and SSH `IdentityFile` paths keep the old home directory. | l. 113, l. 221–223 | **Verified** |
| **M-4** | **The import "safety backup" does not cover four of the seven files it overwrites.** `Backup.create()` copies only `.gitconfig`, `.ssh/config`, `.bashrc`, `.zshrc` and DevPilot config. OpenCode, Claude Code, Codex and RTK configs are overwritten with no backup, contradicting the dialog text "Existing target files will first be backed up." | l. 84, l. 205 vs l. 113 | **Verified** |
| **M-5** | **Import destroys secrets on the destination.** Exported JSON has secret-looking keys *removed*. On import, that redacted file replaces the destination's file outright, so API keys or MCP tokens already present on the new machine are deleted. | l. 128, l. 225 | Code reading |
| **D-1** | **Redis ACL creation always reports failure, even when it succeeds.** The pattern `r"errors:\\s*(\\d+)"` is a raw string, so it matches a literal backslash and never matches `redis-cli --pipe` output. The transcript join also uses a literal `"\\n"`. | l. 852–854 | **Verified** |
| **U-1** | Literal `\n` characters appear in the backup log and in three message boxes (`"\\n"` inside ordinary strings). | l. 1939, 1949–1950, 1958–1963 | **Verified** by reading the string literals |
| **U-2** | Personal data in the UI. The export dialog says "Copy this archive to the **Pop!_OS** machine". The checkbox label names a real private project, "**charity_STC**". | l. 1950, l. 1374 | **Verified** |
| **U-3** | After import, `self.cfg` is reloaded, but the workspace tree, root entry and agent directory are not refreshed, so the UI shows stale state. | l. 1962 | Code reading |
| **G-1** | Editing a profile's label regenerates `host_alias` and `key_path`. The previously generated key is orphaned and the profile reports "SSH key missing". Alias collisions between profiles are never checked. | l. 1800–1802, l. 1786 | Code reading |
| **G-2** | The manifest `note` says workspace folders "are included recursively" even when `include_workspaces=False`. | l. 187 | **Verified** |
| **T-1** | Toolkit "Install / Update" and "Configure integration" for claude-mem both silently target **OpenCode only** (l. 1156–1157, l. 1179). The `claude-mem` entry in the command table (l. 1162) cannot be reached. | l. 1153–1167 | Code reading |
| **T-2** | Claude Code ↔ Serena detection reports "Configured" if the string `"serena"` appears anywhere in `~/.claude.json`, a file that also stores project history. | l. 1100 | Code reading |
| **X-1** | `.env.example` (a safe template) is excluded from project export because of `name.startswith(".env")`. | l. 136 | **Verified** |

---

## 5. Security review

DevPilot's threat model is a single-user desktop tool that legitimately needs broad access: `pkexec`, the user's dotfiles, and SSH keys. The concern is therefore **not** privilege separation from the user. It is (a) not leaking secrets into artefacts that travel (bundles, logs, backups), (b) not letting data become code, and (c) running third-party installers transparently.

| ID | Risk | Evidence | Severity |
|---|---|---|---|
| **S-1** | **Git credentials leak into migration bundles.** With "include project folders" ticked, every project's `.git/config` is copied verbatim, including `https://user:TOKEN@host` remote URLs. **Verified:** a planted `ghp_…` token appeared in the bundle. | l. 173–183 | **High** |
| **S-2** | **TOML configs are exported unredacted.** `.codex/config.toml` (MCP `env` tables, bearer tokens) and the RTK config bypass `_redact_migration_secrets`, which only handles `.json`. | l. 162–163 | **High** |
| **S-3** | **Config injection into `~/.gitconfig` include files.** The profile's author name and email are interpolated into `[user]\n\tname = {git_name}` with no escaping. A value containing a newline produces a `[core] sshCommand = …` section, which is arbitrary command execution on the next `git` invocation. **Verified** by rendering the template. The SSH host and alias are interpolated into `~/.ssh/config` the same way (l. 2087). The input comes from the local user, so practical exploitability is low. A restored bundle is a cross-machine vector, though: `config.json` from another machine drives these templates. | l. 2074, l. 2087 | **Medium** |
| **S-4** | **MySQL literal escaping depends on server mode.** Backslash escaping (`\'`) is unsafe when `NO_BACKSLASH_ESCAPES` is set: a password containing `'` could terminate the literal in a statement executed as root. Doubling the quote (`''`) is correct in both modes. | l. 324 | Low–Medium |
| **S-5** | **Unpinned remote installers.** The RTK install pipes `raw.githubusercontent.com/…/refs/heads/master/install.sh` (a moving branch) into `sh`. Vendor agent installers are also `curl \| bash`. Showing the command and asking for confirmation is good. There is no checksum, version pin or signature. | l. 1159, l. 38–41 | Medium (accepted by design; needs documentation and future verification) |
| **S-6** | **Backups copy `.bashrc`/`.zshrc`** (which often export tokens) on *every* backup, with no retention. Files are 0600, but they accumulate without bound under `~/.local/share`. | l. 84 | Low |
| **S-7** | **Redaction removes data instead of marking it.** Removal hides the fact that something was dropped, and it causes M-5 on import. Key matching is also over-broad: any key containing "secret" (e.g. `secretary`) is removed. | l. 125–130 | Low |
| **S-8** | **No size or entry limits on import** (zip bomb). Members are path-checked, which is good, but their size is not. | l. 193–243 | Low |
| **S-9** | Thread-safety: worker threads call `self.after()` directly. This works with a threaded Tcl build but is not guaranteed by Tk. | l. 1426, 1535, 1685 | Low |

What is already right and must be kept: argv-list subprocess calls everywhere except deliberate `bash -lc` (and those use `shlex.quote`); passwords over stdin; `pkexec` per action; refusing to overwrite existing DB accounts or SSH keys; managed-marker conflict detection; 0600/0700 permissions; zip path-traversal checks; the read-only policy for unmanaged database processes.

---

## 6. Performance

| Hot spot | Cost (measured on reference machine) | Location |
|---|---|---|
| Package status: 2 subprocesses × 32 packages, sequential, UI thread | **2.68 s** | l. 1401–1408 |
| Database probes: up to 6 subprocesses × 4 servers + `ps` | **0.57 s** | l. 1435–1472 |
| Agent and toolkit `--version`, sequential, UI thread (8 s timeout each) | **2.26 s** (worst case 64 s if a CLI hangs) | l. 1625–1642, 1105–1131 |
| `gh auth status` per HTTPS profile, UI thread | up to 10 s each | l. 1769–1779 |
| **Total before first paint** | **≈ 5.5 s typical** | l. 642 |
| Package refresh is repeated after every DB service action | +2.7 s, UI frozen | l. 1545 |
| Bundle export/import with project folders: zipping on the UI thread | unbounded ("Not Responding") | l. 1946, 1960 |

Root cause: every probe is synchronous and serial, and there is no cache. `dpkg-query -W` accepts many packages in one call, and `apt-cache policy` likewise. Batching alone takes the package probe from 64 processes to 2.

---

## 7. Architectural weaknesses

1. **God object.** `App` holds widgets, state, side effects and policy. There is no service layer, so nothing can be reused by a CLI, a test, or another UI.
2. **No process abstraction.** `subprocess.run`/`Popen` is called directly in 25 places, plus 13 calls through the thin `run()` wrapper,, with timeouts and environment handling that vary between them. Terminal launching is copied three times (l. 1007, 1308, 1711), and the terminal lists differ: `mate-terminal` is only supported for claude-mem.
3. **No task model.** Four separate "busy flag + indeterminate progress bar + `tk.Text` log" implementations (packages, databases, agents, toolkit). None can be cancelled, none report determinate progress, and there is no shared activity history.
4. **Hidden cross-tab coupling.** "Initialize Serena in selected workspace" (Toolkit) and "Use selected workspace" (AI Agents) read the selection from the Workspaces tab's tree widget (l. 1253, l. 1659).
5. **Catalogues hard-coded in code.** Package groups, DB servers, agents and toolkit tools are Python literals with ad-hoc shapes. Adding a tool means editing UI code in several places.
6. **Detection is presence-based and stringly-typed.** Status is passed around as display strings ("Installed", "Update available", "Configured") that are then compared in logic (l. 1164, 1414, 1597).
7. **No structured errors.** Every failure is a `messagebox.showerror(str(e))`, often with the last 2,500 characters of raw stderr.
8. **No logging or diagnostics bundle.** `print()` is used once (l. 638).
9. **Config schema has no migration path** and is tied to the old product name.
10. **Tests verify text, not behaviour.** About 20 of the 59 tests (in 5 files) assert that strings appear in the source, e.g. `assertIn("askdirectory", picker)`. They will break on any refactor without catching any regression.

---

## 8. UI/UX audit

### 8.1 Information architecture

- **7 tabs + 3 sub-tabs, flat and equal-weighted.** There is no overview of the machine's state: a user has to visit every tab to learn whether anything needs attention.
- The **"workspace" concept conflates the workspace root with individual projects.** "Create workspace" creates a folder under the root, which is really a project. There is no project discovery: projects must be registered one by one, and the list cannot be removed from, renamed or searched.
- **Git identity is split across two tabs.** Profiles live in *Git Accounts & SSH*, assignment lives in *Project Workspaces*, and there are three different "apply" buttons with different scopes ("Apply Git / SSH configuration", "Apply to project folder…", "Apply assigned profiles").
- **AI agents and the toolkit tools are split**, even though they configure each other: RTK, Serena and claude-mem are integrations *of* agents. The toolkit's own "Plugins / Integrations" sub-tab is an agent × tool matrix that belongs with the agents.
- Database *clients* sit in Development Setup and database *servers* in their own tab, which is reasonable, but nothing links them.

### 8.2 Redundant or confusing actions (examples)

| Screen | Issue |
|---|---|
| Toolkit → Overview | 6 always-visible actions. "Worker health" and "Disable telemetry" apply only to claude-mem but are shown for every tool. "Configure integration" duplicates the Integrations sub-tab. "Diagnostics" only re-prints the row that is already on screen. |
| Toolkit → Integrations | "Install claude-mem for OpenCode" and "Install claude-mem for Claude Code" duplicate Overview's Install/Update (which itself only targets OpenCode, T-1). |
| Git | 8 buttons in one row. "Refresh auth status" duplicates a refresh that should happen automatically. HTTPS and SSH setup are separate buttons, each of which refuses to run for the other profile type. |
| Databases | 6 lifecycle buttons plus 4 engine-specific "Configure … Access" buttons, of which at most one is ever enabled. |
| Header | "Create Desktop Shortcut" is a one-time task given permanent prominence, and it runs on every launch anyway. |
| Metrics | Results for unrelated operations (RTK setup, Serena init, tool installs) are dumped into the *Metrics* text box, and the app then switches tab to show it (l. 1170, 1199, 1213, 1250, 1265). |

### 8.3 Interaction quality

- **Forms are untyped.** `ask()` (l. 1736) renders every field as free text. The authentication mode is typed as "ssh or https"; there is no email validation, no Cancel button, Enter does not submit, and Escape does not cancel.
- **The SSH wizard** offers 7 buttons in two rows with no stepper, no step state, and no indication of which steps are complete.
- **Feedback is modal and verbose**: 120 `messagebox` calls, many with raw command output.
- **No empty states, no skeletons or loading states, no inline errors, no dark mode, no keyboard navigation design, no search or command palette.**
- **Busy states are unclear**: indeterminate bars that are not tied to a task, and logs that grow forever in a 5-line `Text`.
- Tables show raw values ("unit not found", "—", "Launcher detected") with no hierarchy between primary status and detail.

---

## 9. Testing, CI and delivery

| Aspect | Finding |
|---|---|
| Test suite | 59 tests, **1 failing on `main`** (M-1). Pure helpers are covered reasonably: SQL builders, ps parsing, ccusage parsing, OpenCode merge, bundle creation. **No test covers `restore_workstation_bundle` with workspaces**, the import UI path (M-2), Git config generation (S-3), or SSH config generation. |
| Test style | About 20 tests assert on source text via `ast`; these are refactor-hostile and catch no regressions. |
| CI | Single job: `py_compile` + `unittest`. It runs only on `main` pushes and PRs to `main`. No lint, type-checking, security scanning or packaging check. CI is currently red. |
| Packaging | No package. "Install" means `git clone` + run with system Python and `python3-tk`. The self-copy launcher (l. 449) is a workaround for the missing package. |
| Docs | The README is detailed but drifts: the project tree lists `docs/images/` (absent) and only 2 of 8 test files. The CHANGELOG has entries in the wrong order (0.3.5 before 0.3.4; 0.5.1 before 0.5.0), text *above* the `# Changelog` heading, and repeated `### Fixed` headings. No LICENSE. |
| Conventions | Conventional commits are used consistently. **No SDD/ADR conventions exist yet**; this transformation introduces `docs/adr/` and `docs/specs/`. |

---

## 10. Duplicate functionality and dead code

| Item | Location |
|---|---|
| `generate_key()`: unused, superseded by `setup_ssh().generate` | l. 1813–1827 |
| `configure_mysql_access()`: "backward-compatible entry point" with no callers | l. 744–746 |
| Terminal launch logic ×3, with divergent terminal lists | l. 1007, 1308, 1711 |
| Async command + log + progress ×4 | `_apt`, `_database_task_worker`, `_agent_install_worker`, `_run_tool_async` |
| SSH-config block generation ×2 (wizard vs. apply) | l. 1889–1895, l. 2083–2091 |
| `mysql_sql_literal` vs `_sql_string_literal` (different escaping strategies) | l. 319, l. 373 |
| `_launch_gh_login` checks the username twice | l. 990, l. 995 |
| Unreachable `claude-mem` entry in the toolkit commands table | l. 1162 |

---

## 11. Decisions this audit challenges

| Existing decision | Assessment |
|---|---|
| Single-file distribution "to stay lightweight" | It made sense for a script. For a product it blocks testing, packaging and contribution. Lightweight should mean a small *install* and *runtime*, not one file. |
| Tkinter | Zero dependencies and present on most distros, but it cannot meet the brief's UI requirements. See the stack evaluation. |
| Self-installing launcher on every start | Surprising side effect: it re-creates a desktop icon the user removed. Replace it with real packaging (`.deb`/AppImage) and an explicit one-time action for source checkouts. |
| Removing secret keys during export | Correct goal, wrong mechanism. Use explicit placeholders plus **merge on import** that keeps destination secrets. Treat non-JSON formats too. |
| Export copies `.git/` verbatim | Keeping history is right and required. Remote URLs must be scrubbed of embedded credentials. |
| "Workspace" = registered folder | Split into **Workspace Roots** (many) and **Projects** (discovered, with optional per-project overrides). |
| Toolkit as a peer of AI Agents | Fold integrations into an **AI Workspace** organised by agent. Keep a lean **Toolkit** for the tools' own lifecycle and metrics. |

---

## 12. Prioritised remediation

**Immediate (legacy app, before any rewrite, because it remains the shipping product):** M-1, M-2, M-3, M-4, M-5, D-1, U-1, U-2, S-1, S-2, S-3, S-4, X-1, G-2. These ship as small, separate commits with tests, and CI must return to green.

**Foundation (new platform):** process runner with an argv-only policy and timeouts; task engine with progress, cancellation and history; structured errors; versioned config store with migrations; design system; application shell and navigation; adapters per external tool.

**Migration:** per `FEATURE_MIGRATION_MATRIX.md`. The legacy app is retired only after each row is marked *Verified*.
