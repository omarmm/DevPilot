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

export type SectionId = "overview" | "environment" | "databases" | "projects" | "git" | "agents" | "models" | "toolkit" | "stacks" | "backup" | "settings";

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

export type ServiceAction = "start" | "stop" | "restart" | "enable" | "disable";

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

export type ProfileAction = "generateKey" | "addToAgent" | "testSsh" | "ghLogin";

export interface ProfileInput {
  name: string;
  gitName: string;
  email: string;
  host: string;
  username: string;
  auth: string;
}

export type ClaudeMemAction = "installClaudeCode" | "installOpenCode" | "disableTelemetry";
export type SerenaAction = "configure" | "enable" | "disable";

export interface UsageReport {
  command: string;
  output: string;
  summary: {
    rows: number;
    tokens: Record<string, number>;
    costUsd: number | null;
    unpricedModels: string[];
  } | null;
}

export interface BundlePreview {
  sourceHome: string;
  createdAt: string;
  config: string[];
  projects: { name: string; files: number }[];
  workspaceRoot: string | null;
  ignored: string[];
}

export interface ModelFit {
  level: "gpu" | "partial" | "cpu" | "lowMemory" | "tooLarge";
  label: string;
  detail: string;
  needsMb: number;
}

export interface InstalledModel {
  name: string;
  sizeMb: number;
  family: string;
  parameterSize: string;
  quantization: string;
  contextLength: number | null;
  capabilities: string[];
  capabilitiesKnown: boolean;
  modifiedAt: string;
  loadedGpuPercent: number | null;
  loaded: boolean;
  fit: ModelFit;
  advice: string[];
  lastTest: LastModelTest | null;
}

export interface ModelSuggestion {
  name: string;
  sizeMb: number;
  useCase: string;
  caps: string[];
  note: string;
  fit: ModelFit;
  best: boolean;
}

export interface Hardware {
  gpus: { name: string; vendor: string; vramTotalMb: number; vramFreeMb: number | null }[];
  ramTotalMb: number;
  ramAvailableMb: number;
  swapFreeMb: number;
  cpuThreads: number;
  diskFreeMb: number | null;
}

export interface ModelTestResult {
  kind: "chat" | "tools" | "vision" | "image";
  model: string;
  passed: boolean;
  verdict: string;
  reply: string;
  tokensPerSecond: number | null;
  loadSeconds: number | null;
  promptSeconds: number | null;
  promptTokens: number | null;
  outputTokens: number | null;
  gpuPercent: number | null;
  rating: { level: "fast" | "comfortable" | "usable" | "slow" | "verySlow"; label: string; detail: string } | null;
  notes: string[];
}

export interface LastModelTest {
  tokensPerSecond: number;
  ratingLevel: string;
  ratingLabel: string;
  atUnix: number;
}

export interface PackModel {
  name: string;
  sizeMb: number;
  installed: boolean;
  complete: boolean;
}

export interface Tuning {
  flashAttention: boolean;
  kvCache: "f16" | "q8_0" | "q4_0";
  context: number | null;
  parallel: number | null;
  maxLoaded: number | null;
}

export interface TuningState {
  service: boolean;
  effective: Tuning;
  managed: boolean;
}

export interface ModelsSnapshot {
  tuning: TuningState;
  installNotes: string[];
  installCommand: string;
  state: "ready" | "notRunning" | "notInstalled";
  version: string | null;
  hardware: Hardware;
  models: InstalledModel[];
  suggestions: ModelSuggestion[];
  modelsDir: string;
}

export interface StackProjectNeed {
  name: string;
  path: string;
  reasons: string[];
}

export interface StackComponent {
  id: string;
  name: string;
  description: string;
  state: "installed" | "running" | "stopped" | "missing";
  method: "apt" | "docker" | "manual";
  preview: string;
  port: number | null;
  note: string | null;
  warning: string | null;
  projects: StackProjectNeed[];
  hidden: boolean;
}

export interface StacksSnapshot {
  components: StackComponent[];
  defaults: { id: string; name: string; kind: string; hidden: boolean }[];
  catalogPath: string;
  catalogErrors: string[];
  projectsScanned: number;
  dockerReady: boolean;
}

export interface PlanItem {
  id: string;
  kind: string;
  title: string;
  detail: string;
  recommended: boolean;
  reason: string;
  warning: string | null;
}

export interface ImportPlan {
  sourceHome: string;
  createdAt: string;
  items: PlanItem[];
  notes: string[];
  ignored: string[];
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
  auth: string;
  hostAlias: string;
  keyPath: string;
  keyPathExpanded: string | null;
  privateKeyPresent: boolean;
  publicKey: string | null;
  authStatus: AuthStatus;
  assignedWorkspaces: string[];
  validationErrors: string[];
  configFile: string | null;
  configFileExists: boolean;
  configFileReadable: boolean;
  fileUserName: string | null;
  fileUserEmail: string | null;
  isDuplicateIdentity: boolean;
  health: Health;
  label: string;
}

export interface SshIdentityRef {
  path: string;
  exists: boolean;
  isSymlink: boolean;
  permissions: number | null;
}

export interface SshAliasStatus {
  alias: string;
  hostName: string | null;
  user: string | null;
  port: number | null;
  identityFiles: SshIdentityRef[];
  proxyJump: string | null;
  source: string;
  isPattern: boolean;
  /** Always "parsed": as written in the Host block, not OpenSSH-resolved. */
  valuesSource: "parsed";
  hasProxyCommand: boolean;
  hasNegatedPatterns: boolean;
  includeCondition: string | null;
  health: Health;
  label: string;
  detail: string;
}

export interface SshConfigStatus {
  present: boolean;
  readable: boolean;
  health: Health;
  label: string;
  detail: string;
  aliases: SshAliasStatus[];
  warnings: string[];
  omittedWarnings: number;
  globalOptions: string[];
  limitations: string[];
}

export interface SshPublicKeyStatus {
  filename: string;
  keyType: string | null;
  fingerprint: string | null;
  comment: string | null;
  permissions: number | null;
  referencedBySshConfig: boolean;
  privateKeyPresent: boolean;
  health: Health;
  label: string;
  detail: string;
}

export interface GitIncludeStatus {
  condition: string;
  includePath: string;
  profileId: string | null;
  exists: boolean;
  readable: boolean;
  userName: string | null;
  userEmail: string | null;
  health: Health;
  label: string;
}

export interface SshDiagnosticStatus {
  alias: string;
  hostName: string | null;
  status: AuthStatus;
}

export interface SshDiagnosticsSnapshot {
  sshAvailable: boolean;
  attempted: number;
  eligible: number;
  limit: number;
  diagnostics: SshDiagnosticStatus[];
}

export interface GitSnapshot {
  gitAvailable: boolean;
  ghAvailable: boolean;
  sshAvailable: boolean;
  sshKeygenAvailable: boolean;
  profiles: ProfileStatus[];
  invalidProfileEntries: number;
  managedGitconfig: boolean;
  managedSshConfig: boolean;
  globalUserName: string | null;
  globalUserEmail: string | null;
  globalIncludes: GitIncludeStatus[];
  sshConfig: SshConfigStatus;
  sshKeys: SshPublicKeyStatus[];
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

export interface AgentConfigFile {
  path: string;
  format: string;
  exists: boolean;
  readable: boolean;
  symlink: boolean;
  sizeBytes: number | null;
  label: string;
  detail: string;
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
  configFiles: AgentConfigFile[];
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
  files: number | null;
  items: string[];
  manifestStatus: "valid" | "missing" | "invalid" | "unreadable" | "symlink" | "tooLarge";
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
