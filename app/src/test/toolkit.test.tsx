import { beforeEach, describe, expect, it } from "vitest";
import userEvent from "@testing-library/user-event";
import { render as baseRender, screen, waitFor } from "@testing-library/react";
import type { ReactElement } from "react";
import { TaskProvider } from "../lib/tasks";
import { Toolkit } from "../features/Toolkit";
import { setBackend } from "../lib/ipc";
import { createMockBackend } from "../lib/mock";
import { resetQueryCache } from "../lib/query";

function recording() {
  const calls: string[] = [];
  const base = createMockBackend({ latency: 0 });
  setBackend({ ...base, invoke: <T,>(command: string, args?: Record<string, unknown>) => {
    calls.push(command);
    return base.invoke<T>(command, args);
  } });
  return calls;
}

const render = (ui: ReactElement) => baseRender(<TaskProvider>{ui}</TaskProvider>);

beforeEach(() => {
  resetQueryCache();
  setBackend(createMockBackend({ latency: 0 }));
});

describe("Developer Toolkit page", () => {
  it("renders tool discovery, executable metadata and agent declarations", async () => {
    const user = userEvent.setup();
    render(<Toolkit />);
    expect(await screen.findByRole("heading", { level: 1, name: "Developer Toolkit" })).toBeInTheDocument();
    expect(screen.getByText("RTK")).toBeInTheDocument();
    expect(screen.getByText("Serena")).toBeInTheDocument();
    expect(screen.getByText("ccusage")).toBeInTheDocument();
    expect(screen.getByText("claude-mem")).toBeInTheDocument();
    expect(screen.queryByText("/home/dev/.local/bin/rtk")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /^RTK/ }));
    expect(screen.getByText("/home/dev/.local/bin/rtk")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /^Serena/ }));
    expect(screen.getByText("Claude Code, OpenCode")).toBeInTheDocument();
    expect(screen.getByText("Worker healthy")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /claude-mem worker/ }));
    expect(screen.getByText("37700")).toBeInTheDocument();
  });

  it("explains that declarations do not prove connectivity and confirms before installing", async () => {
    const calls = recording();
    const user = userEvent.setup();
    render(<Toolkit />);
    await screen.findByRole("heading", { level: 1, name: "Developer Toolkit" });
    expect(screen.getByText(/does not prove the tool can authenticate, connect or run successfully/)).toBeInTheDocument();
    await user.click(await screen.findByRole("button", { name: /^RTK/ }));
    await user.click((await screen.findAllByRole("button", { name: /^(Install|Update)$/ }))[0]!);
    expect(calls).not.toContain("tool_install");
    await user.click(screen.getByRole("button", { name: "Run" }));
    await waitFor(() => expect(calls).toContain("tool_install"));
  });

  it("shows a loading state while discovery is pending", () => {
    setBackend({
      native: false,
      invoke: () => new Promise(() => {}),
      listen: async () => () => {},
    });
    render(<Toolkit />);
    expect(screen.getByLabelText("Loading")).toBeInTheDocument();
  });
});
