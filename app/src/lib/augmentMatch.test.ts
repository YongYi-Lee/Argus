import { describe, expect, it } from "vitest";
import { clickKind, matchCards, mergeCards, norm, onCard, pick, ranks, score } from "./augmentMatch";

const cands = [
  { id: 1, name: "把我耍得團團轉" },
  { id: 2, name: "吸血鬼" },
  { id: 3, name: "星界之軀" },
  { id: 4, name: "回復" },
];
// 真的 OCR 輸出長這樣：字中間有空格，小字會錯
const line = (text: string, x: number, y = 0.52) => ({ text, x, y, w: 0.08, h: 0.022 });

describe("augmentMatch", () => {
  it("normalizes spaces and punctuation", () => {
    expect(norm("把 我 耍 得 團 團 轉！")).toBe("把我耍得團團轉");
  });

  it("scores fuzzy names", () => {
    expect(score("把我耍得團團轉", "把我耍得團團轉")).toBe(0);
    expect(score("把我耍得團圍轉", "把我耍得團團轉")).toBe(1);
    expect(score("造成傷時回主命佰", "吸血鬼")).toBeNull();
    expect(score("回複", "回復")).toBeNull(); // 兩個字只認完全一樣
    expect(score("回復", "回復")).toBe(0);
    // OCR 把「線」拆成「糹泉」（實際遇到）
    expect(score(norm("穿 針 引 糹 泉"), "穿針引線")).toBe(1);
  });

  it("finds a row of cards left to right", () => {
    const lines = [
      line("星 界 之 軀", 0.64),
      line("造 成 傷 時 回 主 命 佰", 0.23, 0.57),
      line("把 我 耍 得 團 團 轉", 0.23),
      line("吸 血 鬼", 0.44),
    ];
    const cards = matchCards(lines, cands);
    expect(cards.map((c) => c.id)).toEqual([1, 2, 3]);
    expect(cards[1].cx).toBeCloseTo(0.48);
  });

  it("ignores a single name or names at different heights", () => {
    expect(matchCards([line("吸血鬼", 0.4)], cands)).toEqual([]);
    expect(matchCards([line("吸血鬼", 0.4, 0.2), line("星界之軀", 0.6, 0.6)], cands)).toEqual([]);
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

  it("picks best tier then popularity", () => {
    const cards = matchCards([line("吸血鬼", 0.3), line("星界之軀", 0.5), line("把我耍得團團轉", 0.7)], cands);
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
