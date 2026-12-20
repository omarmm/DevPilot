# Information Architecture

**Status:** Accepted · **Date:** 2026-12-14

## Principles

1. **Start with state, not with tabs.** The first screen answers "is my machine OK, and what needs me?"
2. **Organise by the developer's mental model**: *my machine* → *my projects* → *my identities* → *my AI tools*. The tool that implements a feature does not decide where it lives.
3. **Two levels at most.** Sidebar section, then either a list with a detail pane or in-page segments. No nested tab bars.
4. **Actions live with their object.** Selecting a row reveals *its* actions. No button applies to "whatever is selected in another tab".
5. **One place per concept.** A Git identity is created, assigned, applied and verified in one section.

## Navigation

```
Sidebar                         Content
─────────────────────────────   ────────────────────────────────────────────────
◉ Overview                      health summary, attention list, quick actions
─ MACHINE
  ▣ Environment                 Runtimes & tools (package groups) · status filter
  ⛁ Databases                   servers list → detail (service, access, conflicts)
─ WORK
  ▤ Projects                    workspace roots · discovered projects → detail
  ⎇ Git & SSH                   identities list → detail (SSH key wizard, HTTPS auth,
                                 assignments, apply/verify)
─ AI
  ✦ AI Agents                   agents list → detail (install, launch, integrations:
                                 RTK / Serena / claude-mem / MCP status)
  ⚒ Toolkit                     RTK · Serena · ccusage · claude-mem → lifecycle + usage
─ SYSTEM
  ⟲ Backup & Migration          local backups · export · import (preview → restore)
  ⚙ Settings                    appearance, desktop integration, diagnostics, about
                                 
Global: ⌘K / Ctrl+K command palette · Activity drawer (running + recent tasks) · toasts
```

### Mapping from today's tabs

| Today | Target | Change |
|---|---|---|
| (none) | **Overview** | New: aggregates every section's health with prioritised "needs attention" items, each linking to the fix. |
| Development Setup | **Environment** | Same catalogue, with group cards and inline status chips. One primary action per group ("Install 3 missing"). APT log moves to the Activity drawer. |
| Database Servers | **Databases** | List + detail. One context-aware "Create access account" action replaces four engine-specific buttons. Unmanaged processes appear as read-only cards. |
| Project Workspaces | **Projects** | Split into *Workspace roots* (several) and *Projects* (discovered `.git` dirs under the roots, plus manual entries). The project detail shows Git branch/dirty state, effective identity and "Open in agent". "Initialize Serena" moves here. |
| Git Accounts & SSH | **Git & SSH** | Identity detail with a real stepper (Key → Register → Agent → Alias → Test), auth-status badge, and a single "Apply" with a preview of what will change in `~/.gitconfig` and `~/.ssh/config`. |
| AI Agents + Toolkit ▸ Plugins/Integrations | **AI Agents** | The per-agent detail shows integrations (RTK hook, Serena MCP, claude-mem) with a configure/enable toggle per integration. Removes the separate integration matrix tab. |
| Toolkit ▸ Overview + Metrics | **Toolkit** | Per-tool cards (install/update, health). A "Usage" segment has ccusage period switcher and RTK savings as charts and tables, not a raw text dump. |
| Backup & Recovery | **Backup & Migration** | A history list of local backups. Export becomes a 2-step sheet (scope → summary). Import is a 3-step wizard (choose → preview with per-item actions and warnings → restore with progress). |
| Header "Create Desktop Shortcut" | **Settings ▸ Desktop integration** | One-time action, no longer forced on every launch. |

## Screen anatomy (shared)

```
┌ Page header: title · one-line purpose · [primary action] [⋯ overflow] ┐
│ Optional summary strip (3–4 key numbers with status colour)           │
│ ┌ List (filter/search) ───────────┐ ┌ Detail pane ──────────────────┐ │
│ │ row: icon · name · status chip  │ │ header: name, status, actions │ │
│ │ …                               │ │ sections: facts, integrations │ │
│ └─────────────────────────────────┘ │ inline task progress          │ │
│                                     └───────────────────────────────┘ │
└───────────────────────────────────────────────────────────────────────┘
```

Every screen defines: an **empty state** (what it is, and one action), a **loading state** (skeleton rows, never a blank table), an **error state** (message + hint + retry), and **success feedback** (toast + updated row).

## Status vocabulary (one set, used everywhere)

| Status | Meaning | Colour |
|---|---|---|
| `ok` | Installed / running / configured / verified | green |
| `attention` | Update available, configured but unverified, inactive account | amber |
| `missing` | Not installed / not configured | neutral |
| `error` | Failed check, conflict, broken config | red |
| `unknown` | Check not possible (tool absent, timeout) | muted |
| `busy` | A task is running on this object | accent, animated |
