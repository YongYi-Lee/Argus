import { describe, expect, it } from "vitest";
import { cardTag, type PbChamp } from "./playbook";

const theme = (name: string, opener: string, core: string[], follow: string[], avoid: string[]) => ({
  name, goal: "", how: "", synergy: "", ai: null, opener, core, follow, avoid, build: null,
});

const c: PbChamp = {
  wr: 0.5, wr_top: 0.52, n: 1000, tier: "A",
  augs: { "1": { s: 4.2, p: 0.05 }, "9": { s: -3.1, p: 0.04 } },
  themes: [theme("暴擊流", "1", ["1", "2"], ["3"], ["9"]), theme("坦克流", "5", ["5", "6"], ["2"], [])],
  generic: ["7"],
  traps: ["8"],
};

describe("cardTag", () => {
  it("核心卡標出是哪一套", () => {
    expect(cardTag(c, 1)).toEqual({ kind: "core", theme: 0, score: 4.2 });
    expect(cardTag(c, 6)).toEqual({ kind: "core", theme: 1, score: null });
  });
  it("核心優先於別套的可接", () => {
    // 2 是第 1 套的核心、第 2 套的可接
    expect(cardTag(c, 2).kind).toBe("core");
  });
  it("別拿、這套別拿、可接、萬用", () => {
    expect(cardTag(c, 8).kind).toBe("trap");
    expect(cardTag(c, 9)).toEqual({ kind: "avoid", theme: 0, score: -3.1 });
    expect(cardTag(c, 3)).toEqual({ kind: "follow", theme: 0, score: null });
    expect(cardTag(c, 7).kind).toBe("generic");
  });
  it("沒資料就不標", () => {
    expect(cardTag(c, 42).kind).toBeNull();
    expect(cardTag(undefined, 1).kind).toBeNull();
  });
});
