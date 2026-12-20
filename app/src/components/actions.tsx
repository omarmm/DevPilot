import { useCallback, useState, type ReactNode } from "react";
import { AppError } from "../lib/ipc";
import { invalidate } from "../lib/query";
import { useTasks } from "../lib/tasks";
import { useToast } from "../lib/toast";
import { Button, Dialog } from "./ui";

/** Run a short (non-task) action, report the outcome and refresh stale queries. */
export function useAction() {
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const run = useCallback(
    async (action: () => Promise<unknown>, success?: string, stale: string[] = []) => {
      setBusy(true);
      try {
        await action();
        if (success) toast.show("ok", success);
        return true;
      } catch (err) {
        const e = AppError.from(err);
        toast.show("error", e.message, e.hint ?? undefined);
        return false;
      } finally {
        if (stale.length) invalidate(...stale);
        setBusy(false);
      }
    },
    [toast],
  );
  return { busy, run };
}

/** True while a task of one of these kinds is running. */
export function useTaskBusy(...kinds: string[]): boolean {
  return useTasks().running.some((t) => kinds.includes(t.kind));
}

export interface Field {
  name: string;
  label: string;
  type?: "text" | "password" | "select" | "checkbox";
  options?: { value: string; label: string }[];
  initial?: string | boolean;
  help?: string;
}

export type FormValues = Record<string, string | boolean>;

export interface FormSpec {
  title: string;
  description?: ReactNode;
  fields?: Field[];
  /** Shown verbatim so the user sees what will run. */
  command?: string;
  submitLabel: string;
  danger?: boolean;
  /** Return a message to keep the dialog open. */
  validate?: (values: FormValues) => string | null;
  onSubmit: (values: FormValues) => void;
}

function FormBody({ spec, onClose }: { spec: FormSpec; onClose: () => void }) {
  const [values, setValues] = useState<FormValues>(() =>
    Object.fromEntries((spec.fields ?? []).map((f) => [f.name, f.initial ?? (f.type === "checkbox" ? false : (f.options?.[0]?.value ?? ""))])),
  );
  const [error, setError] = useState<string | null>(null);
  const set = (name: string, value: string | boolean) => setValues((v) => ({ ...v, [name]: value }));
  const submit = () => {
    const problem = spec.validate?.(values) ?? null;
    if (problem) return setError(problem);
    onClose();
    spec.onSubmit(values);
  };
  return (
    <Dialog
      open
      onClose={onClose}
      title={spec.title}
      description={spec.description}
      danger={spec.danger}
      footer={
        <>
          <Button onClick={onClose} data-autofocus={spec.danger ? true : undefined}>Cancel</Button>
          <Button variant={spec.danger ? "danger" : "primary"} onClick={submit}>{spec.submitLabel}</Button>
        </>
      }
    >
      {(spec.fields ?? []).map((f) =>
        f.type === "checkbox" ? (
          <label key={f.name} className="field">
            <span><input type="checkbox" checked={values[f.name] === true} onChange={(e) => set(f.name, e.target.checked)} /> {f.label}</span>
          </label>
        ) : (
          <label key={f.name} className="field">
            <span className="field-label">{f.label}</span>
            {f.type === "select" ? (
              <select value={String(values[f.name])} onChange={(e) => set(f.name, e.target.value)}>
                {f.options?.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
              </select>
            ) : (
              <input type={f.type ?? "text"} value={String(values[f.name])} autoComplete="off" spellCheck={false} onChange={(e) => set(f.name, e.target.value)} />
            )}
            {f.help && <span className="row-sub">{f.help}</span>}
          </label>
        ),
      )}
      {spec.command && (
        <div className="field">
          <span className="field-label">What will run</span>
          <pre className="command-preview selectable">{spec.command}</pre>
        </div>
      )}
      {error && <p role="alert" className="row-sub" style={{ color: "var(--danger, #c33)" }}>{error}</p>}
    </Dialog>
  );
}

/** One dialog per page: `open(spec)` to show it, render `dialog` once. */
export function useFormDialog() {
  const [spec, setSpec] = useState<FormSpec | null>(null);
  const close = useCallback(() => setSpec(null), []);
  return { open: setSpec, dialog: spec ? <FormBody key={spec.title} spec={spec} onClose={close} /> : null };
}
