# Feature Inventory & Migration Matrix

Every capability of the legacy app (`linux_work_setup.py`, 0.5.3-preview) and where it goes. The legacy app is retired only when **every** row is `Verified`.

**Status values:** `Legacy` (not yet ported) · `In Progress` (implementation exists; required verification is pending) · `Ported` (in the new app, automated tests pass) · `Verified` (ported, workflow-checked manually or by an integration test, parity confirmed) · `Fixed-legacy` (defect fixed in the Tk app during transition).

Line references point to `linux_work_setup.py` at `356228c`.

## Environment

| Feature | Current implementation | Target | Status | Tests required | Known limitations |
|---|---|---|---|---|---|
| Package groups catalogue | `GROUPS` l.22 | `core::catalog::packages` | Ported | catalogue snapshot | APT only |
| Package status (installed / missing / update) | `installed_state` l.245, 2 procs per pkg, UI thread | `adapters::apt::status_many`: one `dpkg-query` + one `apt-cache policy` | Ported | parser tests on captured output | Depends on the apt cache being fresh |
| Install missing / update selected | `install`/`_apt` l.1409 | Phase 3 action layer (`usecases::environment::install` → task) | Legacy | Phase 3: argv builder + fake-runner task tests | Intentionally not exposed by the Tauri IPC or UI during Phase 2 read-only discovery |

## Databases

| Feature | Current | Target | Status | Tests | Limitations |
|---|---|---|---|---|---|
| Server catalogue + conflicts | `DATABASE_SERVERS` l.29 | `core::catalog::databases` | Legacy | conflict symmetry (ported) | |
| Package/version/service state | l.255–277 | `adapters::systemd`, `adapters::apt` | Legacy | parser tests | |
| Unmanaged process detection (read-only) | `parse_unmanaged_database_processes` l.279 | `adapters::ps` | Legacy | port all existing ps tests | |
| Install/upgrade with port and conflict checks | l.1558 | `usecases::databases::install` | Legacy | precondition tests | |
| start/stop/restart/enable/disable | l.1594 | `usecases::databases::service_action` (enum) | Legacy | argv test per action | |
| Access accounts MySQL/MariaDB/PostgreSQL/Redis | l.748, builders l.327–418 | `domain::db_access` + use case | Legacy | port builder tests; quote doubling (S-4) | Redis success regex bug D-1 |

## Projects & Workspaces

| Feature | Current | Target | Status | Tests | Limitations |
|---|---|---|---|---|---|
| Workspace root setting | `save_root` l.1731 | `workspace_roots[]` (primary = legacy `settings.workspace_root`) | Legacy | config round-trip | |
| Create / register workspace | l.1747–1762 | Projects: create folder / add existing | Legacy | | |
| Project discovery | — (none) | scan roots for `.git` (depth ≤ 3, skip deps) | New | discovery test on temp tree | |
| Assign Git profile | l.1923 | project/root detail → identity picker | Legacy | | |
| Open project in agent | l.1658 (cross-tab) | project detail → "Open in…" | Legacy | | |
| Initialize Serena in project | l.1252 (cross-tab) | project detail action | Legacy | | |

## Git & SSH

| Feature | Current | Target | Status | Tests | Limitations |
|---|---|---|---|---|---|
| Profile CRUD | l.1780–1812 | `usecases::git::profiles` with validation (email, host, auth enum) | Legacy | validation tests | G-1 alias regeneration; read-only discovery ported in Phase 2.2, CRUD remains Phase 3 |
| Ed25519 key generation (no overwrite) | wizard l.1850 | `adapters::ssh::keygen` | Legacy | refuses overwrite | Not in Phase 2.2 (read-only) |
| Copy public key, open provider page | l.1859–1869 | detail actions | Legacy | `ssh_key_settings_url` tests ported | Public keys are inventoried read-only in Phase 2.2; copy/open actions deferred |
| ssh-agent load | l.1870 | `adapters::ssh::agent_add` | Legacy | | Agent started by DevPilot lives for the app session only |
| SSH host aliases (managed block) | l.1885, l.2083 (duplicated) | `domain::ssh_config::render` + `infra::fs::replace_block` | Legacy | render + injection tests | Writing remains Phase 3; read-only discovery ported (below) |
| Test SSH connection | l.1898 | `adapters::ssh::test` | Ported | output classifier + FakeRunner argv tests | Phase 2.2: `ssh_diagnostics` use case, strict host keys + batch mode, max 16 concrete aliases, lazy command (not in snapshot/overview) |
| `includeIf` per workspace | l.2066 | `domain::gitconfig::render` (escaped) | Ported | injection test + discovery tests (missing/broken/symlink includes) | Phase 2.2 lists and validates existing global includes read-only; writing remains Phase 3 |
| Apply identity to one repo + verify + rollback | l.2012 | `usecases::git::apply_repo_identity` | Legacy | temp-repo integration test | |
| HTTPS via `gh auth login --web` + account verification | l.988 | `adapters::gh` + terminal | Legacy | | Account verification is ported (below); interactive login remains Phase 3 and needs a desktop terminal |
| Install `gh` via APT | l.951 | environment task | Legacy | | |
| Per-profile auth status | `github_cli_auth_status` l.421 | `adapters::gh::status` (async, cached) | Ported | gh parser tests (active/inactive/missing/missing-binary) + use-case tests | SSH profiles report key-pair presence in the snapshot; live connection results come from the separate diagnostics command |
| Profile & SSH read-only discovery (Phase 2.2) | profile files under `git-profiles/`, `~/.gitconfig`, `~/.ssh/config` | `usecases::git::snapshot` extensions + `domain::ssh_config` parser + `adapters::ssh` (`ssh -G`, `ssh-keygen -l`) | Ported | temp-home + FakeRunner tests: valid/invalid/missing/duplicate profiles, broken includes, permission errors, secret redaction | Private key contents are never read; includes confined to `~/.ssh` (max 8 files); `Match` block options are not enumerated; wildcard patterns are not contacted |
| Public SSH key inventory | wizard key display | `usecases::git` ssh_keys via `ssh-keygen -l` | Ported | Ed25519/RSA/invalid/duplicate/missing-private/permission tests | Metadata only (type, fingerprint, comment, permissions); fingerprint is Unknown when `ssh-keygen` is unavailable |

## AI Agents

| Feature | Current | Target | Status | Tests | Limitations |
|---|---|---|---|---|---|
| Catalogue (OpenCode, Claude Code, Codex, Copilot) | `AI_AGENTS` l.37 | `core::catalog::AGENTS` | Ported | catalogue uniqueness test | |
| Detect + version (extra PATH dirs) | l.1625 | `adapters::binaries::detect_many` via Runner | Ported | FakeRunner installed/missing/version test | Version is the first non-empty output line; executable lookup uses PATH plus supported user bin dirs |
| AI Agents inventory page (Phase 2.3) | legacy agent section | `features/Agents.tsx` + `agents_snapshot` | In Progress | browser mock UI + shell navigation tests (pending execution) | Desktop execution still requires local verification |
| Supported global agent config locations (metadata only) | known agent config paths | `usecases::agents::config_files` | In Progress | temp-home missing/readable/symlink/secret-non-disclosure tests (pending execution) | Claude, OpenCode and Codex paths only; Copilot paths and project-local config discovery are not yet catalogued; max 1 MiB; symlinks not followed |
| Known developer-tool integration declarations (read-only) | toolkit integration detection | `adapters::integrations::detect` | In Progress | temp-home detection tests (pending execution) | Known paths/schemas only; config presence is not live connectivity; JSONC and arbitrary MCP server inventories are not claimed |
| Install/update via vendor script with confirmation | l.1664 | task; verbatim command in dialog | Legacy | | Unsigned vendor scripts (S-5); deferred to Phase 3 |
| Launch in terminal at directory | l.1698 | `adapters::terminal::launch` (single terminal list) | Legacy | argv builder per terminal | Deferred to Phase 3 |
| Full MCP server inventory | — | future read-only parser across supported agent config formats | Legacy | parser tests | Not implemented by Phase 2.3; do not infer connected/healthy state |

## Developer Toolkit

| Feature | Current | Target | Status | Tests | Limitations |
|---|---|---|---|---|---|
| Read-only Developer Toolkit inventory (Phase 2.4) | legacy toolkit section | `features/Toolkit.tsx` + `toolkit_snapshot` | Verified | 71 frontend tests pass; desktop page manually checked; 162 core tests pass | No install/update/configuration actions in this phase |
| Detect RTK/Serena/ccusage/claude-mem | l.1105 | catalogue + `adapters::binaries::detect_many` | Verified | desktop discovery verified; binary detection covered by core tests | ccusage can be available via npx without a global binary; claude-mem may be a plugin rather than an executable |
| Install/update per tool | l.1153 | task | Legacy | | T-1 claude-mem OpenCode-only; deferred to Phase 3 |
| RTK `init` per client + backup + verify | l.1182 | AI Agents ▸ integration toggle | Legacy | argv tests | Deferred to Phase 3 |
| Serena MCP merge into OpenCode + toggle | l.527, l.1203 | `domain::opencode::merge_serena` | Legacy | port merge tests | JSONC not supported; deferred to Phase 3 |
| Integration detection matrix | l.1083 | per-agent integration status | Verified | core tests + desktop page manually checked | Supported declarations only; does not prove live connectivity |
| ccusage daily/weekly/session | l.543, l.1269 | `adapters::ccusage` + Usage view | Legacy | port parser tests | Pricing coverage from ccusage; deferred beyond discovery |
| RTK gain report | l.1270 | Usage view | Legacy | | Text output only; deferred beyond discovery |
| claude-mem data directory + worker health discovery | l.1301–1364 | Toolkit ▸ claude-mem detail | Verified | desktop page manually checked; core tests pass | Loopback health probe only; telemetry and installer remain deferred |

## Backup & Migration

| Feature | Current | Target | Status | Tests | Limitations |
|---|---|---|---|---|---|
| Read-only local backup inventory (Phase 2.5) | `Backup.create` manifests + `BACKUP_DIR` | `features/BackupMigration.tsx` + `backups_list` + `app_info.backupDir` | Verified | frontend inventory/empty-state/navigation tests; core tests for missing directory, invalid manifests, symlinks and filesystem errors; desktop verification confirmed by user | Unknown manifest counts are represented as unknown, not zero; unreadable backup root is surfaced as an error |
| Manually delete selected old backup (user-requested) | Existing backup manifests under `BACKUP_DIR` | `usecases::backups::delete` (task) + confirmation in `features/BackupMigration.tsx` | Ported | temp-home tests for path boundaries, symlinks, latest/unverified confirmation, recent unfinished sets, partial failure and task events; frontend dialog tests; automated WebDriver run of the desktop app | No automatic or bulk deletion. The classic app takes no write lock, so a set with no manifest is refused for 5 minutes after it last changed. Manual desktop check pending |
| Manual local backup | `Backup.create` l.83 | backup store + history list | Legacy | | No retention (S-6) |
| Read-only workstation migration scope disclosure | `MIGRATION_FILES`, exclusions and v1 manifest | `features/BackupMigration.tsx` | In Progress | UI scope/exclusion tests; verify copy against legacy format | Static documentation only; no bundle inspection or preview in Phase 2.5 |
| Export bundle: config always, projects optional | l.141 | `usecases::migration::export` (task, progress) | Fixed-legacy (M-1, S-1, S-2, X-1, G-2) | ported + new tests | |
| Workspace Root always included | l.144–152 | same | Fixed-legacy (M-1) | `test_workstation_bundle_skips_projects_by_default` | |
| Git history preserved for selected projects | l.173 | same + remote URL credential scrub | Fixed-legacy (S-1) | | |
| Import preview | l.1953 | 3-step wizard | Fixed-legacy (M-2) | | |
| Safety backup before restore | l.205 | covers **every** target file | Fixed-legacy (M-4) | | |
| Home-path rewriting | l.119 | JSON + gitconfig + ssh config | Fixed-legacy (M-3) | | |
| Secret handling on restore | l.225 | merge keeps destination secrets | Fixed-legacy (M-5) | | |

## Shell / platform

| Feature | Current | Target | Status | Tests | Limitations |
|---|---|---|---|---|---|
| Desktop + menu launcher | l.449, runs every launch | `.deb` package; Settings ▸ "Create desktop shortcut" for source runs | Legacy | | |
