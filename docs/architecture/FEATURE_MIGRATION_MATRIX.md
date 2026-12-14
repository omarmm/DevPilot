# Feature Inventory & Migration Matrix

Every capability of the legacy app (`linux_work_setup.py`, 0.5.3-preview) and where it goes. The legacy app is retired only when **every** row is `Verified`.

**Status values:** `Legacy` (only in the Tk app) · `Ported` (in the new app, tests pass) · `Verified` (ported, workflow-checked manually or by an integration test, parity confirmed) · `Fixed-legacy` (defect fixed in the Tk app during transition).

Line references point to `linux_work_setup.py` at `356228c`.

## Environment

| Feature | Current implementation | Target | Status | Tests required | Known limitations |
|---|---|---|---|---|---|
| Package groups catalogue | `GROUPS` l.22 | `core::catalog::packages` | Ported | catalogue snapshot | APT only |
| Package status (installed / missing / update) | `installed_state` l.245, 2 procs per pkg, UI thread | `adapters::apt::status_many`: one `dpkg-query` + one `apt-cache policy` | Ported | parser tests on captured output | Depends on the apt cache being fresh |
| Install missing / update selected | `install`/`_apt` l.1409 | `usecases::environment::install` → task, `apt` resource lock | Ported | argv builder test; fake-runner task test | No `apt update` first (unchanged; documented) |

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
| Profile CRUD | l.1780–1812 | `usecases::git::profiles` with validation (email, host, auth enum) | Legacy | validation tests | G-1 alias regeneration |
| Ed25519 key generation (no overwrite) | wizard l.1850 | `adapters::ssh::keygen` | Legacy | refuses overwrite | |
| Copy public key, open provider page | l.1859–1869 | detail actions | Legacy | `ssh_key_settings_url` tests ported | |
| ssh-agent load | l.1870 | `adapters::ssh::agent_add` | Legacy | | Agent started by DevPilot lives for the app session only |
| SSH host aliases (managed block) | l.1885, l.2083 (duplicated) | `domain::ssh_config::render` + `infra::fs::replace_block` | Legacy | render + injection tests | |
| Test SSH connection | l.1898 | `adapters::ssh::test` | Legacy | output classifier test | |
| `includeIf` per workspace | l.2066 | `domain::gitconfig::render` (escaped) | Fixed-legacy (S-3) | injection test | |
| Apply identity to one repo + verify + rollback | l.2012 | `usecases::git::apply_repo_identity` | Legacy | temp-repo integration test | |
| HTTPS via `gh auth login --web` + account verification | l.988 | `adapters::gh` + terminal | Legacy | | Needs a desktop terminal |
| Install `gh` via APT | l.951 | environment task | Legacy | | |
| Per-profile auth status | `github_cli_auth_status` l.421 | `adapters::gh::status` (async, cached) | Legacy | port tests | |

## AI Agents

| Feature | Current | Target | Status | Tests | Limitations |
|---|---|---|---|---|---|
| Catalogue (OpenCode, Claude Code, Codex, Copilot) | `AI_AGENTS` l.37 | `core::catalog::agents` | Legacy | catalogue tests ported | |
| Detect + version (extra PATH dirs) | l.1625 | `adapters::agents::detect` parallel | Legacy | | |
| Install/update via vendor script with confirmation | l.1664 | task; verbatim command in dialog | Legacy | | Unsigned vendor scripts (S-5) |
| Launch in terminal at directory | l.1698 | `adapters::terminal::launch` (single terminal list) | Legacy | argv builder per terminal | |
| MCP servers view | — | read-only list from each agent's config | New (Phase 3) | parser tests | |

## Developer Toolkit

| Feature | Current | Target | Status | Tests | Limitations |
|---|---|---|---|---|---|
| Detect RTK/Serena/ccusage/claude-mem | l.1105 | catalogue + detect | Legacy | | |
| Install/update per tool | l.1153 | task | Legacy | | T-1 claude-mem OpenCode-only |
| RTK `init` per client + backup + verify | l.1182 | AI Agents ▸ integration toggle | Legacy | argv tests | |
| Serena MCP merge into OpenCode + toggle | l.527, l.1203 | `domain::opencode::merge_serena` | Legacy | port merge tests | JSONC not supported |
| Integration detection matrix | l.1083 | per-agent integration status | Legacy | detection tests on temp home | T-2 weak Claude/Serena detection |
| ccusage daily/weekly/session | l.543, l.1269 | `adapters::ccusage` + Usage view | Legacy | port parser tests | Pricing coverage from ccusage |
| RTK gain report | l.1270 | Usage view | Legacy | | Text output only |
| claude-mem installer, worker health, telemetry | l.1301–1364 | Toolkit ▸ claude-mem detail | Legacy | port data-dir/port tests | Interactive installer needs a terminal |

## Backup & Migration

| Feature | Current | Target | Status | Tests | Limitations |
|---|---|---|---|---|---|
| Manual local backup | `Backup.create` l.83 | backup store + history list | Legacy | | No retention (S-6) |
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
