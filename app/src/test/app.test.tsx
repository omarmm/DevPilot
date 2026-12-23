import { beforeEach, describe, expect, it } from "vitest";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { App } from "../App";
import { setBackend, type Backend } from "../lib/ipc";
import { createMockBackend } from "../lib/mock";
import { resetQueryCache } from "../lib/query";

beforeEach(() => {
  resetQueryCache();
  setBackend(createMockBackend({ latency: 0 }));
});

function recordingMock(): { backend: Backend; calls: string[] } {
  const inner = createMockBackend({ latency: 0 });
  const calls: string[] = [];
  return {
    calls,
    backend: {
      native: false,
      invoke<T>(command: string, args?: Record<string, unknown>) {
        calls.push(command);
        return inner.invoke<T>(command, args);
      },
      listen: inner.listen,
    },
  };
}

describe("Overview and SSH diagnostics", () => {
  it("loading the Overview never triggers SSH diagnostics", async () => {
    const { backend, calls } = recordingMock();
    setBackend(backend);
    render(<App />);
    await screen.findByText(/items? need your attention|looks good/);
    expect(calls).toContain("overview_snapshot");
    expect(calls).not.toContain("ssh_diagnostics");
  });

  it("the Overview Git tile agrees with the Git snapshot in browser mode", async () => {
    const backend = createMockBackend({ latency: 0 });
    const git = await backend.invoke<import("../lib/types").GitSnapshot>("git_snapshot");
    const overview = await backend.invoke<import("../lib/types").OverviewSnapshot>("overview_snapshot");
    const tile = overview.sections.find((s) => s.section === "git")!;
    expect(tile.headline).toBe(`${git.profiles.length} identities`);
    const ready = git.profiles.filter((p) => p.authStatus.health === "ok").length;
    expect(tile.detail).toBe(`${ready} ready to authenticate`);
    const gitAttention = overview.attention.filter((a) => a.section === "git").map((a) => a.title);
    expect(gitAttention).toEqual(git.profiles.filter((p) => p.authStatus.health !== "ok").map((p) => `${p.name}: ${p.authStatus.label}`));
  });
});

describe("DevPilot shell", () => {
  it("shows the overview with section tiles and attention items", async () => {
    render(<App />);
    expect(await screen.findByText("4 items need your attention")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Environment: 24 installed/ })).toBeInTheDocument();
    expect(screen.getByText("Work: Signed in, inactive")).toBeInTheDocument();
  });

  it("navigates with the sidebar and marks the current page", async () => {
    const user = userEvent.setup();
    render(<App />);
    const nav = screen.getByRole("navigation");
    await user.click(within(nav).getByRole("button", { name: /Environment/ }));
    expect(within(nav).getByRole("button", { name: /Environment/ })).toHaveAttribute("aria-current", "page");
    expect(await screen.findByRole("heading", { level: 1, name: "Environment" })).toBeInTheDocument();
  });

  it("opens the command palette with Ctrl+K and runs a command", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.keyboard("{Control>}k{/Control}");
    const input = screen.getByRole("combobox", { name: "Command" });
    await user.type(input, "settings");
    await user.keyboard("{Enter}");
    expect(await screen.findByRole("heading", { level: 1, name: "Settings" })).toBeInTheDocument();
    expect(screen.queryByRole("dialog", { name: "Command palette" })).not.toBeInTheDocument();
  });

  it("shows the migrated Databases page instead of the pending placeholder", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(screen.getByRole("navigation")).getByRole("button", { name: /Databases/ }));
    expect(await screen.findByRole("heading", { level: 1, name: "Databases" })).toBeInTheDocument();
    expect(screen.queryByText("Moving to the new DevPilot")).not.toBeInTheDocument();
    expect((await screen.findAllByText("MySQL Server")).length).toBeGreaterThan(0);
  });

  it("shows the migrated Projects page instead of the pending placeholder", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(screen.getByRole("navigation")).getByRole("button", { name: /Projects/ }));
    expect(await screen.findByRole("heading", { level: 1, name: "Projects" })).toBeInTheDocument();
    expect(screen.queryByText("Moving to the new DevPilot")).not.toBeInTheDocument();
    expect((await screen.findAllByText("api-gateway")).length).toBeGreaterThan(0);
  });

  it("shows the migrated Backup & Migration discovery page instead of the pending placeholder", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(screen.getByRole("navigation")).getByRole("button", { name: /Backup & Migration/ }));
    expect(await screen.findByRole("heading", { level: 1, name: "Backup & Migration" })).toBeInTheDocument();
    expect(screen.queryByText("Moving to the new DevPilot")).not.toBeInTheDocument();
    expect(screen.getByText("Existing safety backups")).toBeInTheDocument();
  });

  it("shows the migrated Developer Toolkit page instead of the pending placeholder", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(screen.getByRole("navigation")).getByRole("button", { name: /Toolkit/ }));
    expect(await screen.findByRole("heading", { level: 1, name: "Developer Toolkit" })).toBeInTheDocument();
    expect(screen.queryByText("Moving to the new DevPilot")).not.toBeInTheDocument();
    expect(screen.getByText("RTK")).toBeInTheDocument();
  });

  it("shows the migrated AI Agents page instead of the pending placeholder", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(screen.getByRole("navigation")).getByRole("button", { name: /AI Agents/ }));
    expect(await screen.findByRole("heading", { level: 1, name: "AI Agents" })).toBeInTheDocument();
    expect(screen.queryByText("Moving to the new DevPilot")).not.toBeInTheDocument();
    expect(screen.getByText("Claude Code")).toBeInTheDocument();
    expect(screen.getByText("OpenCode")).toBeInTheDocument();
  });

  it("shows the migrated Git & SSH page instead of the pending placeholder", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(screen.getByRole("navigation")).getByRole("button", { name: /Git & SSH/ }));
    expect(await screen.findByRole("heading", { level: 1, name: "Git & SSH" })).toBeInTheDocument();
    expect(screen.queryByText("Moving to the new DevPilot")).not.toBeInTheDocument();
    expect((await screen.findAllByText("Personal")).length).toBeGreaterThan(0);
    expect((await screen.findAllByText("github-personal")).length).toBeGreaterThan(0);
  });

  it("switches theme from settings", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(screen.getByRole("navigation")).getByRole("button", { name: /Settings/ }));
    await user.click(await screen.findByRole("button", { name: "Dark" }));
    expect(document.documentElement.dataset.theme).toBe("dark");
    await user.click(screen.getByRole("button", { name: "Light" }));
    expect(document.documentElement.dataset.theme).toBe("light");
  });
});

describe("Environment actions", () => {
  it("asks for confirmation before APT runs", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(screen.getByRole("navigation")).getByRole("button", { name: /Environment/ }));
    await user.click(await screen.findByRole("button", { name: /^PHP/ }));
    await screen.findByText("composer");
    await user.click(screen.getAllByRole("button", { name: /^Install / })[0]!);
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText(/pkexec apt-get install -y/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("filters the read-only inventory to packages with updates", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(screen.getByRole("navigation")).getByRole("button", { name: /Environment/ }));
    await user.click(await screen.findByRole("button", { name: /^PHP/ }));
    await screen.findByText("composer");
    await user.click(screen.getByRole("button", { name: "Updates" }));
    expect(screen.getByText("git")).toBeInTheDocument();
    expect(screen.queryByText("composer")).not.toBeInTheDocument();
  });

  it("clears a package search from the empty state", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(screen.getByRole("navigation")).getByRole("button", { name: /Environment/ }));
    await user.click(await screen.findByRole("button", { name: /^PHP/ }));
    await screen.findByText("composer");
    await user.type(screen.getByRole("textbox", { name: "Filter packages" }), "zzz");
    expect(screen.getByText("No packages match")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(screen.getByRole("button", { name: /^PHP/ })).toBeInTheDocument();
  });
});
