# Technology Stack Evaluation

**Status:** Accepted, see [ADR-0002](../adr/0002-adopt-tauri-rust-react.md) · **Date:** 2026-12-14

## 1. What DevPilot actually needs

These requirements come from the audit, not from fashion:

| # | Requirement | Evidence / reason |
|---|---|---|
| R1 | Run many external commands (`apt`, `dpkg`, `systemctl`, `pkexec`, `git`, `ssh-*`, `gh`, `npx`, vendor installers) safely, concurrently and cancellably, with streamed output | 38 call sites today; the UI freezes for about 5.5 s at startup |
| R2 | Read and write dotfiles atomically with marker-based merges, and build/read zip archives of up to several GB | Git/SSH/agent configs; workstation migration |
| R3 | Premium, themeable UI (light and dark), dense data views, command palette, keyboard-first | Product brief; Tkinter cannot do this |
| R4 | First-class Linux desktop integration: menu entry, icon, file dialogs, opening terminals and URLs, polkit | Core audience is Linux Mint / Ubuntu |
| R5 | Credible path to Windows | Product brief |
| R6 | Small, quick and quiet: a utility that is opened often and briefly | "Lightweight" is part of the current identity |
| R7 | Distributable as a normal package with updates | No packaging exists today |
| R8 | Maintainable by a very small team; testable domain logic | Solo-maintained repository |
| R9 | Security boundary between untrusted *content* (third-party output, imported bundles) and privileged *actions* | S-1…S-8 in the audit |

## 2. Facts measured on the reference machine

| Fact | Consequence |
|---|---|
| `libxcb-cursor0` is **not installed** on a stock Linux Mint 22.3 desktop | PySide6 ≥ 6.5 refuses to start its X11 (xcb) platform plugin without it. A Qt app needs an extra system dependency, or must bundle it, on the primary target distro. |
| `libwebkit2gtk-4.1-0` **is installed** (system WebKitGTK 4.1) | A Tauri app's only significant runtime dependency is already present on the target. |
| Rust 1.100, Node 22, `cargo`/`npm` available; Tauri 2 crates already in the local cargo cache | No toolchain bootstrap cost for development. |
| Current app: zero third-party Python dependencies, but `python3-tk` is not installed by default on Mint/Ubuntu | Even today, "no dependencies" requires an `apt install`. |

## 3. Options

### A. Python + Tkinter (status quo)
Mature, but stuck at its ceiling. There is no native dark mode or theming engine beyond `ttk` styles, HiDPI is weak, there is no layout system suited to responsive cards, and the single-threaded event loop has no async primitives. **It fails R3** and the bar the brief sets.

### B. Python + Qt (PySide6, Widgets or QML)
- **Strengths:** reuses the Python domain code nearly as is (R8); excellent process (`QProcess`), filesystem and threading APIs (R1, R2); truly native widgets; strong Windows support (R5); QML can deliver a modern look.
- **Weaknesses:** PySide6 wheels are about 150–250 MB installed. A frozen app (PyInstaller/Nuitka) typically ships at 80–150 MB. The `libxcb-cursor0` gap is a real install-time failure on the target distro. Getting a Linear/Raycast-grade look takes either heavy QSS work in Widgets or adopting QML, which is a second paradigm the team would have to learn. Python has no content/privilege boundary (R9).
- **Fit:** good for R1, R2, R4, R5 and R8; middling for R3, R6 and R7.

### C. Tauri 2 + Python sidecar ("Python + Tauri")
A web UI in Tauri, with the existing Python logic running as a sidecar process over JSON-RPC.
- **Strengths:** keeps the Python logic and gains a web UI.
- **Weaknesses:** three languages (TS, Rust shell, Python); a frozen Python sidecar per platform (+25–40 MB); two processes to supervise; and the Rust security layer cannot see inside the sidecar, so the capability model is mostly bypassed. It doubles packaging complexity for a codebase whose domain logic is only about 1,200 lines.
- **Fit:** only attractive as a *temporary* bridge. Not worth it at this code size.

### D. Tauri 2 + Rust core + React/TypeScript (**recommended**)
- **UI (R3):** HTML/CSS gives full design freedom. Theming is CSS variables, and light/dark comes from `prefers-color-scheme` plus a user override. Mature tooling (Vite, Testing Library).
- **System work (R1, R2):** `std::process::Command` takes argv only, with no shell by default. `tokio` provides concurrent probes with timeouts and cancellation. `serde` handles JSON and TOML, the `zip` crate handles archives, and the type system turns the audit's stringly-typed statuses into enums.
- **Linux (R4):** uses system WebKitGTK (already present). Official plugins cover dialogs, opener, shell and the updater. The bundler emits `.deb`, `.rpm` and AppImage.
- **Windows (R5):** WebView2 is preinstalled on Windows 10/11, and the bundler emits MSI/NSIS. Platform-specific adapters (APT→winget, systemd→Services) fit the adapter boundary.
- **Footprint (R6):** installers are typically 5–15 MB. Memory is dominated by the WebKit web process (≈ 80–150 MB typical on Linux), which is comparable to or lower than PySide6 and well below Electron.
- **Security (R9):** the webview can only call explicitly registered commands, and Tauri capabilities scope those per window. Privileged and destructive logic lives in Rust behind typed commands. The frontend never constructs shell commands.
- **Weaknesses:** the domain logic must be **ported to Rust**. That is about 1,200 lines of Python, with its behaviour pinned down by existing tests that carry over as Rust tests. It means two languages (Rust + TS). WebKitGTK has GPU/driver quirks on some systems; the known `WEBKIT_DISABLE_DMABUF_RENDERER` workaround is documented and can be applied automatically.
- **Fit:** best on R3, R5, R6, R7 and R9; good on R1, R2 and R4; R8 is acceptable because the core is a plain Rust crate that can be tested without a GUI.

### E. Electron + React/TypeScript
Bundles Chromium, so rendering is consistent everywhere and the ecosystem is the largest. The cost is about 80–120 MB installers and 150–300 MB RAM for a utility that is opened briefly. Node's `child_process` is adequate, and the security model (context isolation, preload IPC) is workable but opt-in and easy to get wrong. It **fails R6** without offering anything DevPilot needs that Tauri lacks.

### F. Others considered
- **Flutter desktop:** good UI, but weak Linux desktop integration (GTK embedding, file dialogs via plugins) and Dart-only system code. No advantage here.
- **GTK4 + libadwaita (Rust or Python):** the most native-looking option on GNOME, but poor on Windows (R5), and Adwaita's look is GNOME-specific rather than a product identity.
- **Wails (Go + web):** a close cousin of Tauri with a smaller ecosystem and a weaker capability/security model. Tauri wins on maturity of plugins, the updater and the bundler.

## 4. Scored comparison

Scores run from 1 (poor) to 5 (excellent), weighted by importance to DevPilot.

| Criterion | Weight | Tk | PySide6 | Tauri+Py | **Tauri+Rust** | Electron |
|---|---:|---:|---:|---:|---:|---:|
| Desktop UI quality / flexibility | 5 | 1 | 3 | 5 | **5** | 5 |
| Native Linux integration | 4 | 3 | 4 | 4 | **4** | 3 |
| Windows path | 3 | 2 | 5 | 3 | **4** | 5 |
| Performance / startup | 3 | 3 | 4 | 3 | **4** | 2 |
| Memory footprint | 3 | 5 | 3 | 3 | **4** | 1 |
| Process & filesystem control | 5 | 3 | 5 | 4 | **5** | 4 |
| Security boundaries | 4 | 2 | 2 | 3 | **5** | 3 |
| Packaging & updates | 4 | 1 | 3 | 2 | **5** | 4 |
| Developer experience | 3 | 3 | 4 | 2 | **4** | 4 |
| Maintainability / testability | 4 | 2 | 4 | 2 | **4** | 4 |
| Migration cost from today | 3 | 5 | 4 | 4 | **2** | 2 |
| **Weighted total (max 205)** | | 106 | 152 | 134 | **176** | 143 |

The scores are judgements, so the ranking matters more than the exact numbers. Only Tauri+Rust leads clearly. PySide6 is the defensible runner-up, and would win if keeping Python were a hard constraint.

## 5. Recommendation

**Adopt Tauri 2 with a Rust core crate and a React + TypeScript frontend.**

What decides it is not popularity. DevPilot is mostly an **orchestrator of privileged system actions with a rich UI on top**. Rust gives the orchestration layer the strongest safety and typing; the webview gives the UI the quality bar the product wants; and Tauri's command/capability boundary is the security boundary DevPilot currently lacks. The size of the port (≈ 1,200 lines of domain logic) is small enough to do once, carefully, with tests, and the existing Python tests define the expected behaviour.

**Conditions that would reverse this decision:** (1) a hard requirement to keep Python as the extension language for third-party plugins; (2) WebKitGTK proving unreliable on a significant share of target GPUs even with the DMABUF workaround. Under (1), choose PySide6 + QML. Under (2), Electron is the fallback, because the React UI carries over unchanged.

## 6. Incremental migration

1. **Keep the Tkinter app shipping.** Fix its critical defects first (audit §12).
2. **Shared on-disk contracts.** The new app reads and writes the *same* `~/.config/linux-work-setup/config.json` (schema v2, extended additively to v3), the same managed markers and the same `.devpilot.zip` format v1. Both apps can be used on one machine during the transition.
3. **Port by vertical slice.** For each feature: Rust adapter + use case + tests (ported from Python), then a UI screen, then a parity check against the matrix row.
4. **Retire the legacy app** only when every row in `FEATURE_MIGRATION_MATRIX.md` is *Verified*. Until then, the new app can offer "Open legacy view" for any unmigrated feature.
