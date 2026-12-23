import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render as baseRender, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Models } from "../features/Models";
import { scaledSize } from "../lib/image";
import { setBackend } from "../lib/ipc";
import { createMockBackend } from "../lib/mock";
import { resetQueryCache } from "../lib/query";
import { TaskProvider } from "../lib/tasks";

// jsdom has no image decoder or canvas; the size rule is tested on its own below.
vi.mock("../lib/image", async (original) => ({
  ...(await original<typeof import("../lib/image")>()),
  prepareImage: async (url: string) => {
    if (!url.startsWith("data:image/")) throw new Error("not an image");
    return { url: "data:image/jpeg;base64,/9j/PREPARED", width: 1024, height: 576, originalWidth: 1920, originalHeight: 1080 };
  },
}));

function setup(clipboard: string | null = "data:image/png;base64,iVBORw0KGgo") {
  const calls: { command: string; args?: Record<string, unknown> }[] = [];
  const base = createMockBackend({ latency: 0 });
  setBackend({ ...base, invoke: async <T,>(command: string, args?: Record<string, unknown>) => {
    calls.push({ command, args });
    if (command === "clipboard_image") return clipboard as T;
    const out = await base.invoke<T>(command, args);
    if (command !== "models_snapshot") return out;
    const snap = out as { models: { name: string }[] };
    return { ...snap, models: snap.models.map((m) => (m.name === "qwen3:8b" ? { ...m, capabilities: ["completion", "vision"] } : m)) } as T;
  } });
  baseRender(<TaskProvider><Models /></TaskProvider>);
  return { calls, sent: () => calls.filter((c) => c.command === "models_try_image") };
}

async function openDialog(user: ReturnType<typeof userEvent.setup>) {
  await user.click(await screen.findByRole("button", { name: /^qwen3:8b/ }));
  await user.click(screen.getByRole("button", { name: "Try image qwen3:8b" }));
  return screen.findByRole("dialog");
}

beforeEach(() => resetQueryCache());

describe("Try an image", () => {
  it("is offered only for vision models", async () => {
    setup();
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: /^qwen2.5-coder:14b/ }));
    expect(screen.queryByRole("button", { name: /^Try image/ })).not.toBeInTheDocument();
  });

  it("pastes with Ctrl+V, sends the scaled image with the chosen prompt and shows the answer", async () => {
    const { calls, sent } = setup();
    const user = userEvent.setup();
    const dialog = await openDialog(user);
    // Nothing touches the clipboard until the user asks.
    expect(calls.some((c) => c.command === "clipboard_image")).toBe(false);
    await user.click(within(dialog).getByRole("button", { name: "Run" }));
    expect(within(dialog).getByRole("alert")).toHaveTextContent("Paste or choose an image first.");

    fireEvent.paste(document.body, { clipboardData: { types: [] } });
    expect(await within(dialog).findByText(/1920 × 1080, sent as 1024 × 576/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Tutorial step" }));
    expect(sent()).toHaveLength(0);
    await user.click(within(dialog).getByRole("button", { name: "Run" }));
    expect(await screen.findByText(/answered about your image/)).toBeInTheDocument();
    expect(screen.getByText(/read the image in 12.4s/)).toBeInTheDocument();
    expect(screen.getByAltText("Image that was sent")).toBeInTheDocument();
    expect(sent()[0]!.args).toMatchObject({ name: "qwen3:8b", image: "/9j/PREPARED" });
    expect(String(sent()[0]!.args!.prompt)).toContain("tutorial step");
  });

  it("leaves pasted text to the prompt field", async () => {
    const { calls } = setup();
    const dialog = await openDialog(userEvent.setup());
    fireEvent.paste(within(dialog).getByLabelText("Prompt"), { clipboardData: { types: ["text/plain"] } });
    expect(calls.some((c) => c.command === "clipboard_image")).toBe(false);
  });

  it("explains an empty clipboard and accepts a file instead", async () => {
    setup(null);
    const user = userEvent.setup();
    const dialog = await openDialog(user);
    await user.click(within(dialog).getByRole("button", { name: "Paste image" }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent("no image on the clipboard");
    await user.upload(within(dialog).getByLabelText("Image file"), new File(["x"], "shot.png", { type: "image/png" }));
    expect(await within(dialog).findByAltText("Image to send")).toBeInTheDocument();
    await waitFor(() => expect(within(dialog).queryByRole("alert")).not.toBeInTheDocument());
  });
});

describe("scaledSize", () => {
  it("limits the longest edge and never enlarges", () => {
    expect(scaledSize(1920, 1080)).toEqual([1024, 576]);
    expect(scaledSize(1080, 1920)).toEqual([576, 1024]);
    expect(scaledSize(640, 480)).toEqual([640, 480]);
    expect(scaledSize(5000, 1)).toEqual([1024, 1]);
  });
});
