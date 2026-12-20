import { useState } from "react";
import { FolderGit2, FolderOpen } from "lucide-react";
import { Button, Callout, Card, EmptyState, ErrorState, PageHeader, RefreshButton, SkeletonRows, StatusBadge } from "../components/ui";
import { useAction, useFormDialog } from "../components/actions";
import { api, AppError } from "../lib/ipc";
import { useQuery } from "../lib/query";
import type { Project } from "../lib/types";

const AGENT_CHOICES = [
  { value: "claude", label: "Claude Code" },
  { value: "opencode", label: "OpenCode" },
  { value: "codex", label: "Codex CLI" },
  { value: "copilot", label: "GitHub Copilot CLI" },
];

function ProjectTags({ project, profileName }: { project: Project; profileName: (id: string) => string }) {
  return (
    <span className="tag-row">
      <span className="tag">{project.isGit ? "Git" : "Not a repository"}</span>
      <span className="tag">{project.workspaceId ? "Registered workspace" : "Discovered project"}</span>
      {project.hasSerena && <span className="tag">Serena</span>}
      {project.gitProfileId && <span className="tag">{profileName(project.gitProfileId)}</span>}
    </span>
  );
}

export function Projects() {
  const q = useQuery("projects", api.projects);
  const [selectedPath, setSelectedPath] = useState<string | null>(null);
  const [openError, setOpenError] = useState<string | null>(null);
  const git = useQuery("git", api.git);
  const { busy, run } = useAction();
  const form = useFormDialog();
  const profiles = git.data?.profiles ?? [];
  const profileName = (id: string) => profiles.find((p) => p.id === id)?.name ?? id;
  const change = (action: () => Promise<unknown>, success: string) => void run(action, success, ["projects", "git", "overview"]);

  const data = q.data;
  const selected = data?.projects.find((p) => p.path === selectedPath) ?? data?.projects[0] ?? null;

  // Git details are only requested for the selected Git repository; selecting
  // a non-Git project resolves locally without ever calling the backend.
  const details = useQuery(`projects:details:${selected?.path ?? "none"}`, () =>
    selected?.isGit ? api.projectDetails(selected.path) : Promise.resolve(null),
  );
  const repoStatus = details.data ?? null;

  const select = (path: string) => {
    setSelectedPath(path);
    setOpenError(null);
  };

  const openFolder = async (path: string) => {
    setOpenError(null);
    try {
      await api.openPath(path);
    } catch (err) {
      setOpenError(AppError.from(err).message);
    }
  };

  const refresh = () => {
    void q.refresh();
    void details.refresh();
  };

  const addWorkspace = () =>
    form.open({
      title: "New workspace",
      description: "Creates a folder inside the primary workspace root and registers it.",
      fields: [{ name: "name", label: "Folder name" }],
      submitLabel: "Create",
      validate: (v) => (String(v.name).trim() ? null : "Enter a folder name."),
      onSubmit: (v) => change(() => api.createWorkspace(String(v.name)), "Workspace created."),
    });
  const registerWorkspace = () =>
    form.open({
      title: "Add existing folder",
      description: "Registers a folder as a workspace. Its files are not changed.",
      fields: [
        { name: "path", label: "Full folder path" },
        { name: "name", label: "Name (optional)" },
      ],
      submitLabel: "Register",
      validate: (v) => (String(v.path).startsWith("/") ? null : "Enter the full path, starting with /."),
      onSubmit: (v) => change(() => api.registerWorkspace(String(v.path), String(v.name)), "Workspace registered."),
    });
  const changeRoot = () =>
    form.open({
      title: "Primary workspace root",
      description: "DevPilot scans this folder for projects and creates new workspaces inside it.",
      fields: [{ name: "path", label: "Full folder path", initial: data?.roots.find((r) => r.primary)?.path ?? "" }],
      submitLabel: "Save",
      validate: (v) => (String(v.path).trim() ? null : "Enter a folder path."),
      onSubmit: (v) => change(() => api.setWorkspaceRoot(String(v.path)), "Workspace root saved."),
    });
  const assign = (project: Project) =>
    form.open({
      title: `Git profile for ${project.name}`,
      description: "Saved in DevPilot. Use “Write Git & SSH config” on the Git & SSH page to apply it to Git.",
      fields: [
        {
          name: "profile",
          label: "Profile",
          type: "select",
          initial: project.gitProfileId ?? "",
          options: [{ value: "", label: "No profile" }, ...profiles.map((p) => ({ value: p.id, label: p.name }))],
        },
      ],
      submitLabel: "Save",
      onSubmit: (v) => change(() => api.assignProfile(project.path, String(v.profile) || null), "Profile assignment saved."),
    });
  const launch = (project: Project) =>
    form.open({
      title: `Open ${project.name} in an agent`,
      description: "Opens a terminal in this folder and starts the agent.",
      fields: [{ name: "agent", label: "Agent", type: "select", options: AGENT_CHOICES }],
      submitLabel: "Open",
      onSubmit: (v) => change(() => api.launchAgent(project.path, String(v.agent)), "Terminal opened."),
    });
  const applyIdentity = (project: Project) =>
    form.open({
      title: `Apply identity to ${project.name}`,
      description: "Sets this repository's user.name and user.email. The current config is backed up first.",
      fields: [
        {
          name: "profile",
          label: "Profile",
          type: "select",
          initial: project.gitProfileId ?? profiles[0]?.id ?? "",
          options: profiles.map((p) => ({ value: p.id, label: `${p.name} <${p.email}>` })),
        },
      ],
      submitLabel: "Apply",
      onSubmit: (v) =>
        void run(() => api.applyRepoIdentity(project.path, String(v.profile)), "Identity applied and verified.", ["projects", "git", "backups"]),
    });

  return (
    <>
      {form.dialog}
      <PageHeader
        title="Projects"
        description="Workspace roots, discovered repositories and registered workspaces."
        actions={
          <div className="action-row">
            <Button onClick={addWorkspace} disabled={busy}>New workspace</Button>
            <Button onClick={registerWorkspace} disabled={busy}>Add existing folder</Button>
            <Button onClick={changeRoot} disabled={busy}>Change root</Button>
            <RefreshButton onClick={refresh} refreshing={q.refreshing || q.loading || details.refreshing} />
          </div>
        }
      />
      {q.error && <ErrorState error={q.error} onRetry={refresh} />}

      {q.loading && (
        <Card>
          <SkeletonRows rows={5} />
        </Card>
      )}

      {data && data.roots.length > 0 && (
        <Card title="Workspace roots" subtitle="Directories DevPilot scans for repositories.">
          <div className="list">
            {data.roots.map((root) => (
              <div key={root.path} className="list-row root-row">
                <div className="grow">
                  <div className="row-title mono selectable">{root.path}</div>
                  <div className="row-sub">
                    {root.primary ? "Primary root" : "Additional root"}
                    {root.gitProfileId ? ` · Git profile ${profileName(root.gitProfileId)}` : " · No Git profile assigned"}
                  </div>
                </div>
                <span className="tag-row">
                  {root.primary && <span className="tag">Primary</span>}
                  <StatusBadge health={root.exists ? "ok" : "error"}>{root.exists ? "Exists" : "Not found"}</StatusBadge>
                </span>
              </div>
            ))}
          </div>
        </Card>
      )}

      {data && data.projects.length === 0 && (
        <Card>
          <EmptyState icon={<FolderGit2 size={20} />} title="No projects found">
            No discovered repositories or registered workspaces were found under the workspace roots above.
          </EmptyState>
        </Card>
      )}

      {data && data.projects.length > 0 && (
        <div className="projects-layout">
          <Card title="Projects" subtitle={`${data.projects.length} found`}>
            <div className="list" role="group" aria-label="Projects">
              {data.projects.map((project) => (
                <button
                  key={project.path}
                  type="button"
                  aria-pressed={selected?.path === project.path}
                  className="list-row project-row"
                  onClick={() => select(project.path)}
                >
                  <span className="grow">
                    <span className="row-title">{project.name}</span>
                    <span className="row-sub mono">{project.path}</span>
                  </span>
                  <ProjectTags project={project} profileName={profileName} />
                </button>
              ))}
            </div>
          </Card>

          <Card className="project-details-card" title={selected?.name ?? "Project details"} subtitle={selected?.path}>
            {selected ? (
              <div className="card-pad project-details">
                <div className="details-actions">
                  <ProjectTags project={selected} profileName={profileName} />
                  <Button icon={<FolderOpen size={14} />} onClick={() => void openFolder(selected.path)}>
                    Open folder
                  </Button>
                </div>
                <div className="action-row">
                  <Button onClick={() => launch(selected)} disabled={busy}>Open in agent</Button>
                  <Button onClick={() => assign(selected)} disabled={busy}>Assign Git profile</Button>
                  {selected.isGit && (
                    <Button onClick={() => applyIdentity(selected)} disabled={busy || profiles.length === 0}>Apply identity to repo</Button>
                  )}
                  {!selected.hasSerena && (
                    <Button
                      disabled={busy}
                      onClick={() =>
                        form.open({
                          title: `Initialize Serena in ${selected.name}`,
                          command: "serena project generate-yml",
                          submitLabel: "Run",
                          onSubmit: () => change(() => api.serenaInit(selected.path), "Serena task started."),
                        })
                      }
                    >
                      Initialize Serena
                    </Button>
                  )}
                  {selected.workspaceId && (
                    <Button
                      disabled={busy}
                      onClick={() =>
                        form.open({
                          title: `Unregister ${selected.name}?`,
                          description: "Removes it from DevPilot only. No files are deleted.",
                          submitLabel: "Unregister",
                          onSubmit: () => change(() => api.unregisterWorkspace(selected.workspaceId!), "Workspace unregistered."),
                        })
                      }
                    >
                      Unregister
                    </Button>
                  )}
                </div>
                {openError && (
                  <Callout tone="error" title="Could not open the folder">
                    {openError}
                  </Callout>
                )}
                <dl className="facts">
                  <dt>Type</dt>
                  <dd>{selected.workspaceId ? "Registered workspace" : "Discovered project"}</dd>
                  <dt>Git repository</dt>
                  <dd>{selected.isGit ? "Yes" : "No"}</dd>
                  <dt>Git profile</dt>
                  <dd className="selectable">{selected.gitProfileId ? profileName(selected.gitProfileId) : "—"}</dd>
                  <dt>Serena</dt>
                  <dd>{selected.hasSerena ? "Present" : "Not present"}</dd>
                  <dt>Workspace root</dt>
                  <dd className="mono selectable">{selected.root ?? "—"}</dd>
                </dl>

                {selected.isGit && details.loading && <SkeletonRows rows={3} />}
                {selected.isGit && details.error && <ErrorState error={details.error} onRetry={() => void details.refresh()} />}
                {selected.isGit && !details.loading && !details.error && !repoStatus && (
                  <Callout tone="attention" title="Git status unavailable">
                    Git details could not be read for this repository.
                  </Callout>
                )}
                {selected.isGit && repoStatus && (
                  <dl className="facts">
                    <dt>Branch</dt>
                    <dd className="mono selectable">{repoStatus.branch ?? "—"}</dd>
                    <dt>Upstream</dt>
                    <dd className="mono selectable">{repoStatus.upstream ?? "—"}</dd>
                    <dt>Ahead / behind</dt>
                    <dd>{repoStatus.ahead} ahead · {repoStatus.behind} behind</dd>
                    <dt>Changed</dt>
                    <dd>{repoStatus.changed}</dd>
                    <dt>Untracked</dt>
                    <dd>{repoStatus.untracked}</dd>
                    <dt>Git user name</dt>
                    <dd className="selectable">{repoStatus.userName ?? "—"}</dd>
                    <dt>Git user email</dt>
                    <dd className="selectable">{repoStatus.userEmail ?? "—"}</dd>
                  </dl>
                )}
                {!selected.isGit && (
                  <Callout tone="info" title="Not a Git repository">
                    Git details are only loaded for Git repositories.
                  </Callout>
                )}
              </div>
            ) : (
              <EmptyState icon={<FolderGit2 size={20} />} title="Select a project">
                Choose a project to see its details.
              </EmptyState>
            )}
          </Card>
        </div>
      )}
    </>
  );
}
