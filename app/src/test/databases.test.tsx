import { beforeEach, describe, expect, it } from "vitest";
import { render as baseRender, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactElement } from "react";
import { TaskProvider } from "../lib/tasks";
import { Databases } from "../features/Databases";
import type { Backend } from "../lib/ipc";
import { setBackend } from "../lib/ipc";
import { resetQueryCache } from "../lib/query";
import type { DatabaseSnapshot, ServerStatus } from "../lib/types";

const render = (ui: ReactElement) => baseRender(<TaskProvider>{ui}</TaskProvider>);

const server = (overrides: Partial<ServerStatus>): ServerStatus => ({
  id: "mysql",
  name: "MySQL Server",
  engine: "mysql",
  package: "mysql-server",
  service: "mysql",
  port: 3306,
  conflicts: [],
  clients: ["mysql"],
  installedVersion: "8.0.40",
  candidateVersion: "8.0.41",
  unitLoaded: true,
  active: "active",
  enabled: "enabled",
  health: "ok",
  label: "Running",
  blockers: [],
  canConfigureAccess: false,
  ...overrides,
});

const snapshot = (overrides: Partial<DatabaseSnapshot> = {}): DatabaseSnapshot => ({
  systemdAvailable: true,
  servers: [
    server({}),
    server({
      id: "mariadb",
      name: "MariaDB Server",
      engine: "mariadb",
      package: "mariadb-server",
      service: "mariadb",
      conflicts: ["mysql"],
      installedVersion: null,
      candidateVersion: "10.11.8",
      unitLoaded: false,
      active: "not installed",
      enabled: "—",
      health: "missing",
      label: "Not installed",
      blockers: ["MySQL Server is installed and uses the same default port."],
    }),
    server({
      id: "postgresql",
      name: "PostgreSQL Server",
      engine: "postgresql",
      package: "postgresql",
      service: "postgresql",
      port: 5432,
      clients: ["psql"],
      active: "inactive",
      enabled: "disabled",
      health: "attention",
      label: "Stopped",
    }),
    server({
      id: "redis",
      name: "Redis Server",
      engine: "redis",
      package: "redis-server",
      service: "redis-server",
      port: 6379,
      clients: ["redis-cli"],
      installedVersion: "7.0.15",
      candidateVersion: "7.0.15",
      active: "failed",
      enabled: "enabled",
      health: "error",
      label: "Failed",
      blockers: ["An unmanaged Redis server (PID 48211) is using port 6380."],
    }),
  ],
  unmanaged: [
    {
      pid: 48211,
      name: "Redis server",
      binary: "/opt/redis/bin/redis-server",
      port: 6380,
      datadir: "/tmp/redis-data",
      socket: "/tmp/redis.sock",
    },
  ],
  ...overrides,
});

function backend(invoke: Backend["invoke"]): Backend {
  return { native: false, invoke, listen: async () => () => {} };
}

const okBackend = (data: DatabaseSnapshot) => backend(async () => data as never);

beforeEach(() => {
  resetQueryCache();
});

describe("Databases page", () => {
  it("renders summary counts, server cards, versions, states, conflicts and blockers", async () => {
    setBackend(okBackend(snapshot()));
    render(<Databases />);

    expect(await screen.findByRole("heading", { level: 1, name: "Databases" })).toBeInTheDocument();
    const user = userEvent.setup();
    const row = (name: string) => screen.getByRole("button", { name: new RegExp(`^${name}`) }).closest('[role="listitem"]') as HTMLElement;
    const open = async (name: string) => {
      await user.click(within(row(name)).getByRole("button", { name: new RegExp(`^${name}`) }));
      return row(name);
    };
    for (const name of ["MySQL Server", "MariaDB Server", "PostgreSQL Server", "Redis Server"]) {
      expect(row(name)).toBeInTheDocument();
    }
    // Collapsed by default: no actions or details until a row is chosen.
    expect(screen.queryByRole("button", { name: "Update MySQL Server" })).not.toBeInTheDocument();
    expect(screen.getAllByText("Running").length).toBeGreaterThan(0);
    expect(screen.getAllByText("1").length).toBeGreaterThan(0);

    const mysql = await open("MySQL Server");
    expect(within(mysql).getByText("3306")).toBeInTheDocument();
    expect(within(mysql).getByText("8.0.40")).toBeInTheDocument();
    expect(within(mysql).getByText("8.0.41")).toBeInTheDocument();
    expect(within(mysql).getByText("enabled")).toBeInTheDocument();
    expect(within(mysql).getByText("Running")).toBeInTheDocument();
    // Only actions that fit each server's state are offered.
    const names = (card: HTMLElement) => within(card).queryAllByRole("button").slice(1).map((b) => b.textContent);
    expect(names(mysql)).toEqual(["Update", "Restart", "Stop", "Disable at boot"]);

    const mariadb = await open("MariaDB Server");
    expect(within(mariadb).getByText("Not installed")).toBeInTheDocument();
    expect(within(mariadb).getAllByText(/MySQL Server/).length).toBeGreaterThan(0);
    expect(within(mariadb).getByText("MySQL Server is installed and uses the same default port.")).toBeInTheDocument();
    expect(within(mariadb).getByText("10.11.8")).toBeInTheDocument();
    expect(names(mariadb)).toEqual(["Install"]);

    const postgres = await open("PostgreSQL Server");
    expect(within(postgres).getByText("Stopped")).toBeInTheDocument();
    expect(within(postgres).getByText("disabled")).toBeInTheDocument();
    expect(within(postgres).getByText("5432")).toBeInTheDocument();
    expect(names(postgres)).toEqual(["Update", "Start", "Enable at boot"]);

    const redis = await open("Redis Server");
    expect(within(redis).getByText("Failed")).toBeInTheDocument();
  });

  it("renders unmanaged processes with pid, binary, port, datadir and socket", async () => {
    setBackend(okBackend(snapshot()));
    render(<Databases />);
    await userEvent.setup().click(await screen.findByRole("button", { name: /^Redis Server/ }));
    expect(await screen.findByText("PID 48211")).toBeInTheDocument();
    expect(screen.getByText("/opt/redis/bin/redis-server")).toBeInTheDocument();
    expect(screen.getByText("Port 6380")).toBeInTheDocument();
    expect(screen.getByText(/Datadir:/)).toHaveTextContent("/tmp/redis-data");
    expect(screen.getByText(/Socket:/)).toHaveTextContent("/tmp/redis.sock");
    expect(screen.getByText(/An unmanaged Redis server \(PID 48211\) is using port 6380\./)).toBeInTheDocument();
  });

  it("shows a clear callout when systemd is unavailable", async () => {
    setBackend(okBackend(snapshot({ systemdAvailable: false, unmanaged: [] })));
    render(<Databases />);
    expect(await screen.findByText("Systemd is not available")).toBeInTheDocument();
    expect(screen.getByText(/Service state \(active and enabled\) cannot be read/)).toBeInTheDocument();
    expect(screen.getByText("No unmanaged database processes detected.")).toBeInTheDocument();
  });

  it("shows an empty state when no servers are returned", async () => {
    setBackend(okBackend(snapshot({ servers: [], unmanaged: [] })));
    render(<Databases />);
    expect(await screen.findByText("No database servers found")).toBeInTheDocument();
  });

  it("runs a service action only after confirmation", async () => {
    const calls: [string, unknown][] = [];
    setBackend(
      backend(async (command, args) => {
        calls.push([command, args]);
        if (command === "databases_snapshot") return snapshot() as never;
        return (command === "tasks_list" ? [] : 7) as never;
      }),
    );
    const user = userEvent.setup();
    render(<Databases />);
    await user.click(await screen.findByRole("button", { name: /^MySQL Server/ }));
    await user.click(await screen.findByRole("button", { name: "Stop MySQL Server" }));
    expect(screen.getByText("pkexec systemctl stop mysql")).toBeInTheDocument();
    expect(calls.map(([c]) => c)).not.toContain("database_service");
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Stop" }));
    expect(calls).toContainEqual(["database_service", { id: "mysql", action: "stop" }]);
  });

  it("shows a loading state while the snapshot is pending", () => {
    setBackend(backend(() => new Promise(() => {})));
    render(<Databases />);
    expect(screen.getByRole("heading", { level: 1, name: "Databases" })).toBeInTheDocument();
    expect(screen.getByLabelText("Loading")).toBeInTheDocument();
  });

  it("shows an error state when the snapshot fails", async () => {
    setBackend(
      backend(async () => {
        throw { code: "externalTool", message: "Package status could not be read.", hint: "Check APT, then retry.", detail: null };
      }),
    );
    render(<Databases />);
    expect(await screen.findByText("Package status could not be read.")).toBeInTheDocument();
    expect(screen.getByText("Check APT, then retry.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Retry" })).toBeInTheDocument();
  });
});
