# 0004 — Process execution and privilege policy

* Status: Accepted · Date: 2026-12-14

## Context
The legacy app calls `subprocess` directly from 38 sites, with inconsistent timeouts. User-controlled strings are interpolated into config files that Git and SSH execute (audit S-3).

## Decision
1. All external commands go through `infra::process::Runner` with a `CommandSpec` (argv vector, explicit env allow-list, cwd, stdin, timeout, privilege flag). No API accepts a shell string.
2. Shell pipelines exist only as **catalogue constants** (vendor installers). They are displayed verbatim before confirmation and never interpolated with user data.
3. Privilege escalation uses `pkexec` with argv built from enumerated actions. DevPilot refuses to run as root.
4. Config renderers (`gitconfig`, `ssh_config`) validate every value. Control characters and newlines are rejected, and Git values are quoted and escaped per git-config syntax.
5. Probe commands have short timeouts (≤ 10 s) and run in parallel. Long actions are cancellable tasks.
6. Logged argv is redacted.

## Consequences
Testable through `FakeRunner`. There is a single place to audit for injection.
