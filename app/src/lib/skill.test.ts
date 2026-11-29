import { describe, expect, it } from "vitest";
import { cap, nextSkill } from "./skill";

const ORDER = [..."QWEQQRQWQWRWWEE"];
const PRIO = ["Q", "W", "E"];
const lv = (q: number, w: number, e: number, r: number) => ({ Q: q, W: w, E: e, R: r });

describe("nextSkill", () => {
  it("follows the order when the player does", () => {
    expect(nextSkill(ORDER, PRIO, lv(0, 0, 0, 0), 1)).toEqual({ skill: "Q", pending: 1 });
    expect(nextSkill(ORDER, PRIO, lv(1, 1, 1, 0), 3)).toEqual({ skill: "Q", pending: 0 });
    expect(nextSkill(ORDER, PRIO, lv(3, 1, 1, 0), 6)).toEqual({ skill: "R", pending: 1 });
  });

  it("picks the first missed step when the player went off-order", () => {
    // 3 級點成 Q、Q、W：E 還沒點到
    expect(nextSkill(ORDER, PRIO, lv(2, 1, 0, 0), 4).skill).toBe("E");
  });

  it("never suggests a skill the champion level does not allow", () => {
    // 5 級點完了，沒點數：看升 6 級後，可以點大招
    expect(nextSkill(ORDER, PRIO, lv(3, 1, 1, 0), 5)).toEqual({ skill: "R", pending: 0 });
    // 2 級時 Q 最多 1 級，順序說再點 Q 也不行，改點別的
    expect(nextSkill([..."QQQ"], PRIO, lv(1, 0, 0, 0), 2)).toEqual({ skill: "W", pending: 1 });
  });

  it("falls back to R then priority after the order runs out", () => {
    expect(nextSkill(ORDER, PRIO, lv(5, 5, 4, 2), 16)).toEqual({ skill: "R", pending: 0 });
    expect(nextSkill(ORDER, PRIO, lv(5, 5, 4, 3), 17)).toEqual({ skill: "E", pending: 0 });
    expect(nextSkill(ORDER, PRIO, lv(5, 5, 5, 3), 18)).toEqual({ skill: null, pending: 0 });
  });

  it("handles missing data", () => {
    expect(nextSkill([], [], lv(0, 0, 0, 0), 1).skill).toBe("Q");
  });
});

describe("cap", () => {
  it("limits basic skills to half the level and R to 6/11/16", () => {
    expect(cap("Q", 1)).toBe(1);
    expect(cap("Q", 4)).toBe(2);
    expect(cap("Q", 18)).toBe(5);
    expect(cap("R", 5)).toBe(0);
    expect(cap("R", 11)).toBe(2);
  });
});
