import { Fragment, useMemo, useState, type ReactNode } from "react";
import { ExternalLink, Wrench } from "lucide-react";
import { useAction, useFormDialog, useTaskBusy } from "../components/actions";
import { Button, Card, Callout, ErrorState, ExpandList, ExpandRow, PageHeader, RefreshButton, SkeletonRows, StatusBadge, useAccordion } from "../components/ui";
import { api } from "../lib/ipc";
import { useQuery } from "../lib/query";
import type { ClaudeMemAction, Health, SerenaAction, ToolStatus, UsageReport } from "../lib/types";

const AGENT_NAMES: Record<string, string> = {
  claude: "Claude Code",
  opencode: "OpenCode",
  codex: "Codex CLI",
  copilot: "GitHub Copilot CLI",
};

function ToolCard({ tool, actions, open, onToggle }: { tool: ToolStatus; actions: ReactNode; open: boolean; onToggle: () => void }) {
  const configuredNames = tool.configuredIn.map((id) => AGENT_NAMES[id] ?? id);
  return (
    <ExpandRow
      icon={<Wrench size={16} />}
      title={tool.name}
      summary={tool.purpose}
      badge={<StatusBadge health={tool.health}>{tool.label}</StatusBadge>}
      open={open}
      onToggle={onToggle}
    >
      <>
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
        <div className="action-row">{actions}</div>
        <div className="details-actions">
          <span className="row-sub">Project documentation</span>
          <a className="btn btn-sm" href={tool.docs} target="_blank" rel="noreferrer">
            Documentation <ExternalLink size={13} />
          </a>
        </div>
      </>
    </ExpandRow>
  );
}

function installCommand(tool: ToolStatus): string {
  const spec = tool.install;
  if (spec.kind === "vendorScript") return spec.command;
  if (spec.kind === "argv") return (tool.health === "ok" ? spec.upgrade : spec.install).join(" ");
  return spec.argv.join(" ");
}

function workerHealth(port: number | null): Health {
  return port === null ? "missing" : "ok";
}

export function Toolkit() {
  const q = useQuery("toolkit", api.toolkit);
  const data = q.data;
  const installed = useMemo(() => data?.tools.filter((tool) => tool.health === "ok").length ?? 0, [data]);
  const configured = useMemo(() => data?.tools.filter((tool) => tool.configuredIn.length > 0).length ?? 0, [data]);
  const { busy, run } = useAction();
  const form = useFormDialog();
  const acc = useAccordion();
  const working = useTaskBusy("toolkit") || busy;
  const [report, setReport] = useState<UsageReport | null>(null);
  const STALE = ["toolkit", "agents"];

  const install = (tool: ToolStatus) =>
    form.open({
      title: `${tool.health === "ok" ? "Update" : "Install"} ${tool.name}?`,
      command: installCommand(tool),
      submitLabel: "Run",
      onSubmit: () => void run(() => api.installTool(tool.id), "Installation started.", STALE),
    });
  const claudeMem = (action: ClaudeMemAction, title: string, args: string) =>
    form.open({
      title,
      description: "Opens a terminal. claude-mem asks its own questions there; DevPilot chooses nothing for you.",
      command: `npx --yes claude-mem ${args}`,
      submitLabel: "Open terminal",
      onSubmit: () => void run(() => api.claudeMem(action), "Terminal opened. Refresh when it finishes."),
    });
  const rtk = () =>
    form.open({
      title: "Set up RTK for an agent",
      description: "Backs up the agent's files, runs rtk init, then shows what RTK reports. Restart the agent afterwards.",
      fields: [
        {
          name: "client",
          label: "Agent",
          type: "select",
          options: ["claude", "opencode", "codex"].map((id) => ({ value: id, label: AGENT_NAMES[id]! })),
        },
      ],
      submitLabel: "Set up",
      onSubmit: (v) => void run(() => api.configureRtk(String(v.client)), "RTK setup started.", [...STALE, "backups"]),
    });
  const serena = (action: SerenaAction, title: string) =>
    form.open({
      title,
      description: "Edits only mcp.serena in OpenCode's opencode.json, after a backup. Restart OpenCode afterwards.",
      submitLabel: "Save",
      onSubmit: () => void run(() => api.serenaOpencode(action), "OpenCode config updated.", [...STALE, "backups"]),
    });
  const usage = (kind: string) => {
    setReport(null);
    void run(async () => setReport(await api.usageReport(kind)));
  };

  const actionsFor = (tool: ToolStatus) => {
    switch (tool.id) {
      case "claude-mem":
        return (
          <>
            <Button disabled={working} onClick={() => claudeMem("installClaudeCode", "Install claude-mem", "install")}>Set up for Claude Code</Button>
            <Button disabled={working} onClick={() => claudeMem("installOpenCode", "Install claude-mem for OpenCode", "install --ide opencode")}>Set up for OpenCode</Button>
            <Button disabled={working} onClick={() => claudeMem("disableTelemetry", "Disable claude-mem telemetry", "telemetry disable")}>Disable telemetry</Button>
          </>
        );
      default:
        return (
          <>
            <Button disabled={working || !tool.installerAvailable} onClick={() => install(tool)}>
              {tool.health === "ok" ? "Update" : "Install"}
            </Button>
            {tool.id === "rtk" && tool.health === "ok" && <Button disabled={working} onClick={rtk}>Set up for an agent</Button>}
            {tool.id === "serena" && (
              <>
                <Button disabled={working} onClick={() => serena("configure", "Add Serena to OpenCode?")}>Add to OpenCode</Button>
                <Button disabled={working} onClick={() => serena("enable", "Enable Serena in OpenCode?")}>Enable</Button>
                <Button disabled={working} onClick={() => serena("disable", "Disable Serena in OpenCode?")}>Disable</Button>
              </>
            )}
          </>
        );
    }
  };

  return (
    <>
      {form.dialog}
      <PageHeader
        title="Developer Toolkit"
        description="Local developer utilities, executable versions, agent declarations and claude-mem worker discovery."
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
          <ExpandList label="Tools">
            {data.tools.map((tool) => <ToolCard key={tool.id} tool={tool} actions={actionsFor(tool)} open={acc.isOpen(tool.id)} onToggle={() => acc.toggle(tool.id)} />)}
          </ExpandList>
          <ExpandList label="Reports and services">
          <ExpandRow title="Usage reports" summary="Read from your local agent logs by ccusage and RTK." open={acc.isOpen("usage")} onToggle={() => acc.toggle("usage")}>
            <>
              <div className="action-row">
                <Button disabled={busy} onClick={() => usage("daily")}>Daily</Button>
                <Button disabled={busy} onClick={() => usage("weekly")}>Weekly</Button>
                <Button disabled={busy} onClick={() => usage("session")}>Sessions</Button>
                <Button disabled={busy} onClick={() => usage("rtk")}>RTK savings</Button>
              </div>
              {report && (
                <>
                  <p className="row-sub mono selectable">{report.command}</p>
                  {report.summary ? (
                    <dl className="facts">
                      <dt>Rows</dt>
                      <dd>{report.summary.rows}</dd>
                      {Object.entries(report.summary.tokens).map(([name, value]) => (
                        <Fragment key={name}>
                          <dt>{name}</dt>
                          <dd>{value.toLocaleString("en-US")}</dd>
                        </Fragment>
                      ))}
                      <dt>Cost</dt>
                      <dd>{report.summary.costUsd === null ? "Unavailable, not zero" : `$${report.summary.costUsd.toFixed(4)} (as reported)`}</dd>
                    </dl>
                  ) : (
                    <pre className="command-preview selectable">{report.output}</pre>
                  )}
                </>
              )}
            </>
          </ExpandRow>
          <ExpandRow
            title="claude-mem worker"
            summary="Local data directory and loopback health probe."
            badge={<StatusBadge health={workerHealth(data.claudeMem.workerPort)}>{data.claudeMem.workerPort === null ? "Worker not responding" : "Worker healthy"}</StatusBadge>}
            open={acc.isOpen("worker")}
            onToggle={() => acc.toggle("worker")}
          >
            <>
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
            </>
          </ExpandRow>
          </ExpandList>
        </>
      )}
      {data?.tools.length === 0 && <Card><div className="card-pad"><p>No developer tools are in the supported catalogue.</p></div></Card>}
    </>
  );
}
