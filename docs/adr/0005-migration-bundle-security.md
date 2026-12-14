# 0005 — Workstation migration bundle security

* Status: Accepted · Date: 2026-12-14

## Context
The audit found credential leakage (S-1, S-2), destructive imports (M-4, M-5) and broken identity migration (M-3).

## Decision
* **Always** include the Workspace Root configuration. If no config file exists, synthesise one from defaults. Project folders stay **opt-in**.
* Secrets are replaced with the placeholder `"<redacted by DevPilot>"` rather than removed. This applies to JSON *and* TOML (line-based for TOML keys with secret-like names).
* `.git/config` files in exported projects have userinfo stripped from remote URLs (`https://user:token@host` → `https://host`). Git history is otherwise preserved.
* Include `~/.config/linux-work-setup/git-profiles/*.gitconfig`. Rewrite the source home to the destination home in JSON, `.gitconfig`, include files and `.ssh/config`.
* On import: create a safety backup of **every** file that will be overwritten. For JSON, merge so that destination values replace placeholders. Never write a placeholder over a real value.
* `.env.example` / `.env.sample` / `.env.template` are kept. Real `.env*` files stay excluded.
* Imports reject archives above 20 GiB uncompressed or 500,000 entries, and reject absolute paths, `..` and symlink members.

## Consequences
Bundles are safer to move. Restores do not destroy destination credentials. The format stays v1: new members are additive, and old bundles still import.
