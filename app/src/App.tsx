import { useCallback, useEffect, useMemo, useState } from "react";
import { Activity, Moon, RefreshCw, Sun } from "lucide-react";
import { Agents } from "./features/Agents";
import { BackupMigration } from "./features/BackupMigration";
import { Models } from "./features/Models";
import { Stacks } from "./features/Stacks";
import { Databases } from "./features/Databases";
import { Environment } from "./features/Environment";
import { GitSsh } from "./features/GitSsh";
import { Overview } from "./features/Overview";
import { Projects } from "./features/Projects";
import { Pending } from "./features/Pending";
import { Settings } from "./features/Settings";
import { Toolkit } from "./features/Toolkit";
import { api } from "./lib/ipc";
import { invalidate, useQuery } from "./lib/query";
import { TaskProvider, useTasks } from "./lib/tasks";
import { applyTheme, resolveTheme, watchSystemTheme, type ThemePreference } from "./lib/theme";
import { ToastProvider } from "./lib/toast";
import type { Health, SectionId } from "./lib/types";
import { ActivityDrawer } from "./shell/ActivityDrawer";
import { CommandPalette, type PaletteCommand } from "./shell/CommandPalette";
import { SECTIONS, sectionById } from "./shell/sections";
import { Sidebar } from "./shell/Sidebar";

const IMPLEMENTED: SectionId[] = ["overview", "environment", "databases", "projects", "git", "agents", "models", "toolkit", "stacks", "backup", "settings"];

function Shell() {
  const [section, setSection] = useState<SectionId>("overview");
  const [theme, setTheme] = useState<ThemePreference>("system");
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [activityOpen, setActivityOpen] = useState(false);
  const { running } = useTasks();
  const overview = useQuery("overview", api.overview);
  const info = useQuery("app-info", api.appInfo);

  useEffect(() => {
    void api
      .uiPrefs()
      .then((prefs) => {
        if (prefs.theme) setTheme(prefs.theme);
        if (prefs.lastSection && SECTIONS.some((s) => s.id === prefs.lastSection)) setSection(prefs.lastSection);
      })
      .catch(() => {});
    return watchSystemTheme();
  }, []);
  useEffect(() => applyTheme(theme), [theme]);

  const navigate = useCallback((id: SectionId) => {
    setSection(id);
    void api.setUiPrefs({ lastSection: id }).catch(() => {});
  }, []);
  const chooseTheme = useCallback((t: ThemePreference) => {
    setTheme(t);
    void api.setUiPrefs({ theme: t }).catch(() => {});
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen((o) => !o);
      } else if ((e.ctrlKey || e.metaKey) && /^[1-9]$/.test(e.key)) {
        const target = SECTIONS[Number(e.key) - 1];
        if (target) {
          e.preventDefault();
          navigate(target.id);
        }
      } else if (e.key === "Escape") {
        setActivityOpen(false);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [navigate]);

  const health = useMemo(() => {
    const map: Partial<Record<SectionId, Health>> = {};
    overview.data?.sections.forEach((s) => (map[s.section] = s.health));
    return map;
  }, [overview.data]);

  const commands = useMemo<PaletteCommand[]>(
    () => [
      ...SECTIONS.map((s, i) => ({ id: `go-${s.id}`, label: `Go to ${s.label}`, hint: i < 9 ? `Ctrl+${i + 1}` : undefined, icon: s.icon, keywords: s.keywords, run: () => navigate(s.id) })),
      { id: "activity", label: "Show activity", icon: Activity, keywords: "tasks progress logs", run: () => setActivityOpen(true) },
      { id: "refresh", label: "Refresh all status", icon: RefreshCw, keywords: "reload rescan", run: () => invalidate("overview", "environment", "databases", "projects", "git", "agents", "models", "toolkit", "stacks", "backups") },
      { id: "theme", label: resolveTheme(theme) === "dark" ? "Switch to light theme" : "Switch to dark theme", icon: resolveTheme(theme) === "dark" ? Sun : Moon, keywords: "appearance theme dark light", run: () => chooseTheme(resolveTheme(theme) === "dark" ? "light" : "dark") },
    ],
    [navigate, chooseTheme, theme],
  );

  const def = sectionById(section);
  return (
    <div className="app">
      <Sidebar current={section} onNavigate={navigate} health={health} version={info.data?.version} runningTasks={running.length} onOpenPalette={() => setPaletteOpen(true)} onOpenActivity={() => setActivityOpen(true)} />
      <main className="main">
        <div className="page" key={section}>
          <div className="page-inner">
            {section === "overview" && <Overview onNavigate={navigate} />}
            {section === "environment" && <Environment />}
            {section === "databases" && <Databases />}
            {section === "projects" && <Projects />}
            {section === "stacks" && <Stacks />}
            {section === "git" && <GitSsh />}
            {section === "agents" && <Agents />}
            {section === "models" && <Models />}
            {section === "toolkit" && <Toolkit />}
            {section === "backup" && <BackupMigration />}
            {section === "settings" && <Settings theme={theme} onTheme={chooseTheme} />}
            {!IMPLEMENTED.includes(section) && <Pending section={def} />}
          </div>
        </div>
      </main>
      <CommandPalette open={paletteOpen} onClose={() => setPaletteOpen(false)} commands={commands} />
      <ActivityDrawer open={activityOpen} onClose={() => setActivityOpen(false)} />
    </div>
  );
}

export function App() {
  return (
    <ToastProvider>
      <TaskProvider>
        <Shell />
      </TaskProvider>
    </ToastProvider>
  );
}
