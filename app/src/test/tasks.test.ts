import { describe, expect, it } from "vitest";
import { applyUpdate } from "../lib/tasks";
import type { TaskHeader } from "../lib/types";

const header = (over: Partial<TaskHeader> = {}): TaskHeader => ({ id: 1, title: "Install git", kind: "apt", resource: "apt", status: "running", progress: null, message: null, startedMs: 0, finishedMs: null, error: null, result: null, ...over });

describe("applyUpdate", () => {
  it("adds unknown tasks at the top", () => {
    const tasks = applyUpdate([], { task: header(), lines: ["a"] });
    const next = applyUpdate(tasks, { task: header({ id: 2 }), lines: [] });
    expect(next.map((t) => t.id)).toEqual([2, 1]);
    expect(next[1]!.log).toEqual(["a"]);
  });

  it("appends log lines and updates the header", () => {
    let tasks = applyUpdate([], { task: header(), lines: ["one"] });
    tasks = applyUpdate(tasks, { task: header({ progress: 0.5 }), lines: ["two"] });
    tasks = applyUpdate(tasks, { task: header({ status: "succeeded" }), lines: [] });
    expect(tasks).toHaveLength(1);
    expect(tasks[0]!.log).toEqual(["one", "two"]);
    expect(tasks[0]!.status).toBe("succeeded");
  });

  it("bounds the log to 500 lines", () => {
    let tasks = applyUpdate([], { task: header(), lines: [] });
    tasks = applyUpdate(tasks, { task: header(), lines: Array.from({ length: 700 }, (_, i) => `l${i}`) });
    expect(tasks[0]!.log).toHaveLength(500);
    expect(tasks[0]!.log.at(-1)).toBe("l699");
  });
});
