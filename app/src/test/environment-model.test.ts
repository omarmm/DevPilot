import { describe, expect, it } from "vitest";
import { aptCommand, filterGroups, planInstall } from "../features/environment-model";
import { sampleEnvironment } from "../lib/mock";

const groups = sampleEnvironment.groups;

describe("environment model", () => {
  it("filters to packages that are not installed", () => {
    const result = filterGroups(groups, "missing", "");
    const names = result.flatMap((g) => g.packages.map((p) => p.name));
    expect(names).toContain("composer");
    expect(names).not.toContain("curl");
    expect(result.every((g) => g.packages.length > 0)).toBe(true);
  });

  it("filters to upgradable packages", () => {
    const names = filterGroups(groups, "updates", "").flatMap((g) => g.packages.map((p) => p.name));
    expect(names.sort()).toEqual(["docker.io", "git"]);
  });

  it("matches a group name and keeps all its packages", () => {
    const result = filterGroups(groups, "all", "docker");
    expect(result).toHaveLength(1);
    expect(result[0]!.packages).toHaveLength(2);
  });

  it("plans a single install transaction for a mixed selection", () => {
    const plan = planInstall(["composer", "git", "curl", "composer"], groups)!;
    // curl is up to date, so it is not actionable and is dropped.
    expect(plan.packages).toEqual(["composer", "git"]);
    expect(plan.upgradeOnly).toBe(false);
    expect(plan.verb).toBe("Install and update");
    expect(aptCommand(plan)).toBe("pkexec apt-get install -y composer git");
  });

  it("uses --only-upgrade when every package is already installed", () => {
    const plan = planInstall(["git", "docker.io"], groups)!;
    expect(plan.upgradeOnly).toBe(true);
    expect(plan.verb).toBe("Update");
    expect(aptCommand(plan)).toContain("--only-upgrade");
  });

  it("returns null when nothing selected is actionable", () => {
    expect(planInstall(["curl", "not-a-package"], groups)).toBeNull();
  });
});
