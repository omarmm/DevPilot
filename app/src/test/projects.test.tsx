import { beforeEach, describe, expect, it } from "vitest";
import { render as baseRender, screen, within } from "@testing-library/react";
import type { ReactElement } from "react";
import { TaskProvider } from "../lib/tasks";
import userEvent from "@testing-library/user-event";
import { Projects } from "../features/Projects";
import type { Backend } from "../lib/ipc";
import { setBackend } from "../lib/ipc";
import { resetQueryCache } from "../lib/query";
import type { ProjectsSnapshot, RepoStatus } from "../lib/types";

const render = (ui: ReactElement) => baseRender(<TaskProvider>{ui}</TaskProvider>);

const HOME = "/home/dev";

const snapshot: ProjectsSnapshot = {
  roots: [
    { path: `${HOME}/Projects`, primary: true, exists: true, gitProfileId: null },
    { path: `${HOME}/Elsewhere`, primary: false, exists: false, gitProfileId: "p-work" },
  ],
  projects: [
    { name: "api-gateway", path: `${HOME}/Projects/work/api-gateway`, root: `${HOME}/Projects`, isGit: true, workspaceId: null, gitProfileId: "p-work", hasSerena: true },
    { name: "Personal", path: `${HOME}/Projects/personal`, root: `${HOME}/Projects`, isGit: false, workspaceId: "w-personal", gitProfileId: "p-personal", hasSerena: false },
    { name: "web-dashboard", path: `${HOME}/Projects/personal/web-dashboard`, root: `${HOME}/Projects`, isGit: true, workspaceId: null, gitProfileId: "p-personal", hasSerena: false },
  ],
};

const repoStatus: RepoStatus = {
  branch: "main",
  upstream: "origin/main",
  ahead: 1,
  behind: 2,
  changed: 3,
  untracked: 4,
  userName: "Dev Example",
  userEmail: "dev@company.example",
};

interface Call {
  command: string;
  args: Record<string, unknown>;
}

function recordingBackend(calls: Call[], overrides: Partial<Record<string, () => unknown>> = {}): Backend {
  return {
    native: false,
    async invoke<T>(command: string, args: Record<string, unknown> = {}) {
      calls.push({ command, args });
      if (overrides[command]) return overrides[command]() as T;
      switch (command) {
        case "projects_snapshot":
          return structuredClone(snapshot) as T;
        case "project_details":
          return structuredClone(repoStatus) as T;
        case "open_path":
          return null as T;
        default:
          throw { code: "unsupported", message: `No handler for ${command}`, hint: null, detail: null };
      }
    },
    listen: async () => () => {},
  };
}

beforeEach(() => {
  resetQueryCache();
});

describe("Projects page", () => {
  it("renders workspace roots, primary distinction and existence", async () => {
    const calls: Call[] = [];
    setBackend(recordingBackend(calls));
    render(<Projects />);

    expect((await screen.findAllByText(`${HOME}/Projects`)).length).toBeGreaterThan(0);
    expect(screen.getByText(`${HOME}/Elsewhere`)).toBeInTheDocument();
    expect(screen.getAllByText("Primary").length).toBeGreaterThan(0);
    expect(screen.getByText("Exists")).toBeInTheDocument();
    expect(screen.getByText("Not found")).toBeInTheDocument();
    expect(screen.getByText(/Git profile p-work/)).toBeInTheDocument();
  });

  it("renders discovered projects, registered workspaces, Git state, Serena and profiles", async () => {
    const calls: Call[] = [];
    setBackend(recordingBackend(calls));
    render(<Projects />);

    expect(await screen.findByRole("button", { name: /api-gateway/ })).toBeInTheDocument();
    const apiButton = screen.getByRole("button", { name: /api-gateway/ });
    expect(within(apiButton).getByText("Git")).toBeInTheDocument();
    expect(within(apiButton).getByText("Discovered project")).toBeInTheDocument();
    expect(within(apiButton).getByText("Serena")).toBeInTheDocument();
    expect(within(apiButton).getByText("p-work")).toBeInTheDocument();

    const personal = screen.getByRole("button", { name: /Personal/ });
    expect(within(personal).getByText("Registered workspace")).toBeInTheDocument();
    expect(within(personal).getByText("Not a repository")).toBeInTheDocument();
  });

  it("loads Git details for the selected Git repository", async () => {
    const user = userEvent.setup();
    const calls: Call[] = [];
    setBackend(recordingBackend(calls));
    render(<Projects />);

    await screen.findByRole("button", { name: /web-dashboard/ });
    await user.click(screen.getByRole("button", { name: /web-dashboard/ }));

    expect(await screen.findByText("origin/main")).toBeInTheDocument();
    expect(screen.getByText("main")).toBeInTheDocument();
    expect(screen.getByText(/1 ahead · 2 behind/)).toBeInTheDocument();
    expect(screen.getByText("Dev Example")).toBeInTheDocument();
    expect(screen.getByText("dev@company.example")).toBeInTheDocument();
    // Changed / untracked counts appear as their own facts.
    expect(screen.getByText("Changed")).toBeInTheDocument();
    expect(screen.getByText("Untracked")).toBeInTheDocument();

    const detailCalls = calls.filter((c) => c.command === "project_details");
    expect(detailCalls.some((c) => c.args.path === `${HOME}/Projects/personal/web-dashboard`)).toBe(true);
  });

  it("does not request Git details for a non-Git project", async () => {
    const user = userEvent.setup();
    const calls: Call[] = [];
    setBackend(recordingBackend(calls));
    render(<Projects />);

    await screen.findByRole("button", { name: /Personal/ });
    await user.click(screen.getByRole("button", { name: /Personal/ }));

    expect(await screen.findByText("Not a Git repository")).toBeInTheDocument();
    expect(screen.queryByText("Git status unavailable")).not.toBeInTheDocument();
    const detailPaths = calls.filter((c) => c.command === "project_details").map((c) => c.args.path);
    expect(detailPaths).not.toContain(`${HOME}/Projects/personal`);
  });

  it("opens the selected project folder through openPath", async () => {
    const user = userEvent.setup();
    const calls: Call[] = [];
    setBackend(recordingBackend(calls));
    render(<Projects />);

    await screen.findByRole("button", { name: /web-dashboard/ });
    await user.click(screen.getByRole("button", { name: /web-dashboard/ }));
    await user.click(await screen.findByRole("button", { name: "Open folder" }));

    expect(calls.some((c) => c.command === "open_path" && c.args.path === `${HOME}/Projects/personal/web-dashboard`)).toBe(true);
  });

  it("shows a loading state while the snapshot is pending", () => {
    const pending: Backend = {
      native: false,
      invoke: () => new Promise(() => {}),
      listen: async () => () => {},
    };
    setBackend(pending);
    render(<Projects />);
    expect(screen.getByRole("heading", { level: 1, name: "Projects" })).toBeInTheDocument();
    expect(screen.getByLabelText("Loading")).toBeInTheDocument();
  });

  it("shows an error state when the snapshot fails", async () => {
    const calls: Call[] = [];
    setBackend(
      recordingBackend(calls, {
        projects_snapshot: () => {
          throw { code: "io", message: "Projects could not be read.", hint: "Retry in a moment.", detail: null };
        },
      }),
    );
    render(<Projects />);
    expect(await screen.findByText("Projects could not be read.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Retry" })).toBeInTheDocument();
  });

  it("shows an empty state when no projects are found", async () => {
    const calls: Call[] = [];
    setBackend(
      recordingBackend(calls, {
        projects_snapshot: () => ({ roots: snapshot.roots, projects: [] }),
      }),
    );
    render(<Projects />);
    expect(await screen.findByText("No projects found")).toBeInTheDocument();
    expect(calls.some((c) => c.command === "project_details")).toBe(false);
  });
});
