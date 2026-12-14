import { FolderOpen, Monitor, Moon, Sun } from "lucide-react";
import { Button, Card, Callout, PageHeader, Segmented } from "../components/ui";
import { api } from "../lib/ipc";
import { useQuery } from "../lib/query";
import type { ThemePreference } from "../lib/theme";
import { useToast } from "../lib/toast";
import { AppError } from "../lib/ipc";

export function Settings({ theme, onTheme }: { theme: ThemePreference; onTheme: (t: ThemePreference) => void }) {
  const info = useQuery("app-info", api.appInfo);
  const toast = useToast();
  const open = async (path: string) => {
    try {
      await api.openPath(path);
    } catch (err) {
      toast.show("error", AppError.from(err).message);
    }
  };
  const ThemeIcon = theme === "dark" ? Moon : theme === "light" ? Sun : Monitor;
  return (
    <>
      <PageHeader title="Settings" description="Appearance, files and information about DevPilot." />
      <Card title="Appearance">
        <div className="settings-row">
          <ThemeIcon size={18} color="var(--text-muted)" />
          <div className="grow">
            <div className="row-title">Theme</div>
            <div className="row-sub">System follows your desktop's light or dark preference.</div>
          </div>
          <Segmented
            label="Theme"
            value={theme}
            onChange={onTheme}
            options={[
              { value: "system", label: "System" },
              { value: "light", label: "Light" },
              { value: "dark", label: "Dark" },
            ]}
          />
        </div>
      </Card>
      {info.data && (
        <Card title="Files">
          <div className="settings-row">
            <div className="grow">
              <div className="row-title">Configuration</div>
              <div className="row-sub mono selectable">{info.data.configFile}</div>
            </div>
            <Button size="sm" icon={<FolderOpen size={13} />} onClick={() => void open(info.data!.configFile.replace(/\/[^/]+$/, ""))}>Open folder</Button>
          </div>
          <div className="settings-row">
            <div className="grow">
              <div className="row-title">Safety backups</div>
              <div className="row-sub mono selectable">{info.data.backupDir}</div>
            </div>
            <Button size="sm" icon={<FolderOpen size={13} />} onClick={() => void open(info.data!.backupDir)}>Open folder</Button>
          </div>
        </Card>
      )}
      {info.data && (
        <Card title="About" padded>
          <dl className="facts">
            <dt>Version</dt>
            <dd className="selectable">{info.data.version}</dd>
            <dt>Classic app</dt>
            <dd>{info.data.legacyAppPresent ? "Installed — it shares this configuration and stays available during the transition." : "Not installed"}</dd>
          </dl>
        </Card>
      )}
      <Callout tone="info" title="Shared configuration">
        DevPilot and the classic DevPilot app read and write the same configuration file, so you can use either while the migration completes.
      </Callout>
    </>
  );
}
