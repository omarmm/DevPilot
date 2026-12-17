import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { GitBranch, KeyRound, PlayCircle, Server } from "lucide-react";
import { Button, Callout, Card, EmptyState, ErrorState, PageHeader, RefreshButton, SearchInput, SkeletonRows, StatusBadge } from "../components/ui";
import { useAction, useFormDialog } from "../components/actions";
import { AppError, api } from "../lib/ipc";
import { useQuery } from "../lib/query";
import type { AuthStatus, Health, ProfileAction, ProfileStatus, SshDiagnosticsSnapshot } from "../lib/types";

/** Same pages as the core's `ssh_key_settings_url`. */
function keySettingsUrl(host: string): string {
  return host === "github.com" ? "https://github.com/settings/keys" : `https://${host}/-/profile/keys`;
}

function toneFor(health: Health): "ok" | "attention" | "error" | "info" {
  if (health === "ok") return "ok";
  if (health === "error") return "error";
  if (health === "attention" || health === "missing") return "attention";
  return "info";
}

function modeString(mode: number | null): string {
  return mode === null ? "—" : `0o${mode.toString(8).padStart(3, "0")}`;
}

interface ProfileControls {
  busy: boolean;
  ghAvailable: boolean;
  onEdit: () => void;
  onRemove: () => void;
  onAction: (action: ProfileAction, success: string) => void;
  onInstallGh: () => void;
  onCopyKey: () => void;
  onOpenKeyPage: () => void;
}

function ProfileDetail({ profile, controls }: { profile: ProfileStatus; controls: ProfileControls }) {
  const { busy, onAction } = controls;
  return (
    <div className="card-pad project-details">
      <div className="action-row">
        <Button disabled={busy} onClick={controls.onEdit}>Edit</Button>
        <Button disabled={busy} onClick={controls.onRemove}>Remove</Button>
        {profile.auth === "ssh" && !profile.privateKeyPresent && (
          <Button disabled={busy} onClick={() => onAction("generateKey", "Terminal opened. Refresh when it finishes.")}>Generate SSH key</Button>
        )}
        {profile.auth === "ssh" && profile.privateKeyPresent && (
          <>
            <Button disabled={busy} onClick={() => onAction("addToAgent", "Terminal opened.")}>Add to ssh-agent</Button>
            <Button disabled={busy} onClick={() => onAction("testSsh", "Terminal opened.")}>Test in terminal</Button>
          </>
        )}
        {profile.publicKey && (
          <>
            <Button disabled={busy} onClick={controls.onCopyKey}>Copy public key</Button>
            <Button disabled={busy} onClick={controls.onOpenKeyPage}>Open key settings</Button>
          </>
        )}
        {profile.auth === "https" && controls.ghAvailable && (
          <Button disabled={busy} onClick={() => onAction("ghLogin", "Terminal opened. Refresh after signing in.")}>Sign in with GitHub CLI</Button>
        )}
        {profile.auth === "https" && !controls.ghAvailable && (
          <Button disabled={busy} onClick={controls.onInstallGh}>Install GitHub CLI</Button>
        )}
      </div>
      <div className="details-actions">
        <span className="tag-row">
          <span className="tag">{profile.host}</span>
          <span className="tag">{profile.auth}</span>
          {profile.isDuplicateIdentity && <span className="tag">Duplicate identity</span>}
        </span>
        <StatusBadge health={profile.health}>{profile.label}</StatusBadge>
      </div>
      {profile.validationErrors.length > 0 && (
        <Callout tone="error" title="Profile validation errors">
          <ul className="warning-list">
            {profile.validationErrors.map((err) => (
              <li key={err}>{err}</li>
            ))}
          </ul>
        </Callout>
      )}
      <dl className="facts">
        <dt>Git user name</dt>
        <dd className="selectable">{profile.gitName || "—"}</dd>
        <dt>Git user email</dt>
        <dd className="selectable">{profile.email || "—"}</dd>
        <dt>Hosting user</dt>
        <dd className="selectable">{profile.username || "—"}</dd>
        <dt>Host alias</dt>
        <dd className="mono selectable">{profile.hostAlias || "—"}</dd>
        <dt>Key path</dt>
        <dd className="mono selectable">{profile.keyPathExpanded?.toString() ?? profile.keyPath ?? "—"}</dd>
        <dt>Private key</dt>
        <dd>{profile.privateKeyPresent ? "Present" : "Not present"}</dd>
        <dt>Configuration file</dt>
        <dd className="mono selectable">{profile.configFile ?? "—"}</dd>
        <dt>Config file exists</dt>
        <dd>{profile.configFileExists ? "Yes" : "No"}</dd>
        <dt>Config file readable</dt>
        <dd>{profile.configFileReadable ? "Yes" : "No"}</dd>
        <dt>Identity in file</dt>
        <dd className="selectable">
          {profile.fileUserName || profile.fileUserEmail
            ? `${profile.fileUserName ?? "—"} <${profile.fileUserEmail ?? "—"}>`
            : "—"}
        </dd>
        <dt>Assigned workspaces</dt>
        <dd className="mono selectable">{profile.assignedWorkspaces.length > 0 ? profile.assignedWorkspaces.join(", ") : "None"}</dd>
      </dl>
      <Callout tone={toneFor(profile.authStatus.health)} title={`${profile.authStatus.label}`}>
        {profile.authStatus.detail}
      </Callout>
      {profile.publicKey && (
        <div>
          <p className="section-label">Public key</p>
          <p className="mono selectable public-key-text">{profile.publicKey}</p>
        </div>
      )}
    </div>
  );
}

type DiagnosticsState =
  | { status: "idle" }
  | { status: "running" }
  | { status: "done"; data: SshDiagnosticsSnapshot }
  | { status: "failed"; error: AppError };

/**
 * SSH connection checks run only when the user presses "Run checks": they
 * contact remote hosts and may execute commands from the SSH configuration.
 * They are deliberately not a cached query, so mounting, refreshing or
 * revisiting the page never triggers them.
 */
function useSshDiagnostics() {
  const [state, setState] = useState<DiagnosticsState>({ status: "idle" });
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const run = useCallback(async () => {
    setState({ status: "running" });
    try {
      const data = await api.sshDiagnostics();
      if (mounted.current) setState({ status: "done", data });
    } catch (err) {
      if (mounted.current) setState({ status: "failed", error: AppError.from(err) });
    }
  }, []);
  return { state, run };
}

function AuthRow({ title, status }: { title: string; status: AuthStatus }) {
  return (
    <div className="list-row">
      <div className="grow">
        <div className="row-title">{title}</div>
        <div className="row-sub">{status.detail}</div>
      </div>
      <StatusBadge health={status.health}>{status.label}</StatusBadge>
    </div>
  );
}

const diagnosticsLimit = 16;

function DiagnosticsResult({ data }: { data: SshDiagnosticsSnapshot }) {
  if (!data.sshAvailable) {
    return (
      <Callout tone="info" title="SSH client missing">
        OpenSSH (ssh) is not installed; connection checks were not run.
      </Callout>
    );
  }
  if (data.diagnostics.length === 0) {
    return <p className="card-subtitle">No concrete SSH aliases to check (0 attempted).</p>;
  }
  return (
    <>
      {data.eligible > data.attempted && (
        <Callout tone="attention" title={`Checked ${data.attempted} of ${data.eligible} aliases`}>
          Only the first {data.limit} concrete aliases are checked per run.
        </Callout>
      )}
      <div className="list">
        {data.diagnostics.map((d) => (
          <AuthRow key={d.alias} title={`${d.alias}${d.hostName ? ` → ${d.hostName}` : ""}`} status={d.status} />
        ))}
      </div>
    </>
  );
}

export function GitSsh() {
  const q = useQuery("git", api.git);
  const diag = useSshDiagnostics();
  const [search, setSearch] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);

  const { busy, run } = useAction();
  const form = useFormDialog();
  const STALE = ["git", "projects", "overview"];

  const editProfile = (profile: ProfileStatus | null) =>
    form.open({
      title: profile ? `Edit ${profile.name}` : "Add Git profile",
      fields: [
        { name: "name", label: "Profile name", initial: profile?.name },
        { name: "gitName", label: "Git user name", initial: profile?.gitName },
        { name: "email", label: "Commit email", initial: profile?.email },
        { name: "host", label: "Host", initial: profile?.host ?? "github.com" },
        { name: "username", label: "Hosting username", initial: profile?.username },
        {
          name: "auth",
          label: "Authentication",
          type: "select",
          initial: profile?.auth ?? "ssh",
          options: [
            { value: "ssh", label: "SSH key" },
            { value: "https", label: "HTTPS with GitHub CLI" },
          ],
        },
      ],
      submitLabel: "Save",
      validate: (v) =>
        ["name", "gitName", "email", "host", "username"].some((k) => !String(v[k]).trim()) ? "Fill in every field." : null,
      onSubmit: (v) =>
        void run(
          () =>
            api.saveProfile(profile?.id ?? null, {
              name: String(v.name),
              gitName: String(v.gitName),
              email: String(v.email),
              host: String(v.host),
              username: String(v.username),
              auth: String(v.auth),
            }),
          "Profile saved.",
          STALE,
        ),
    });

  const controlsFor = (profile: ProfileStatus): ProfileControls => ({
    busy,
    ghAvailable: q.data?.ghAvailable ?? false,
    onEdit: () => editProfile(profile),
    onRemove: () =>
      form.open({
        title: `Remove ${profile.name}?`,
        description: "Removes the profile and its workspace assignments. SSH keys and written config are kept.",
        submitLabel: "Remove profile",
        danger: true,
        onSubmit: () => void run(() => api.removeProfile(profile.id), "Profile removed.", STALE),
      }),
    onAction: (action, success) => void run(() => api.profileAction(profile.id, action), success),
    onInstallGh: () =>
      form.open({
        title: "Install GitHub CLI?",
        command: "apt-get install gh",
        submitLabel: "Install",
        onSubmit: () => void run(() => api.installGh(), "Installation started.", STALE),
      }),
    onCopyKey: () =>
      void run(() => navigator.clipboard.writeText(profile.publicKey ?? ""), "Public key copied."),
    onOpenKeyPage: () => void run(() => api.openUrl(keySettingsUrl(profile.host))),
  });

  const writeConfig = () =>
    form.open({
      title: "Write Git & SSH config",
      description:
        "Backs up first, then writes the identity files, the managed include rules in ~/.gitconfig and the SSH aliases in ~/.ssh/config. Text outside DevPilot's blocks is kept.",
      submitLabel: "Write config",
      onSubmit: () => void run(() => api.applyGitConfig(), "Configuration written.", [...STALE, "backups"]),
    });

  const data = q.data;
  const filtered = useMemo(() => {
    const needle = search.trim().toLowerCase();
    const profiles = data?.profiles ?? [];
    if (!needle) return profiles;
    return profiles.filter((p) =>
      [p.name, p.gitName, p.email, p.host, p.username, p.id].some((v) => v.toLowerCase().includes(needle)),
    );
  }, [data, search]);
  const selected =
    data?.profiles.find((p) => p.id === selectedId) ?? filtered[0] ?? data?.profiles[0] ?? null;

  const authIssues = useMemo(() => {
    const ids = new Set<string>();
    for (const p of data?.profiles ?? []) {
      if (p.health !== "ok" || p.authStatus.health !== "ok" || p.validationErrors.length > 0) ids.add(p.id);
    }
    return ids.size;
  }, [data]);

  // Refresh re-reads local state only; it never re-runs connection checks.
  const refresh = () => {
    void q.refresh();
  };

  return (
    <>
      {form.dialog}
      <PageHeader
        title="Git & SSH"
        description="Git identities, SSH configuration, public keys and authentication health."
        actions={
          <div className="action-row">
            <Button onClick={() => editProfile(null)} disabled={busy}>Add profile</Button>
            <Button onClick={writeConfig} disabled={busy || !data?.profiles.length}>Write Git &amp; SSH config</Button>
            <RefreshButton onClick={refresh} refreshing={q.refreshing || q.loading} />
          </div>
        }
      />
      {q.error && <ErrorState error={q.error} onRetry={refresh} />}
      {q.loading && (
        <Card>
          <SkeletonRows rows={5} />
        </Card>
      )}

      {data && (
        <>
          <div className="stats">
            {([
              ["Git profiles", data.profiles.length],
              ["SSH aliases", data.sshConfig.aliases.length],
              ["Public keys", data.sshKeys.length],
              ["Authentication issues", authIssues],
            ] as const).map(([label, value]) => (
              <div className="card stat" key={label}>
                <div className="stat-value">{value}</div>
                <div className="stat-label">{label}</div>
              </div>
            ))}
          </div>

          <Card title="Global Git configuration" subtitle="Effective global identity and conditional includes.">
            <div className="card-pad">
              <dl className="facts">
                <dt>Git user name</dt>
                <dd className="selectable">{data.globalUserName ?? "—"}</dd>
                <dt>Git user email</dt>
                <dd className="selectable">{data.globalUserEmail ?? "—"}</dd>
                <dt>Tools</dt>
                <dd>
                  git {data.gitAvailable ? "available" : "missing"} · gh {data.ghAvailable ? "available" : "missing"} · ssh{" "}
                  {data.sshAvailable ? "available" : "missing"} · ssh-keygen {data.sshKeygenAvailable ? "available" : "missing"}
                </dd>
                <dt>Managed blocks</dt>
                <dd>
                  gitconfig {data.managedGitconfig ? "managed by DevPilot" : "not found"} · ssh config{" "}
                  {data.managedSshConfig ? "managed by DevPilot" : "not found"}
                </dd>
              </dl>
              {data.invalidProfileEntries > 0 && (
                <Callout tone="attention" title={`${data.invalidProfileEntries} invalid profile entr${data.invalidProfileEntries === 1 ? "y" : "ies"} in configuration`}>
                  Stored profile entries that could not be read are not shown below. Fix or remove them in the classic app or
                  config file, then refresh.
                </Callout>
              )}
              {data.globalIncludes.length > 0 && (
                <div className="list git-include-list">
                  {data.globalIncludes.map((inc) => (
                    <div key={`${inc.condition}-${inc.includePath}`} className="list-row">
                      <div className="grow">
                        <div className="row-title mono">{inc.condition}</div>
                        <div className="row-sub mono selectable">{inc.includePath}</div>
                        <div className="row-sub">
                          {inc.profileId ? `Profile ${inc.profileId} · ` : ""}
                          {inc.userName || inc.userEmail ? `${inc.userName ?? "—"} <${inc.userEmail ?? "—"}>` : "No identity in file"}
                        </div>
                      </div>
                      <StatusBadge health={inc.health}>{inc.label}</StatusBadge>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </Card>

          {data.profiles.length === 0 ? (
            <Card>
              <EmptyState icon={<GitBranch size={20} />} title="No Git profiles found">
                No Git identities are stored in the DevPilot configuration on this machine.
              </EmptyState>
            </Card>
          ) : (
            <div className="projects-layout">
              <Card
                title="Git profiles"
                subtitle={`${data.profiles.filter((p) => p.health === "ok").length} valid of ${data.profiles.length}`}
              >
                <div className="card-pad git-search">
                  <SearchInput value={search} onChange={setSearch} placeholder="Filter profiles" />
                </div>
                <div className="list" role="group" aria-label="Git profiles">
                  {filtered.map((profile, index) => (
                    <button
                      // Profile IDs may be duplicated in a damaged config.
                      key={`${profile.id}-${index}`}
                      type="button"
                      aria-pressed={selected?.id === profile.id}
                      className="list-row project-row"
                      onClick={() => setSelectedId(profile.id)}
                    >
                      <span className="grow">
                        <span className="row-title">{profile.name}</span>
                        <span className="row-sub">
                          {profile.gitName || "—"} · {profile.email || "— missing"}
                        </span>
                      </span>
                      <span className="tag-row">
                        <span className="tag">{profile.host}</span>
                        <span className="tag">{profile.auth}</span>
                        <StatusBadge health={profile.health}>{profile.label}</StatusBadge>
                      </span>
                    </button>
                  ))}
                  {filtered.length === 0 && (
                    <div className="card-pad">
                      <p className="card-subtitle">No profiles match “{search}”.</p>
                    </div>
                  )}
                </div>
              </Card>

              <Card className="project-details-card" title={selected?.name ?? "Profile details"} subtitle={selected?.id}>
                {selected ? (
                  <ProfileDetail profile={selected} controls={controlsFor(selected)} />
                ) : (
                  <EmptyState icon={<GitBranch size={20} />} title="Select a profile">
                    Choose a Git profile to see its details.
                  </EmptyState>
                )}
              </Card>
            </div>
          )}

          <Card
            title="SSH configuration"
            subtitle={`${data.sshConfig.label} — ${data.sshConfig.detail}`}
          >
            {!data.sshConfig.present ? (
              <EmptyState icon={<Server size={20} />} title="No SSH configuration found">
                No ~/.ssh/config file exists on this machine.
              </EmptyState>
            ) : data.sshConfig.aliases.length === 0 ? (
              <EmptyState icon={<Server size={20} />} title={data.sshConfig.label}>
                {data.sshConfig.detail}
              </EmptyState>
            ) : (
              <div className="list">
                {data.sshConfig.aliases.map((alias) => (
                  <div key={`${alias.source}-${alias.alias}`} className="list-row">
                    <div className="grow">
                      <div className="row-title mono selectable">{alias.alias}</div>
                      <div className="row-sub">
                        {alias.hostName ?? "—"}
                        {alias.user ? ` · ${alias.user}` : ""}
                        {alias.port ? ` · port ${alias.port}` : ""}
                        {alias.proxyJump ? ` · via ${alias.proxyJump}` : ""}
                      </div>
                      {(alias.hasProxyCommand || alias.hasNegatedPatterns || alias.includeCondition) && (
                        <div className="row-sub">
                          {[
                            alias.hasProxyCommand ? "Uses ProxyCommand (value hidden)" : null,
                            alias.hasNegatedPatterns ? "Host line excludes some hosts (!pattern)" : null,
                            alias.includeCondition ? `Applies only under ${alias.includeCondition}` : null,
                          ]
                            .filter(Boolean)
                            .join(" · ")}
                        </div>
                      )}
                      {alias.identityFiles.length > 0 && (
                        <div className="row-sub mono selectable">
                          {alias.identityFiles.map((i) => `${i.path} (${i.exists ? "exists" : "missing"})`).join(", ")}
                        </div>
                      )}
                      <div className="row-sub">{alias.source}</div>
                    </div>
                    <StatusBadge health={alias.health}>{alias.label}</StatusBadge>
                  </div>
                ))}
              </div>
            )}
            {data.sshConfig.globalOptions.length > 0 && (
              <div className="card-pad">
                <Callout tone="info" title="Options outside Host blocks">
                  <p>These apply to every host and take precedence over values set later in Host blocks.</p>
                  <ul className="warning-list">
                    {data.sshConfig.globalOptions.map((o) => (
                      <li key={o} className="mono selectable">{o}</li>
                    ))}
                  </ul>
                </Callout>
              </div>
            )}
            {(data.sshConfig.warnings.length > 0 || data.sshConfig.omittedWarnings > 0) && (
              <div className="card-pad">
                <Callout tone="attention" title="Configuration warnings">
                  <ul className="warning-list">
                    {data.sshConfig.warnings.map((w, i) => (
                      <li key={`${i}-${w}`}>{w}</li>
                    ))}
                  </ul>
                  {data.sshConfig.omittedWarnings > 0 && (
                    <p>…and {data.sshConfig.omittedWarnings} more not shown.</p>
                  )}
                </Callout>
              </div>
            )}
            {data.sshConfig.present && data.sshConfig.readable && data.sshConfig.limitations.length > 0 && (
              <details className="card-pad ssh-limitations">
                <summary>How these values were read</summary>
                <ul className="warning-list">
                  {data.sshConfig.limitations.map((l) => (
                    <li key={l}>{l}</li>
                  ))}
                </ul>
              </details>
            )}
          </Card>

          <Card title="SSH public keys" subtitle={`${data.sshKeys.length} found in ~/.ssh`}>
            {data.sshKeys.length === 0 ? (
              <EmptyState icon={<KeyRound size={20} />} title="No public keys found">
                No usable .pub key files were found in ~/.ssh.
              </EmptyState>
            ) : (
              <div className="list">
                {data.sshKeys.map((key) => (
                  <div key={key.filename} className="list-row">
                    <div className="grow">
                      <div className="row-title mono selectable">{key.filename}</div>
                      <div className="row-sub mono selectable">
                        {[key.keyType, key.fingerprint, key.comment].filter(Boolean).join(" · ") || "—"}
                      </div>
                      <div className="row-sub">
                        {key.detail}
                        {key.referencedBySshConfig ? " Referenced by SSH configuration." : " Not referenced by SSH configuration."}
                      </div>
                    </div>
                    <span className="tag-row">
                      <span className="tag">{modeString(key.permissions)}</span>
                      <span className="tag">{key.privateKeyPresent ? "Private key present" : "Private key missing"}</span>
                      <StatusBadge health={key.health}>{key.label}</StatusBadge>
                    </span>
                  </div>
                ))}
              </div>
            )}
          </Card>

          <Card title="Authentication" subtitle="GitHub CLI status and safe SSH connection checks (strict host keys, no prompts).">
            <div className="card-pad" style={{ display: "flex", flexDirection: "column", gap: "var(--space-4)" }}>
              <div>
                <p className="section-label">GitHub CLI (HTTPS profiles)</p>
                {data.profiles.filter((p) => p.auth === "https").length === 0 ? (
                  <p className="card-subtitle">No HTTPS profiles use GitHub CLI authentication.</p>
                ) : (
                  <div className="list">
                    {data.profiles
                      .filter((p) => p.auth === "https")
                      .map((p) => (
                        <AuthRow key={p.id} title={`${p.name} — ${p.username}@${p.host}`} status={p.authStatus} />
                      ))}
                  </div>
                )}
              </div>
              <div>
                <p className="section-label">SSH connection checks</p>
                <Callout tone="info" title="Checks run only when you ask">
                  Running checks connects to each concrete SSH alias (at most {diagnosticsLimit}) with your own SSH
                  configuration. That can execute commands it declares, such as ProxyCommand. Checks never prompt,
                  never accept unknown host keys (strict host-key checking, batch mode) and time out after a few
                  seconds. Nothing is changed on this machine.
                </Callout>
                <div className="details-actions">
                  <Button
                    icon={<PlayCircle size={14} />}
                    loading={diag.state.status === "running"}
                    onClick={() => void diag.run()}
                  >
                    {diag.state.status === "running" ? "Running checks…" : diag.state.status === "idle" ? "Run checks" : "Run checks again"}
                  </Button>
                </div>
                {diag.state.status === "idle" && <p className="card-subtitle">Not run yet.</p>}
                {diag.state.status === "running" && <SkeletonRows rows={2} />}
                {diag.state.status === "failed" && <ErrorState error={diag.state.error} onRetry={() => void diag.run()} />}
                {diag.state.status === "done" && (
                  <DiagnosticsResult data={diag.state.data} />
                )}
              </div>
            </div>
          </Card>
        </>
      )}
    </>
  );
}
