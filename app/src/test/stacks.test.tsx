import { beforeEach, describe, expect, it } from "vitest";
import { render as baseRender, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactElement } from "react";
import { Stacks } from "../features/Stacks";
import { setBackend } from "../lib/ipc";
import { createMockBackend } from "../lib/mock";
import { resetQueryCache } from "../lib/query";
import { TaskProvider } from "../lib/tasks";

const render = (ui: ReactElement) => baseRender(<TaskProvider>{ui}</TaskProvider>);

beforeEach(() => {
  resetQueryCache();
});

describe("Stacks", () => {
  it("shows what a project needs and installs only after the command is confirmed", async () => {
    const calls: string[] = [];
    const base = createMockBackend({ latency: 0 });
    setBackend({ ...base, invoke: <T,>(command: string, args?: Record<string, unknown>) => {
      calls.push(command);
      return base.invoke<T>(command, args);
    } });
    const user = userEvent.setup();
    render(<Stacks />);
    expect((await screen.findAllByText(/shop-api/)).length).toBeGreaterThan(0);
    expect(screen.queryByText(/package.json uses mongoose/)).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /MongoDB/ }));
    expect(screen.getByText(/package.json uses mongoose/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Install MongoDB" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(/docker run -d --name devpilot-mongodb/)).toBeInTheDocument();
    expect(calls).not.toContain("stacks_install");
    await user.click(within(dialog).getByRole("button", { name: "Install" }));
    await waitFor(() => expect(calls).toContain("stacks_install"));
  });

  it("hides a default tool", async () => {
    const calls: string[] = [];
    const base = createMockBackend({ latency: 0 });
    setBackend({ ...base, invoke: <T,>(command: string, args?: Record<string, unknown>) => {
      calls.push(`${command}:${JSON.stringify(args ?? {})}`);
      return base.invoke<T>(command, args);
    } });
    const user = userEvent.setup();
    render(<Stacks />);
    await user.click(await screen.findByRole("button", { name: /Default tools/ }));
    await user.click(await screen.findByRole("button", { name: "Hide PHP / Laravel" }));
    await waitFor(() => expect(calls.some((c) => c.startsWith("stacks_set_hidden") && c.includes("group:php") && c.includes("true"))).toBe(true));
  });
});
