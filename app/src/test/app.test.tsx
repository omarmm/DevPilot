import { beforeEach, describe, expect, it } from "vitest";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { App } from "../App";
import { setBackend } from "../lib/ipc";
import { createMockBackend } from "../lib/mock";
import { resetQueryCache } from "../lib/query";

beforeEach(() => {
  resetQueryCache();
  setBackend(createMockBackend({ latency: 0 }));
});

describe("DevPilot shell", () => {
  it("shows the overview with section tiles and attention items", async () => {
    render(<App />);
    expect(await screen.findByText("3 items need your attention")).toBeInTheDocument();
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

describe("Environment install flow", () => {
  it("selects packages, confirms with the exact command and tracks the task", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(screen.getByRole("navigation")).getByRole("button", { name: /Environment/ }));
    await user.click(await screen.findByRole("checkbox", { name: "Select composer" }));
    await user.click(screen.getByRole("checkbox", { name: "Select git" }));
    // Up-to-date packages cannot be selected.
    expect(screen.getByRole("checkbox", { name: "Select curl" })).toBeDisabled();

    await user.click(screen.getByRole("button", { name: "Install and update 2" }));
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText("pkexec apt-get install -y composer git")).toBeInTheDocument();

    await user.click(within(dialog).getByRole("button", { name: "Install and update" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    // Selection is cleared and the task completes with a notification.
    expect(screen.queryByRole("region", { name: "Selection" })).not.toBeInTheDocument();
    expect(await screen.findByText("Completed successfully.", {}, { timeout: 4000 })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /Activity/ }));
    expect(within(screen.getByRole("dialog", { name: "Activity" })).getByText("Install 2 packages")).toBeInTheDocument();
  });

  it("cancelling the confirmation runs nothing", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(screen.getByRole("navigation")).getByRole("button", { name: /Environment/ }));
    await user.click(await screen.findByRole("checkbox", { name: "Select composer" }));
    await user.click(screen.getByRole("button", { name: "Install 1" }));
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /Activity/ }));
    expect(await screen.findByText("No activity yet")).toBeInTheDocument();
  });

  it("filters to updates and shows an empty state when nothing matches", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(screen.getByRole("navigation")).getByRole("button", { name: /Environment/ }));
    await screen.findByRole("checkbox", { name: "Select composer" });
    await user.click(screen.getByRole("button", { name: "Updates" }));
    expect(screen.queryByRole("checkbox", { name: "Select composer" })).not.toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: "Select git" })).toBeInTheDocument();
    await user.type(screen.getByRole("textbox", { name: "Filter packages" }), "zzz");
    expect(screen.getByText("No packages match")).toBeInTheDocument();
  });
});
