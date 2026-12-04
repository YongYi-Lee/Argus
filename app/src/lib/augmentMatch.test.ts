import { describe, expect, it } from "vitest";
import { clickKind, mergeCards, onCard, pick, ranks, spacing, toCards } from "./augmentMatch";

const cands = [
  { id: 1, name: "把我耍得團團轉" },
  { id: 2, name: "吸血鬼" },
  { id: 3, name: "星界之軀" },
  { id: 4, name: "回復" },
];
const read = (name: string, cx: number) => ({ name, cx, top: 0.401, h: 0.019 });

describe("augmentMatch", () => {
  it("maps read names to ids left to right, preferring the champion's list", () => {
    const all = [...cands, { id: 12, name: "吸血鬼" }];
    const cards = toCards([read("把我耍得團團轉", 0.31), read("吸血鬼", 0.5), read("不存在", 0.69)], [{ id: 12, name: "吸血鬼" }], all);
    expect(cards.map((c) => c.id)).toEqual([1, 12]);
    expect(cards[1]).toEqual({ id: 12, cx: 0.5, top: 0.401, h: 0.019 });
    // 這隻英雄的名單沒有：用全部的
    expect(toCards([read("吸血鬼", 0.5)], [], all).map((c) => c.id)).toEqual([2]);
  });

  it("keeps each slot until something else is read there", () => {
    const at = (id: number, cx: number) => ({ id, cx, top: 0.4, h: 0.02 });
    const three = [at(1, 0.31), at(2, 0.5), at(3, 0.69)];
    // 滑鼠停在中間那張，讀不到：保留
    expect(mergeCards(three, [at(1, 0.31), at(3, 0.69)]).map((c) => c.id)).toEqual([1, 2, 3]);
    // 重骰中間那張：換掉
    expect(mergeCards(three, [at(1, 0.31), at(9, 0.5), at(3, 0.69)]).map((c) => c.id)).toEqual([1, 9, 3]);
    expect(mergeCards([], three)).toEqual(three);
  });

  it("knows whether a click is on a card", () => {
    // 實測 4K：卡名 y = 0.40，x = 0.31 / 0.50 / 0.69
    const cards = [0.31, 0.5, 0.69].map((cx, i) => ({ id: i, cx, top: 0.4, h: 0.019 }));
    const r = 16 / 9;
    expect(onCard(cards, 0.5, 0.35, r)).toBe(true); // 中間那張的圖示
    expect(onCard(cards, 0.69, 0.6, r)).toBe(true); // 右邊那張下面的重骰
    expect(onCard(cards, 0.05, 0.4, r)).toBe(false); // 左邊空白處
    expect(onCard(cards, 0.5, 0.9, r)).toBe(false); // 下面空白處
    expect(onCard([], 0.5, 0.4, r)).toBe(false);
    // 實測的點擊：重骰按鈕在 0.71，選卡點在卡面 0.60，0.79 是卡外面
    expect(clickKind(cards, 0.701, 0.708, r)).toMatchObject({ kind: "reroll", card: { id: 2 } });
    expect(clickKind(cards, 0.507, 0.715, r)).toMatchObject({ kind: "reroll", card: { id: 1 } });
    expect(clickKind(cards, 0.356, 0.604, r)).toMatchObject({ kind: "pick", card: { id: 0 } });
    expect(clickKind(cards, 0.657, 0.792, r)).toBeNull();
  });

  it("counts unread slots between cards", () => {
    const c = (cx: number) => ({ id: 0, cx, top: 0.4, h: 0.019 });
    // 重金屬：兩張卡在左右卡位（實測 1080p）
    expect(spacing([c(0.308), c(0.692)])).toBeCloseTo(0.192);
    expect(spacing([c(0.308), c(0.5), c(0.692)])).toBeCloseTo(0.192);
    // 相鄰兩張（另一張沒讀到）照原樣
    expect(spacing([c(0.308), c(0.5)])).toBeCloseTo(0.192);
    // 四張的排法只讀到最左、最右
    expect(spacing([c(0.212), c(0.788)])).toBeCloseTo(0.192);
    // 視窗模式（間距 0.178）
    expect(spacing([c(0.322), c(0.678)])).toBeCloseTo(0.178);
  });

  it("picks best tier then popularity", () => {
    const cards = toCards([read("吸血鬼", 0.3), read("星界之軀", 0.5), read("把我耍得團團轉", 0.7)], cands, cands);
    const rated = [
      { id: 1, tier: 1, popular: 9 },
      { id: 2, tier: 0, popular: 1 },
      { id: 3, tier: 0, popular: 3 },
    ];
    expect(pick(cards, rated)).toBe(3);
    expect(pick(cards, [{ id: 2, tier: 5, popular: 50 }, { id: 1, tier: 3, popular: 1 }])).toBe(1);
    expect(pick(cards, [])).toBeNull();
    expect([...ranks(rated)]).toEqual([[3, 1], [2, 2], [1, 3]]);
  });
});
