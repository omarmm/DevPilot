// TypeScript mirrors of the Rust (serde camelCase) types in devpilot-core.
// Keep in sync with crates/devpilot-core/src/usecases/*.rs.

export type Health = "ok" | "missing" | "unknown" | "attention" | "error";

export type ErrorCode =
  | "notFound"
  | "invalid"
  | "conflict"
  | "permissionDenied"
  | "cancelled"
  | "timeout"
  | "externalTool"
  | "io"
  | "unsupported";

export interface CoreErrorShape {
  code: ErrorCode;
  message: string;
  hint: string | null;
  detail: string | null;
}

export type SectionId = "overview" | "environment" | "databases" | "projects" | "git" | "agents" | "toolkit" | "backup" | "settings";

export interface SectionHealth {
  section: SectionId;
  health: Health;
  headline: string;
  detail: string;
}

export interface AttentionItem {
  section: SectionId;
  health: Health;
  title: string;
  detail: string;
}

export interface OverviewSnapshot {
  sections: SectionHealth[];
  attention: AttentionItem[];
  host: { os: string; kernel: string; hostname: string };
}

export interface PackageState {
  name: string;
  installed: string | null;
  candidate: string | null;
  health: Health;
  label: string;
}

export interface GroupStatus {
  id: string;
  name: string;
  description: string;
  packages: PackageState[];
  health: Health;
}

export interface EnvironmentSnapshot {
  aptAvailable: boolean;
  groups: GroupStatus[];
  counts: { installed: number; updates: number; missing: number; unavailable: number };
}

export interface UnmanagedProcess {
  pid: number;
  name: string;
  binary: string;
  port: number;
  datadir: string | null;
  socket: string | null;
}

export interface ServerStatus {
  id: string;
  name: string;
  engine: "mysql" | "mariadb" | "postgresql" | "redis";
  package: string;
  service: string;
  port: number;
  conflicts: string[];
  clients: string[];
  installedVersion: string | null;
  candidateVersion: string | null;
  unitLoaded: boolean;
  active: string;
  enabled: string;
  health: Health;
  label: string;
  blockers: string[];
  canConfigureAccess: boolean;
}

export interface DatabaseSnapshot {
  systemdAvailable: boolean;
  servers: ServerStatus[];
  unmanaged: UnmanagedProcess[];
}

export interface WorkspaceRoot {
  path: string;
  primary: boolean;
  exists: boolean;
  gitProfileId: string | null;
}

export interface Project {
  name: string;
  path: string;
  root: string | null;
  isGit: boolean;
  workspaceId: string | null;
  gitProfileId: string | null;
  hasSerena: boolean;
}

export interface ProjectsSnapshot {
  roots: WorkspaceRoot[];
  projects: Project[];
}

export interface RepoStatus {
  branch: string | null;
  upstream: string | null;
  ahead: number;
  behind: number;
  changed: number;
  untracked: number;
  userName: string | null;
  userEmail: string | null;
}

export interface AuthStatus {
  health: Health;
  label: string;
  detail: string;
}

export interface ProfileStatus {
  id: string;
  name: string;
  gitName: string;
  email: string;
  host: string;
  username: string;
  auth: "ssh" | "https";
  hostAlias: string;
  keyPath: string;
  keyPathExpanded: string | null;
  privateKeyPresent: boolean;
  publicKey: string | null;
  authStatus: AuthStatus;
  assignedWorkspaces: string[];
}

export interface GitSnapshot {
  gitAvailable: boolean;
  ghAvailable: boolean;
  profiles: ProfileStatus[];
  managedGitconfig: boolean;
  managedSshConfig: boolean;
  globalUserName: string | null;
  globalUserEmail: string | null;
}

export interface BinaryInfo {
  command: string;
  path: string | null;
  version: string | null;
}

export interface Integration {
  agent: string;
  tool: string;
  health: Health;
  label: string;
  detail: string;
  path: string;
}

export interface AgentStatus {
  id: string;
  name: string;
  vendor: string;
  command: string;
  installCommand: string;
  docs: string;
  note: string | null;
  binary: BinaryInfo;
  health: Health;
  label: string;
  integrations: Integration[];
}

export interface AgentsSnapshot {
  agents: AgentStatus[];
  curlAvailable: boolean;
}

export type InstallSpec =
  | { kind: "vendorScript"; command: string; requires: string }
  | { kind: "argv"; install: string[]; upgrade: string[]; requires: string }
  | { kind: "interactive"; argv: string[]; requires: string };

export interface ToolStatus {
  id: string;
  name: string;
  purpose: string;
  command: string;
  install: InstallSpec;
  docs: string;
  binary: BinaryInfo;
  health: Health;
  label: string;
  configuredIn: string[];
  installerAvailable: boolean;
}

export interface ToolkitSnapshot {
  tools: ToolStatus[];
  claudeMem: { dataDir: string; dataPresent: boolean; workerPort: number | null; workerVersion: string | null };
  npxAvailable: boolean;
}

export interface BackupEntry {
  id: string;
  path: string;
  files: number;
  items: string[];
}

export type TaskStatus = "running" | "succeeded" | "failed" | "cancelled";

export interface TaskHeader {
  id: number;
  title: string;
  kind: string;
  resource: string | null;
  status: TaskStatus;
  progress: number | null;
  message: string | null;
  startedMs: number;
  finishedMs: number | null;
  error: CoreErrorShape | null;
  result: unknown;
}

export interface TaskSnapshot extends TaskHeader {
  log: string[];
}

export interface TaskUpdate {
  task: TaskHeader;
  lines: string[];
}

export interface AppInfo {
  version: string;
  home: string;
  configFile: string;
  backupDir: string;
  legacyAppPresent: boolean;
}

export interface UiPrefs {
  theme?: "system" | "light" | "dark";
  lastSection?: SectionId;
}
