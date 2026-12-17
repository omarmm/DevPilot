import { beforeEach, describe, expect, it } from "vitest";
import { render as baseRender, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactElement } from "react";
import { BackupMigration } from "../features/BackupMigration";
import { setBackend } from "../lib/ipc";
import { createMockBackend } from "../lib/mock";
import { resetQueryCache } from "../lib/query";
import { TaskProvider } from "../lib/tasks";

const render = (ui: ReactElement) => baseRender(<TaskProvider>{ui}</TaskProvider>);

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

  it("deletes only the chosen older backup after confirmation", async () => {
    const user = userEvent.setup();
    render(<BackupMigration />);
    await user.click(await screen.findByRole("button", { name: /delete backup.*20261209-174003-552901/i }));
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText(/cannot be undone/i)).toBeInTheDocument();
    expect(within(dialog).queryByRole("checkbox")).not.toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Delete permanently" }));
    await waitFor(() => expect(screen.queryByText(/20261209-174003-552901/)).not.toBeInTheDocument());
    expect(screen.getByText(/20261214-091522-118204/)).toBeInTheDocument();
  });

  it("requires a stronger confirmation for the newest backup", async () => {
    const user = userEvent.setup();
    render(<BackupMigration />);
    await user.click(await screen.findByRole("button", { name: /delete backup.*20261214-091522-118204/i }));
    const confirm = screen.getByRole("button", { name: "Delete permanently" });
    expect(confirm).toBeDisabled();
    await user.click(screen.getByRole("checkbox", { name: /latest backup/i }));
    expect(confirm).toBeEnabled();
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(screen.getByText(/20261214-091522-118204/)).toBeInTheDocument();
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
