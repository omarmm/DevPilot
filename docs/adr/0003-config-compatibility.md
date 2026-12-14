# 0003 — Share the legacy config file during the transition

* Status: Accepted · Date: 2026-12-14

## Context
Users must keep a working app during migration. The legacy app rejects any `schema_version` other than 1 or 2 (l.64). It preserves unknown top-level keys, because it `update()`s its defaults with the loaded data and saves the whole dict.

## Decision
The new app reads and writes `~/.config/linux-work-setup/config.json`, keeps `schema_version: 2`, and only **adds** keys (`workspace_roots`, `projects`, `ui`). It keeps `settings.workspace_root` as the primary root, so the legacy app keeps working. Managed markers in `~/.gitconfig` and `~/.ssh/config` stay byte-identical. The backup and `.devpilot.zip` formats stay v1-compatible.

## Consequences
Both apps can run on the same machine. The schema bump and directory rename wait until Phase 5, when the legacy app is retired.
