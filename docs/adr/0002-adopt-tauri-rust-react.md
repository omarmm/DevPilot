# 0002 — Adopt Tauri 2 + Rust core + React/TypeScript

* Status: Accepted · Date: 2026-12-14 · Details: [TECH_STACK_EVALUATION.md](../architecture/TECH_STACK_EVALUATION.md)

## Context
The Tkinter single-file app cannot meet the UI, theming, async and packaging requirements (audit §6–§9). DevPilot mainly orchestrates privileged system actions behind a rich UI.

## Options
Tkinter (status quo), PySide6, Tauri + Python sidecar, **Tauri + Rust + React**, Electron, Flutter, GTK4, Wails.

## Decision
Build the new app with Tauri 2. All logic lives in a GUI-free Rust crate (`devpilot-core`), and the UI is React + TypeScript. Port the ~1,200 lines of Python domain logic with its tests.

## Consequences
* Best UI freedom, smallest packages, an enforceable webview→backend boundary, and a single-language core with strong types.
* Two languages (Rust, TS). A one-time port. WebKitGTK GPU quirks need a documented workaround.
* Reversal triggers: Python required as the plugin language → PySide6. WebKitGTK unreliable on target hardware → Electron, reusing the React UI.
