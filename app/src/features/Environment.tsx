import { useMemo, useState } from "react";
import { ChevronDown, ChevronRight, Download, PackageSearch, ShieldCheck } from "lucide-react";
import { Button, Callout, Card, ConfirmDialog, EmptyState, ErrorState, PageHeader, RefreshButton, SearchInput, Segmented, SkeletonRows, StatusBadge, TaskInline } from "../components/ui";
import { api } from "../lib/ipc";
import { useQuery } from "../lib/query";
import { useTasks } from "../lib/tasks";
import type { GroupStatus } from "../lib/types";
import { actionable, aptCommand, filterGroups, planInstall, type InstallPlan, type PackageFilter } from "./environment-model";

function GroupCard({ group, selected, toggle, setMany, collapsed, onToggleCollapsed, busy }: {
  group: GroupStatus;
  selected: Set<string>;
  toggle: (name: string) => void;
  setMany: (names: string[], on: boolean) => void;
  collapsed: boolean;
  onToggleCollapsed: () => void;
  busy: boolean;
}) {
  const candidates = group.packages.filter(actionable).map((p) => p.name);
  const allPicked = candidates.length > 0 && candidates.every((n) => selected.has(n));
  const installed = group.packages.filter((p) => p.installed).length;
  return (
    <section className="card group-card">
      <div className="card-header" onClick={onToggleCollapsed}>
        <button className="btn btn-ghost btn-icon btn-sm" aria-label={collapsed ? `Expand ${group.name}` : `Collapse ${group.name}`} aria-expanded={!collapsed} onClick={(e) => { e.stopPropagation(); onToggleCollapsed(); }}>
          {collapsed ? <ChevronRight size={15} /> : <ChevronDown size={15} />}
        </button>
        <div style={{ flex: 1, minWidth: 0 }}>
          <h2 className="card-title">{group.name}</h2>
          <p className="card-subtitle">{group.description}</p>
        </div>
        <span className="group-meta">{installed} of {group.packages.length} installed</span>
        {candidates.length > 0 && (
          <Button size="sm" disabled={busy} onClick={(e) => { e.stopPropagation(); setMany(candidates, !allPicked); }}>
            {allPicked ? "Clear selection" : `Select ${candidates.length}`}
          </Button>
        )}
      </div>
      {!collapsed && (
        <div className="list">
          {group.packages.map((p) => {
            const can = actionable(p);
            return (
              <label key={p.name} className={`list-row${can ? " selectable-row" : ""}`}>
                <input type="checkbox" className="checkbox" checked={selected.has(p.name)} disabled={!can || busy} onChange={() => toggle(p.name)} aria-label={`Select ${p.name}`} />
                <div className="grow">
                  <div className="row-title mono">{p.name}</div>
                </div>
                <span className="pkg-version selectable" title={p.candidate ? `Candidate ${p.candidate}` : undefined}>
                  {p.installed ? (p.health === "attention" && p.candidate ? `${p.installed} → ${p.candidate}` : p.installed) : (p.candidate ?? "—")}
                </span>
                <StatusBadge health={p.health}>{p.label}</StatusBadge>
              </label>
            );
          })}
        </div>
      )}
    </section>
  );
}

export function Environment() {
  const q = useQuery("environment", api.environment);
  const tasks = useTasks();
  const [filter, setFilter] = useState<PackageFilter>("all");
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  const [pending, setPending] = useState<InstallPlan | null>(null);
  const [taskId, setTaskId] = useState<number | null>(null);

  const aptTask = tasks.running.find((t) => t.resource === "apt");
  const ownTask = tasks.byId(taskId);
  const busy = Boolean(aptTask);
  const groups = useMemo(() => filterGroups(q.data?.groups ?? [], filter, query), [q.data, filter, query]);
  const plan = useMemo(() => planInstall(selected, q.data?.groups ?? []), [selected, q.data]);

  const toggle = (name: string) =>
    setSelected((s) => {
      const next = new Set(s);
      if (next.has(name)) next.delete(name);
      else next.add(name);
      return next;
    });
  const setMany = (names: string[], on: boolean) =>
    setSelected((s) => {
      const next = new Set(s);
      names.forEach((n) => (on ? next.add(n) : next.delete(n)));
      return next;
    });

  const run = async (p: InstallPlan) => {
    const id = await tasks.start(() => api.installPackages(p.packages, p.upgradeOnly));
    if (id !== null) {
      setTaskId(id);
      setSelected(new Set());
    }
  };

  const counts = q.data?.counts;
  return (
    <>
      <PageHeader
        title="Environment"
        description="Languages, runtimes and developer packages from your APT sources."
        actions={<RefreshButton onClick={q.refresh} refreshing={q.refreshing || q.loading} />}
      />
      {q.error && <ErrorState error={q.error} onRetry={q.refresh} />}
      {q.data && !q.data.aptAvailable && (
        <Callout tone="attention" title="APT was not found">
          DevPilot manages packages through APT on Debian-based systems (Ubuntu, Linux Mint, Pop!_OS, Debian). Package status cannot be read on this system.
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

      {(ownTask?.status === "running" || ownTask?.status === "failed") && (
        <Card padded>
          <TaskInline task={ownTask} onCancel={() => void tasks.cancel(ownTask.id)} />
        </Card>
      )}
      {busy && !ownTask && <Callout tone="info" title="A package task is running">Package actions are available again when it finishes. Follow it in Activity.</Callout>}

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

      {q.loading && (
        <Card>
          <SkeletonRows rows={6} />
        </Card>
      )}
      {q.data && groups.length === 0 && (
        <Card>
          <EmptyState icon={<PackageSearch size={20} />} title="No packages match" action={<Button onClick={() => { setFilter("all"); setQuery(""); }}>Clear filters</Button>}>
            {filter === "updates" ? "Everything in the catalogue is up to date." : filter === "missing" ? "Every catalogue package is installed." : "Try a different search."}
          </EmptyState>
        </Card>
      )}
      {groups.map((g) => (
        <GroupCard
          key={g.id}
          group={g}
          selected={selected}
          toggle={toggle}
          setMany={setMany}
          busy={busy}
          collapsed={collapsed.has(g.id)}
          onToggleCollapsed={() =>
            setCollapsed((c) => {
              const next = new Set(c);
              if (next.has(g.id)) next.delete(g.id);
              else next.add(g.id);
              return next;
            })
          }
        />
      ))}

      {plan && (
        <div className="selection-bar" role="region" aria-label="Selection">
          <span className="grow">
            <strong>{plan.packages.length}</strong> {plan.packages.length === 1 ? "package" : "packages"} selected
          </span>
          <Button variant="ghost" onClick={() => setSelected(new Set())}>Clear</Button>
          <Button variant="primary" icon={<Download size={14} />} disabled={busy} onClick={() => setPending(plan)}>
            {plan.verb} {plan.packages.length}
          </Button>
        </div>
      )}

      <ConfirmDialog
        open={pending !== null}
        onClose={() => setPending(null)}
        onConfirm={() => pending && void run(pending)}
        title={pending ? `${pending.verb} ${pending.packages.length === 1 ? pending.packages[0] : `${pending.packages.length} packages`}?` : ""}
        description="Your system will ask for your password. The installation runs in the background; you can keep working."
        confirmLabel={pending?.verb ?? "Install"}
        icon={<ShieldCheck size={18} />}
        command={pending ? aptCommand(pending) : undefined}
      />
    </>
  );
}
