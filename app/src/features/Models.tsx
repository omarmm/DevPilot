import { useMemo, useState } from "react";
import { Cpu } from "lucide-react";
import { useFormDialog, useTaskBusy } from "../components/actions";
import { Button, Callout, Card, ErrorState, ExpandList, ExpandRow, PageHeader, RefreshButton, SkeletonRows, StatusBadge, TaskInline, useAccordion } from "../components/ui";
import { api } from "../lib/ipc";
import { useQuery } from "../lib/query";
import { useTasks } from "../lib/tasks";
import type { Hardware, Health, ModelFit } from "../lib/types";

const FIT_HEALTH: Record<ModelFit["level"], Health> = { gpu: "ok", partial: "attention", cpu: "attention", tooLarge: "error" };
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
      {q.loading && <Card><SkeletonRows rows={4} /></Card>}
      {data && (
        <>
          <Card padded>
            <p className="row-title"><Cpu size={14} /> This computer</p>
            <p className="row-sub">{hardwareSummary(data.hardware)}</p>
            {data.version && <p className="row-sub">Ollama {data.version}</p>}
          </Card>
          {data.state === "notInstalled" && (
            <Callout tone="attention" title="Ollama is not installed">
              Install it from https://ollama.com/download, then refresh. The suggestions below already account for your hardware.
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
                      {m.loaded && <p className="row-sub">Loaded now{m.loadedGpuPercent !== null ? `, ${m.loadedGpuPercent}% in GPU memory` : ""}.</p>}
                      <div className="action-row">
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
