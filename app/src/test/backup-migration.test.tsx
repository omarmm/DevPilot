import { beforeEach, describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import { BackupMigration } from "../features/BackupMigration";
import { setBackend } from "../lib/ipc";
import { createMockBackend } from "../lib/mock";
import { resetQueryCache } from "../lib/query";

beforeEach(() => {
  resetQueryCache();
  setBackend(createMockBackend({ latency: 0 }));
});

describe("Backup & Migration discovery", () => {
  it("renders local backup inventory and storage location", async () => {
    render(<BackupMigration />);
    expect(await screen.findByRole("heading", { level: 1, name: "Backup & Migration" })).toBeInTheDocument();
    expect(screen.getByText("Local safety backups")).toBeInTheDocument();
    expect(screen.getByText("Latest backup")).toBeInTheDocument();
    expect(screen.getByText("/home/dev/.local/share/linux-work-setup/backups")).toBeInTheDocument();
    expect(screen.getByText(/20261214-091522-118204/)).toBeInTheDocument();
  });

  it("documents migration scope, exclusions and read-only boundary", async () => {
    render(<BackupMigration />);
    await screen.findByRole("heading", { level: 1, name: "Backup & Migration" });
    expect(screen.getByText("Project folders — opt-in")).toBeInTheDocument();
    expect(screen.getByText(/Private SSH keys, credential stores and tokens/)).toBeInTheDocument();
    expect(screen.getByText(/no backup, export, import or restore is performed here/i)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /create backup|export|import|restore/i })).not.toBeInTheDocument();
  });

  it("documents manual old-backup deletion as planned, not active", async () => {
    render(<BackupMigration />);
    await screen.findByRole("heading", { level: 1, name: "Backup & Migration" });
    expect(screen.getByText("Backup retention")).toBeInTheDocument();
    expect(screen.getByText(/manually delete selected old safety backups/i)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /delete backup/i })).not.toBeInTheDocument();
  });

  it("shows an empty state when no local backups are recorded", async () => {
    const backend = createMockBackend({ latency: 0 });
    setBackend({
      native: false,
      invoke: async <T,>(command: string, args?: Record<string, unknown>) => {
        if (command === "backups_list") return [] as T;
        return backend.invoke<T>(command, args);
      },
      listen: backend.listen,
    });
    render(<BackupMigration />);
    expect(await screen.findByText("No recorded backups found")).toBeInTheDocument();
  });
});
