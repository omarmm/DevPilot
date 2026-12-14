import type { GroupStatus, PackageState } from "../lib/types";

export type PackageFilter = "all" | "missing" | "updates" | "installed";

export function matchesFilter(p: PackageState, filter: PackageFilter): boolean {
  switch (filter) {
    case "missing":
      return !p.installed && p.candidate !== null;
    case "updates":
      return p.health === "attention";
    case "installed":
      return p.installed !== null;
    default:
      return true;
  }
}

export function filterGroups(groups: GroupStatus[], filter: PackageFilter, query: string): GroupStatus[] {
  const q = query.trim().toLowerCase();
  return groups
    .map((g) => {
      const groupHit = q !== "" && g.name.toLowerCase().includes(q);
      const packages = g.packages.filter((p) => matchesFilter(p, filter) && (q === "" || groupHit || p.name.includes(q)));
      return { ...g, packages };
    })
    .filter((g) => g.packages.length > 0);
}

/** Packages in a set that an action can act on (installable or upgradable). */
export function actionable(p: PackageState): boolean {
  return p.candidate !== null && (!p.installed || p.health === "attention");
}

export interface InstallPlan {
  packages: string[];
  /** true when every package is already installed: run `--only-upgrade`. */
  upgradeOnly: boolean;
  verb: "Install" | "Update" | "Install and update";
}

/**
 * One APT transaction covers both cases: `apt-get install` installs missing
 * packages and upgrades installed ones, so a mixed selection is a single task.
 */
export function planInstall(selected: Iterable<string>, groups: GroupStatus[]): InstallPlan | null {
  const byName = new Map(groups.flatMap((g) => g.packages).map((p) => [p.name, p] as const));
  const picked = [...new Set(selected)].map((n) => byName.get(n)).filter((p): p is PackageState => !!p && actionable(p));
  if (picked.length === 0) return null;
  const missing = picked.filter((p) => !p.installed).length;
  const updates = picked.length - missing;
  return {
    packages: picked.map((p) => p.name).sort(),
    upgradeOnly: missing === 0,
    verb: missing && updates ? "Install and update" : missing ? "Install" : "Update",
  };
}

export function aptCommand(plan: InstallPlan): string {
  return `pkexec apt-get install -y ${plan.upgradeOnly ? "--only-upgrade " : ""}${plan.packages.join(" ")}`;
}
