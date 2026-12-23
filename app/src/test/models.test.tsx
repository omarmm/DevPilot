import { beforeEach, describe, expect, it } from "vitest";
import { render as baseRender, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactElement } from "react";
import { Models } from "../features/Models";
import { setBackend } from "../lib/ipc";
import { createMockBackend } from "../lib/mock";
import { resetQueryCache } from "../lib/query";
import { TaskProvider } from "../lib/tasks";

const render = (ui: ReactElement) => baseRender(<TaskProvider>{ui}</TaskProvider>);

function recording() {
  const calls: string[] = [];
  const base = createMockBackend({ latency: 0 });
  setBackend({ ...base, invoke: <T,>(command: string, args?: Record<string, unknown>) => {
    calls.push(`${command}:${JSON.stringify(args ?? {})}`);
    return base.invoke<T>(command, args);
  } });
  return calls;
}

beforeEach(() => resetQueryCache());

describe("Local Models", () => {
  it("shows hardware, installed models with fit and capabilities, and suggestions", async () => {
    recording();
    const user = userEvent.setup();
    render(<Models />);
    expect(await screen.findByText(/NVIDIA GeForce RTX 4060 8.0 GB/)).toBeInTheDocument();
    expect(screen.getByText("qwen3:8b")).toBeInTheDocument();
    expect(screen.getByText("Partly on CPU")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /^qwen3:8b/ }));
    // Each label appears once as a filter button and once as a capability chip.
    expect(screen.getAllByText("Tools")).toHaveLength(2);
    expect(screen.getAllByText("Reasoning")).toHaveLength(2);
    expect(screen.getByText(/Loaded now, 100% in GPU memory/)).toBeInTheDocument();
    // Filter suggestions by capability.
    expect(screen.getByText("qwen2.5-coder:7b")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Vision" }));
    expect(screen.queryByText("qwen2.5-coder:7b")).not.toBeInTheDocument();
    expect(screen.getByText("qwen2.5vl:7b")).toBeInTheDocument();
  });

  it("downloads and removes only after the command is confirmed", async () => {
    const calls = recording();
    const user = userEvent.setup();
    render(<Models />);
    await user.click(await screen.findByRole("button", { name: /^qwen2.5vl:7b/ }));
    await user.click(screen.getByRole("button", { name: "Download qwen2.5vl:7b" }));
    expect(within(screen.getByRole("dialog")).getByText("ollama pull qwen2.5vl:7b")).toBeInTheDocument();
    expect(calls.some((c) => c.startsWith("models_pull"))).toBe(false);
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Download" }));
    await waitFor(() => expect(calls.some((c) => c.startsWith("models_pull") && c.includes("qwen2.5vl:7b"))).toBe(true));

    await user.click(screen.getByRole("button", { name: /^qwen3:8b/ }));
    await user.click(await screen.findByRole("button", { name: "Remove qwen3:8b" }));
    expect(within(screen.getByRole("dialog")).getByText("ollama rm qwen3:8b")).toBeInTheDocument();
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(calls.some((c) => c.startsWith("models_remove"))).toBe(true));
  });
});

describe("Local Models transfer", () => {
  it("exports a model to the chosen folder after confirmation", async () => {
    const calls = recording();
    const user = userEvent.setup();
    render(<Models />);
    await user.click(await screen.findByRole("button", { name: /^qwen3:8b/ }));
    await user.click(await screen.findByRole("button", { name: "Export qwen3:8b" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(/\/media\/usb\/DevPilot-Ollama-Models/, { selector: "code" })).toBeInTheDocument();
    expect(calls.some((c) => c.startsWith("models_export"))).toBe(false);
    await user.click(within(dialog).getByRole("button", { name: "Export" }));
    await waitFor(() => expect(calls.some((c) => c.startsWith("models_export") && c.includes("qwen3:8b") && c.includes("/media/usb"))).toBe(true));
  });

  it("imports only the ticked models that are complete and not installed", async () => {
    const calls = recording();
    const user = userEvent.setup();
    render(<Models />);
    await user.click(await screen.findByRole("button", { name: "Import from folder" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(/qwen3:8b · 5.2 GB · already installed/)).toBeInTheDocument();
    expect(within(dialog).getByText(/gemma3:12b .* incomplete/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Import" }));
    await waitFor(() => expect(calls.some((c) => c.startsWith("models_import"))).toBe(true));
    const call = calls.find((c) => c.startsWith("models_import"))!;
    expect(call).toContain('"names":["qwen3:4b"]');
  });
});

describe("Local Models performance", () => {
  it("shows a tip for a partly-on-CPU model and applies settings after confirmation", async () => {
    const calls = recording();
    const user = userEvent.setup();
    render(<Models />);
    await user.click(await screen.findByRole("button", { name: /^qwen2.5-coder:14b/ }));
    expect(screen.getByText(/Tip: Turn on Flash Attention with a q8_0 KV cache/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Edit settings" }));
    const dialog = await screen.findByRole("dialog");
    await user.selectOptions(within(dialog).getByLabelText(/KV cache precision/), "q8_0");
    await user.click(within(dialog).getByRole("button", { name: "Apply and restart" }));
    expect(within(dialog).getByText(/needs Flash Attention/)).toBeInTheDocument();
    expect(calls.some((c) => c.startsWith("models_tuning_apply"))).toBe(false);
    await user.click(within(dialog).getByLabelText("Flash Attention"));
    await user.selectOptions(within(dialog).getByLabelText(/Default context length/), "8192");
    await user.click(within(dialog).getByRole("button", { name: "Apply and restart" }));
    await waitFor(() => expect(calls.some((c) => c.startsWith("models_tuning_apply"))).toBe(true));
    const call = calls.find((c) => c.startsWith("models_tuning_apply"))!;
    expect(call).toContain('"flashAttention":true');
    expect(call).toContain('"kvCache":"q8_0"');
    expect(call).toContain('"context":8192');
  });
});

describe("Install Ollama", () => {
  it("shows what the installer will do and opens it only after confirmation", async () => {
    const calls: string[] = [];
    const base = createMockBackend({ latency: 0 });
    setBackend({ ...base, invoke: async <T,>(command: string, args?: Record<string, unknown>) => {
      calls.push(command);
      if (command === "models_snapshot") {
        const snap = await base.invoke<Record<string, unknown>>(command, args);
        return { ...snap, state: "notInstalled", models: [], installNotes: ["No supported GPU found: models will run on the CPU, so choose small ones."], installCommand: "curl -fsSL https://ollama.com/install.sh -o /tmp/x.sh && sh /tmp/x.sh" } as T;
      }
      return base.invoke<T>(command, args);
    } });
    const user = userEvent.setup();
    render(<Models />);
    await user.click(await screen.findByRole("button", { name: "Install Ollama" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(/will run on the CPU/)).toBeInTheDocument();
    expect(within(dialog).getByText(/ollama.com\/install.sh/)).toBeInTheDocument();
    expect(calls).not.toContain("models_install_ollama");
    await user.click(within(dialog).getByRole("button", { name: "Open installer" }));
    await waitFor(() => expect(calls).toContain("models_install_ollama"));
  });
});

describe("Try a model", () => {
  it("runs a chat test and a tool check and shows the verdict and speed", async () => {
    const calls = recording();
    const user = userEvent.setup();
    render(<Models />);
    await user.click(await screen.findByRole("button", { name: /^qwen3:8b/ }));
    expect(screen.queryByRole("button", { name: /Test vision/ })).not.toBeInTheDocument();
    expect(screen.getByText(/Last test on this computer: 31.2 tokens\/s \(Comfortable\)/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Try qwen3:8b" }));
    const dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "Run" }));
    expect(await screen.findByText(/qwen3:8b: The model answered/)).toBeInTheDocument();
    expect(screen.getByText(/24.5 tokens\/s/)).toBeInTheDocument();
    expect(screen.getByText("Comfortable.")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Test tool calling qwen3:8b" }));
    expect(await screen.findByText(/Tool calling works/)).toBeInTheDocument();
    expect(calls.filter((c) => c.startsWith("models_test"))).toHaveLength(2);
  });
});

describe("Not enough free memory", () => {
  const LOW = { level: "lowMemory", label: "Not enough free memory", detail: "Needs about 5.8 GB of system memory, but only 3.3 GB of system memory is free right now. Close other programs first.", needsMb: 5900 };

  /** Backend whose qwen3:8b reports low memory from the given snapshot read onwards. */
  function lowFrom(read: number) {
    const calls: string[] = [];
    let reads = 0;
    const base = createMockBackend({ latency: 0 });
    setBackend({ ...base, invoke: async <T,>(command: string, args?: Record<string, unknown>) => {
      calls.push(command);
      const out = await base.invoke<T>(command, args);
      if (command !== "models_snapshot" || ++reads < read) return out;
      const snap = out as { models: { name: string }[] };
      return { ...snap, models: snap.models.map((m) => (m.name === "qwen3:8b" ? { ...m, fit: LOW } : m)) } as T;
    } });
    return calls;
  }

  it("shows a badge and asks before loading the model", async () => {
    const calls = lowFrom(1);
    const user = userEvent.setup();
    render(<Models />);
    const row = await screen.findByRole("button", { name: /^qwen3:8b/ });
    expect(within(row).getByText("Not enough free memory")).toBeInTheDocument();
    await user.click(row);
    await user.click(screen.getByRole("button", { name: "Try qwen3:8b" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(/only 3.3 GB of system memory is free/)).toBeInTheDocument();
    expect(within(dialog).queryByRole("button", { name: "Run" })).not.toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(calls).not.toContain("models_test");

    // Tool checks normally start at once; they ask first here too.
    await user.click(screen.getByRole("button", { name: "Test tool calling qwen3:8b" }));
    const confirm = await screen.findByRole("dialog");
    expect(calls).not.toContain("models_test");
    await user.click(within(confirm).getByRole("button", { name: "Run anyway" }));
    await waitFor(() => expect(calls).toContain("models_test"));
  });

  it("notices memory that ran low after the page was loaded", async () => {
    lowFrom(2);
    const user = userEvent.setup();
    render(<Models />);
    await user.click(await screen.findByRole("button", { name: /^qwen3:8b/ }));
    expect(screen.queryByText("Not enough free memory")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Try qwen3:8b" }));
    expect(within(await screen.findByRole("dialog")).getByRole("button", { name: "Run anyway" })).toBeInTheDocument();
  });
});
