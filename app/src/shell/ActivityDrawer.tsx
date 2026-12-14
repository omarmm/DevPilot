import { useState } from "react";
import { CheckCircle2, CircleSlash, Loader2, X, XCircle, Activity } from "lucide-react";
import { Button, EmptyState, Progress, timeAgo } from "../components/ui";
import { useTasks } from "../lib/tasks";
import type { TaskSnapshot } from "../lib/types";

function duration(t: TaskSnapshot) {
  const end = t.finishedMs ?? Date.now();
  const s = Math.max(0, Math.round((end - t.startedMs) / 1000));
  return s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${s % 60}s`;
}

function TaskCard({ task, onCancel }: { task: TaskSnapshot; onCancel: () => void }) {
  const [open, setOpen] = useState(task.status === "running" || task.status === "failed");
  const Icon = { running: Loader2, succeeded: CheckCircle2, failed: XCircle, cancelled: CircleSlash }[task.status];
  const color = { running: "var(--accent-text)", succeeded: "var(--ok)", failed: "var(--error)", cancelled: "var(--text-subtle)" }[task.status];
  return (
    <div className="task">
      <div className="task-head" onClick={() => setOpen((o) => !o)} role="button" aria-expanded={open} tabIndex={0} onKeyDown={(e) => e.key === "Enter" && setOpen((o) => !o)}>
        <Icon size={16} style={{ color, flex: "none" }} className={task.status === "running" ? "spin" : undefined} />
        <div className="grow">
          <div className="row-title">{task.title}</div>
          <div className="row-sub">
            {task.status === "running" ? task.message ?? "Running…" : task.status === "failed" ? task.error?.message : `${task.status === "succeeded" ? "Completed" : "Cancelled"} ${timeAgo(task.finishedMs ?? undefined)}`}
            {" · "}
            {duration(task)}
          </div>
        </div>
        {task.status === "running" && (
          <Button size="sm" variant="ghost" onClick={(e) => { e.stopPropagation(); onCancel(); }}>
            Cancel
          </Button>
        )}
      </div>
      {task.status === "running" && <Progress value={task.progress} />}
      {open && task.error?.hint && <p style={{ margin: "0 16px 10px", color: "var(--text-muted)" }}>{task.error.hint}</p>}
      {open && (task.log.length > 0 || task.error?.detail) && (
        <pre className="log selectable">{[...task.log, ...(task.error?.detail ? ["", task.error.detail] : [])].join("\n")}</pre>
      )}
    </div>
  );
}

export function ActivityDrawer({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { tasks, cancel } = useTasks();
  if (!open) return null;
  return (
    <>
      <div className="drawer-scrim" onClick={onClose} />
      <aside className="drawer" role="dialog" aria-label="Activity">
        <div className="drawer-header">
          <h2>Activity</h2>
          <Button variant="ghost" iconOnly aria-label="Close activity" onClick={onClose} icon={<X size={16} />} />
        </div>
        <div className="drawer-body">
          {tasks.length === 0 ? (
            <EmptyState icon={<Activity size={20} />} title="No activity yet">
              Installations, updates, service changes, backups and migrations appear here with their progress and output.
            </EmptyState>
          ) : (
            tasks.map((t) => <TaskCard key={t.id} task={t} onCancel={() => void cancel(t.id)} />)
          )}
        </div>
      </aside>
    </>
  );
}
