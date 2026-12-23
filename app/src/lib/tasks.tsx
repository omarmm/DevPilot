import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { AppError, api, onTaskUpdate } from "./ipc";
import { invalidate } from "./query";
import { useToast } from "./toast";
import type { TaskSnapshot, TaskUpdate } from "./types";

/** Which cached queries a finished task of a given kind makes stale. */
const INVALIDATES: Record<string, string[]> = {
  apt: ["environment", "databases", "overview"],
  database: ["databases", "overview"],
  git: ["git", "projects", "overview"],
  agent: ["agents", "toolkit", "overview"],
  toolkit: ["toolkit", "agents", "overview"],
  backup: ["backups"],
  models: ["models", "overview"],
  stack: ["stacks", "environment", "databases", "overview"],
  migration: ["backups", "git", "projects", "agents", "toolkit", "overview"],
};

interface TaskApi {
  tasks: TaskSnapshot[];
  running: TaskSnapshot[];
  /** Start a backend task; returns its id, or null if it could not start. */
  start: (begin: () => Promise<number>) => Promise<number | null>;
  cancel: (id: number) => Promise<void>;
  byId: (id: number | null | undefined) => TaskSnapshot | undefined;
}

const TaskContext = createContext<TaskApi | null>(null);

export function useTasks(): TaskApi {
  const ctx = useContext(TaskContext);
  if (!ctx) throw new Error("useTasks must be used inside TaskProvider");
  return ctx;
}

export function applyUpdate(tasks: TaskSnapshot[], update: TaskUpdate): TaskSnapshot[] {
  const index = tasks.findIndex((t) => t.id === update.task.id);
  if (index === -1) return [{ ...update.task, log: [...update.lines] }, ...tasks];
  const prev = tasks[index]!;
  const next = { ...prev, ...update.task, log: update.lines.length ? [...prev.log, ...update.lines].slice(-500) : prev.log };
  const copy = tasks.slice();
  copy[index] = next;
  return copy;
}

export function TaskProvider({ children }: { children: ReactNode }) {
  const [tasks, setTasks] = useState<TaskSnapshot[]>([]);
  const toast = useToast();
  const toastRef = useRef(toast);
  toastRef.current = toast;

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    let snapshotLoaded = false;
    const pendingUpdates: TaskUpdate[] = [];

    const applyLiveUpdate = (update: TaskUpdate) => {
      setTasks((all) => applyUpdate(all, update));
      const t = update.task;
      if (t.status === "running") return;
      (INVALIDATES[t.kind] ?? []).forEach((key) => invalidate(key));
      if (t.status === "succeeded") toastRef.current.show("ok", t.title, "Completed successfully.");
      else if (t.status === "cancelled") toastRef.current.show("info", t.title, "Cancelled.");
      else toastRef.current.show("error", t.title, t.error?.message ?? "Failed.");
    };

    const receiveUpdate = (update: TaskUpdate) => {
      if (!snapshotLoaded) pendingUpdates.push(update);
      else applyLiveUpdate(update);
    };

    const initialize = async () => {
      // Subscribe before taking the initial snapshot. Updates received while
      // the snapshot is in flight are replayed afterward, so a late snapshot
      // cannot overwrite a newer task event.
      try {
        const stop = await onTaskUpdate(receiveUpdate);
        if (disposed) stop();
        else unlisten = stop;
      } catch {
        // The snapshot remains useful even if event subscription is unavailable.
      }

      try {
        const initial = await api.tasks();
        if (!disposed && Array.isArray(initial)) setTasks(initial);
      } catch {
        // Keep the live event stream available if the initial snapshot fails.
      }

      snapshotLoaded = true;
      if (!disposed) pendingUpdates.forEach(applyLiveUpdate);
    };

    void initialize();
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  const start = useCallback(async (begin: () => Promise<number>) => {
    try {
      return await begin();
    } catch (err) {
      const e = AppError.from(err);
      toastRef.current.show("error", e.message, e.hint ?? undefined);
      return null;
    }
  }, []);

  const cancel = useCallback(async (id: number) => {
    try {
      await api.cancelTask(id);
    } catch (err) {
      toastRef.current.show("error", AppError.from(err).message);
    }
  }, []);

  const value = useMemo<TaskApi>(
    () => ({
      tasks,
      running: tasks.filter((t) => t.status === "running"),
      start,
      cancel,
      byId: (id) => (id == null ? undefined : tasks.find((t) => t.id === id)),
    }),
    [tasks, start, cancel],
  );
  return <TaskContext.Provider value={value}>{children}</TaskContext.Provider>;
}
