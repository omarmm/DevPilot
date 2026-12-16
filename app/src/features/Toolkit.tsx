import { useMemo } from "react";
import { ExternalLink, Wrench } from "lucide-react";
import { Card, Callout, ErrorState, PageHeader, RefreshButton, SkeletonRows, StatusBadge } from "../components/ui";
import { api } from "../lib/ipc";
import { useQuery } from "../lib/query";
import type { Health, ToolStatus } from "../lib/types";

const AGENT_NAMES: Record<string, string> = {
  claude: "Claude Code",
  opencode: "OpenCode",
  codex: "Codex CLI",
  copilot: "GitHub Copilot CLI",
};

function ToolCard({ tool }: { tool: ToolStatus }) {
  const configuredNames = tool.configuredIn.map((id) => AGENT_NAMES[id] ?? id);
  return (
    <Card
      title={<span className="inline-title"><Wrench size={16} /> {tool.name}</span>}
      subtitle={tool.purpose}
      actions={<StatusBadge health={tool.health}>{tool.label}</StatusBadge>}
    >
      <div className="card-pad project-details">
        <dl className="facts">
          <dt>Command</dt>
          <dd className="mono">{tool.command}</dd>
          <dt>Executable</dt>
          <dd className="mono selectable">{tool.binary.path ?? "No standalone executable detected"}</dd>
          <dt>Version</dt>
          <dd className="mono">{tool.binary.version ?? "Not reported"}</dd>
          <dt>Runtime prerequisite</dt>
          <dd>{tool.install.requires} · {tool.installerAvailable ? "Available" : "Not detected"}</dd>
          <dt>Agent configuration</dt>
          <dd>{configuredNames.length ? configuredNames.join(", ") : "No supported declaration detected"}</dd>
        </dl>
        <div className="details-actions">
          <span className="row-sub">Project documentation</span>
          <a className="btn btn-sm" href={tool.docs} target="_blank" rel="noreferrer">
            Documentation <ExternalLink size={13} />
          </a>
        </div>
      </div>
    </Card>
  );
}

function workerHealth(port: number | null): Health {
  return port === null ? "missing" : "ok";
}

export function Toolkit() {
  const q = useQuery("toolkit", api.toolkit);
  const data = q.data;
  const installed = useMemo(() => data?.tools.filter((tool) => tool.health === "ok").length ?? 0, [data]);
  const configured = useMemo(() => data?.tools.filter((tool) => tool.configuredIn.length > 0).length ?? 0, [data]);

  return (
    <>
      <PageHeader
        title="Developer Toolkit"
        description="Local developer utilities, executable versions, agent declarations and claude-mem worker discovery. Read-only — DevPilot does not install, update or change tool configuration here."
        actions={<RefreshButton onClick={() => void q.refresh()} refreshing={q.refreshing || q.loading} />}
      />
      {q.error && <ErrorState error={q.error} onRetry={() => void q.refresh()} />}
      {q.loading && <Card><SkeletonRows rows={4} /></Card>}
      {data && (
        <>
          <div className="stats">
            <div className="card stat"><div className="stat-value">{data.tools.length}</div><div className="stat-label">Catalogued tools</div></div>
            <div className="card stat"><div className="stat-value">{installed}</div><div className="stat-label">Available / detected</div></div>
            <div className="card stat"><div className="stat-value">{configured}</div><div className="stat-label">Declared in agents</div></div>
            <div className="card stat"><div className="stat-value">{data.npxAvailable ? "Yes" : "No"}</div><div className="stat-label">npx available</div></div>
          </div>
          <Callout tone="info" title="Discovery is not configuration health">
            An agent declaration means a supported local configuration marker was found. It does not prove the tool can authenticate, connect or run successfully. ccusage may be available on demand through npx without a global executable.
          </Callout>
          <div className="tiles">
            {data.tools.map((tool) => <ToolCard key={tool.id} tool={tool} />)}
          </div>
          <Card
            title="claude-mem worker"
            subtitle="Local data directory and loopback health probe."
            actions={<StatusBadge health={workerHealth(data.claudeMem.workerPort)}>{data.claudeMem.workerPort === null ? "Worker not responding" : "Worker healthy"}</StatusBadge>}
          >
            <div className="card-pad project-details">
              <dl className="facts">
                <dt>Data directory</dt>
                <dd className="mono selectable">{data.claudeMem.dataDir}</dd>
                <dt>Data present</dt>
                <dd>{data.claudeMem.dataPresent ? "Yes" : "No"}</dd>
                <dt>Worker port</dt>
                <dd className="mono">{data.claudeMem.workerPort ?? "No healthy worker detected"}</dd>
                <dt>Worker version</dt>
                <dd className="mono">{data.claudeMem.workerVersion ?? "Not reported"}</dd>
              </dl>
              <p className="row-sub">Health is reported only when a local 127.0.0.1 health endpoint responds with status “ok”. No remote host is contacted.</p>
            </div>
          </Card>
        </>
      )}
      {data?.tools.length === 0 && <Card><div className="card-pad"><p>No developer tools are in the supported catalogue.</p></div></Card>}
    </>
  );
}
