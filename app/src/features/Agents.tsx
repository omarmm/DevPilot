import { useMemo } from "react";
import { Bot, ExternalLink, PlugZap } from "lucide-react";
import { Card, Callout, ErrorState, PageHeader, RefreshButton, SkeletonRows, StatusBadge } from "../components/ui";
import { api } from "../lib/ipc";
import { useQuery } from "../lib/query";
import type { AgentConfigFile, AgentStatus, Health, Integration } from "../lib/types";

function toneFor(health: Health): "ok" | "attention" | "error" | "info" {
  if (health === "ok") return "ok";
  if (health === "error") return "error";
  if (health === "missing" || health === "attention") return "attention";
  return "info";
}

function IntegrationRow({ integration }: { integration: Integration }) {
  return (
    <div className="list-row">
      <div className="grow">
        <div className="row-title">{integration.tool}</div>
        <div className="row-sub">{integration.detail}</div>
        <div className="mono row-sub selectable">{integration.path}</div>
      </div>
      <StatusBadge health={integration.health}>{integration.label}</StatusBadge>
    </div>
  );
}

function configHealth(file: AgentConfigFile): Health {
  if (file.readable) return "ok";
  if (file.symlink || file.exists) return "attention";
  return "missing";
}

function AgentCard({ agent }: { agent: AgentStatus }) {
  return (
    <Card
      title={<span className="inline-title"><Bot size={16} /> {agent.name}</span>}
      subtitle={agent.vendor}
      actions={<StatusBadge health={agent.health}>{agent.label}</StatusBadge>}
    >
      <div className="card-pad project-details">
        <dl className="facts">
          <dt>Command</dt>
          <dd className="mono">{agent.command}</dd>
          <dt>Executable</dt>
          <dd className="mono selectable">{agent.binary.path ?? "Not found on PATH or supported user bin directories"}</dd>
          <dt>Version</dt>
          <dd className="mono">{agent.binary.version ?? "Not available"}</dd>
          <dt>Installation</dt>
          <dd>{agent.binary.path ? "Executable detected" : "No executable detected"}</dd>
        </dl>
        {agent.note && <Callout tone="info">{agent.note}</Callout>}
        <div className="details-actions">
          <span className="row-sub">Vendor documentation</span>
          <a className="btn btn-sm" href={agent.docs} target="_blank" rel="noreferrer">
            Documentation <ExternalLink size={13} />
          </a>
        </div>
        <div>
          <div className="section-label">Global configuration files ({agent.configFiles.length})</div>
          {agent.configFiles.length > 0 ? (
            <div className="list">
              {agent.configFiles.map((file) => (
                <div className="list-row" key={file.path}>
                  <div className="grow">
                    <div className="row-title">{file.format}</div>
                    <div className="mono row-sub selectable">{file.path}</div>
                    <div className="row-sub">{file.detail}</div>
                  </div>
                  <StatusBadge health={configHealth(file)}>{file.label}</StatusBadge>
                </div>
              ))}
            </div>
          ) : (
            <p className="card-subtitle">No global configuration location is currently catalogued for this agent.</p>
          )}
        </div>
        <div>
          <div className="section-label"><PlugZap size={14} /> Detected integrations ({agent.integrations.length})</div>
          {agent.integrations.length > 0 ? (
            <div className="list">
              {agent.integrations.map((integration) => (
                <IntegrationRow key={`${integration.agent}:${integration.tool}:${integration.path}`} integration={integration} />
              ))}
            </div>
          ) : (
            <p className="card-subtitle">No supported integration declarations detected.</p>
          )}
        </div>
      </div>
    </Card>
  );
}

export function Agents() {
  const q = useQuery("agents", api.agents);
  const data = q.data;
  const installed = useMemo(() => data?.agents.filter((agent) => agent.binary.path !== null).length ?? 0, [data]);

  return (
    <>
      <PageHeader
        title="AI Agents"
        description="Installed coding agents, executable versions and locally detected integration declarations. Read-only — DevPilot does not install, launch or change agent configuration here."
        actions={<RefreshButton onClick={() => void q.refresh()} refreshing={q.refreshing || q.loading} />}
      />
      {q.error && <ErrorState error={q.error} onRetry={() => void q.refresh()} />}
      {q.loading && <Card><SkeletonRows rows={5} /></Card>}
      {data && (
        <>
          <div className="stats">
            <div className="card stat"><div className="stat-value">{data.agents.length}</div><div className="stat-label">Catalogued agents</div></div>
            <div className="card stat"><div className="stat-value">{installed}</div><div className="stat-label">Executables detected</div></div>
            <div className="card stat"><div className="stat-value">{data.agents.reduce((sum, agent) => sum + agent.integrations.filter((item) => item.health === "ok").length, 0)}</div><div className="stat-label">Configured integrations</div></div>
            <div className="card stat"><div className="stat-value">{data.agents.reduce((sum, agent) => sum + agent.integrations.length, 0)}</div><div className="stat-label">Integration checks</div></div>
          </div>
          <Callout tone="info" title="Configuration is not connectivity">
            An integration marked Configured means a supported local declaration or plugin marker was found. It does not prove that an MCP server is running, authenticated or reachable.
          </Callout>
          <div className="tiles">
            {data.agents.map((agent) => <AgentCard key={agent.id} agent={agent} />)}
          </div>
          {!data.curlAvailable && (
            <Callout tone="attention" title="curl is unavailable">
              Agent discovery still works, but curl-dependent setup workflows are unavailable. Setup actions are intentionally outside this read-only phase.
            </Callout>
          )}
        </>
      )}
      {data?.agents.length === 0 && <Card><div className="card-pad"><p>No agents are in the supported catalogue.</p></div></Card>}
    </>
  );
}
