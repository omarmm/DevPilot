import { describe, expect, it } from "vitest";
import { Boxes } from "lucide-react";
import { score, type PaletteCommand } from "../shell/CommandPalette";

const cmd = (label: string, keywords = ""): PaletteCommand => ({ id: label, label, keywords, icon: Boxes, run: () => {} });

describe("command palette ranking", () => {
  it("prefers prefix matches over substring and keyword matches", () => {
    expect(score(cmd("Go to Databases"), "go")).toBe(3);
    expect(score(cmd("Go to Databases"), "data")).toBe(2);
    expect(score(cmd("Go to Databases", "mysql redis"), "mysql")).toBe(1);
  });
  it("requires every word to match", () => {
    expect(score(cmd("Go to Environment", "apt php"), "php docker")).toBe(0);
    expect(score(cmd("Go to Environment", "apt php"), "php apt")).toBe(1);
  });
});
