import { useMemo, useState } from "react";
import { Layers } from "lucide-react";
import { useAction, useFormDialog, useTaskBusy } from "../components/actions";
import { Button, Callout, Card, ErrorState, ExpandList, ExpandRow, PageHeader, RefreshButton, SkeletonRows, StatusBadge, TaskInline, useAccordion } from "../components/ui";
import { api } from "../lib/ipc";
import { useQuery } from "../lib/query";
import { useTasks } from "../lib/tasks";
import type { Health, StackComponent } from "../lib/types";

const STATE: Record<StackComponent["state"], { health: Health; label: string }> = {
  installed: { health: "ok", label: "Installed" },
  running: { health: "ok", label: "Running in Docker" },
  stopped: { health: "attention", label: "Container stopped" },
  missing: { health: "missing", label: "Not installed" },
};

export function Stacks() {
  const q = useQuery("stacks", api.stacks);
  const data = q.data;
  const form = useFormDialog();
  const tasks = useTasks();
  const busyTask = useTaskBusy("apt", "stack");
  const { busy: toggling, run } = useAction();
  const [taskId, setTaskId] = useState<number | null>(null);
  const [showAll, setShowAll] = useState(false);
  const acc = useAccordion();
  const start = (begin: () => Promise<number>) => void tasks.start(begin).then(setTaskId);
  const busy = busyTask || toggling;

  const install = (c: StackComponent) => {
    if (c.method === "manual") return void api.openUrl(c.preview);
    form.open({
      title: `Install ${c.name}?`,
      description: c.method === "docker" ? "Runs in an isolated container bound to this computer only. Your data lives in a named Docker volume." : "Installs from your distribution's packages.",
      command: c.preview,
      submitLabel: "Install",
      onSubmit: () => start(() => api.installStack(c.id)),
    });
  };
  const container = (c: StackComponent, action: "start" | "stop" | "remove") =>
    form.open({
      title: `${action === "remove" ? "Remove" : action === "stop" ? "Stop" : "Start"} the ${c.name} container?`,
      description: action === "remove" ? "The container is removed. Its data volume is kept, so installing again restores your data." : undefined,
      command: `docker ${action === "remove" ? "rm -f" : action} devpilot-${c.id}`,
      submitLabel: action === "remove" ? "Remove" : action === "stop" ? "Stop" : "Start",
      danger: action !== "start",
      onSubmit: () => start(() => api.stackContainer(c.id, action)),
    });
  const hide = (id: string, hidden: boolean) => void run(() => api.setToolHidden(id, hidden), hidden ? "Hidden." : "Shown again.", ["stacks", "environment", "databases", "overview"]);

  const { needed, others } = useMemo(() => {
    const all = (data?.components ?? []).filter((c) => showAll || !c.hidden);
    return {
      needed: all.filter((c) => c.projects.length > 0 && !c.hidden),
      others: all.filter((c) => c.projects.length === 0 || c.hidden),
    };
  }, [data, showAll]);

  const row = (c: StackComponent) => {
    const s = STATE[c.state];
    const docker = c.method === "docker";
    const summary = c.projects.length > 0 ? `Needed by ${c.projects.map((p) => p.name).join(", ")}` : c.description;
    return (
      <ExpandRow key={c.id} title={c.name} summary={summary} badge={<StatusBadge health={s.health}>{s.label}</StatusBadge>} open={acc.isOpen(c.id)} onToggle={() => acc.toggle(c.id)}>
        <p className="row-sub">{c.description}</p>
        {c.projects.length > 0 && (
          <ul className="warning-list">
            {c.projects.map((p) => (
              <li key={p.path}>
                <strong>{p.name}</strong>: {p.reasons.join(", ")}
              </li>
            ))}
          </ul>
        )}
        {c.warning && <Callout tone="attention">{c.warning}</Callout>}
        {c.note && <p className="row-sub">{c.note}</p>}
        <div className="action-row">
          {c.state === "missing" && <Button size="sm" variant="primary" disabled={busy} aria-label={`Install ${c.name}`} onClick={() => install(c)}>{c.method === "manual" ? "Open instructions" : "Install"}</Button>}
          {docker && c.state === "stopped" && <Button size="sm" disabled={busy} onClick={() => container(c, "start")}>Start</Button>}
          {docker && c.state === "running" && <Button size="sm" disabled={busy} onClick={() => container(c, "stop")}>Stop</Button>}
          {docker && (c.state === "running" || c.state === "stopped") && <Button size="sm" disabled={busy} onClick={() => container(c, "remove")}>Remove container</Button>}
          <Button size="sm" disabled={busy} aria-label={`${c.hidden ? "Show" : "Hide"} ${c.name}`} onClick={() => hide(`stack:${c.id}`, !c.hidden)}>{c.hidden ? "Show" : "Hide"}</Button>
        </div>
      </ExpandRow>
    );
  };

  return (
    <>
      {form.dialog}
      <PageHeader
        title="Stacks"
        description="What your projects need, found from their files. Nothing is installed until you confirm."
        actions={<RefreshButton onClick={q.refresh} refreshing={q.refreshing || q.loading} />}
      />
      {q.error && <ErrorState error={q.error} onRetry={q.refresh} />}
      <TaskInline task={tasks.byId(taskId)} />
      {q.loading && <Card><SkeletonRows rows={4} /></Card>}
      {data && (
        <>
          {data.catalogErrors.length > 0 && (
            <Callout tone="attention" title="Some entries in your catalogue were skipped">
              <ul className="warning-list">{data.catalogErrors.map((e) => <li key={e}>{e}</li>)}</ul>
            </Callout>
          )}
          <h2 className="section-label">Needed by your projects ({data.projectsScanned} scanned)</h2>
          {needed.length === 0 ? (
            <Card padded><p className="row-sub"><Layers size={14} /> Nothing detected yet. Add dependencies to a project and refresh.</p></Card>
          ) : (
            <ExpandList label="Needed by your projects">{needed.map(row)}</ExpandList>
          )}
          <h2 className="section-label">Other components</h2>
          <ExpandList label="Other components">{others.map(row)}</ExpandList>
          <h2 className="section-label">Customize</h2>
          <ExpandList label="Customize">
            <ExpandRow title="Default tools" summary={`${data.defaults.filter((d) => d.hidden).length} hidden. Hidden tools leave Environment, Databases and the overview counts; nothing is uninstalled.`} open={acc.isOpen("defaults")} onToggle={() => acc.toggle("defaults")}>
              {data.defaults.map((d) => (
                <div key={d.id} className="row-line">
                  <span className="grow"><span className="row-title">{d.name}</span> <span className="row-sub">{d.kind}</span></span>
                  <Button size="sm" disabled={toggling} aria-label={`${d.hidden ? "Show" : "Hide"} ${d.name}`} onClick={() => hide(d.id, !d.hidden)}>{d.hidden ? "Show" : "Hide"}</Button>
                </div>
              ))}
            </ExpandRow>
            <ExpandRow title="Your own components" summary="Add tools or stacks in a file. Entries with a built-in id replace it." open={acc.isOpen("own")} onToggle={() => acc.toggle("own")}>
              <p className="mono selectable">{data.catalogPath}</p>
              <div className="action-row">
                <Button size="sm" onClick={() => setShowAll((v) => !v)}>{showAll ? "Hide the hidden ones" : "Show hidden components"}</Button>
              </div>
            </ExpandRow>
          </ExpandList>
        </>
      )}
    </>
  );
}
