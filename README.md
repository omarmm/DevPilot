# DevPilot

**Your Linux development environment, under control.**

DevPilot is a desktop app for setting up and managing a Linux developer workstation: packages and runtimes, local databases, project stacks, Git identities and SSH keys, AI coding agents, local LLMs, and safe backups and migration to another machine. Every change is shown as the exact command first, runs only after you confirm, and appears in an Activity drawer.

## Screenshots

![Overview, Environment and Databases pages](docs/images/overview.gif)

*Workstation health at a glance, then package groups and database servers. Recorded on Linux Mint.*

![Stacks page and install confirmation dialog](docs/images/stacks.gif)

*What your projects need, and the exact command shown before anything is installed. Recorded on Linux Mint, demo data.*

![Local Models page testing an installed model](docs/images/models.gif)

*Hardware, model capabilities and fit, and a quick test with speed and rating (waiting time shortened). Recorded on Linux Mint.*

![Git & SSH page with two demo profiles](docs/images/git-ssh.gif)

*Separate Git identities and SSH keys for each profile. Recorded on Linux Mint, demo data.*

![Import review plan on the Backup & Migration page](docs/images/migration.gif)

*Review what a workstation bundle would change before importing it. Recorded on Linux Mint, demo data.*

> **Status: alpha (`0.6.0-alpha.14`).** The new desktop app (Tauri, Rust and React) lives on the `feat/platform-transformation` branch. Features marked *Ported* have automated tests; *Verified* means checked by hand on a real desktop (see [the device checklist](docs/PHASE_3_DEVICE_CHECKLIST.md)). The original Python/Tkinter app is still in this repository and keeps working.

## What it does

| Page | What you get |
|---|---|
| **Overview** | Health of the whole workstation at a glance. |
| **Environment** | Languages, runtimes and developer packages by group; install or update through APT. Hide tools you do not use. |
| **Databases** | MySQL, MariaDB, PostgreSQL and Redis: install, service control, port-conflict warnings, unmanaged-process detection, and per-database access accounts (new accounts only; passwords are never stored). Collapsible rows show details only for the item you open. |
| **Stacks** | Reads your project files (`package.json`, `composer.json`, requirements, `.env`, compose files) to find missing tools such as MongoDB, Redis or PostgreSQL. Installs them with APT, or runs databases Ubuntu does not package in Docker on a free local port. The catalogue is editable. See [docs/STACKS.md](docs/STACKS.md). |
| **Projects** | Workspace roots, discovered repositories, a Git profile per workspace. |
| **Git & SSH** | Several commit identities, generated Ed25519 keys with separate host aliases, conditional includes, GitHub sign-in, and safe writing of the managed Git/SSH sections. |
| **AI Agents** | Install, update and launch terminal coding agents and their integrations. |
| **Local Models** | Ollama in one place: install it, see installed models with their capabilities (tools, vision, reasoning, embeddings), and whether this computer can run each one (GPU, partly on CPU, CPU only). Suggestions fit your VRAM and RAM. Download, remove, **try** a model (chat, tool-calling and vision checks with speed), move a model to another computer through a folder or USB drive (checksum-verified), and tune Ollama's GPU memory settings. See [docs/LOCAL_MODELS.md](docs/LOCAL_MODELS.md). |
| **Toolkit** | RTK, Serena, ccusage usage reports and the claude-mem worker (with a Node.js version check before it starts). |
| **Backup & Migration** | Timestamped safety backups, one-at-a-time deletion, and export/import of a workstation bundle. Import is a reviewed plan: DevPilot compares the bundle with this machine, recommends what to bring over, and applies only what you tick. |
| **Settings** | Appearance, desktop integration and diagnostics. |

A command palette and an Activity drawer (running and finished tasks, with cancel) are available from every page.

## Safety principles

- **Confirm first.** Changes show the exact command and wait for you. Privileged steps go through `pkexec`; run DevPilot as your normal user, never with `sudo`.
- **Nothing is overwritten silently.** Managed sections in `~/.gitconfig` and `~/.ssh/config` are clearly marked and everything else is preserved. A backup is made before every configuration write. Import never overwrites existing files, projects or models.
- **Secrets stay out.** SSH private keys are never copied into backups or bundles. Secret-like values in exported configuration are redacted, and database passwords are passed by standard input and never saved.
- **Local only.** DevPilot talks to Ollama on `127.0.0.1` only. Docker databases are bound to `127.0.0.1`.
- **Validated input.** Package, image and model names come from validated catalogues or strict patterns, never from free text spliced into a shell.

## Requirements

- Linux Mint 22.x, Ubuntu 24.04 or a compatible Debian-based distribution (developed and tested with Mint).
- APT and `pkexec` (`policykit-1`) for package actions.
- Git and the OpenSSH client for Git/SSH features; `curl` for agent and Ollama installers.
- A terminal emulator (the system `x-terminal-emulator`, GNOME Terminal, Xfce Terminal, Konsole, Kitty or Alacritty) for actions that must stay visible, such as installers.
- Optional: Docker (Stacks databases), Ollama (Local Models), an NVIDIA driver or AMD ROCm for GPU models.

## Install

There is no published release yet. Build the `.deb` yourself:

```bash
git clone https://github.com/omarmm/DevPilot.git
cd DevPilot
git checkout feat/platform-transformation
cd app
npm install
npx tauri build --bundles deb
sudo dpkg -i ../target/release/bundle/deb/DevPilot_*_amd64.deb
devpilot
```

Building needs Rust, Node.js 20 or newer, and Tauri's Linux packages (see the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)). To run from source without packaging: `cd app && npm install && npx tauri dev`.

## Configuration and data

To stay compatible with the earlier app, settings live in `~/.config/linux-work-setup/config.json` and backups in `~/.local/share/linux-work-setup/backups/`. Your own stack catalogue entries are in `~/.config/devpilot/stacks.json`. The old and new apps can be used side by side.

## The original Python app

`linux_work_setup.py` is the first version (Tkinter). It is kept for now and still runs with `python3 linux_work_setup.py` (needs `python3` and `python3-tk`). It will be retired once the new app is verified on real machines; see the [roadmap](docs/ROADMAP.md).

## Development

```bash
cargo fmt --all -- --check
cargo clippy -p devpilot-core --all-targets -- -D warnings
cargo test -p devpilot-core      # core logic, with a fake command runner and temporary homes
cd app
npm run typecheck && npm test && npm run build
```

```text
DevPilot/
├── crates/devpilot-core/   Rust core: domain rules, use cases, system adapters (no GUI code)
├── app/                    Tauri shell (src-tauri) and React interface (src)
├── docs/                   Roadmap, architecture, decisions (adr), feature docs, device checklist
├── tests/                  Tests for the original Python app
├── linux_work_setup.py     Original Tkinter app
├── CHANGELOG.md
└── CONTRIBUTING.md, SECURITY.md
```

The architecture and the reasons behind the stack are in [docs/architecture](docs/architecture) and [docs/adr](docs/adr). The porting status of every feature is tracked in [FEATURE_MIGRATION_MATRIX.md](docs/architecture/FEATURE_MIGRATION_MATRIX.md).

## Current limitations

- Most new features are *Ported* (automated tests) but not yet *Verified* on a real desktop. Local Models installs, GPU tuning and USB transfers in particular need real-machine checks.
- Local Models estimates what fits from model size and memory; real use also depends on context length and other programs. Only NVIDIA and AMD GPUs are detected, and only Ollama's default port is supported.
- Performance settings need Ollama running as a systemd service.
- HTTPS multi-account credential isolation is not automated.
- Package availability depends on your APT repositories and distribution.
- Actions that run external installers need an interactive desktop session.

## Roadmap

Phases and exit criteria are in [docs/ROADMAP.md](docs/ROADMAP.md). Next: verify every feature on real machines, accessibility pass, `.deb` release with an updater, then retire the Python app.

## Contributing

Bug reports, feature suggestions, and pull requests are welcome. Please read [CONTRIBUTING.md](CONTRIBUTING.md) before contributing. Never commit private keys, access tokens, passwords, personal configuration files, or backup archives.

## Security

Please read [SECURITY.md](SECURITY.md) for responsible vulnerability reporting guidance.

## License

No license has been selected yet. Until a license file is added, all rights are reserved by the copyright holder; reuse, redistribution, and modification are not automatically granted.

---

<p align="center">Made for developers who want a cleaner, safer, more organized Linux workstation.</p>
