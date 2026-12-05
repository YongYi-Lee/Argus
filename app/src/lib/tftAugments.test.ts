import { describe, expect, it } from "vitest";
import { augmentsFor, tierList, type AugData } from "./tftAugments";

const a: AugData = {
  author: "x",
  updatedAt: null,
  fetchedAt: 0,
  augments: {
    S1: { name: "劍", desc: "給一把劍", rarity: "Silver", tier: "S" },
    G1: { name: "金幣", desc: "給錢", rarity: "Gold", tier: "S" },
    B1: { name: "普通", desc: "", rarity: "Gold", tier: "B" },
    N: { name: "沒分級", desc: "", rarity: "Gold", tier: null },
  },
  comps: [
    { cluster: "1", title: "VAYNE", units: ["A", "B", "C", "D"], augments: [{ id: "S1", tier: "S" }] },
    { cluster: "2", title: "JINX", units: ["A", "E", "F", "G"], augments: [{ id: "G1", tier: "S" }] },
    { cluster: "3", title: "空的", units: ["A", "B", "C", "D", "E"], augments: [] },
  ],
};

describe("套路對到 MetaTFT 推薦", () => {
  it("挑英雄重疊最多的那群", () => {
    const r = augmentsFor(a, ["A", "B", "C", "D", "X"]);
    expect(r?.comp.cluster).toBe("1");
    expect(r?.similarity).toBeCloseTo(0.8);
  });
  it("沒有推薦的群不算", () => {
    expect(augmentsFor(a, ["A", "B", "C", "D", "E"])?.comp.cluster).toBe("1");
  });
  it("重疊太少就當作對不到", () => {
    expect(augmentsFor(a, ["A", "X", "Y", "Z"])).toBeNull();
  });
});

describe("分級列表", () => {
  it("沒分級的不列，同級的稀有度高的在前", () => {
    expect(tierList(a).map((x) => x.id)).toEqual(["G1", "S1", "B1"]);
  });
  it("可以搜名稱、說明，或只看一種稀有度", () => {
    expect(tierList(a, "錢").map((x) => x.id)).toEqual(["G1"]);
    expect(tierList(a, "", "Silver").map((x) => x.id)).toEqual(["S1"]);
  });
});
