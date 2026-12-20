import { Activity, Search } from "lucide-react";
import icon from "../../../assets/devpilot.svg";
import { Dot, Kbd } from "../components/ui";
import type { Health, SectionId } from "../lib/types";
import { GROUP_LABELS, SECTIONS } from "./sections";

export function Sidebar({ current, onNavigate, health, version, runningTasks, onOpenPalette, onOpenActivity }: {
  current: SectionId;
  onNavigate: (id: SectionId) => void;
  health: Partial<Record<SectionId, Health>>;
  version?: string;
  runningTasks: number;
  onOpenPalette: () => void;
  onOpenActivity: () => void;
}) {
  const groups = Object.keys(GROUP_LABELS) as (keyof typeof GROUP_LABELS)[];
  return (
    <aside className="sidebar" aria-label="Main navigation">
      <div className="brand">
        <img src={icon} alt="" />
        <span className="brand-name">DevPilot</span>
        {version && <span className="brand-version">v{version}</span>}
      </div>
      <button className="palette-trigger" onClick={onOpenPalette}>
        <Search size={14} aria-hidden />
        <span>Search…</span>
        <Kbd>Ctrl</Kbd>
        <Kbd>K</Kbd>
      </button>
      <nav className="nav">
        {groups.map((group) => (
          <div className={group === "top" ? undefined : "nav-group"} key={group}>
            {GROUP_LABELS[group] && <div className="nav-group-label">{GROUP_LABELS[group]}</div>}
            {SECTIONS.filter((s) => s.group === group).map((s) => {
              const h = health[s.id];
              return (
                <button key={s.id} className="nav-item" aria-current={current === s.id ? "page" : undefined} onClick={() => onNavigate(s.id)}>
                  <s.icon size={16} aria-hidden />
                  <span>{s.label}</span>
                  {h && (h === "attention" || h === "error") && <Dot health={h} />}
                </button>
              );
            })}
          </div>
        ))}
      </nav>
      <div className="sidebar-footer">
        <button className="activity-trigger" onClick={onOpenActivity} aria-label={`Activity, ${runningTasks} running`}>
          <Activity size={15} aria-hidden />
          Activity
          {runningTasks > 0 && <span className="activity-count">{runningTasks}</span>}
        </button>
      </div>
    </aside>
  );
}
