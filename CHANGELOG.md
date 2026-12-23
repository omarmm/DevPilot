# Changelog

All notable DevPilot preview releases are documented here.

## Unreleased

- Local Models can try a vision model on your own screenshot. "Try an image" takes a pasted image (Ctrl+V) or a PNG, JPEG or WebP file, with ready prompts to describe the screen, read its text, write a tutorial step or suggest a zoom area. The image is scaled to at most 1024 pixels, goes only to Ollama on 127.0.0.1 and is not saved.
- Fixed: a model that ran out of memory while loading was reported as "Ollama did not answer in time." DevPilot now tells a real timeout from Ollama stopping, and names memory as the probable cause when free memory was too low. Models that this computer could run, but not with the memory free right now, are marked "Not enough free memory", and testing them asks first.
- Fixed: Stacks said PostgreSQL was installed when only the `psql` client was present, while Databases (correctly) said the server was not installed. Stacks now looks for the server package only. MySQL and Redis were already checked by their server programs.
- Model tests now judge the result on this computer. The measured speed gets a plain rating (Fast, Comfortable, Usable, Slow, Very slow; a rule of thumb, not a quality score), DevPilot compares what was measured with the memory estimate (for example "estimated to fit in GPU memory, but only 60% is loaded there"), and each model remembers its latest chat test so models can be compared on the same machine.
- Local Models can try a model after you download it. "Try it" sends your prompt and shows the answer with tokens per second, load time and how much sits in GPU memory. "Test tools" checks that a tool-calling model really calls a tool, and "Test vision" checks that a vision model reads a small red test image. Everything stays on 127.0.0.1 and nothing is saved.
- README rewritten for the new desktop app: pages, safety principles, requirements, building the `.deb`, development commands and current limitations.
- Local Models can install Ollama. When it is missing, "Install Ollama" shows what the official installer will do on this computer (CUDA with a working NVIDIA driver, a warning when an NVIDIA card has no working driver, the extra ROCm download for AMD, CPU only otherwise) and the exact command. After you confirm, the installer opens in a visible terminal where you enter your administrator password.
- Local Models now has a Performance card and per-model tips. For a model that only partly fits in GPU memory, DevPilot works out from its architecture how much KV cache the context needs and tells you what would put it fully on the GPU (a q8_0 KV cache with Flash Attention, a shorter default context, or a smaller quantization). "Edit settings" writes one DevPilot-owned systemd drop-in (Flash Attention, KV cache type, default context, parallel requests, models kept loaded), restarts Ollama after one administrator prompt, then checks that the service really runs with those values. "Reset to defaults" removes it. Not available when Ollama is not a systemd service.
- Local Models can now move a model between computers: "Export to folder" copies one model (manifest plus files) into `DevPilot-Ollama-Models` on a USB drive or any folder, and "Import from folder" brings ticked models into this computer's Ollama. Every file is checked against its SHA-256 while copying, damaged or incomplete models are refused, installed models are never overwritten, and a system-owned Ollama folder needs one administrator prompt. Use exFAT or ext4 drives; FAT32 cannot hold files over 4 GB.
- New Local Models page (AI group): shows whether Ollama is installed and running, your installed models with size, quantization, context length and capabilities (tools, vision, reasoning, embeddings), and whether this computer can run each one (GPU, partly CPU, CPU only). It suggests models that fit your GPU memory and RAM, with a capability filter. Download and remove run `ollama pull` / `ollama rm` after you confirm the exact command. Fit levels are estimates from model size, and catalogue sizes are approximate.
- Compact, collapsible lists: Databases, Stacks, AI Agents, Toolkit and Environment show one line per item (name, short summary, status). Details and actions appear only for the item you choose, one at a time.

- New Stacks page: DevPilot reads project files (package.json, composer.json, requirements, .env and compose files) to find missing tools such as MongoDB, Redis or PostgreSQL, shows the exact command, and installs only after you confirm. Databases that Ubuntu does not package run in Docker on a free local port. You can add your own components in `~/.config/devpilot/stacks.json` and hide default tools you do not use. See `docs/STACKS.md`.
- Version is now 0.6.0-alpha.14 so each build installs as a distinct package version.

- Import also accepts safety backups (`.tar.gz`) from Create backup now and the classic app, with secrets redacted on the way in. Import is now a reviewed plan: DevPilot compares the bundle with this machine, recommends what to bring over (profiles that reuse your existing SSH host and key, workspaces remapped to differently spelled folders, missing SSH hosts, missing Git sections, optional take-over of manual `includeIf` rules, config files, new projects) and applies only what you tick. Existing files, projects and Git/SSH settings are never overwritten. The Git/SSH config writer no longer shadows SSH hosts you defined yourself.

### DevPilot (Tauri) — Phase 3
- Delete one old safety backup at a time from Backup & Migration, after confirmation. The newest backup and backups with unreadable manifests need an extra acknowledgement. Nothing is deleted automatically.
- Install and update packages, install database servers, control their services and create local database accounts, each after confirmation.
- Create, register and unregister workspaces, assign Git profiles, open a project in an agent and initialize Serena.
- Add, edit and remove Git profiles; generate, load, copy and test SSH keys; sign in with GitHub CLI; write the Git and SSH configuration; apply an identity to one repository with rollback.
- Install agents and tools, set up RTK, Serena (OpenCode) and claude-mem, and run ccusage and RTK usage reports.
- Create safety backups and export or import the v1 workstation bundle. Import restores only files the format defines into the home directory.
- Sync `package-lock.json` with the pinned Tauri versions so `npm ci` works again.


### Added
- Added a **Set up HTTPS authentication** action for HTTPS Git profiles. It launches GitHub CLI's browser/device sign-in, configures Git's credential helper, and verifies the authenticated GitHub username matches the selected profile without collecting passwords or tokens.

### Fixed
- Workstation export always includes the Workspace Root configuration, even when DevPilot has never saved a configuration file.
- Importing a bundle that contains project folders no longer fails at the preview step; the preview lists configuration files and per-project file counts.
- Git identities keep working after migration: per-profile include files are exported, and home-directory paths are rewritten in `~/.gitconfig`, include files and `~/.ssh/config`.
- The import safety backup now covers every configuration file that will be overwritten (OpenCode, Claude Code, Codex and RTK configs were previously overwritten without backup).
- Redis ACL account creation no longer reports failure after succeeding.
- Backup and migration messages no longer show literal `\n` sequences; the UI refreshes the workspace root, workspaces and profiles after import.
- Renaming a Git profile no longer orphans its SSH key; generated SSH aliases no longer collide.
- `.env.example`, `.env.sample`, `.env.template` and `.env.dist` are kept when exporting project folders.
- Export and import run in the background with a progress window instead of freezing the UI.
- Desktop and application-menu launchers now use a stable per-user installed copy instead of the source checkout path, avoiding stale working-directory errors after the repository is moved.
- GitHub CLI installation now runs in the background with a visible indeterminate progress indicator and completion/error feedback.
- Git profile rows now display per-account GitHub CLI authentication status and can be refreshed from the UI.
- Desktop shortcut creation now always creates the XDG Desktop directory when needed, writes a directly executable `DevPilot.desktop` launcher with an explicit working directory, and provides a manual **Create Desktop Shortcut** action with the resulting paths.
- Applying a Git profile now detects the repository from which DevPilot was launched and writes the selected commit author name and email to that repository's local Git configuration.
- Added a project-folder picker for cases where DevPilot was launched outside the target repository.
- Verifies the resulting local Git identity and backs up the target repository's `.git/config` before changing it; restores the saved file if applying or verification fails.

### Security
- Credentials embedded in Git remote URLs (`https://user:token@…`) and `http.extraheader` lines are removed from exported project `.git/config` files; `.git-credentials`, `.netrc`, `.pgpass` and `.npmrc` auth lines are excluded.
- Secret-like values in exported TOML configuration (e.g. `~/.codex/config.toml`) are now redacted.
- Redacted values are replaced with a placeholder instead of being deleted; import keeps the destination machine's existing secrets and never writes the placeholder.
- Git identity and SSH alias rendering validates and quotes all values, preventing configuration injection through profile fields or imported configuration.
- MySQL string literals double single quotes, which is safe whether or not `NO_BACKSLASH_ESCAPES` is enabled.
- Import rejects symbolic-link members and archives that exceed entry-count or size limits.

### Documentation
- Added the product and architecture audit, technology stack evaluation, target architecture, information architecture, feature migration matrix, roadmap and ADRs under `docs/`.

## [0.5.3-preview]

- Clarify that Workspace Root configuration is always backed up; only project folders and their files are optional.

## [0.5.2-preview]

- Make project-folder inclusion in Workstation Migration an explicit opt-in checkbox; default export contains configuration only.

## [0.5.1-preview]

- Include top-level project workspace directories in migration archives, preserving Git metadata and executable permissions.
- Exclude `.env*`, credentials, dependency folders and generated build caches from workspace copies.
- Preview workspace files during import and back up overwritten destination project files.

## [0.5.0-preview]

- Add portable workstation migration export/import in Backup & Recovery.
- Preview selected configuration files before restore and create a destination safety backup.
- Exclude private keys, credential stores, database data, project files, installed packages, and binaries.
- Rewrite source-home paths in JSON configuration when restoring to a different Linux user/home.

## [0.4.2-preview]

- Fix claude-mem Install / Update to launch its interactive installer in a visible terminal.
- Add MATE and XFCE terminal support for interactive installers.

## [0.4.1-preview]

- Request `ccusage@latest` explicitly when running reports through npx, avoiding stale cached package versions.

## [0.4.0-preview]

- Add the Developer Productivity Toolkit for RTK, Serena, ccusage, and claude-mem.
- Add claude-mem detection, OpenCode and Claude Code installer launchers, local worker health checks, and telemetry controls.
- Add unit tests for claude-mem data paths, client detection, and worker port parsing.
- Keep claude-mem memory data user-owned and untouched by DevPilot.

## [0.3.5-preview]

- Add dedicated access configuration buttons for MySQL, MariaDB, PostgreSQL, and Redis.
- Scope SQL accounts to an existing database and Redis ACL users to an explicit key pattern.
- Enable only the access action for the selected, installed, running server.

## [0.3.4-preview]

- Add MySQL account setup for local GUI database clients.
- Use privileged socket authentication without changing root credentials or saving passwords.
- Default to one-database privileges; make local-admin privileges an explicit choice.

## [0.3.0-preview] - 2026-11-20

### Added
- Dedicated **Database Servers** tab for MySQL, MariaDB, PostgreSQL, and Redis.
- APT package installation and upgrade actions for database servers.
- Systemd service status, start, stop, restart, enable-at-boot, and disable-at-boot controls.
- Detection of manually launched database server processes, including PID, port, data directory, and socket when available.
- Default-port and MySQL/MariaDB conflict checks before installation or service start.
- Automated tests for server catalog conflicts and unmanaged process detection.

### Safety
- Unmanaged database processes are displayed read-only; DevPilot does not stop or alter them.
- Package/service actions require explicit confirmation and privileged authorization.
- Existing client tools remain separate from server packages.


## [0.2.0-preview] - 2026-11-20

### Added
- New **AI Agents** tab for OpenCode CLI, Claude Code, OpenAI Codex CLI, and GitHub Copilot CLI.
- Detects installed agent commands and displays their versions.
- Installs or updates agents using vendor-published Linux installer commands after user confirmation.
- Launches an installed agent in a new terminal at a chosen directory or registered workspace.
- Installer output and status feedback in the DevPilot interface.
- Static tests for the supported agent catalog and command mapping.

### Security and behavior
- Installer source URLs and exact commands are visible before confirmation.
- Agent installers run as the current user without `sudo`.
- DevPilot does not collect provider credentials; users authenticate in each agent after launch.
- GitHub Copilot CLI requires an eligible Copilot subscription.

## [0.1.0-preview] - 2026-11-20

### Added
- Initial public project packaging and documentation.
- Guided APT package status, install, and update interface.
- Project workspace creation and registration.
- Multiple Git identity profiles and workspace assignment.
- SSH Ed25519 key generation and per-profile host aliases.
- Git conditional includes for workspace-specific identities.
- Timestamped backups for managed Git and SSH configuration changes.
- Basic GitHub Actions Python syntax check.

### Known limitations
- Per-account HTTPS credential isolation is not implemented.
- Shell prompt integration and workspace move/rename are not implemented.
- Automated behavioral tests are not included yet.
