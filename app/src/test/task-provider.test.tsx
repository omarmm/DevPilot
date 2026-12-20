import { act, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { setBackend, type Backend } from "../lib/ipc";
import { TaskProvider, useTasks } from "../lib/tasks";
import { ToastProvider } from "../lib/toast";
import type { TaskSnapshot, TaskUpdate } from "../lib/types";

function TaskList() {
  const { tasks } = useTasks();
  return <ul>{tasks.map((task) => <li key={task.id}>{task.title}: {task.status}</li>)}</ul>;
}

afterEach(() => setBackend(null));

describe("TaskProvider event integration", () => {
  it("replays task events received while the initial snapshot is loading", async () => {
    let listener: ((payload: unknown) => void) | undefined;
    let resolveSnapshot!: (tasks: TaskSnapshot[]) => void;
    const snapshot = new Promise<TaskSnapshot[]>((resolve) => { resolveSnapshot = resolve; });
    const backend: Backend = {
      native: false,
      invoke: async <T,>(command: string) => {
        if (command === "tasks_list") return snapshot as Promise<T>;
        return [] as T;
      },
      listen: async (_event, handler) => {
        listener = handler;
        return () => { listener = undefined; };
      },
    };
    setBackend(backend);

    render(
      <ToastProvider>
        <TaskProvider>
          <TaskList />
        </TaskProvider>
      </ToastProvider>,
    );

    await waitFor(() => expect(listener).toBeDefined());
    const update: TaskUpdate = {
      task: {
        id: 7,
        title: "Discovery integration",
        kind: "test",
        resource: null,
        status: "succeeded",
        progress: 1,
        message: null,
        startedMs: 1,
        finishedMs: 2,
        error: null,
        result: null,
      },
      lines: ["completed"],
    };
    act(() => listener?.(update));
    await act(async () => { resolveSnapshot([]); });

    expect(await screen.findByText("Discovery integration: succeeded")).toBeInTheDocument();
  });
});
