// In-memory backend used outside Tauri (browser development, unit tests,
// documentation screenshots). It never touches the real system.
import { TASK_EVENT, type Backend } from "./ipc";
import type {
  AgentsSnapshot,
  BackupEntry,
  DatabaseSnapshot,
  EnvironmentSnapshot,
  GitSnapshot,
  Health,
  OverviewSnapshot,
  ProjectsSnapshot,
  SshDiagnosticsSnapshot,
  TaskUpdate,
  ToolkitSnapshot,
} from "./types";

const HOME = "/home/dev";

const pkg = (name: string, installed: string | null, candidate: string | null) => ({
  name,
  installed,
  candidate,
  health: installed ? (candidate && candidate !== installed ? "attention" : "ok") : candidate ? "missing" : "unknown",
  label: installed ? (candidate && candidate !== installed ? "Update available" : "Installed") : candidate ? "Not installed" : "Unavailable in APT sources",
}) as const;

export const sampleEnvironment: EnvironmentSnapshot = {
  aptAvailable: true,
  counts: { installed: 24, updates: 2, missing: 6, unavailable: 0 },
  groups: [
    { id: "essentials", name: "Essentials", description: "Version control, downloads, compilers and archive tools.", health: "attention", packages: [pkg("git", "1:2.43.0-1", "1:2.43.0-2"), pkg("curl", "8.5.0-2", "8.5.0-2"), pkg("wget", "1.21.4", "1.21.4"), pkg("build-essential", "12.10", "12.10"), pkg("ca-certificates", "20240203", "20240203"), pkg("gnupg", "2.4.4", "2.4.4"), pkg("unzip", "6.0-28", "6.0-28")] },
    { id: "php", name: "PHP / Laravel", description: "PHP runtime, common extensions and Composer.", health: "missing", packages: [pkg("php", null, "2:8.3"), pkg("php-cli", null, "2:8.3"), pkg("php-common", null, "2:93"), pkg("php-mysql", null, "2:8.3"), pkg("php-xml", null, "2:8.3"), pkg("php-curl", "2:8.3", "2:8.3"), pkg("php-mbstring", "2:8.3", "2:8.3"), pkg("php-zip", "2:8.3", "2:8.3"), pkg("composer", null, "2.7.1")] },
    { id: "python", name: "Python / FastAPI / AI", description: "Python 3 with pip, venv, headers and pipx.", health: "ok", packages: [pkg("python3", "3.12.3", "3.12.3"), pkg("python3-pip", "24.0", "24.0"), pkg("python3-venv", "3.12.3", "3.12.3"), pkg("python3-dev", "3.12.3", "3.12.3"), pkg("pipx", "1.4.3", "1.4.3")] },
    { id: "node", name: "Node.js", description: "Distribution Node.js and npm.", health: "ok", packages: [pkg("nodejs", "18.19.1", "18.19.1"), pkg("npm", "9.2.0", "9.2.0")] },
    { id: "db-clients", name: "Database clients", description: "Command-line clients for MySQL, SQLite and PostgreSQL.", health: "ok", packages: [pkg("mysql-client", "8.0.40", "8.0.40"), pkg("sqlite3", "3.45.1", "3.45.1"), pkg("postgresql-client", "16+257", "16+257")] },
    { id: "docker", name: "Docker", description: "Docker Engine and the Compose v2 plugin.", health: "attention", packages: [pkg("docker.io", "24.0.7", "26.1.3"), pkg("docker-compose-v2", "2.24.6", "2.24.6")] },
    { id: "utilities", name: "Utilities", description: "Process viewer, tree, jq and the OpenSSH client.", health: "ok", packages: [pkg("htop", "3.3.0", "3.3.0"), pkg("tree", "2.1.1", "2.1.1"), pkg("jq", "1.7.1", "1.7.1"), pkg("openssh-client", "1:9.6p1", "1:9.6p1")] },
  ],
};

const databases: DatabaseSnapshot = {
  systemdAvailable: true,
  servers: [
    { id: "mysql", name: "MySQL Server", engine: "mysql", package: "mysql-server", service: "mysql", port: 3306, conflicts: ["mariadb"], clients: ["mysql"], installedVersion: "8.0.40-0ubuntu0.24.04.1", candidateVersion: "8.0.40-0ubuntu0.24.04.1", unitLoaded: true, active: "active", enabled: "enabled", health: "ok", label: "Running", blockers: [], canConfigureAccess: true },
    { id: "mariadb", name: "MariaDB Server", engine: "mariadb", package: "mariadb-server", service: "mariadb", port: 3306, conflicts: ["mysql"], clients: ["mariadb", "mysql"], installedVersion: null, candidateVersion: "1:10.11.8", unitLoaded: false, active: "not installed", enabled: "—", health: "missing", label: "Not installed", blockers: ["MySQL Server is installed and uses the same default port."], canConfigureAccess: false },
    { id: "postgresql", name: "PostgreSQL Server", engine: "postgresql", package: "postgresql", service: "postgresql", port: 5432, conflicts: [], clients: ["psql"], installedVersion: "16+257", candidateVersion: "16+257", unitLoaded: true, active: "inactive", enabled: "disabled", health: "attention", label: "Stopped", blockers: [], canConfigureAccess: false },
    { id: "redis", name: "Redis Server", engine: "redis", package: "redis-server", service: "redis-server", port: 6379, conflicts: [], clients: ["redis-cli"], installedVersion: null, candidateVersion: "5:7.0.15", unitLoaded: false, active: "not installed", enabled: "—", health: "missing", label: "Not installed", blockers: [], canConfigureAccess: false },
  ],
  unmanaged: [{ pid: 48211, name: "Redis server", binary: "/opt/redis/bin/redis-server", port: 6380, datadir: null, socket: null }],
};

const projects: ProjectsSnapshot = {
  roots: [{ path: `${HOME}/Projects`, primary: true, exists: true, gitProfileId: null }],
  projects: [
    { name: "api-gateway", path: `${HOME}/Projects/work/api-gateway`, root: `${HOME}/Projects`, isGit: true, workspaceId: null, gitProfileId: "p-work", hasSerena: true },
    { name: "billing-service", path: `${HOME}/Projects/work/billing-service`, root: `${HOME}/Projects`, isGit: true, workspaceId: null, gitProfileId: "p-work", hasSerena: false },
    { name: "dotfiles", path: `${HOME}/Projects/personal/dotfiles`, root: `${HOME}/Projects`, isGit: true, workspaceId: null, gitProfileId: "p-personal", hasSerena: false },
    { name: "Personal", path: `${HOME}/Projects/personal`, root: `${HOME}/Projects`, isGit: false, workspaceId: "w-personal", gitProfileId: "p-personal", hasSerena: false },
    { name: "web-dashboard", path: `${HOME}/Projects/personal/web-dashboard`, root: `${HOME}/Projects`, isGit: true, workspaceId: null, gitProfileId: "p-personal", hasSerena: true },
    { name: "Work", path: `${HOME}/Projects/work`, root: `${HOME}/Projects`, isGit: false, workspaceId: "w-work", gitProfileId: "p-work", hasSerena: false },
  ],
};

const git: GitSnapshot = {
  gitAvailable: true,
  ghAvailable: true,
  sshAvailable: true,
  sshKeygenAvailable: true,
  managedGitconfig: true,
  managedSshConfig: true,
  globalUserName: "Dev Example",
  globalUserEmail: "dev@example.com",
  invalidProfileEntries: 1,
  globalIncludes: [
    { condition: `gitdir:${HOME}/Projects/work/**`, includePath: `${HOME}/.config/linux-work-setup/git-profiles/p-work.gitconfig`, profileId: "p-work", exists: true, readable: true, userName: "Dev Example", userEmail: "dev@company.example", health: "ok", label: "Include readable" },
  ],
  profiles: [
    { id: "p-personal", name: "Personal", gitName: "Dev Example", email: "dev@example.com", host: "github.com", username: "dev-example", auth: "ssh", hostAlias: "github-personal", keyPath: `${HOME}/.ssh/id_ed25519_github-personal`, keyPathExpanded: `${HOME}/.ssh/id_ed25519_github-personal`, privateKeyPresent: true, publicKey: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExampleKeyOnlyForScreenshots dev@example.com", authStatus: { health: "ok", label: "SSH key ready", detail: "Key pair present. Use Test connection to verify registration." }, assignedWorkspaces: [`${HOME}/Projects/personal`], validationErrors: [], configFile: `${HOME}/.config/linux-work-setup/git-profiles/p-personal.gitconfig`, configFileExists: true, configFileReadable: true, fileUserName: "Dev Example", fileUserEmail: "dev@example.com", isDuplicateIdentity: false, health: "ok", label: "SSH key ready" },
    { id: "p-work", name: "Work", gitName: "Dev Example", email: "dev@company.example", host: "github.com", username: "dev-company", auth: "https", hostAlias: "", keyPath: "", keyPathExpanded: null, privateKeyPresent: false, publicKey: null, authStatus: { health: "attention", label: "Signed in, inactive", detail: "dev-company is saved in GitHub CLI but another account is active." }, assignedWorkspaces: [`${HOME}/Projects/work`], validationErrors: [], configFile: `${HOME}/.config/linux-work-setup/git-profiles/p-work.gitconfig`, configFileExists: true, configFileReadable: true, fileUserName: "Dev Example", fileUserEmail: "dev@company.example", isDuplicateIdentity: false, health: "attention", label: "Signed in, inactive" },
    { id: "p-broken", name: "Broken", gitName: "Dev Example", email: "not-an-email", host: "github.com", username: "dev-broken", auth: "https", hostAlias: "", keyPath: "", keyPathExpanded: null, privateKeyPresent: false, publicKey: null, authStatus: { health: "missing", label: "Not signed in", detail: "No GitHub CLI login for dev-broken on github.com." }, assignedWorkspaces: [], validationErrors: ["Commit email must look like name@example.com."], configFile: `${HOME}/.config/linux-work-setup/git-profiles/p-broken.gitconfig`, configFileExists: false, configFileReadable: false, fileUserName: null, fileUserEmail: null, isDuplicateIdentity: false, health: "error", label: "Invalid profile" },
  ],
  sshConfig: {
    present: true,
    readable: true,
    health: "attention",
    label: "Configuration warnings",
    detail: "1 warning(s); first: ~/.ssh/config:12: unsupported option `Compression` ignored",
    warnings: ["~/.ssh/config:12: unsupported option `Compression` ignored"],
    omittedWarnings: 0,
    globalOptions: [],
    limitations: [
      "Values are read from the configuration files as written; DevPilot does not run OpenSSH to resolve the effective configuration.",
      "Options from other matching Host blocks (including wildcards such as `Host *`), global options and system-wide defaults may change the values that actually apply.",
      "Match blocks, and files they include, are not evaluated.",
      "Negated patterns (`!host`) are not listed as hosts and are not evaluated.",
    ],
    aliases: [
      { alias: "github-personal", hostName: "github.com", user: "git", port: 22, identityFiles: [{ path: `${HOME}/.ssh/id_ed25519_github-personal`, exists: true, isSymlink: false, permissions: 384 }], proxyJump: null, source: "~/.ssh/config", isPattern: false, valuesSource: "parsed", hasProxyCommand: false, hasNegatedPatterns: false, includeCondition: null, health: "ok", label: "Parsed", detail: "Values as written in this Host block. OpenSSH's effective configuration was not resolved; global options, wildcard blocks and Match blocks may change what applies." },
      { alias: "gitlab-work", hostName: "gitlab.com", user: "git", port: 2222, identityFiles: [{ path: `${HOME}/.ssh/id_ed25519_missing`, exists: false, isSymlink: false, permissions: null }], proxyJump: null, source: "~/.ssh/config", isPattern: false, valuesSource: "parsed", hasProxyCommand: false, hasNegatedPatterns: false, includeCondition: null, health: "attention", label: "Identity file missing", detail: `Referenced identity file ${HOME}/.ssh/id_ed25519_missing was not found.` },
      { alias: "*.example.com", hostName: null, user: "wildcarduser", port: null, identityFiles: [], proxyJump: null, source: "~/.ssh/config", isPattern: true, valuesSource: "parsed", hasProxyCommand: false, hasNegatedPatterns: false, includeCondition: null, health: "unknown", label: "Wildcard pattern", detail: "Pattern entry, not a concrete host; its options apply to every matching host." },
    ],
  },
  sshKeys: [
    { filename: "id_ed25519_github-personal.pub", keyType: "ssh-ed25519", fingerprint: "SHA256:mockEd25519FingerprintExample", comment: "dev@example.com", permissions: 420, referencedBySshConfig: true, privateKeyPresent: true, health: "ok", label: "Public key valid", detail: "Public key parsed successfully." },
    { filename: "id_rsa_old.pub", keyType: "ssh-rsa", fingerprint: "SHA256:mockRsaFingerprintExample", comment: "old@example.com", permissions: 420, referencedBySshConfig: false, privateKeyPresent: false, health: "attention", label: "Private key missing", detail: "No matching private key file exists next to this public key." },
  ],
};

const sshDiagnostics: SshDiagnosticsSnapshot = {
  sshAvailable: true,
  attempted: 2,
  eligible: 2,
  limit: 16,
  diagnostics: [
    { alias: "github-personal", hostName: "github.com", status: { health: "ok", label: "Connection verified", detail: "SSH authentication succeeded." } },
    { alias: "gitlab-work", hostName: "gitlab.com", status: { health: "error", label: "Host key unknown", detail: "The host key is not trusted yet." } },
  ],
};

const integrations = (agent: string, rtk: boolean, serena: boolean, mem: boolean) => [
  { agent, tool: "rtk", health: rtk ? "ok" : "missing", label: rtk ? "Configured" : "Not configured", detail: rtk ? "RTK hook configured" : "No RTK hook", path: `${HOME}/.config/${agent}` },
  { agent, tool: "serena", health: serena ? "ok" : "missing", label: serena ? "Configured" : "Not configured", detail: serena ? "Serena MCP server declared" : "No Serena MCP entry", path: `${HOME}/.config/${agent}` },
  { agent, tool: "claude-mem", health: mem ? "ok" : "missing", label: mem ? "Configured" : "Not configured", detail: mem ? "Plugin detected" : "No plugin", path: `${HOME}/.config/${agent}` },
] as AgentsSnapshot["agents"][number]["integrations"];

const agents: AgentsSnapshot = {
  curlAvailable: true,
  agents: [
    { id: "claude", name: "Claude Code", vendor: "Anthropic", command: "claude", installCommand: "curl -fsSL https://claude.ai/install.sh | bash", docs: "https://code.claude.com/docs/en/getting-started", note: null, binary: { command: "claude", path: `${HOME}/.local/bin/claude`, version: "2.1.0 (Claude Code)" }, health: "ok", label: "Installed", configFiles: [
      { path: `${HOME}/.claude/settings.json`, format: "JSON", exists: true, readable: true, symlink: false, sizeBytes: 820, label: "Readable", detail: "File metadata is readable; configuration contents are not exposed." },
      { path: `${HOME}/.claude.json`, format: "JSON", exists: true, readable: true, symlink: false, sizeBytes: 2400, label: "Readable", detail: "File metadata is readable; configuration contents are not exposed." },
    ], integrations: integrations("claude", true, true, true) },
    { id: "opencode", name: "OpenCode", vendor: "SST", command: "opencode", installCommand: "curl -fsSL https://opencode.ai/v2/install | bash", docs: "https://opencode.ai/docs/", note: null, binary: { command: "opencode", path: `${HOME}/.opencode/bin/opencode`, version: "opencode v2.4.2" }, health: "ok", label: "Installed", configFiles: [
      { path: `${HOME}/.config/opencode/opencode.json`, format: "JSON / JSONC", exists: true, readable: true, symlink: false, sizeBytes: 610, label: "Readable", detail: "File metadata is readable; configuration contents are not exposed." },
    ], integrations: integrations("opencode", false, true, false) },
    { id: "codex", name: "Codex CLI", vendor: "OpenAI", command: "codex", installCommand: "curl -fsSL https://chatgpt.com/codex/install.sh | sh", docs: "https://learn.chatgpt.com/docs/cli", note: null, binary: { command: "codex", path: null, version: null }, health: "missing", label: "Not installed", configFiles: [
      { path: `${HOME}/.codex/config.toml`, format: "TOML", exists: false, readable: false, symlink: false, sizeBytes: null, label: "Missing", detail: "No file exists at this supported global configuration location." },
      { path: `${HOME}/.codex/hooks.json`, format: "JSON", exists: false, readable: false, symlink: false, sizeBytes: null, label: "Missing", detail: "No file exists at this supported global configuration location." },
    ], integrations: integrations("codex", false, false, false).slice(0, 2) },
    { id: "copilot", name: "GitHub Copilot CLI", vendor: "GitHub", command: "copilot", installCommand: "curl -fsSL https://gh.io/copilot-install | bash", docs: "https://docs.github.com/en/copilot", note: "Requires an eligible Copilot subscription.", binary: { command: "copilot", path: null, version: null }, health: "missing", label: "Not installed", configFiles: [], integrations: [] },
  ],
};

const toolkit: ToolkitSnapshot = {
  npxAvailable: true,
  claudeMem: { dataDir: `${HOME}/.claude-mem`, dataPresent: true, workerPort: 37700, workerVersion: "17.4.0" },
  tools: [
    { id: "rtk", name: "RTK", purpose: "Compresses command output for coding agents and reports token savings.", command: "rtk", install: { kind: "vendorScript", command: "curl -fsSL https://raw.githubusercontent.com/rtk-ai/rtk/refs/heads/master/install.sh | sh", requires: "curl" }, docs: "https://github.com/rtk-ai/rtk", binary: { command: "rtk", path: `${HOME}/.local/bin/rtk`, version: "rtk 0.31.0" }, health: "ok", label: "Installed", configuredIn: ["claude"], installerAvailable: true },
    { id: "serena", name: "Serena", purpose: "Semantic code navigation and project context over MCP.", command: "serena", install: { kind: "argv", install: ["uv", "tool", "install", "-p", "3.13", "serena-agent"], upgrade: ["uv", "tool", "upgrade", "serena-agent"], requires: "uv" }, docs: "https://github.com/oraios/serena", binary: { command: "serena", path: `${HOME}/.local/bin/serena`, version: "serena 0.1.4" }, health: "ok", label: "Installed", configuredIn: ["claude", "opencode"], installerAvailable: true },
    { id: "ccusage", name: "ccusage", purpose: "Local token and cost analytics for coding agents.", command: "ccusage", install: { kind: "argv", install: ["npm", "install", "-g", "ccusage"], upgrade: ["npm", "update", "-g", "ccusage"], requires: "npm" }, docs: "https://github.com/ryoppippi/ccusage", binary: { command: "ccusage", path: null, version: null }, health: "ok", label: "Runs on demand via npx", configuredIn: [], installerAvailable: true },
    { id: "claude-mem", name: "claude-mem", purpose: "Persistent cross-session memory for coding agents (local by default).", command: "claude-mem", install: { kind: "interactive", argv: ["npx", "--yes", "claude-mem", "install"], requires: "npx" }, docs: "https://github.com/thedotmack/claude-mem", binary: { command: "claude-mem", path: null, version: null }, health: "ok", label: "Installed (plugin)", configuredIn: ["claude"], installerAvailable: true },
  ],
};

const backups: BackupEntry[] = [
  { id: "20261214-091522-118204", path: `${HOME}/.local/share/linux-work-setup/backups/20261214-091522-118204`, files: 4, manifestStatus: "valid", items: [".gitconfig", ".ssh/config", ".bashrc", ".config/linux-work-setup/config.json"] },
  { id: "20261209-174003-552901", path: `${HOME}/.local/share/linux-work-setup/backups/20261209-174003-552901`, files: 3, manifestStatus: "valid", items: [".gitconfig", ".ssh/config", ".config/linux-work-setup/config.json"] },
];

// The Overview's Git tile and attention items are derived from the Git mock
// with the same rules as usecases::overview, so the two never disagree.
const healthRank: Record<Health, number> = { ok: 0, missing: 1, unknown: 2, attention: 3, error: 4 };
const worstHealth = (levels: Health[]): Health => levels.reduce<Health>((a, b) => (healthRank[b] > healthRank[a] ? b : a), "ok");
function gitSection(): OverviewSnapshot["sections"][number] {
  const ready = git.profiles.filter((p) => p.authStatus.health === "ok").length;
  const n = git.profiles.length;
  return {
    section: "git",
    health: n === 0 ? "missing" : worstHealth(git.profiles.map((p) => p.authStatus.health)),
    headline: `${n} ${n === 1 ? "identity" : "identities"}`,
    detail: `${ready} ready to authenticate`,
  };
}
function gitAttention(): OverviewSnapshot["attention"] {
  return git.profiles
    .filter((p) => p.authStatus.health !== "ok")
    .map((p) => ({
      section: "git" as const,
      health: healthRank[p.authStatus.health] > healthRank.attention ? p.authStatus.health : ("attention" as Health),
      title: `${p.name}: ${p.authStatus.label}`,
      detail: p.authStatus.detail,
    }));
}

const overview: OverviewSnapshot = {
  host: { os: "Linux Mint 22.3", kernel: "6.8.0-49-generic", hostname: "workstation" },
  sections: [
    { section: "environment", health: "attention", headline: "24 installed", detail: "2 updates · 6 missing" },
    { section: "databases", health: "attention", headline: "1 of 2 running", detail: "1 unmanaged process" },
    { section: "projects", health: "ok", headline: "6 projects", detail: "4 Git repositories · 1 root" },
    gitSection(),
    { section: "agents", health: "ok", headline: "2 of 4 installed", detail: "5 integrations" },
    { section: "toolkit", health: "ok", headline: "4 of 4 ready", detail: "claude-mem worker healthy on port 37700" },
  ],
  attention: [
    { section: "environment", health: "attention", title: "2 package updates available", detail: "Review and update from Environment." },
    ...gitAttention(),
    { section: "databases", health: "attention", title: "PostgreSQL Server is stopped", detail: "Start it from Databases when you need it." },
  ],
};

const delay = (ms: number) => new Promise((r) => setTimeout(r, ms));

export function createMockBackend(options: { latency?: number } = {}): Backend {
  const latency = options.latency ?? 250;
  const listeners = new Map<string, Set<(p: unknown) => void>>();
  let storedBackups = backups;
  let nextTaskId = 1;

  const emit = (update: TaskUpdate) => listeners.get(TASK_EVENT)?.forEach((handler) => handler(structuredClone(update)));

  /** A task that reports running, applies `done`, then reports success. */
  const startTask = (title: string, kind: string, done?: () => void, result: unknown = null) => {
    const task = { id: nextTaskId++, title, kind, resource: kind, status: "running" as const, progress: null, message: title, startedMs: Date.now(), finishedMs: null, error: null, result: null };
    emit({ task, lines: [] });
    setTimeout(() => {
      done?.();
      emit({ task: { ...task, status: "succeeded", progress: 1, finishedMs: Date.now(), result }, lines: [] });
    }, latency);
    return task.id;
  };

  /** Mirrors usecases::backups::delete, including its running → succeeded events. */
  const deleteBackup = ({ id, confirmLatest, acknowledgeUnverified }: Record<string, unknown>) => {
    const index = storedBackups.findIndex((b) => b.id === id);
    const reject = (code: string, message: string) => {
      throw { code, message, hint: null, detail: null };
    };
    if (index === -1) reject("notFound", "That backup is no longer in the inventory.");
    if (index === 0 && !confirmLatest) reject("invalid", "This is the newest recovery point and needs an extra confirmation.");
    if (storedBackups[index]!.manifestStatus !== "valid" && !acknowledgeUnverified) reject("invalid", "The contents of this backup cannot be verified and need an extra acknowledgement.");
    return startTask(`Delete backup ${String(id)}`, "backup", () => {
      storedBackups = storedBackups.filter((b) => b.id !== id);
    });
  };

  const handlers: Record<string, (args: Record<string, unknown>) => unknown> = {
    app_info: () => ({ version: "0.6.0-alpha.13", home: HOME, configFile: `${HOME}/.config/linux-work-setup/config.json`, backupDir: `${HOME}/.local/share/linux-work-setup/backups`, legacyAppPresent: true }),
    ui_prefs_get: () => ({}),
    ui_prefs_set: () => null,
    overview_snapshot: () => overview,
    environment_snapshot: () => sampleEnvironment,
    databases_snapshot: () => databases,
    projects_snapshot: () => projects,
    project_details: () => ({ branch: "main", upstream: "origin/main", ahead: 1, behind: 0, changed: 3, untracked: 1, userName: "Dev Example", userEmail: "dev@company.example" }),
    git_snapshot: () => git,
    ssh_diagnostics: () => sshDiagnostics,
    agents_snapshot: () => agents,
    toolkit_snapshot: () => toolkit,
    backups_list: () => storedBackups,
    backups_delete: deleteBackup,
    environment_install: () => startTask("Install packages", "apt"),
    database_install: () => startTask("Install server", "database"),
    database_service: () => startTask("Service action", "database"),
    database_create_access: () => startTask("Create account", "database"),
    workspace_set_root: () => null,
    workspace_create: () => null,
    workspace_register: () => null,
    workspace_unregister: () => null,
    workspace_assign: () => null,
    project_launch_agent: () => null,
    project_serena_init: () => startTask("Initialize Serena", "toolkit"),
    profile_save: () => "p-new",
    profile_remove: () => null,
    profile_action: () => null,
    gh_install: () => startTask("Install GitHub CLI", "git"),
    git_apply_config: () => `${HOME}/.local/share/linux-work-setup/backups/mock`,
    repo_apply_identity: (args) => String(args?.path),
    agent_install: () => startTask("Install agent", "agent"),
    tool_install: () => startTask("Install tool", "toolkit"),
    claude_mem_run: () => null,
    rtk_configure: () => startTask("Configure RTK", "toolkit"),
    serena_opencode: () => null,
    usage_report: (args) => ({ command: `ccusage ${String(args?.kind)} --json`, output: "{}", summary: { rows: 1, tokens: { totalTokens: 1200 }, costUsd: null, unpricedModels: [] } }),
    backups_create: () => `${HOME}/.local/share/linux-work-setup/backups/mock`,
    migration_export: () => startTask("Export workstation bundle", "migration"),
    migration_inspect: () => ({ sourceHome: "/home/old", createdAt: "2026-12-01T10:00:00", config: [".gitconfig", ".ssh/config"], projects: [{ name: "api", files: 12 }], workspaceRoot: `${HOME}/Projects`, ignored: [] }),
    models_snapshot: () => ({
      state: "ready",
      version: "0.9.0",
      installNotes: [],
      installCommand: "curl -fsSL https://ollama.com/install.sh -o /tmp/devpilot-ollama-install.sh && sh /tmp/devpilot-ollama-install.sh",
      tuning: { service: true, managed: false, effective: { flashAttention: false, kvCache: "f16", context: null, parallel: null, maxLoaded: null } },
      hardware: { gpus: [{ name: "NVIDIA GeForce RTX 4060", vendor: "NVIDIA", vramTotalMb: 8188, vramFreeMb: 7000 }], ramTotalMb: 31900, ramAvailableMb: 24000, swapFreeMb: 2000, cpuThreads: 16, diskFreeMb: 220000 },
      models: [
        { name: "qwen3:8b", sizeMb: 5320, family: "qwen3", parameterSize: "8.2B", quantization: "Q4_K_M", contextLength: 40960, capabilities: ["completion", "tools", "thinking"], capabilitiesKnown: true, modifiedAt: "2026-12-01T10:00:00Z", loadedGpuPercent: 100, loaded: true, advice: [], lastTest: { tokensPerSecond: 31.2, ratingLevel: "comfortable", ratingLabel: "Comfortable", atUnix: 1766400000 }, fit: { level: "gpu", label: "Fits in GPU", detail: "Needs about 6.5 GB of the 8.0 GB of VRAM.", needsMb: 6630 } },
        { name: "qwen2.5-coder:14b", sizeMb: 9000, family: "qwen2", parameterSize: "14.8B", quantization: "Q4_K_M", contextLength: 32768, capabilities: ["completion", "tools", "insert"], capabilitiesKnown: true, modifiedAt: "2026-11-20T10:00:00Z", loadedGpuPercent: null, loaded: false, lastTest: null, advice: ["Turn on Flash Attention with a q8_0 KV cache: it halves the cache and would fit the model entirely in GPU memory at 4096 tokens."], fit: { level: "partial", label: "Partly on CPU", detail: "Needs about 10.7 GB; 8.0 GB of VRAM plus system memory. It runs, but slower.", needsMb: 10860 } },
      ],
      suggestions: [
        { name: "qwen2.5-coder:7b", sizeMb: 4700, useCase: "Coding", caps: ["completion", "tools", "insert"], note: "Code completion and editing; supports fill-in-the-middle.", fit: { level: "gpu", label: "Fits in GPU", detail: "Needs about 5.7 GB of the 8.0 GB of VRAM.", needsMb: 5917 }, best: true },
        { name: "qwen2.5vl:7b", sizeMb: 6000, useCase: "Vision", caps: ["completion", "vision"], note: "Strong at screenshots, documents and charts.", fit: { level: "gpu", label: "Fits in GPU", detail: "Needs about 7.2 GB of the 8.0 GB of VRAM.", needsMb: 7412 }, best: true },
        { name: "nomic-embed-text", sizeMb: 274, useCase: "Embeddings", caps: ["embedding"], note: "Text embeddings for search and RAG.", fit: { level: "gpu", label: "Fits in GPU", detail: "Needs about 0.8 GB of the 8.0 GB of VRAM.", needsMb: 827 }, best: true },
      ],
      modelsDir: `${HOME}/.ollama/models`,
    }),
    models_install_ollama: () => null,
    clipboard_image: () => "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAIAAACQkWg2AAAAF0lEQVR4nGP4z8BAEiJN9aiGUQ1DSgMAkPn/Afnh+ngAAAAASUVORK5CYII=",
    models_try_image: ({ name }) =>
      startTask(`Try ${String(name)} with an image`, "model-test", undefined, { kind: "image", model: name, passed: true, verdict: "The model answered about your image.", reply: "A settings window with a red square.", tokensPerSecond: 21, loadSeconds: 3.2, promptSeconds: 12.4, promptTokens: 280, outputTokens: 60, gpuPercent: 100, rating: null, notes: [] }),
    models_test: ({ name, kind }) =>
      startTask(`Test ${String(name)}`, "model-test", undefined, {
        kind,
        model: name,
        passed: true,
        verdict: kind === "tools" ? "Tool calling works: the model called get_weather." : kind === "vision" ? "Vision works: the model saw the red image." : "The model answered.",
        reply: kind === "tools" ? 'get_weather {"city":"Cairo"}' : kind === "vision" ? "Red" : "lambda s: s[::-1]",
        tokensPerSecond: 24.5,
        loadSeconds: 2.1,
        promptSeconds: 0.2,
        promptTokens: 20,
        outputTokens: 40,
        gpuPercent: 100,
        rating: { level: "comfortable", label: "Comfortable", detail: "Good for chat and coding help." },
        notes: [],
      }),
    models_pull: () => startTask("Download model", "models"),
    models_remove: () => startTask("Remove model", "models"),
    models_tuning_apply: () => startTask("Apply Ollama performance settings", "models"),
    models_tuning_reset: () => startTask("Reset Ollama performance settings", "models"),
    models_export: () => startTask("Export model", "models"),
    models_import: () => startTask("Import model", "models"),
    models_pack: () => [
      { name: "qwen3:4b", sizeMb: 2500, installed: false, complete: true },
      { name: "qwen3:8b", sizeMb: 5320, installed: true, complete: true },
      { name: "gemma3:12b", sizeMb: 8100, installed: false, complete: false },
    ],
    stacks_snapshot: () => ({
      components: [
        { id: "mongodb", name: "MongoDB", description: "Document database, run in a Docker container.", state: "missing", method: "docker", preview: "docker run -d --name devpilot-mongodb --restart unless-stopped -p 127.0.0.1:27017:27017 -v devpilot-mongodb-data:/data/db mongo:7", port: 27017, note: null, warning: null, projects: [{ name: "shop-api", path: `${HOME}/Projects/shop-api`, reasons: ["package.json uses mongoose"] }], hidden: false },
        { id: "node", name: "Node.js", description: "JavaScript runtime and npm.", state: "installed", method: "apt", preview: "pkexec apt-get install -y nodejs npm", port: null, note: null, warning: null, projects: [{ name: "shop-api", path: `${HOME}/Projects/shop-api`, reasons: ["has package.json"] }], hidden: false },
        { id: "redis", name: "Redis", description: "In-memory data store.", state: "missing", method: "apt", preview: "pkexec apt-get install -y redis-server", port: null, note: null, warning: null, projects: [], hidden: false },
      ],
      defaults: [{ id: "group:php", name: "PHP / Laravel", kind: "Packages", hidden: false }, { id: "db:mysql", name: "MySQL Server", kind: "Database server", hidden: false }],
      catalogPath: `${HOME}/.config/devpilot/stacks.json`,
      catalogErrors: [],
      projectsScanned: 3,
      dockerReady: true,
    }),
    stacks_install: () => startTask("Install component", "stack"),
    stacks_container: () => startTask("Container action", "stack"),
    stacks_set_hidden: () => null,
    migration_plan: () => ({
      sourceHome: "/home/old",
      createdAt: "2026-12-01T10:00:00",
      items: [
        { id: "profile:p1", kind: "profile", title: "Add Git profile “Work”", detail: "Git identity: Omar <omar@example.com>", recommended: true, reason: "You have no profile for omar on github.com yet.", warning: null },
        { id: "ssh:prod", kind: "sshHost", title: "Add SSH host prod", detail: "Host prod\n  HostName 10.0.0.1", recommended: true, reason: "This host is not defined in your SSH config.", warning: null },
        { id: "takeover:/home/me/Projects/work", kind: "takeover", title: "Let DevPilot manage the Git identity for /home/me/Projects/work", detail: "Removes a manual includeIf rule", recommended: true, reason: "A manual rule already covers this folder.", warning: "The identity currently used there differs from the profile." },
        { id: "file:.claude/settings.json", kind: "file", title: "Use the bundle's ~/.claude/settings.json", detail: "3 lines differ", recommended: false, reason: "You already have this file.", warning: null },
      ],
      notes: ["Kept your [core] section; the bundle's differs."],
      ignored: [],
    }),
    migration_apply: () => startTask("Import selected changes", "migration"),
    migration_import: () => startTask("Import workstation bundle", "migration"),
    tasks_list: () => [],
    task_cancel: () => null,
    open_path: () => null,
  };

  return {
    native: false,
    async invoke<T>(command: string, args: Record<string, unknown> = {}) {
      await delay(latency);
      const handler = handlers[command];
      if (!handler) throw { code: "unsupported", message: `Mock backend has no command ${command}`, hint: null, detail: null };
      return structuredClone(handler(args)) as T;
    },
    async listen(event, handler) {
      if (!listeners.has(event)) listeners.set(event, new Set());
      listeners.get(event)!.add(handler);
      return () => listeners.get(event)?.delete(handler);
    },
  };
}
