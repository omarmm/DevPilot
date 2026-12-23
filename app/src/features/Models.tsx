import { useCallback, useMemo, useState, type ReactNode } from "react";
import { Cpu } from "lucide-react";
import { useFormDialog, useTaskBusy } from "../components/actions";
import { Button, Callout, Card, ErrorState, ExpandList, ExpandRow, PageHeader, RefreshButton, SkeletonRows, StatusBadge, TaskInline, useAccordion } from "../components/ui";
import { api } from "../lib/ipc";
import type { PreparedImage } from "../lib/image";
import { useQuery } from "../lib/query";
import { useTasks } from "../lib/tasks";
import type { Hardware, Health, InstalledModel, ModelFit, ModelTestResult, Tuning } from "../lib/types";
import { TryImageDialog } from "./TryImageDialog";

const FIT_HEALTH: Record<ModelFit["level"], Health> = { gpu: "ok", partial: "attention", cpu: "attention", lowMemory: "attention", tooLarge: "error" };
const CAP_LABEL: Record<string, string> = { completion: "Chat", tools: "Tools", vision: "Vision", thinking: "Reasoning", embedding: "Embeddings", insert: "Code insert" };
const FILTERS = [
  { id: "all", label: "All" },
  { id: "tools", label: "Tools" },
  { id: "vision", label: "Vision" },
  { id: "thinking", label: "Reasoning" },
  { id: "embedding", label: "Embeddings" },
];

const gb = (mb: number) => `${(mb / 1024).toFixed(1)} GB`;

function hardwareSummary(hw: Hardware) {
  const gpu = hw.gpus.length > 0 ? hw.gpus.map((g) => `${g.name} ${gb(g.vramTotalMb)}`).join(" + ") : "No supported GPU detected";
  return `${gpu} · RAM ${gb(hw.ramTotalMb)} (${gb(hw.ramAvailableMb)} free) · ${hw.cpuThreads} threads${hw.diskFreeMb === null ? "" : ` · ${gb(hw.diskFreeMb)} free disk`}`;
}

function Caps({ caps }: { caps: string[] }) {
  const shown = caps.filter((c) => CAP_LABEL[c]);
  if (shown.length === 0) return null;
  return (
    <span className="chips">
      {shown.map((c) => (
        <span key={c} className="chip">{CAP_LABEL[c]}</span>
      ))}
    </span>
  );
}

export function Models() {
  const q = useQuery("models", api.models);
  const data = q.data;
  const form = useFormDialog();
  const tasks = useTasks();
  const busy = useTaskBusy("models");
  const acc = useAccordion();
  const [taskId, setTaskId] = useState<number | null>(null);
  const [filter, setFilter] = useState("all");
  const [testId, setTestId] = useState<number | null>(null);
  const testTask = tasks.byId(testId);
  const testResult = testTask?.status === "succeeded" ? (testTask.result as ModelTestResult | null) : null;
  const [image, setImage] = useState<PreparedImage | null>(null);
  const [imageFor, setImageFor] = useState<{ model: string; warning: ReactNode } | null>(null);
  /** What the latest image test sent, shown beside its answer. */
  const [sent, setSent] = useState<string | null>(null);
  const closeImage = useCallback(() => setImageFor(null), []);
  const testBusy = testTask?.status === "running";
  const start = (begin: () => Promise<number>) => void tasks.start(begin).then(setTaskId);

  const addByName = () =>
    form.open({
      title: "Add a model",
      description: "Any name from the Ollama library, for example qwen3:8b. Size is shown on its library page.",
      fields: [{ name: "name", label: "Model name", type: "text" }],
      validate: (v) => (String(v.name).trim() ? null : "Enter a model name."),
      submitLabel: "Continue",
      onSubmit: (v) => download(String(v.name).trim()),
    });
  const download = (name: string) =>
    form.open({
      title: `Download ${name}?`,
      description: "The download can be several gigabytes and runs in the background.",
      command: `ollama pull ${name}`,
      submitLabel: "Download",
      onSubmit: () => start(() => api.pullModel(name)),
    });
  const remove = (name: string) =>
    form.open({
      title: `Remove ${name}?`,
      description: "Frees the disk space. You can download it again later.",
      command: `ollama rm ${name}`,
      submitLabel: "Remove",
      danger: true,
      onSubmit: () => start(() => api.removeModel(name)),
    });

  const installOllama = () =>
    form.open({
      title: "Install Ollama?",
      description: (
        <>
          {data?.installNotes.map((n) => <p key={n}>{n}</p>)}
          <p>A terminal opens and shows every step. When it finishes, come back here and press Refresh.</p>
        </>
      ),
      command: data?.installCommand,
      submitLabel: "Open installer",
      onSubmit: () => void api.installOllama().catch((e: unknown) => form.open({ title: "Could not start the installer", description: e instanceof Error ? e.message : String(e), submitLabel: "OK", onSubmit: () => {} })),
    });
  const runTest = (name: string, kind: "chat" | "tools" | "vision", prompt: string) => void tasks.start(() => api.testModel(name, kind, prompt)).then(setTestId);
  // Free memory changes by the minute, so it is read again on click instead of trusting the list.
  const memoryWarning = async (m: InstalledModel) => {
    const now = await api.models().catch(() => null);
    const fit = now?.models.find((x) => x.name === m.name)?.fit ?? m.fit;
    if (fit.level !== "lowMemory" && fit.level !== "tooLarge") return null;
    return (
      <Callout tone="attention" title={fit.label}>
        {fit.detail} If memory runs out, Linux may stop Ollama or another open program.
      </Callout>
    );
  };
  const checkModel = async (m: InstalledModel, kind: "tools" | "vision") => {
    const warning = await memoryWarning(m);
    if (!warning) return runTest(m.name, kind, "");
    form.open({ title: `Test ${m.name}?`, description: warning, submitLabel: "Run anyway", onSubmit: () => runTest(m.name, kind, "") });
  };
  const openImage = async (m: InstalledModel) => {
    const warning = await memoryWarning(m);
    setImageFor({ model: m.name, warning });
  };
  const runImage = (prompt: string, picked: PreparedImage) => {
    const { model } = imageFor!;
    closeImage();
    setSent(picked.url);
    void tasks.start(() => api.tryImage(model, prompt, picked.url)).then(setTestId);
  };
  const tryModel = async (m: InstalledModel) => {
    const { name } = m;
    const warning = await memoryWarning(m);
    form.open({
      title: `Try ${name}`,
      description: (
        <>
          <p>Sends one prompt to the model on this computer and shows the answer and its speed. Nothing is saved. The first run loads the model, which can take a while.</p>
          {warning}
        </>
      ),
      fields: [{ name: "prompt", label: "Prompt", type: "text", initial: "Write a Python function that reverses a string, in one line." }],
      validate: (v) => (String(v.prompt).trim() ? null : "Write a prompt."),
      submitLabel: warning ? "Run anyway" : "Run",
      onSubmit: (v) => runTest(name, "chat", String(v.prompt)),
    });
  };
  const exportModel = async (name: string) => {
    const dest = await api.chooseFolder();
    if (!dest) return;
    form.open({
      title: `Export ${name}?`,
      description: (
        <>
          Copies the model into <code>{dest}/DevPilot-Ollama-Models</code>. Every file is checked while it is copied. Use a drive formatted exFAT or ext4; FAT32 cannot hold files over 4 GB.
        </>
      ),
      command: `copy ${name} → ${dest}/DevPilot-Ollama-Models`,
      submitLabel: "Export",
      onSubmit: () => start(() => api.exportModel(name, dest)),
    });
  };
  const importModels = async () => {
    const dir = await api.chooseFolder();
    if (!dir) return;
    let found;
    try {
      found = await api.modelPack(dir);
    } catch (e) {
      form.open({ title: "Nothing to import", description: e instanceof Error ? e.message : "No exported models were found in that folder.", submitLabel: "OK", onSubmit: () => {} });
      return;
    }
    const usable = found.filter((m) => m.complete && !m.installed);
    form.open({
      title: "Import models",
      description: usable.length === 0 ? "Nothing here can be imported. Models already installed are never overwritten." : "Models found in that folder. Installed ones are skipped. If Ollama's folder needs administrator rights you will be asked once.",
      fields: found.map((m) => ({
        name: m.name,
        label: `${m.name} · ${gb(m.sizeMb)}${m.installed ? " · already installed" : m.complete ? "" : " · incomplete"}`,
        type: "checkbox" as const,
        initial: m.complete && !m.installed,
      })),
      command: `copy models from ${dir} → Ollama`,
      submitLabel: "Import",
      validate: (v) => (usable.some((m) => v[m.name] === true) ? null : "Choose at least one model that can be imported."),
      onSubmit: (v) => {
        const names = usable.filter((m) => v[m.name] === true).map((m) => m.name);
        start(() => api.importModels(dir, names));
      },
    });
  };

  const tuningText = (t: Tuning) =>
    [
      `Flash Attention ${t.flashAttention ? "on" : "off"}`,
      `KV cache ${t.kvCache}`,
      `context ${t.context ?? "default"}`,
      `parallel ${t.parallel ?? "default"}`,
      `max loaded ${t.maxLoaded ?? "default"}`,
    ].join(" · ");
  const editTuning = () => {
    const cur = data!.tuning.effective;
    const numbers = (values: number[]) => [{ value: "", label: "Ollama default" }, ...values.map((n) => ({ value: String(n), label: String(n) }))];
    form.open({
      title: "Performance settings",
      description: "Applies to the Ollama service and restarts it, which unloads models currently in memory. A smaller context and a compressed KV cache leave more GPU memory for the model itself.",
      fields: [
        { name: "flash", label: "Flash Attention", type: "checkbox", initial: cur.flashAttention },
        { name: "kv", label: "KV cache precision", type: "select", initial: cur.kvCache, options: [{ value: "f16", label: "f16 (default, most accurate)" }, { value: "q8_0", label: "q8_0 (about half the memory)" }, { value: "q4_0", label: "q4_0 (about a quarter, some quality loss)" }], help: "q8_0 and q4_0 need Flash Attention." },
        { name: "context", label: "Default context length (tokens)", type: "select", initial: cur.context === null ? "" : String(cur.context), options: numbers([2048, 4096, 8192, 16384, 32768, 65536, 131072]) },
        { name: "parallel", label: "Parallel requests", type: "select", initial: cur.parallel === null ? "" : String(cur.parallel), options: numbers([1, 2, 4, 8]) },
        { name: "max", label: "Models kept loaded at once", type: "select", initial: cur.maxLoaded === null ? "" : String(cur.maxLoaded), options: numbers([1, 2, 3, 4]) },
      ],
      command: "write /etc/systemd/system/ollama.service.d/devpilot.conf, then restart ollama",
      submitLabel: "Apply and restart",
      validate: (v) => (v.kv !== "f16" && v.flash !== true ? "A compressed KV cache needs Flash Attention turned on." : null),
      onSubmit: (v) => {
        const num = (x: string | boolean | undefined) => (x === "" ? null : Number(x));
        const tuning: Tuning = { flashAttention: v.flash === true, kvCache: v.kv as Tuning["kvCache"], context: num(v.context), parallel: num(v.parallel), maxLoaded: num(v.max) };
        start(() => api.applyTuning(tuning));
      },
    });
  };
  const resetTuning = () =>
    form.open({
      title: "Reset performance settings?",
      description: "Removes DevPilot's settings file and restarts Ollama with its defaults.",
      command: "remove /etc/systemd/system/ollama.service.d/devpilot.conf, then restart ollama",
      submitLabel: "Reset and restart",
      danger: true,
      onSubmit: () => start(() => api.resetTuning()),
    });

  const matches = (caps: string[]) => filter === "all" || caps.includes(filter);
  const groups = useMemo(() => {
    const by = new Map<string, NonNullable<typeof data>["suggestions"]>();
    for (const s of (data?.suggestions ?? []).filter((x) => matches(x.caps))) by.set(s.useCase, [...(by.get(s.useCase) ?? []), s]);
    return [...by.entries()];
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [data, filter]);

  return (
    <>
      {form.dialog}
      {imageFor && <TryImageDialog model={imageFor.model} warning={imageFor.warning} image={image} onImage={setImage} onClose={closeImage} onRun={runImage} />}
      <PageHeader
        title="Local Models"
        description="Models served by Ollama on this computer, and what your hardware can run."
        actions={
          <>
            {data?.state === "ready" && <Button size="sm" disabled={busy} onClick={addByName}>Add a model</Button>}
            {data && data.state !== "notInstalled" && <Button size="sm" disabled={busy} onClick={() => void importModels()}>Import from folder</Button>}
            <RefreshButton onClick={() => void q.refresh()} refreshing={q.refreshing || q.loading} />
          </>
        }
      />
      {q.error && <ErrorState error={q.error} onRetry={() => void q.refresh()} />}
      <TaskInline task={tasks.byId(taskId)} />
      <TaskInline task={testTask} />
      {testResult && (
        <Callout tone={testResult.passed ? "ok" : "attention"} title={`${testResult.model}: ${testResult.verdict}`}>
          {testResult.kind === "image" && sent && <img className="tested-image" src={sent} alt="Image that was sent" />}
          {testResult.reply && <pre className="command-preview selectable">{testResult.reply}</pre>}
          {testResult.rating && <p className="row-sub"><strong>{testResult.rating.label}.</strong> {testResult.rating.detail} Rule of thumb from the measured speed, not a quality score.</p>}
          {testResult.notes.map((n) => <p key={n} className="row-sub">{n}</p>)}
          <p className="row-sub">
            {[
              testResult.tokensPerSecond !== null ? `${testResult.tokensPerSecond} tokens/s` : null,
              testResult.loadSeconds !== null ? `loaded in ${testResult.loadSeconds}s` : null,
              testResult.kind === "image" && testResult.promptSeconds !== null ? `read the image in ${testResult.promptSeconds}s` : null,
              testResult.outputTokens !== null ? `${testResult.outputTokens} tokens out` : null,
              testResult.gpuPercent !== null ? `${testResult.gpuPercent}% in GPU memory` : null,
            ].filter(Boolean).join(" · ")}
          </p>
        </Callout>
      )}
      {q.loading && <Card><SkeletonRows rows={4} /></Card>}
      {data && (
        <>
          <Card padded>
            <p className="row-title"><Cpu size={14} /> This computer</p>
            <p className="row-sub">{hardwareSummary(data.hardware)}</p>
            {data.version && <p className="row-sub">Ollama {data.version}</p>}
          </Card>
          {data.state !== "notInstalled" && (
            <Card padded>
              <p className="row-title">Performance</p>
              {data.tuning.service ? (
                <>
                  <p className="row-sub">{tuningText(data.tuning.effective)}</p>
                  <div className="action-row">
                    <Button size="sm" disabled={busy} onClick={editTuning}>Edit settings</Button>
                    {data.tuning.managed && <Button size="sm" disabled={busy} onClick={resetTuning}>Reset to defaults</Button>}
                  </div>
                </>
              ) : (
                <p className="row-sub">Ollama is not a systemd service here, so DevPilot cannot change its settings. Set OLLAMA_FLASH_ATTENTION=1, OLLAMA_KV_CACHE_TYPE=q8_0 and OLLAMA_CONTEXT_LENGTH in the environment where you start <code>ollama serve</code>.</p>
              )}
            </Card>
          )}
          {data.state === "notInstalled" && (
            <Callout tone="attention" title="Ollama is not installed">
              Install it to download and run models here. The suggestions below already account for your hardware.
              <div className="action-row">
                <Button size="sm" variant="primary" onClick={installOllama}>Install Ollama</Button>
              </div>
            </Callout>
          )}
          {data.state === "notRunning" && (
            <Callout tone="attention" title="Ollama is installed but not running">
              Start it with <code>systemctl start ollama</code> or run <code>ollama serve</code>, then refresh.
            </Callout>
          )}
          {data.state === "ready" && (
            <>
              <h2 className="section-label">Installed ({data.models.length})</h2>
              {data.models.length === 0 ? (
                <Card padded><p className="row-sub">No models yet. Pick one from the suggestions below.</p></Card>
              ) : (
                <ExpandList label="Installed models">
                  {data.models.map((m) => (
                    <ExpandRow
                      key={m.name}
                      title={m.name}
                      summary={[m.parameterSize, m.quantization, gb(m.sizeMb), m.contextLength ? `${Math.round(m.contextLength / 1024)}K context` : null].filter(Boolean).join(" · ")}
                      badge={<StatusBadge health={FIT_HEALTH[m.fit.level]}>{m.fit.label}</StatusBadge>}
                      open={acc.isOpen(m.name)}
                      onToggle={() => acc.toggle(m.name)}
                    >
                      <Caps caps={m.capabilities} />
                      {!m.capabilitiesKnown && <p className="row-sub">Capabilities are not reported. Update Ollama to see what this model supports.</p>}
                      <p className="row-sub">{m.fit.detail}</p>
                      {m.advice.map((tip) => (
                        <p key={tip} className="row-sub">Tip: {tip}</p>
                      ))}
                      {m.lastTest && <p className="row-sub">Last test on this computer: {m.lastTest.tokensPerSecond} tokens/s ({m.lastTest.ratingLabel}), {new Date(m.lastTest.atUnix * 1000).toLocaleDateString()}.</p>}
                      {m.loaded && <p className="row-sub">Loaded now{m.loadedGpuPercent !== null ? `, ${m.loadedGpuPercent}% in GPU memory` : ""}.</p>}
                      <div className="action-row">
                        <Button size="sm" variant="primary" disabled={busy || testBusy} aria-label={`Try ${m.name}`} onClick={() => void tryModel(m)}>Try it</Button>
                        {m.capabilities.includes("tools") && <Button size="sm" disabled={busy || testBusy} aria-label={`Test tool calling ${m.name}`} onClick={() => void checkModel(m, "tools")}>Test tools</Button>}
                        {m.capabilities.includes("vision") && <Button size="sm" disabled={busy || testBusy} aria-label={`Try image ${m.name}`} onClick={() => void openImage(m)}>Try an image</Button>}
                        {m.capabilities.includes("vision") && <Button size="sm" disabled={busy || testBusy} aria-label={`Test vision ${m.name}`} onClick={() => void checkModel(m, "vision")}>Test vision</Button>}
                        <Button size="sm" disabled={busy} aria-label={`Export ${m.name}`} onClick={() => void exportModel(m.name)}>Export to folder</Button>
                        <Button size="sm" disabled={busy} aria-label={`Remove ${m.name}`} onClick={() => remove(m.name)}>Remove</Button>
                      </div>
                    </ExpandRow>
                  ))}
                </ExpandList>
              )}
            </>
          )}
          <h2 className="section-label">Suggested for this computer</h2>
          <div className="chips filter-chips" role="group" aria-label="Filter by capability">
            {FILTERS.map((f) => (
              <Button key={f.id} size="sm" variant={filter === f.id ? "primary" : "default"} aria-pressed={filter === f.id} onClick={() => setFilter(f.id)}>{f.label}</Button>
            ))}
          </div>
          <p className="row-sub">Estimates from model size and your memory. Models too large for this computer are not listed.</p>
          {groups.length === 0 && <Card padded><p className="row-sub">Nothing matches this filter.</p></Card>}
          {groups.map(([useCase, items]) => (
            <div key={useCase}>
              <h3 className="section-label">{useCase}</h3>
              <ExpandList label={useCase}>
                {items.map((s) => (
                  <ExpandRow
                    key={s.name}
                    title={s.name}
                    summary={`${gb(s.sizeMb)} · ${s.note}`}
                    badge={<StatusBadge health={s.best ? "ok" : FIT_HEALTH[s.fit.level]}>{s.best ? "Best fit" : s.fit.label}</StatusBadge>}
                    open={acc.isOpen(`s:${s.name}`)}
                    onToggle={() => acc.toggle(`s:${s.name}`)}
                  >
                    <Caps caps={s.caps} />
                    <p className="row-sub">{s.fit.detail}</p>
                    {data.state === "ready" && (
                      <div className="action-row">
                        <Button size="sm" variant="primary" disabled={busy} aria-label={`Download ${s.name}`} onClick={() => download(s.name)}>Download</Button>
                      </div>
                    )}
                  </ExpandRow>
                ))}
              </ExpandList>
            </div>
          ))}
        </>
      )}
    </>
  );
}
