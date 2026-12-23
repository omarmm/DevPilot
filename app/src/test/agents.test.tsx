import { beforeEach, describe, expect, it } from "vitest";
import userEvent from "@testing-library/user-event";
import { render as baseRender, screen, waitFor, within } from "@testing-library/react";
import type { ReactElement } from "react";
import { TaskProvider } from "../lib/tasks";
import { Agents } from "../features/Agents";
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

describe("AI Agents page", () => {
  it("renders the catalogue, executable details and integration declarations", async () => {
    const user = userEvent.setup();
    render(<Agents />);
    expect(await screen.findByRole("heading", { level: 1, name: "AI Agents" })).toBeInTheDocument();
    expect(screen.getByText("Claude Code")).toBeInTheDocument();
    expect(screen.getByText("OpenCode")).toBeInTheDocument();
    expect(screen.getByText("Codex CLI")).toBeInTheDocument();
    expect(screen.getByText("GitHub Copilot CLI")).toBeInTheDocument();
    // Details appear only for the chosen agent.
    expect(screen.queryByText("/home/dev/.local/bin/claude")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /Claude Code/ }));
    expect(screen.getByText("/home/dev/.local/bin/claude")).toBeInTheDocument();
    expect(screen.getByText("2.1.0 (Claude Code)")).toBeInTheDocument();
    expect(screen.getByText("/home/dev/.claude/settings.json")).toBeInTheDocument();
    expect(screen.getAllByText("Configured").length).toBeGreaterThan(0);
    await user.click(screen.getByRole("button", { name: /Codex CLI/ }));
    expect(screen.getByText("/home/dev/.codex/config.toml")).toBeInTheDocument();
    expect(screen.getByText(/does not prove that an MCP server is running/)).toBeInTheDocument();
  });

  it("shows the installer command and runs it only after confirmation", async () => {
    const calls = recording();
    const user = userEvent.setup();
    render(<Agents />);
    await user.click(await screen.findByRole("button", { name: /Claude Code/ }));
    await user.click(await screen.findByRole("button", { name: "Reinstall or update" }));
    expect(screen.getByText("curl -fsSL https://claude.ai/install.sh | bash", { selector: "pre" })).toBeInTheDocument();
    expect(calls).not.toContain("agent_install");
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Install" }));
    await waitFor(() => expect(calls).toContain("agent_install"));
  });

  it("shows a loading state while discovery is pending", () => {
    setBackend({
      native: false,
      invoke: () => new Promise(() => {}),
      listen: async () => () => {},
    });
    render(<Agents />);
    expect(screen.getByLabelText("Loading")).toBeInTheDocument();
  });
});
