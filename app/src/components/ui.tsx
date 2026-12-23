import { useEffect, useId, useRef, useState, type ButtonHTMLAttributes, type ReactNode } from "react";
import { AlertTriangle, CheckCircle2, ChevronDown, ChevronRight, Copy, Info, Loader2, RefreshCw, Search, X, XCircle } from "lucide-react";
import type { AppError } from "../lib/ipc";
import type { Health, TaskSnapshot } from "../lib/types";

/* ---------- Button ---------- */
type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: "default" | "primary" | "danger" | "ghost";
  size?: "sm" | "md" | "lg";
  icon?: ReactNode;
  loading?: boolean;
  iconOnly?: boolean;
  tooltip?: string;
};

export function Button({ variant = "default", size = "md", icon, loading, iconOnly, tooltip, className = "", children, disabled, ...rest }: ButtonProps) {
  const classes = ["btn", variant !== "default" && `btn-${variant}`, size !== "md" && `btn-${size}`, iconOnly && "btn-icon", className].filter(Boolean).join(" ");
  return (
    <button type="button" className={classes} disabled={disabled || loading} data-tooltip={tooltip} aria-busy={loading || undefined} {...rest}>
      {loading ? <Loader2 size={14} className="spin" aria-hidden /> : icon}
      {children}
    </button>
  );
}

export function RefreshButton({ onClick, refreshing, label = "Refresh" }: { onClick: () => void; refreshing?: boolean; label?: string }) {
  return (
    <Button icon={<RefreshCw size={14} className={refreshing ? "spin" : undefined} />} onClick={onClick} disabled={refreshing} aria-label={label}>
      {refreshing ? "Refreshing…" : label}
    </Button>
  );
}

/* ---------- Status ---------- */
export function StatusBadge({ health, children, busy }: { health: Health; children: ReactNode; busy?: boolean }) {
  return <span className={`status status-${busy ? "busy" : health}`}>{children}</span>;
}

export function Dot({ health }: { health: Health }) {
  return <span className={`dot dot-${health}`} aria-hidden />;
}

/* ---------- Layout ---------- */
export function PageHeader({ title, description, actions }: { title: string; description?: ReactNode; actions?: ReactNode }) {
  return (
    <header className="page-header">
      <div className="titles">
        <h1 className="page-title">{title}</h1>
        {description && <p className="page-description">{description}</p>}
      </div>
      {actions && <div className="page-actions">{actions}</div>}
    </header>
  );
}

export function Card({ title, subtitle, actions, children, className = "", padded }: { title?: ReactNode; subtitle?: ReactNode; actions?: ReactNode; children: ReactNode; className?: string; padded?: boolean }) {
  return (
    <section className={`card ${className}`}>
      {(title || actions) && (
        <div className="card-header">
          <div style={{ flex: 1, minWidth: 0 }}>
            {title && <h2 className="card-title">{title}</h2>}
            {subtitle && <p className="card-subtitle">{subtitle}</p>}
          </div>
          {actions}
        </div>
      )}
      {padded ? <div className="card-pad">{children}</div> : children}
    </section>
  );
}

/* ---------- States ---------- */
export function EmptyState({ icon, title, children, action }: { icon: ReactNode; title: string; children?: ReactNode; action?: ReactNode }) {
  return (
    <div className="empty">
      <div className="empty-icon">{icon}</div>
      <h3>{title}</h3>
      {children && <p>{children}</p>}
      {action}
    </div>
  );
}

export function SkeletonRows({ rows = 4 }: { rows?: number }) {
  return (
    <div className="list" role="status" aria-busy="true" aria-label="Loading">
      {Array.from({ length: rows }, (_, i) => (
        <div className="list-row" key={i}>
          <div className="skeleton" style={{ width: 28, height: 28, borderRadius: 8 }} />
          <div className="grow" style={{ display: "flex", flexDirection: "column", gap: 6 }}>
            <div className="skeleton" style={{ width: `${40 + ((i * 17) % 30)}%`, height: 11 }} />
            <div className="skeleton" style={{ width: `${25 + ((i * 11) % 25)}%`, height: 9 }} />
          </div>
          <div className="skeleton" style={{ width: 70, height: 20, borderRadius: 999 }} />
        </div>
      ))}
    </div>
  );
}

export function Callout({ tone = "info", title, children, action }: { tone?: "info" | "attention" | "error" | "ok"; title?: ReactNode; children?: ReactNode; action?: ReactNode }) {
  const Icon = { info: Info, attention: AlertTriangle, error: XCircle, ok: CheckCircle2 }[tone];
  return (
    <div className={`callout callout-${tone}`} role={tone === "error" ? "alert" : undefined}>
      <Icon size={16} />
      <div style={{ flex: 1, minWidth: 0 }}>
        {title && <p className="callout-title">{title}</p>}
        {children && <div className="callout-body">{children}</div>}
      </div>
      {action}
    </div>
  );
}

export function ErrorState({ error, onRetry }: { error: AppError; onRetry?: () => void }) {
  return (
    <Callout tone="error" title={error.message} action={onRetry && <Button size="sm" onClick={onRetry}>Retry</Button>}>
      {error.hint && <p style={{ margin: 0 }}>{error.hint}</p>}
      {error.detail && (
        <details style={{ marginTop: 6 }}>
          <summary style={{ cursor: "pointer" }}>Details</summary>
          <pre className="log" style={{ marginTop: 6 }}>{error.detail}</pre>
        </details>
      )}
    </Callout>
  );
}

/* ---------- Inputs ---------- */
export function SearchInput({ value, onChange, placeholder = "Filter…" }: { value: string; onChange: (v: string) => void; placeholder?: string }) {
  return (
    <label className="search">
      <Search size={14} aria-hidden />
      <input value={value} onChange={(e) => onChange(e.target.value)} placeholder={placeholder} aria-label={placeholder} />
      {value && (
        <button className="btn btn-ghost btn-icon btn-sm" style={{ width: 20, height: 20 }} aria-label="Clear filter" onClick={() => onChange("")}>
          <X size={12} />
        </button>
      )}
    </label>
  );
}

export function Segmented<T extends string>({ value, options, onChange, label }: { value: T; options: { value: T; label: string }[]; onChange: (v: T) => void; label: string }) {
  return (
    <div className="segmented" role="group" aria-label={label}>
      {options.map((o) => (
        <button key={o.value} type="button" aria-pressed={o.value === value} onClick={() => onChange(o.value)}>
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function CopyButton({ text, label = "Copy" }: { text: string; label?: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <Button
      size="sm"
      icon={copied ? <CheckCircle2 size={13} /> : <Copy size={13} />}
      onClick={async () => {
        await navigator.clipboard?.writeText(text);
        setCopied(true);
        setTimeout(() => setCopied(false), 1500);
      }}
    >
      {copied ? "Copied" : label}
    </Button>
  );
}

/* ---------- Progress ---------- */
export function Progress({ value }: { value: number | null }) {
  return (
    <div className={`progress${value == null ? " indeterminate" : ""}`} role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={value == null ? undefined : Math.round(value * 100)}>
      <span style={{ width: `${Math.round((value ?? 0) * 100)}%` }} />
    </div>
  );
}

/** Inline status for a running/finished task, shown next to the control that started it. */
export function TaskInline({ task, onCancel }: { task: TaskSnapshot | undefined; onCancel?: () => void }) {
  if (!task) return null;
  if (task.status === "running") {
    return (
      <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
        <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
          <Loader2 size={14} className="spin" style={{ animation: "spin 0.8s linear infinite", color: "var(--accent-text)" }} />
          <span style={{ flex: 1 }}>{task.message ?? task.title}</span>
          {onCancel && <Button size="sm" variant="ghost" onClick={onCancel}>Cancel</Button>}
        </div>
        <Progress value={task.progress} />
        {task.log.length > 0 && <pre className="log selectable" style={{ maxHeight: 140 }}>{task.log.slice(-8).join("\n")}</pre>}
      </div>
    );
  }
  if (task.status === "failed" && task.error) {
    return (
      <Callout tone="error" title={task.error.message}>
        {task.error.hint}
      </Callout>
    );
  }
  return null;
}

/* ---------- Dialog ---------- */
export function Dialog({ open, onClose, title, description, icon, danger, wide, children, footer }: { open: boolean; onClose: () => void; title: string; description?: ReactNode; icon?: ReactNode; danger?: boolean; wide?: boolean; children?: ReactNode; footer?: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const titleId = useId();
  useEffect(() => {
    if (!open) return;
    const previous = document.activeElement as HTMLElement | null;
    const node = ref.current;
    const focusables = () => Array.from(node?.querySelectorAll<HTMLElement>("button, input, select, textarea, [href], [tabindex]:not([tabindex='-1'])") ?? []).filter((el) => !el.hasAttribute("disabled"));
    (node?.querySelector<HTMLElement>("[data-autofocus]") ?? focusables()[0])?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      } else if (e.key === "Tab") {
        const items = focusables();
        if (!items.length) return;
        const first = items[0]!;
        const last = items[items.length - 1]!;
        if (e.shiftKey && document.activeElement === first) {
          e.preventDefault();
          last.focus();
        } else if (!e.shiftKey && document.activeElement === last) {
          e.preventDefault();
          first.focus();
        }
      }
    };
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("keydown", onKey, true);
      previous?.focus?.();
    };
  }, [open, onClose]);
  if (!open) return null;
  return (
    <div className="scrim" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div ref={ref} className={`dialog${wide ? " dialog-wide" : ""}`} role="dialog" aria-modal="true" aria-labelledby={titleId}>
        <div className="dialog-header">
          {icon && <div className={`dialog-icon${danger ? " danger" : ""}`}>{icon}</div>}
          <div style={{ flex: 1 }}>
            <h2 id={titleId}>{title}</h2>
            {description && <p>{description}</p>}
          </div>
        </div>
        {children && <div className="dialog-body">{children}</div>}
        {footer && <div className="dialog-footer">{footer}</div>}
      </div>
    </div>
  );
}

/** Consistent confirmation for actions with side effects; shows the exact command. */
export function ConfirmDialog({ open, onClose, onConfirm, title, description, confirmLabel, command, danger, icon, children }: { open: boolean; onClose: () => void; onConfirm: () => void; title: string; description?: ReactNode; confirmLabel: string; command?: string; danger?: boolean; icon?: ReactNode; children?: ReactNode }) {
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={title}
      description={description}
      icon={icon ?? (danger ? <AlertTriangle size={18} /> : <Info size={18} />)}
      danger={danger}
      footer={
        <>
          <Button onClick={onClose} data-autofocus={danger ? true : undefined}>Cancel</Button>
          <Button
            variant={danger ? "danger" : "primary"}
            onClick={() => {
              onClose();
              onConfirm();
            }}
          >
            {confirmLabel}
          </Button>
        </>
      }
    >
      {children}
      {command && (
        <div className="field">
          <span className="field-label">Command that will run</span>
          <pre className="command-preview selectable">{command}</pre>
        </div>
      )}
    </Dialog>
  );
}

export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="kbd">{children}</kbd>;
}

export function timeAgo(ms: number | undefined): string {
  if (!ms) return "";
  const s = Math.round((Date.now() - ms) / 1000);
  if (s < 10) return "just now";
  if (s < 60) return `${s}s ago`;
  const m = Math.round(s / 60);
  if (m < 60) return `${m} min ago`;
  const h = Math.round(m / 60);
  return h < 24 ? `${h} h ago` : `${Math.round(h / 24)} d ago`;
}

/* ---------- Collapsible rows ---------- */
/** One row open at a time: choosing another row closes the previous one. */
export function useAccordion(initial: string | null = null) {
  const [openId, setOpenId] = useState<string | null>(initial);
  return { openId, isOpen: (id: string) => openId === id, toggle: (id: string) => setOpenId((cur) => (cur === id ? null : id)) };
}

export function ExpandList({ children, label }: { children: ReactNode; label?: string }) {
  return <div className="xlist" role="list" aria-label={label}>{children}</div>;
}

/** A compact row that shows its details and actions only when chosen. */
export function ExpandRow({ title, summary, badge, open, onToggle, children, icon }: {
  title: ReactNode;
  summary?: ReactNode;
  badge?: ReactNode;
  open: boolean;
  onToggle: () => void;
  children: ReactNode;
  icon?: ReactNode;
}) {
  const bodyId = useId();
  return (
    <div className={`xrow${open ? " xrow-open" : ""}`} role="listitem">
      <button type="button" className="xrow-head" aria-expanded={open} aria-controls={bodyId} onClick={onToggle}>
        <span className="xrow-chevron" aria-hidden>{open ? <ChevronDown size={15} /> : <ChevronRight size={15} />}</span>
        {icon && <span className="xrow-icon" aria-hidden>{icon}</span>}
        <span className="xrow-main">
          <span className="xrow-title">{title}</span>
          {summary && <span className="xrow-summary">{summary}</span>}
        </span>
        {badge}
      </button>
      {open && <div className="xrow-body" id={bodyId}>{children}</div>}
    </div>
  );
}
