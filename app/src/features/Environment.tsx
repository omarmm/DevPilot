import { useMemo, useState } from "react";
import { PackageSearch } from "lucide-react";
import { useFormDialog, useTaskBusy } from "../components/actions";
import { Button, Callout, Card, EmptyState, ErrorState, ExpandList, ExpandRow, PageHeader, RefreshButton, SearchInput, Segmented, SkeletonRows, StatusBadge, TaskInline } from "../components/ui";
import { api } from "../lib/ipc";
import { useQuery } from "../lib/query";
import { useTasks } from "../lib/tasks";
import type { GroupStatus } from "../lib/types";
import { filterGroups, type PackageFilter } from "./environment-model";

function GroupCard({ group, collapsed, onToggleCollapsed, onApt, busy }: {
  onApt: (packages: string[], upgrade: boolean) => void;
  busy: boolean;
  group: GroupStatus;
  collapsed: boolean;
  onToggleCollapsed: () => void;
}) {
  const installed = group.packages.filter((p) => p.installed).length;
  const missing = group.packages.filter((p) => !p.installed && p.candidate).map((p) => p.name);
  const updates = group.packages.filter((p) => p.installed && p.health === "attention").map((p) => p.name);
  return (
    <ExpandRow
      title={group.name}
      summary={`${group.description} · ${installed} of ${group.packages.length} installed${updates.length ? ` · ${updates.length} update${updates.length > 1 ? "s" : ""}` : ""}`}
      badge={<StatusBadge health={group.health}>{updates.length ? "Updates available" : missing.length ? "Incomplete" : "Installed"}</StatusBadge>}
      open={!collapsed}
      onToggle={onToggleCollapsed}
    >
      <div className="action-row">
        {missing.length > 0 && <Button size="sm" disabled={busy} aria-label={`Install missing in ${group.name}`} onClick={() => onApt(missing, false)}>Install missing</Button>}
        {updates.length > 0 && <Button size="sm" disabled={busy} aria-label={`Update ${group.name}`} onClick={() => onApt(updates, true)}>Update</Button>}
      </div>
      <div className="list">
        {group.packages.map((p) => (
          <div key={p.name} className="list-row">
            <div className="grow">
              <div className="row-title mono">{p.name}</div>
            </div>
            <span className="pkg-version selectable" title={p.candidate ? `Candidate ${p.candidate}` : undefined}>
              {p.installed ? (p.health === "attention" && p.candidate ? `${p.installed} → ${p.candidate}` : p.installed) : (p.candidate ?? "—")}
            </span>
            <StatusBadge health={p.health}>{p.label}</StatusBadge>
            {!p.installed && p.candidate && <Button size="sm" disabled={busy} aria-label={`Install ${p.name}`} onClick={() => onApt([p.name], false)}>Install</Button>}
            {p.installed && p.health === "attention" && <Button size="sm" disabled={busy} aria-label={`Update ${p.name}`} onClick={() => onApt([p.name], true)}>Update</Button>}
          </div>
        ))}
      </div>
    </ExpandRow>
  );
}

export function Environment() {
  const q = useQuery("environment", api.environment);
  const [filter, setFilter] = useState<PackageFilter>("all");
  const [query, setQuery] = useState("");
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const filtering = filter !== "all" || query.trim() !== "";

  const groups = useMemo(() => filterGroups(q.data?.groups ?? [], filter, query), [q.data, filter, query]);
  const counts = q.data?.counts;
  const form = useFormDialog();
  const tasks = useTasks();
  const busy = useTaskBusy("apt", "database");
  const [taskId, setTaskId] = useState<number | null>(null);
  const onApt = (packages: string[], upgrade: boolean) =>
    form.open({
      title: upgrade ? "Update packages?" : "Install packages?",
      description: "APT runs after you approve the administrator prompt.",
      command: `pkexec apt-get install -y ${upgrade ? "--only-upgrade " : ""}${packages.join(" ")}`,
      submitLabel: upgrade ? "Update" : "Install",
      onSubmit: () => void tasks.start(() => api.installPackages(packages, upgrade)).then(setTaskId),
    });
  return (
    <>
      <PageHeader
        title="Environment"
        description="Languages, runtimes and developer packages from your APT sources. Nothing changes until you confirm."
        actions={<RefreshButton onClick={q.refresh} refreshing={q.refreshing || q.loading} />}
      />
      <TaskInline task={tasks.byId(taskId)} onCancel={taskId ? () => void tasks.cancel(taskId) : undefined} />
      {q.error && <ErrorState error={q.error} onRetry={q.refresh} />}
      {q.data && !q.data.aptAvailable && (
        <Callout tone="attention" title="APT was not found">
          DevPilot reads package status through APT on Debian-based systems (Ubuntu, Linux Mint, Pop!_OS, Debian). Package status cannot be read on this system.
        </Callout>
      )}

      {counts && (
        <div className="stats">
          {([["Installed", counts.installed], ["Updates available", counts.updates], ["Not installed", counts.missing], ["Unavailable", counts.unavailable]] as const).map(([label, value]) => (
            <div className="card stat" key={label}>
              <div className="stat-value">{value}</div>
              <div className="stat-label">{label}</div>
            </div>
          ))}
        </div>
      )}

      <div className="toolbar">
        <Segmented
          label="Filter packages"
          value={filter}
          onChange={setFilter}
          options={[
            { value: "all", label: "All" },
            { value: "missing", label: "Not installed" },
            { value: "updates", label: "Updates" },
            { value: "installed", label: "Installed" },
          ]}
        />
        <div className="spacer" />
        <div style={{ width: 260 }}>
          <SearchInput value={query} onChange={setQuery} placeholder="Filter packages" />
        </div>
      </div>

      {q.loading && <Card><SkeletonRows rows={6} /></Card>}
      {q.data && groups.length === 0 && (
        <Card>
          <EmptyState icon={<PackageSearch size={20} />} title="No packages match" action={<button className="btn" onClick={() => { setFilter("all"); setQuery(""); }}>Clear filters</button>}>
            {filter === "updates" ? "Everything in the catalogue is up to date." : filter === "missing" ? "Every catalogue package is installed." : "Try a different search."}
          </EmptyState>
        </Card>
      )}
      {groups.length > 0 && (
        <ExpandList label="Package groups">
          {groups.map((group) => (
            <GroupCard
              key={group.id}
              group={group}
              onApt={onApt}
              busy={busy}
              collapsed={!(expanded.has(group.id) || filtering)}
              onToggleCollapsed={() => setExpanded((current) => {
                const next = new Set(current);
                if (next.has(group.id)) next.delete(group.id);
                else next.add(group.id);
                return next;
              })}
            />
          ))}
        </ExpandList>
      )}
      {form.dialog}
    </>
  );
}
