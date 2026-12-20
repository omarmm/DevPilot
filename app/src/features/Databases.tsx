import { useMemo, useState } from "react";
import { Database } from "lucide-react";
import { useFormDialog, useTaskBusy } from "../components/actions";
import { Button, Callout, Card, EmptyState, ErrorState, ExpandList, ExpandRow, PageHeader, RefreshButton, SkeletonRows, StatusBadge, TaskInline, useAccordion } from "../components/ui";
import { api } from "../lib/ipc";
import { useQuery } from "../lib/query";
import { useTasks } from "../lib/tasks";
import type { ServerStatus, ServiceAction } from "../lib/types";

interface ServerActions {
  busy: boolean;
  install: (server: ServerStatus) => void;
  service: (server: ServerStatus, action: ServiceAction) => void;
  access: (server: ServerStatus) => void;
}

const SERVICE_LABELS: Record<ServiceAction, string> = { start: "Start", stop: "Stop", restart: "Restart", enable: "Enable at boot", disable: "Disable at boot" };

function serviceActions(server: ServerStatus): ServiceAction[] {
  if (!server.installedVersion || !server.unitLoaded) return [];
  return [...(server.active === "active" ? (["restart", "stop"] as const) : (["start"] as const)), server.enabled === "enabled" ? "disable" : "enable"];
}

function ServerCard({ server, nameById, actions, open, onToggle }: { server: ServerStatus; nameById: Map<string, string>; actions: ServerActions; open: boolean; onToggle: () => void }) {
  const conflictNames = server.conflicts.map((id) => nameById.get(id) ?? id);
  return (
    <ExpandRow
      title={server.name}
      summary={`Port ${server.port}${server.installedVersion ? ` · ${server.installedVersion}` : ""}${server.blockers.length ? " · blocked" : ""}`}
      badge={<StatusBadge health={server.health}>{server.label}</StatusBadge>}
      open={open}
      onToggle={onToggle}
    >
      <dl className="facts">
        <dt>Package</dt>
        <dd className="mono selectable">{server.package}</dd>
        <dt>Service</dt>
        <dd className="mono selectable">{server.service}</dd>
        <dt>Enabled</dt>
        <dd>{server.enabled}</dd>
        <dt>Active</dt>
        <dd>{server.active}</dd>
        <dt>Port</dt>
        <dd>{server.port}</dd>
        <dt>Installed version</dt>
        <dd className="mono selectable">{server.installedVersion ?? "—"}</dd>
        <dt>Candidate version</dt>
        <dd className="mono selectable">{server.candidateVersion ?? "—"}</dd>
        <dt>Conflicts</dt>
        <dd>{conflictNames.length > 0 ? conflictNames.join(", ") : "None"}</dd>
      </dl>
      {server.blockers.length > 0 && (
        <div className="server-blockers">
          <p className="section-label">Blockers</p>
          <ul>
            {server.blockers.map((blocker) => (
              <li key={blocker}>{blocker}</li>
            ))}
          </ul>
        </div>
      )}
      <div className="action-row">
        <Button size="sm" disabled={actions.busy} aria-label={`${server.installedVersion ? "Update" : "Install"} ${server.name}`} onClick={() => actions.install(server)}>
          {server.installedVersion ? "Update" : "Install"}
        </Button>
        {serviceActions(server).map((a) => (
          <Button key={a} size="sm" disabled={actions.busy} aria-label={`${SERVICE_LABELS[a]} ${server.name}`} onClick={() => actions.service(server, a)}>{SERVICE_LABELS[a]}</Button>
        ))}
        {server.canConfigureAccess && <Button size="sm" variant="primary" disabled={actions.busy} aria-label={`Create account on ${server.name}`} onClick={() => actions.access(server)}>Create account</Button>}
      </div>
    </ExpandRow>
  );
}

export function Databases() {
  const q = useQuery("databases", api.databases);
  const data = q.data;
  const form = useFormDialog();
  const tasks = useTasks();
  const busy = useTaskBusy("apt", "database");
  const [taskId, setTaskId] = useState<number | null>(null);
  const acc = useAccordion();
  const start = (begin: () => Promise<number>) => void tasks.start(begin).then(setTaskId);
  const actions: ServerActions = {
    busy,
    install: (s) =>
      form.open({
        title: `${s.installedVersion ? "Update" : "Install"} ${s.name}?`,
        description: "The package may create a data directory and start its service.",
        command: `pkexec apt-get install -y ${s.installedVersion ? "--only-upgrade " : ""}${s.package}`,
        submitLabel: s.installedVersion ? "Update" : "Install",
        onSubmit: () => start(() => api.installDatabase(s.id)),
      }),
    service: (s, action) =>
      form.open({
        title: `${SERVICE_LABELS[action]} ${s.name}?`,
        command: `pkexec systemctl ${action} ${s.service}`,
        submitLabel: SERVICE_LABELS[action],
        danger: action === "stop" || action === "disable",
        onSubmit: () => start(() => api.databaseService(s.id, action)),
      }),
    access: (s) => {
      const redis = s.engine === "redis";
      form.open({
        title: `Create a ${s.name} account`,
        description: "A new local account with limited privileges. Existing accounts are never changed and the password is not saved.",
        fields: [
          { name: "username", label: "Username", initial: "devpilot_app" },
          { name: "password", label: "Password (12–128 characters)", type: "password" },
          { name: "confirm", label: "Confirm password", type: "password" },
          redis
            ? { name: "scope", label: "Allowed key pattern", initial: "app:*" }
            : { name: "scope", label: "Existing database name", initial: "app_db", help: "The database must already exist." },
        ],
        submitLabel: "Create account",
        validate: (v) => (v.password !== v.confirm ? "The passwords do not match." : String(v.password).length < 12 ? "Use at least 12 characters." : null),
        onSubmit: (v) => start(() => api.createDatabaseAccess(s.id, String(v.username), String(v.password), String(v.scope))),
      });
    },
  };
  const nameById = useMemo(() => new Map((data?.servers ?? []).map((s) => [s.id, s.name])), [data]);
  const counts = useMemo(() => {
    const servers = data?.servers ?? [];
    return {
      servers: servers.length,
      running: servers.filter((s) => s.active === "active").length,
      installed: servers.filter((s) => s.installedVersion !== null).length,
      unmanaged: data?.unmanaged.length ?? 0,
    };
  }, [data]);

  return (
    <>
      <PageHeader
        title="Databases"
        description="Database servers, their services and accounts. Nothing changes until you confirm; manually started processes are never touched."
        actions={<RefreshButton onClick={q.refresh} refreshing={q.refreshing || q.loading} />}
      />
      {q.error && <ErrorState error={q.error} onRetry={q.refresh} />}
      <TaskInline task={tasks.byId(taskId)} onCancel={taskId ? () => void tasks.cancel(taskId) : undefined} />
      {data && !data.systemdAvailable && (
        <Callout tone="attention" title="Systemd is not available">
          Service state (active and enabled) cannot be read on this system. Package and process information below may still be shown.
        </Callout>
      )}

      {data && (
        <div className="stats">
          {([["Servers", counts.servers], ["Running", counts.running], ["Installed", counts.installed], ["Unmanaged processes", counts.unmanaged]] as const).map(([label, value]) => (
            <div className="card stat" key={label}>
              <div className="stat-value">{value}</div>
              <div className="stat-label">{label}</div>
            </div>
          ))}
        </div>
      )}

      {q.loading && (
        <Card>
          <SkeletonRows rows={4} />
        </Card>
      )}

      {data && data.servers.length === 0 && (
        <Card>
          <EmptyState icon={<Database size={20} />} title="No database servers found">
            DevPilot did not return any database servers on this system.
          </EmptyState>
        </Card>
      )}

      {data && data.servers.length > 0 && (
        <ExpandList label="Database servers">
          {data.servers.map((server) => (
            <ServerCard key={server.id} server={server} nameById={nameById} actions={actions} open={acc.isOpen(server.id)} onToggle={() => acc.toggle(server.id)} />
          ))}
        </ExpandList>
      )}

      {data && (
        <Card
          title="Unmanaged processes"
          subtitle={data.unmanaged.length > 0 ? "Database processes not managed by a systemd service above." : "No unmanaged database processes detected."}
        >
          {data.unmanaged.length > 0 && (
            <div className="list">
              {data.unmanaged.map((p) => (
                <div key={`${p.pid}-${p.binary}-${p.port}`} className="list-row unmanaged-row">
                  <div className="grow">
                    <div className="row-title">
                      {p.name} <span className="tag">PID {p.pid}</span>
                    </div>
                    <div className="row-sub mono selectable">{p.binary}</div>
                    {p.datadir && <div className="row-sub">Datadir: <span className="mono selectable">{p.datadir}</span></div>}
                    {p.socket && <div className="row-sub">Socket: <span className="mono selectable">{p.socket}</span></div>}
                  </div>
                  <span className="tag">Port {p.port}</span>
                </div>
              ))}
            </div>
          )}
        </Card>
      )}
      {form.dialog}
    </>
  );
}
