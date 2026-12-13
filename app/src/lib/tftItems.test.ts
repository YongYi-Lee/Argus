import { describe, expect, it } from "vitest";
import { carriers, generality, needs, plans, recipes, slotKey, targets, type TftComp, type TftData, type TftUnit } from "./tftItems";

const unit = (u: string, items: string[], priority: number | null, role: string | null): TftUnit => ({
  unit: u, star: 2, items, core: true, priority, role,
});
const comp = (id: string, count: number, units: TftUnit[]): TftComp => ({
  id, name: id, tier: "S", avg: 4, top4: 0.5, win: 0.1, pick: 0.1, count, small: false, level: 9, strategyLevel: 8,
  reroll: false, difficulty: 2, units, traits: [], flex: [], badges: [],
});

// 三種散件：劍 S、弓 B、手套 G
const d: TftData = {
  set: 99,
  patch: "99.1",
  updatedAt: "",
  gameCount: 300,
  fetchedAt: 0,
  components: [
    { id: "S", name: "劍" },
    { id: "B", name: "弓" },
    { id: "G", name: "手套" },
  ],
  items: {
    SS: { name: "死神", from: ["S", "S"], emblem: false },
    SB: { name: "巨人殺手", from: ["S", "B"], emblem: false },
    SG: { name: "無盡", from: ["S", "G"], emblem: false },
    BB: { name: "紅Buff", from: ["B", "B"], emblem: false },
    BG: { name: "最後耳語", from: ["B", "G"], emblem: false },
    GG: { name: "竊賊", from: ["G", "G"], emblem: false },
    X: { name: "專屬", from: [], emblem: false },
  },
  opItems: {},
  units: { Jhin: { name: "燼", img: "", cost: 4 }, Tank: { name: "坦", img: "", cost: 2 } },
  traits: {},
  comps: [
    // 坦克順位寫在前面，但主C的 priority 是 1，要排第一
    comp("1", 200, [unit("Tank", ["SS"], 2, "tank"), unit("Jhin", ["SG", "BG", "X"], 1, "carry"), unit("Filler", [], null, "other")]),
    comp("2", 100, [unit("Jhin", ["BG", "SG", "BB"], null, "carry")]),
  ],
};
const main = d.comps[0];

describe("合成表與統計", () => {
  it("兩個散件不分順序對到成裝", () => {
    const r = recipes(d);
    expect(r.get("B|S")).toBe("SB");
    expect(r.size).toBe(6);
  });
  it("通用度依套路場次加總", () => {
    const g = generality(d);
    expect(g.SG).toBeCloseTo(1);
    expect(g.BB).toBeCloseTo(1 / 3);
    expect(g.X).toBeUndefined();
  });
  it("帶裝的英雄依 OP.GG 順位排，沒帶裝的不算", () => {
    expect(carriers(main).map((u) => u.unit)).toEqual(["Jhin", "Tank"]);
  });
  it("目標只算能合成的，主C排前面", () => {
    const t = targets(d, main);
    expect(t.map((x) => x.item)).toEqual(["SG", "BG", "SS"]);
    expect(t[0].rank).toBe(0);
  });
});

describe("散件規劃", () => {
  it("主C的裝能合就合", () => {
    const [best] = plans(d, { S: 1, G: 1 }, main, false);
    expect(best.crafted.map((c) => c.item)).toEqual(["SG"]);
    expect(best.crafted[0].target?.unit).toBe("Jhin");
  });

  it("劍給主C的無盡，不拿去跟另一把劍合坦克的裝", () => {
    const [best] = plans(d, { S: 2, G: 1 }, main, false);
    expect(best.crafted.map((c) => c.item)).toEqual(["SG"]);
    expect(best.held.map((h) => h.component)).toEqual(["S"]);
  });

  it("缺一塊的散件標先留，並寫出還差什麼", () => {
    const [best] = plans(d, { B: 1 }, main, false);
    expect(best.crafted).toEqual([]);
    expect(best.held[0]).toMatchObject({ component: "B", missing: "G" });
    expect(best.held[0].target?.item).toBe("BG");
  });

  it("沒選套路時只合通用裝，冷門的先留", () => {
    const [best] = plans(d, { S: 1, G: 1, B: 2 }, null, false);
    // 無盡和最後耳語兩套都用得到，紅Buff只有一套用
    expect(best.crafted).toHaveLength(1);
    expect(["SG", "BG"]).toContain(best.crafted[0].item);
    expect(best.crafted.map((c) => c.item)).not.toContain("BB");
  });

  it("第一、二階段比較願意合", () => {
    const [best] = plans(d, { B: 2 }, null, true);
    expect(best.crafted.map((c) => c.item)).toEqual(["BB"]);
  });

  it("每種組合只出現一次", () => {
    const ps = plans(d, { S: 2, B: 2, G: 2 }, main, false, 50);
    const keys = ps.map((p) => p.crafted.map((c) => c.item).sort().join(","));
    expect(new Set(keys).size).toBe(keys.length);
    expect(ps[0].crafted.map((c) => c.item).sort()).toEqual(["BG", "SG"]);
    expect(ps[0].held.map((h) => h.component).sort()).toEqual(["B", "S"]);
  });

  it("十幾個散件也算得很快", () => {
    const t = performance.now();
    plans(d, { S: 5, B: 5, G: 5 }, main, true);
    expect(performance.now() - t).toBeLessThan(500);
  });
});

describe("還差什麼", () => {
  it("散件先分給分數高的目標", () => {
    const n = needs(d, { S: 1 }, main);
    expect(n[0].parts).toEqual([{ id: "S", have: true }, { id: "G", have: false }]);
    expect(n[2].parts).toEqual([{ id: "S", have: false }, { id: "S", have: false }]);
  });
  it("已經做好的成裝不再分散件，也不再推薦合", () => {
    const done = new Set([slotKey("Jhin", 0)]);
    const n = needs(d, { S: 1 }, main, done);
    expect(n.map((x) => x.target.item)).toEqual(["BG", "SS"]);
    expect(n[1].parts[0].have).toBe(true);
    const [best] = plans(d, { S: 1, G: 1 }, main, false, 3, done);
    expect(best.crafted.every((c) => c.target === null)).toBe(true);
  });
});
