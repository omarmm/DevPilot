import { Archive, FolderOpen, ShieldCheck } from "lucide-react";
import { Button, Callout, Card, EmptyState, ErrorState, PageHeader, RefreshButton, SkeletonRows } from "../components/ui";
import { api } from "../lib/ipc";
import { useQuery } from "../lib/query";

function formatBackupDate(id: string): string {
  const match = /^(\d{4})(\d{2})(\d{2})-(\d{2})(\d{2})(\d{2})/.exec(id);
  if (!match) return id;
  const [, year, month, day, hour, minute, second] = match;
  const date = new Date(Number(year), Number(month) - 1, Number(day), Number(hour), Number(minute), Number(second));
  return Number.isNaN(date.getTime()) ? id : new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" }).format(date);
}

export function BackupMigration() {
  const backups = useQuery("backups", api.backups);
  const info = useQuery("app-info", api.appInfo);
  const latest = backups.data?.[0];

  return (
    <>
      <PageHeader
        title="Backup & Migration"
        description="Discover existing safety backups and review what the workstation migration format includes. Read-only — no backup, export, import or restore is performed here."
        actions={<RefreshButton onClick={() => void backups.refresh()} refreshing={backups.refreshing || backups.loading} />}
      />
      {backups.error && <ErrorState error={backups.error} onRetry={() => void backups.refresh()} />}
      {backups.loading && <Card><SkeletonRows rows={3} /></Card>}
      {backups.data && (
        <>
          <div className="stats">
            <div className="card stat"><div className="stat-value">{backups.data.length}</div><div className="stat-label">Local safety backups</div></div>
            <div className="card stat"><div className="stat-value">{backups.data.reduce((sum, item) => sum + (item.files ?? 0), 0)}</div><div className="stat-label">Recorded files in readable manifests</div></div>
            <div className="card stat"><div className="stat-value">{latest ? formatBackupDate(latest.id) : "—"}</div><div className="stat-label">Latest backup</div></div>
            <div className="card stat"><div className="stat-value">v1</div><div className="stat-label">Migration bundle format</div></div>
          </div>
          {info.data && (
            <Card title="Local backup location" subtitle="Existing safety backups created by the classic app and DevPilot.">
              <div className="settings-row">
                <FolderOpen size={17} color="var(--text-muted)" />
                <div className="grow"><div className="row-title">Backup directory</div><div className="row-sub mono selectable">{info.data.backupDir}</div></div>
                <Button size="sm" onClick={() => void api.openPath(info.data!.backupDir)}>Open folder</Button>
              </div>
            </Card>
          )}
          <Card title="Existing safety backups" subtitle="Newest first. Inventory is read from local manifests; this page does not create or modify backup files.">
            {backups.data.length === 0 ? (
              <EmptyState icon={<Archive size={22} />} title="No recorded backups found">
                The backup directory may be empty or may not exist yet. This inventory does not create one.
              </EmptyState>
            ) : (
              <div className="list">
                {backups.data.map((backup) => (
                  <div className="list-row" key={backup.id}>
                    <div className="list-icon"><Archive size={16} /></div>
                    <div className="grow" style={{ minWidth: 0 }}>
                      <div className="row-title">{formatBackupDate(backup.id)}</div>
                      <div className="row-sub">{backup.files === null ? "File count unknown" : `${backup.files} recorded files`} · {backup.manifestStatus === "valid" ? (backup.items.length ? backup.items.join(", ") : "No copied file entries") : `Manifest ${backup.manifestStatus}`}</div>
                      <div className="row-sub mono selectable">{backup.path}</div>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </Card>
        </>
      )}
      <Card title="Workstation migration coverage" subtitle="Documented scope of the existing v1 portable bundle format.">
        <div className="list">
          <div className="list-row"><ShieldCheck size={17} /><div className="grow"><div className="row-title">Configuration and workspace settings</div><div className="row-sub">DevPilot config, Git profiles, global Git config, SSH config and supported agent/tool configuration files.</div></div></div>
          <div className="list-row"><ShieldCheck size={17} /><div className="grow"><div className="row-title">Project folders — opt-in</div><div className="row-sub">Projects directly under the configured Workspace Root, including Git history. Dependencies, build outputs and caches are excluded.</div></div></div>
          <div className="list-row"><ShieldCheck size={17} /><div className="grow"><div className="row-title">Path and secret handling</div><div className="row-sub">Home paths are rewritten on import. Secret-like configuration values are redacted in the bundle and destination secrets are preserved.</div></div></div>
        </div>
      </Card>
      <Card title="Backup retention" subtitle="Planned management capability — not active in this discovery phase.">
        <div className="card-pad">
          <p className="row-sub">You will be able to manually delete selected old safety backups to free disk space. Deletion will require an explicit confirmation showing the backup date, location and recorded contents. DevPilot will not automatically delete backups or apply a retention policy without your instruction.</p>
        </div>
      </Card>
      <Callout tone="attention" title="Items not included in a portable migration">
        Private SSH keys, credential stores and tokens, .env files, shell startup files, database data directories, installed OS packages and binaries are excluded. Private SSH keys must be transferred separately and securely.
      </Callout>
      <Callout tone="info" title="Discovery boundary">
        Bundle preview, export, import, restore, safety-backup creation and conflict resolution are not available in this phase. They remain deferred until the Action Layer is authorized and implemented.
      </Callout>
    </>
  );
}
