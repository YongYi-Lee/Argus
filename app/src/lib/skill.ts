// 技能推薦：照 OP.GG 的加點順序，找出下一點該點哪個技能。
// 玩家沒照順序點也沒關係：找順序裡第一個「還沒點到」的步驟。

export type Slot = "Q" | "W" | "E" | "R";
export type Levels = Record<Slot, number>;

const MAX: Levels = { Q: 5, W: 5, E: 5, R: 3 };
const SLOTS: Slot[] = ["Q", "W", "E", "R"];

/** 英雄等級 lv 時，這個技能最多能點到幾級（一般技能不超過等級的一半，大招 6/11/16 解鎖）。 */
export function cap(s: Slot, lv: number): number {
  if (s === "R") return lv >= 16 ? 3 : lv >= 11 ? 2 : lv >= 6 ? 1 : 0;
  return Math.min(MAX[s], Math.ceil(lv / 2));
}

export interface SkillHint {
  /** 建議的技能；全部點滿或沒資料是 null。 */
  skill: Slot | null;
  /** 現在手上還有幾點沒點。0 代表這是「下一級」要點的。 */
  pending: number;
}

export function nextSkill(order: string[], priority: string[], levels: Levels, champLevel: number): SkillHint {
  const spent = SLOTS.reduce((n, s) => n + levels[s], 0);
  const pending = Math.max(0, champLevel - spent);
  // 有點數就看現在的等級能點什麼，沒點數就看升下一級後
  const lv = pending > 0 ? champLevel : champLevel + 1;
  const can = (s: Slot) => levels[s] < cap(s, lv);
  const seen: Levels = { Q: 0, W: 0, E: 0, R: 0 };
  for (const x of order) {
    if (!SLOTS.includes(x as Slot)) continue;
    const s = x as Slot;
    seen[s]++;
    if (seen[s] > levels[s] && can(s)) return { skill: s, pending };
  }
  // 順序表只到 15 級左右，後面：能點大招就點大招，否則照主升順序
  const rest: Slot[] = ["R", ...(priority as Slot[]).filter((s) => SLOTS.includes(s)), "Q", "W", "E"];
  return { skill: rest.find(can) ?? null, pending };
}
