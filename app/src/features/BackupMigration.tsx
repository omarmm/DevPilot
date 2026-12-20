import { Archive, FolderOpen, ShieldCheck, Trash2 } from "lucide-react";
import { useState } from "react";
import { useAction, useFormDialog, useTaskBusy } from "../components/actions";
import { Button, Callout, Card, Dialog, EmptyState, ErrorState, PageHeader, RefreshButton, SkeletonRows, TaskInline } from "../components/ui";
import { api } from "../lib/ipc";
import { useQuery } from "../lib/query";
import { useTasks } from "../lib/tasks";
import type { BackupEntry } from "../lib/types";

function formatBackupDate(id: string): string {
  const match = /^(\d{4})(\d{2})(\d{2})-(\d{2})(\d{2})(\d{2})/.exec(id);
  if (!match) return id;
  const [, year, month, day, hour, minute, second] = match;
  const date = new Date(Number(year), Number(month) - 1, Number(day), Number(hour), Number(minute), Number(second));
  return Number.isNaN(date.getTime()) ? id : new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" }).format(date);
}

function describeContents(backup: BackupEntry): string {
  if (backup.manifestStatus !== "valid") return `Manifest ${backup.manifestStatus}`;
  return backup.items.length ? backup.items.join(", ") : "No copied file entries";
}

function DeleteBackupDialog({ backup, isLatest, onClose, onConfirm }: { backup: BackupEntry; isLatest: boolean; onClose: () => void; onConfirm: (confirmLatest: boolean, acknowledgeUnverified: boolean) => void }) {
  const [confirmLatest, setConfirmLatest] = useState(false);
  const [acknowledged, setAcknowledged] = useState(false);
  const unverified = backup.manifestStatus !== "valid";
  const blocked = (isLatest && !confirmLatest) || (unverified && !acknowledged);
  return (
    <Dialog
      open
      danger
      icon={<Trash2 size={18} />}
      title="Permanently delete this backup?"
      description="This cannot be undone. Only this backup set is removed."
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose} data-autofocus>Cancel</Button>
          <Button variant="danger" disabled={blocked} onClick={() => onConfirm(confirmLatest, acknowledged)}>Delete permanently</Button>
        </>
      }
    >
      <div className="row-title">{formatBackupDate(backup.id)}</div>
      <div className="row-sub mono selectable">{backup.path}</div>
      <div className="row-sub">{backup.files === null ? "File count unknown" : `${backup.files} recorded files`} · Manifest {backup.manifestStatus}</div>
      {backup.items.length > 0 && <div className="row-sub">{backup.items.join(", ")}</div>}
      {isLatest && (
        <Callout tone="attention" title="This is your newest recovery point">
          <label><input type="checkbox" checked={confirmLatest} onChange={(e) => setConfirmLatest(e.target.checked)} /> I understand I am deleting the latest backup</label>
        </Callout>
      )}
      {unverified && (
        <Callout tone="attention" title="The contents could not be fully inventoried">
          <label><input type="checkbox" checked={acknowledged} onChange={(e) => setAcknowledged(e.target.checked)} /> Delete it even though I cannot verify what is inside</label>
        </Callout>
      )}
    </Dialog>
  );
}

export function BackupMigration() {
  const backups = useQuery("backups", api.backups);
  const info = useQuery("app-info", api.appInfo);
  const latest = backups.data?.[0];
  const tasks = useTasks();
  const [selected, setSelected] = useState<BackupEntry | null>(null);
  const [taskId, setTaskId] = useState<number | null>(null);

  const remove = async (backup: BackupEntry, confirmLatest: boolean, acknowledgeUnverified: boolean) => {
    setSelected(null);
    const id = await tasks.start(() => api.deleteBackup(backup.id, confirmLatest, acknowledgeUnverified));
    if (id === null) void backups.refresh();
    else setTaskId(id);
  };

  const { busy, run } = useAction();
  const form = useFormDialog();
  const migrating = useTaskBusy("migration", "backup") || busy;
  const [bundleTask, setBundleTask] = useState<number | null>(null);

  const startBundleTask = async (start: () => Promise<number>) => {
    const id = await tasks.start(start);
    if (id !== null) setBundleTask(id);
  };
  const createBackup = () => void run(() => api.createBackup(), "Safety backup created.", ["backups"]);
  const exportBundle = () =>
    form.open({
      title: "Export workstation bundle",
      description: "Private SSH keys, tokens and .env files are never included. You choose where to save next.",
      fields: [{ name: "projects", label: "Include project folders under the workspace root", type: "checkbox" }],
      submitLabel: "Choose location",
      onSubmit: (v) =>
        void run(async () => {
          const stamp = new Date().toISOString().slice(0, 10);
          const path = await api.chooseSavePath(`${info.data?.home ?? ""}/devpilot-workstation-${stamp}.devpilot.zip`);
          if (path) await startBundleTask(() => api.exportBundle(path, v.projects === true));
        }),
    });
  const importBundle = () =>
    void run(async () => {
      const path = await api.chooseBundle();
      if (!path) return;
      const plan = await api.planImport(path);
      if (plan.items.length === 0) {
        form.open({
          title: "Nothing to import",
          description: `This machine already has everything in the bundle from ${plan.sourceHome || "an unknown machine"}.${plan.notes.length ? ` ${plan.notes.join(" ")}` : ""}`,
          submitLabel: "Close",
          onSubmit: () => undefined,
        });
        return;
      }
      form.open({
        title: "Review what to import",
        description: (
          <>
            From {plan.sourceHome || "an unknown machine"}, created {plan.createdAt || "at an unknown time"}. Nothing here replaces what you already
            have. Recommended changes are ticked; untick anything you want to skip. A safety backup is made first. Only import bundles you made yourself.
            {plan.notes.length > 0 && (
              <ul className="warning-list">
                {plan.notes.map((note) => (
                  <li key={note}>{note}</li>
                ))}
              </ul>
            )}
          </>
        ),
        fields: plan.items.map((item) => ({
          name: item.id,
          label: `${item.recommended ? "Recommended: " : "Optional: "}${item.title}`,
          type: "checkbox" as const,
          initial: item.recommended,
          help: [item.reason, item.warning ? `Warning: ${item.warning}` : "", item.detail].filter(Boolean).join("\n"),
        })),
        submitLabel: "Import selected",
        onSubmit: (values) =>
          void startBundleTask(() =>
            api.applyImport(
              path,
              plan.items.filter((item) => values[item.id] === true).map((item) => item.id),
            ),
          ),
      });
    });

  return (
    <>
      {form.dialog}
      <PageHeader
        title="Backup & Migration"
        description="Create and delete safety backups, and move your setup to another machine."
        actions={
          <div className="action-row">
            <Button onClick={createBackup} disabled={migrating}>Create backup now</Button>
            <Button onClick={exportBundle} disabled={migrating}>Export bundle</Button>
            <Button onClick={importBundle} disabled={migrating}>Import bundle</Button>
            <RefreshButton onClick={() => void backups.refresh()} refreshing={backups.refreshing || backups.loading} />
          </div>
        }
      />
      {backups.error && <ErrorState error={backups.error} onRetry={() => void backups.refresh()} />}
      <TaskInline task={tasks.byId(bundleTask)} />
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
          <Card title="Existing safety backups" subtitle="Newest first. Inventory is read from local manifests. Nothing is deleted unless you choose it and confirm.">
            <TaskInline task={tasks.byId(taskId)} />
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
                      <div className="row-sub">{backup.files === null ? "File count unknown" : `${backup.files} recorded files`} · {describeContents(backup)}</div>
                      <div className="row-sub mono selectable">{backup.path}</div>
                    </div>
                    <Button size="sm" icon={<Trash2 size={13} />} aria-label={`Delete backup from ${formatBackupDate(backup.id)} (${backup.id})`} disabled={tasks.running.some((t) => t.kind === "backup")} onClick={() => setSelected(backup)}>Delete</Button>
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
      <Callout tone="attention" title="Items not included in a portable migration">
        Private SSH keys, credential stores and tokens, .env files, shell startup files, database data directories, installed OS packages and binaries are excluded. Private SSH keys must be transferred separately and securely.
      </Callout>
      <Callout tone="info" title="Restoring a single safety backup">
        Safety backups are plain copies with a manifest; restoring one is done by hand from the backup folder. DevPilot never deletes backups automatically.
      </Callout>
      {selected && (
        <DeleteBackupDialog
          key={selected.id}
          backup={selected}
          isLatest={selected.id === latest?.id}
          onClose={() => setSelected(null)}
          onConfirm={(confirmLatest, acknowledged) => void remove(selected, confirmLatest, acknowledged)}
        />
      )}
    </>
  );
}
