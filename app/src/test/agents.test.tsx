import { beforeEach, describe, expect, it } from "vitest";
import { render as baseRender, screen } from "@testing-library/react";
import type { ReactElement } from "react";
import { TaskProvider } from "../lib/tasks";
import { Agents } from "../features/Agents";
import { setBackend } from "../lib/ipc";
import { createMockBackend } from "../lib/mock";
import { resetQueryCache } from "../lib/query";

const render = (ui: ReactElement) => baseRender(<TaskProvider>{ui}</TaskProvider>);

beforeEach(() => {
  resetQueryCache();
  setBackend(createMockBackend({ latency: 0 }));
});

describe("AI Agents page", () => {
  it("renders the catalogue, executable details and integration declarations", async () => {
    render(<Agents />);
    expect(await screen.findByRole("heading", { level: 1, name: "AI Agents" })).toBeInTheDocument();
    expect(screen.getByText("Claude Code")).toBeInTheDocument();
    expect(screen.getByText("OpenCode")).toBeInTheDocument();
    expect(screen.getByText("Codex CLI")).toBeInTheDocument();
    expect(screen.getByText("GitHub Copilot CLI")).toBeInTheDocument();
    expect(screen.getByText("/home/dev/.local/bin/claude")).toBeInTheDocument();
    expect(screen.getByText("2.1.0 (Claude Code)")).toBeInTheDocument();
    expect(screen.getByText("/home/dev/.claude/settings.json")).toBeInTheDocument();
    expect(screen.getByText("/home/dev/.codex/config.toml")).toBeInTheDocument();
    expect(screen.getAllByText("Configured").length).toBeGreaterThan(0);
    expect(screen.getByText(/does not prove that an MCP server is running/)).toBeInTheDocument();
  });

  it("does not expose install, update, launch or configuration mutation controls", async () => {
    render(<Agents />);
    await screen.findByRole("heading", { level: 1, name: "AI Agents" });
    expect(screen.queryByRole("button", { name: /install|update|launch|configure|enable|disable/i })).not.toBeInTheDocument();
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
