import { AlertTriangle, CheckCircle2, ChevronRight, XCircle } from "lucide-react";
import { Card, Dot, ErrorState, PageHeader, RefreshButton, timeAgo } from "../components/ui";
import { api } from "../lib/ipc";
import { useQuery } from "../lib/query";
import type { Health, SectionId } from "../lib/types";
import { SECTIONS, sectionById } from "../shell/sections";

export function overallHealth(levels: Health[]): Health {
  if (levels.includes("error")) return "error";
  if (levels.includes("attention")) return "attention";
  return "ok";
}

export function Overview({ onNavigate }: { onNavigate: (id: SectionId) => void }) {
  const q = useQuery("overview", api.overview);
  const data = q.data;
  const overall = data ? overallHealth(data.attention.map((a) => a.health)) : null;
  const HeroIcon = overall === "error" ? XCircle : overall === "attention" ? AlertTriangle : CheckCircle2;

  return (
    <>
      <PageHeader
        title="Overview"
        description={data ? `${data.host.os} · ${data.host.hostname} · kernel ${data.host.kernel}` : "Health of your workstation at a glance."}
        actions={<RefreshButton onClick={q.refresh} refreshing={q.refreshing || q.loading} />}
      />
      {q.error && <ErrorState error={q.error} onRetry={q.refresh} />}

      {data && overall && (
        <div className="hero">
          <div className={`hero-icon ${overall}`}>
            <HeroIcon size={24} />
          </div>
          <div>
            <h2>{data.attention.length === 0 ? "Everything looks good" : `${data.attention.length} ${data.attention.length === 1 ? "item needs" : "items need"} your attention`}</h2>
            <p>Checked {timeAgo(q.updatedAt)}. DevPilot only reads your system here; nothing changes until you choose an action.</p>
          </div>
        </div>
      )}

      <div className="tiles">
        {q.loading && Array.from({ length: 6 }, (_, i) => <div key={i} className="card skeleton tile-skeleton" />)}
        {data?.sections
          .slice()
          .sort((a, b) => SECTIONS.findIndex((x) => x.id === a.section) - SECTIONS.findIndex((x) => x.id === b.section))
          .map((s) => {
          const def = sectionById(s.section);
          return (
            <button key={s.section} className="card card-interactive tile" onClick={() => onNavigate(s.section)} aria-label={`${def.label}: ${s.headline}, ${s.detail}`}>
              <span className="tile-head">
                <def.icon size={15} aria-hidden />
                {def.label}
                <Dot health={s.health} />
              </span>
              <span className="tile-headline">{s.headline}</span>
              <span className="tile-detail">{s.detail}</span>
            </button>
          );
        })}
      </div>

      {data && data.attention.length > 0 && (
        <Card title="Needs attention" subtitle="Suggested next steps, most important first.">
          <div className="list">
            {data.attention.map((a, i) => (
              <div key={i} className="list-row selectable-row attention-row" role="button" tabIndex={0} onClick={() => onNavigate(a.section)} onKeyDown={(e) => e.key === "Enter" && onNavigate(a.section)}>
                <Dot health={a.health} />
                <div className="grow">
                  <div className="row-title">{a.title}</div>
                  <div className="row-sub">{a.detail}</div>
                </div>
                <span className="tag">{sectionById(a.section).label}</span>
                <ChevronRight size={16} color="var(--text-subtle)" />
              </div>
            ))}
          </div>
        </Card>
      )}
    </>
  );
}
