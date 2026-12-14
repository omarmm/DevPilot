import { useState } from "react";
import { FolderGit2, FolderOpen } from "lucide-react";
import { Button, Callout, Card, EmptyState, ErrorState, PageHeader, RefreshButton, SkeletonRows, StatusBadge } from "../components/ui";
import { api, AppError } from "../lib/ipc";
import { useQuery } from "../lib/query";
import type { Project } from "../lib/types";

function ProjectTags({ project }: { project: Project }) {
  return (
    <span className="tag-row">
      <span className="tag">{project.isGit ? "Git" : "Not a repository"}</span>
      <span className="tag">{project.workspaceId ? "Registered workspace" : "Discovered project"}</span>
      {project.hasSerena && <span className="tag">Serena</span>}
      {project.gitProfileId && <span className="tag">{project.gitProfileId}</span>}
    </span>
  );
}

export function Projects() {
  const q = useQuery("projects", api.projects);
  const [selectedPath, setSelectedPath] = useState<string | null>(null);
  const [openError, setOpenError] = useState<string | null>(null);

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

  return (
    <>
      <PageHeader
        title="Projects"
        description="Workspace roots, discovered repositories and registered workspaces. Read-only — projects are not created or changed here."
        actions={<RefreshButton onClick={refresh} refreshing={q.refreshing || q.loading || details.refreshing} />}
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
                    {root.gitProfileId ? ` · Git profile ${root.gitProfileId}` : " · No Git profile assigned"}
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
                  <ProjectTags project={project} />
                </button>
              ))}
            </div>
          </Card>

          <Card className="project-details-card" title={selected?.name ?? "Project details"} subtitle={selected?.path}>
            {selected ? (
              <div className="card-pad project-details">
                <div className="details-actions">
                  <ProjectTags project={selected} />
                  <Button icon={<FolderOpen size={14} />} onClick={() => void openFolder(selected.path)}>
                    Open folder
                  </Button>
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
                  <dd className="mono selectable">{selected.gitProfileId ?? "—"}</dd>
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
