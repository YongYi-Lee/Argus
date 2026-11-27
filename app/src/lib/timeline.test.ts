import { describe, expect, it } from "vitest";
import { buildOrder, fullStats, keyEvents, teamCurve } from "./timeline";
import { toMatch } from "./match";
import type { StaticData } from "./static";

const S: StaticData = {
  version: "t",
  champions: { 1: { id: "A", name: "阿璃", tags: [] }, 2: { id: "B", name: "布朗姆", tags: [] } },
  items: {
    3089: { name: "死帽", tags: ["SpellDamage"], gold: 3600, into: false },
    1052: { name: "增幅典籍", tags: ["SpellDamage"], gold: 435, into: true },
  },
  perks: {}, styles: {}, spells: {}, augments: {},
};

const m = toMatch({
  platformId: "TW2", gameId: 1, gameMode: "CLASSIC", mapId: 11, gameDuration: 1200,
  participants: [
    { participantId: 1, teamId: 100, championId: 1, kills: 3, win: true, missions: { x: 1 }, firstBloodKill: true },
    { participantId: 2, teamId: 200, championId: 2, kills: 1, win: false, firstBloodKill: false, someNewStat: 7 },
  ],
});

const tl = {
  frames: [
    { timestamp: 0, participantFrames: { 1: { totalGold: 500, minionsKilled: 0 }, 2: { totalGold: 500, minionsKilled: 0 } }, events: [] },
    {
      timestamp: 60000,
      participantFrames: { 1: { totalGold: 1500, minionsKilled: 8, jungleMinionsKilled: 2 }, 2: { totalGold: 900, minionsKilled: 5 } },
      events: [
        { type: "ITEM_PURCHASED", timestamp: 50000, participantId: 1, itemId: 1052 },
        { type: "ITEM_PURCHASED", timestamp: 55000, participantId: 1, itemId: 3089 },
        { type: "ITEM_UNDO", timestamp: 56000, participantId: 1, beforeId: 3089, afterId: 0 },
        { type: "ITEM_PURCHASED", timestamp: 58000, participantId: 1, itemId: 3089 },
        { type: "CHAMPION_KILL", timestamp: 59000, killerId: 1, victimId: 2 },
        { type: "CHAMPION_SPECIAL_KILL", timestamp: 59000, killerId: 1, killType: "KILL_MULTI", multiKillLength: 2 },
        { type: "CHAMPION_KILL", timestamp: 59500, killerId: 0, victimId: 1 },
        { type: "BUILDING_KILL", timestamp: 59800, teamId: 200, buildingType: "TOWER_BUILDING", laneType: "MID_LANE" },
        { type: "ELITE_MONSTER_KILL", timestamp: 59900, killerTeamId: 200, monsterType: "DRAGON", monsterSubType: "FIRE_DRAGON" },
      ],
    },
  ],
};

describe("timeline", () => {
  it("雙方經濟和差距；小兵含野怪", () => {
    expect(teamCurve(m, tl)).toEqual([
      { minute: 0, blue: 500, red: 500, diff: 0 },
      { minute: 1, blue: 1500, red: 900, diff: 600 },
    ]);
    expect(teamCurve(m, tl, "minionsKilled")[1]).toMatchObject({ blue: 10, red: 5 });
  });

  it("出裝只列成裝，撤銷的扣掉", () => {
    expect(buildOrder(tl, 1, S).map((x) => x.itemId)).toEqual([3089]);
  });

  it("事件：擊殺（含多殺）、被塔殺、建築算拆的那方、野怪", () => {
    const ev = keyEvents(m, tl, S);
    expect(ev.map((e) => [e.kind, e.team, e.text])).toEqual([
      ["擊殺", 100, "阿璃 → 布朗姆"],
      ["擊殺", 200, "小兵 / 塔 → 阿璃"],
      ["建築", 100, "中路防禦塔"],
      ["野怪", 200, "小龍（FIRE）"],
    ]);
    expect(ev[0].multi).toBe(2);
  });

  it("完整數據：有中文名的在前，物件和陣列不列", () => {
    const rows = fullStats(m);
    expect(rows[0]).toMatchObject({ key: "kills", label: "擊殺", values: [3, 1] });
    expect(rows.find((r) => r.key === "firstBloodKill")?.values).toEqual([1, 0]);
    expect(rows[rows.length - 1].key).toBe("someNewStat");
    expect(rows.some((r) => r.key === "missions" || r.key === "championId")).toBe(false);
  });
});
