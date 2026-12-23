import { Archive, Bot, Database, FolderGit2, GitBranch, LayoutDashboard, Settings, Wrench, Boxes, Cpu, Layers, type LucideIcon } from "lucide-react";
import type { SectionId } from "../lib/types";

export interface SectionDef {
  id: SectionId;
  label: string;
  description: string;
  icon: LucideIcon;
  group: "top" | "machine" | "work" | "ai" | "system";
  keywords: string;
}

export const SECTIONS: SectionDef[] = [
  { id: "overview", label: "Overview", description: "Health of your workstation at a glance.", icon: LayoutDashboard, group: "top", keywords: "dashboard home health" },
  { id: "environment", label: "Environment", description: "Languages, runtimes and developer packages.", icon: Boxes, group: "machine", keywords: "apt packages runtimes php python node docker install update" },
  { id: "databases", label: "Databases", description: "Local database servers, services and access accounts.", icon: Database, group: "machine", keywords: "mysql mariadb postgresql redis service systemd" },
  { id: "stacks", label: "Stacks", description: "What your projects need, detected from their files.", icon: Layers, group: "work", keywords: "stack mongodb docker framework detect install project needs" },
  { id: "projects", label: "Projects", description: "Workspace roots and discovered repositories.", icon: FolderGit2, group: "work", keywords: "workspace repositories folders serena" },
  { id: "git", label: "Git & SSH", description: "Commit identities, SSH keys and hosting sign-in.", icon: GitBranch, group: "work", keywords: "identity profile ssh key github gitlab https alias" },
  { id: "agents", label: "AI Agents", description: "Coding agents and their integrations.", icon: Bot, group: "ai", keywords: "claude opencode codex copilot mcp integrations" },
  { id: "models", label: "Local Models", description: "Ollama models and what this machine can run.", icon: Cpu, group: "ai", keywords: "ollama model llm qwen llama gpu vram local pull download" },
  { id: "toolkit", label: "Toolkit", description: "RTK, Serena, ccusage and claude-mem.", icon: Wrench, group: "ai", keywords: "rtk serena ccusage claude-mem usage tokens cost memory" },
  { id: "backup", label: "Backup & Migration", description: "Safety backups and moving to another workstation.", icon: Archive, group: "system", keywords: "export import restore migrate bundle" },
  { id: "settings", label: "Settings", description: "Appearance, desktop integration and diagnostics.", icon: Settings, group: "system", keywords: "theme dark light about version shortcut" },
];

export const GROUP_LABELS: Record<SectionDef["group"], string | null> = { top: null, machine: "Machine", work: "Work", ai: "AI", system: "System" };

export const sectionById = (id: SectionId) => SECTIONS.find((s) => s.id === id)!;
