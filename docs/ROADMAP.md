# Transformation Roadmap

Each phase ships as independently reviewable commits on `feat/platform-transformation` and leaves the repository working: legacy tests green, new tests green, legacy app launchable.

| Phase | Goal | Exit criteria |
|---|---|---|
| **0a — Audit & architecture** | Evidence-based audit, stack decision, target architecture, IA, migration matrix, ADRs | Documents merged |
| **0b — Stabilise legacy** | Fix audit defects M-1…M-5, D-1, U-1, U-2, S-1…S-4, X-1, G-2 in the Tk app | CI green; regression test per defect |
| **1 — Foundation** | Cargo workspace, `devpilot-core` (errors, process runner, fs, config store, backup store, task engine), Tauri shell, design system, navigation, command palette, Activity drawer, light/dark | `cargo test`, `vitest`, `tsc`, `clippy -D warnings` green; app builds and launches |
| **2 — Read-only parity** | Overview + status views for every section (environment, databases, projects, git, agents, toolkit, backups) | Every status in the legacy app is visible in the new app, faster (parallel probes) |
| **2.6 — Integration verification** | Verify the React ↔ Tauri IPC contract, task event lifecycle, real-backend wiring, error propagation, read-only command surface and legacy coexistence | Every exposed command has a typed caller and handler; no Phase 3 mutation is reachable from the Phase 2 UI/IPC; frontend + Rust regression suites green; desktop smoke checks complete |
| **3 — Actions parity** | All mutating workflows as tasks: APT, services, DB access, profiles, SSH wizard, apply identity, agent install/launch, integrations, ccusage/RTK reports, export/import | Matrix rows `Ported`; workflow tests with fake runner + temp home |
| **4 — Polish & release** | Manual workflow verification, accessibility pass, `.deb` + AppImage, updater, docs, screenshots, user migration guide | Matrix rows `Verified`; release candidate tagged |
| **5 — Retire legacy** | Remove the Tk app; move config to `~/.config/devpilot/` with a compatibility link | One release cycle after 4 with no parity regressions reported |
