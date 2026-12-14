import { useMemo } from "react";
import { Database } from "lucide-react";
import { Callout, Card, EmptyState, ErrorState, PageHeader, RefreshButton, SkeletonRows, StatusBadge } from "../components/ui";
import { api } from "../lib/ipc";
import { useQuery } from "../lib/query";
import type { ServerStatus } from "../lib/types";

function ServerCard({ server, nameById }: { server: ServerStatus; nameById: Map<string, string> }) {
  const conflictNames = server.conflicts.map((id) => nameById.get(id) ?? id);
  return (
    <Card padded className="server-card">
      <div className="server-head">
        <h2 className="card-title">{server.name}</h2>
        <StatusBadge health={server.health}>{server.label}</StatusBadge>
      </div>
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
    </Card>
  );
}

export function Databases() {
  const q = useQuery("databases", api.databases);
  const data = q.data;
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
        description="Installed database servers, services and unmanaged processes. Read-only — nothing is changed from this page."
        actions={<RefreshButton onClick={q.refresh} refreshing={q.refreshing || q.loading} />}
      />
      {q.error && <ErrorState error={q.error} onRetry={q.refresh} />}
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
        <div className="tiles">
          {data.servers.map((server) => (
            <ServerCard key={server.id} server={server} nameById={nameById} />
          ))}
        </div>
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
    </>
  );
}
