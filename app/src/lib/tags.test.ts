import { describe, expect, it } from "vitest";
import { toMatch, winResult, type RawGame } from "./match";
import { computeTags } from "./tags";
import { ago, mapName, queueName, setClientNames } from "./format";

function player(id: number, teamId: number, over: RawGame = {}): RawGame {
  return {
    puuid: `p${id}`, participantId: id, teamId, riotIdGameName: `P${id}`, riotIdTagline: "TW2", championId: 1,
    kills: 1, deaths: 1, assists: 1, totalDamageDealtToChampions: 1000, totalDamageTaken: 1000, goldEarned: 1000,
    totalMinionsKilled: 10, neutralMinionsKilled: 0, totalHeal: 100, totalDamageShieldedOnTeammates: 0,
    damageDealtToTurrets: 0, timeCCingOthers: 1, win: teamId === 100, challenges: {}, ...over,
  };
}

function game(players: RawGame[], over: RawGame = {}): RawGame {
  return { platformId: "TW2", gameId: 1, queueId: 2400, gameMode: "KIWI", mapId: 12, gameDuration: 1200, participants: players, ...over };
}

const labels = (g: RawGame, id: number) => {
  const m = toMatch(g);
  return computeTags(m.participants.find((p) => p.participantId === id)!, m).map((t) => t.label);
};

describe("toMatch", () => {
  it("算參團率用自己隊伍的擊殺數", () => {
    const m = toMatch(game([player(1, 100, { kills: 3, assists: 1 }), player(2, 100, { kills: 1 }), player(3, 200, { kills: 10 })]));
    expect(m.participants[0].killParticipation).toBeCloseTo(4 / 4);
    expect(m.teams.map((t) => t.teamKey)).toEqual(["TEAM-100", "TEAM-200"]);
  });

  it("競技場用小隊分組並依名次排序", () => {
    const ps = [player(1, 100, { playerSubteamId: 2, subteamPlacement: 3 }), player(2, 100, { playerSubteamId: 1, subteamPlacement: 1 })];
    const m = toMatch(game(ps, { gameMode: "CHERRY", mapId: 30 }));
    expect(m.teams.map((t) => [t.teamKey, t.placement])).toEqual([["CHERRY-1", 1], ["CHERRY-2", 3]]);
  });
});

describe("winResult", () => {
  it("中止、重開、投降、勝負", () => {
    expect(winResult("Abort_Unexpected", { win: true }).result).toBe("abort");
    expect(winResult("", { gameEndedInEarlySurrender: true }).result).toBe("remake");
    expect(winResult("", { teamEarlySurrendered: true })).toEqual({ result: "loss", isSurrender: true });
    expect(winResult("", { gameEndedInSurrender: true, win: false })).toEqual({ result: "loss", isSurrender: true });
    expect(winResult("", { win: true })).toEqual({ result: "win", isSurrender: false });
  });
});

describe("computeTags", () => {
  it("全場最高加 ★，只有隊上最高不加", () => {
    const g = game([
      player(1, 100, { totalDamageDealtToChampions: 5000 }),
      player(2, 100),
      player(3, 200, { totalDamageDealtToChampions: 3000 }),
      player(4, 200),
    ]);
    expect(labels(g, 1)).toContain("★ 傷害");
    expect(labels(g, 3)).toContain("傷害");
    expect(labels(g, 3)).not.toContain("★ 傷害");
  });

  it("多殺扣掉重複計算", () => {
    // 一次五殺：API 會記 doubleKills 1、tripleKills 1、quadraKills 1、pentaKills 1
    const g = game([player(1, 100, { doubleKills: 2, tripleKills: 1, quadraKills: 1, pentaKills: 1 }), player(2, 200)]);
    const ls = labels(g, 1);
    expect(ls).toContain("五殺");
    expect(ls).toContain("雙殺");
    expect(ls.some((l) => l.startsWith("三殺") || l.startsWith("四殺"))).toBe(false);
  });

  it("好鉤要 6 次以上，單殺要 2 次以上", () => {
    const g = game([
      player(1, 100, { challenges: { knockEnemyIntoTeamAndKill: 22, soloKills: 2 } }),
      player(2, 100, { challenges: { knockEnemyIntoTeamAndKill: 5, soloKills: 1 } }),
      player(3, 200),
    ]);
    expect(labels(g, 1)).toEqual(expect.arrayContaining(["好鉤x22", "單殺x2"]));
    expect(labels(g, 2).some((l) => l.startsWith("好鉤") || l.startsWith("單殺"))).toBe(false);
  });

  it("依優先度排序：傷害比經濟前面", () => {
    const g = game([player(1, 100, { totalDamageDealtToChampions: 9000, goldEarned: 9000 }), player(2, 200)]);
    const ls = labels(g, 1);
    expect(ls.indexOf("★ 傷害")).toBeLessThan(ls.indexOf("★ 經濟"));
  });

  it("越塔只在嚎哭深淵 / 召喚峽谷算", () => {
    const p = player(1, 100, { challenges: { killsNearEnemyTurret: 20 } });
    expect(labels(game([p, player(2, 200)]), 1)).toContain("越塔x20");
    expect(labels(game([p, player(2, 200)], { mapId: 30 }), 1).some((l) => l.startsWith("越塔"))).toBe(false);
  });
});

describe("format", () => {
  it("佇列名稱：已知 ID、依 gameMode 猜、都沒有就顯示編號", () => {
    expect(queueName(2400)).toBe("大亂鬥：混亂");
    expect(queueName(3270, "KIWI")).toBe("大亂鬥：混亂（其他）");
    expect(queueName(9999)).toBe("佇列 9999");
  });

  it("有客戶端名稱就用官方名稱，地圖依造型換名字", () => {
    setClientNames({
      queues: { "2400": "官方佇列名" },
      maps: [
        { id: 12, gameMode: "ARAM", mutator: "", name: "咆嘯深淵" },
        { id: 12, gameMode: "ARAM", mutator: "MapSkin_HA_Bilgewater", name: "屠戮大橋" },
        { id: 12, gameMode: "KIWI", mutator: "", name: "咆嘯深淵" },
      ],
    });
    expect(queueName(2400)).toBe("官方佇列名");
    expect(mapName(12, "KIWI", ["mapskin_ha_bilgewater"])).toBe("屠戮大橋");
    expect(mapName(12, "KIWI", [])).toBe("咆嘯深淵");
    expect(mapName(99)).toBe("地圖 99");
    setClientNames({ queues: {}, maps: [] });
  });

  it("多久以前", () => {
    const now = Date.UTC(2026, 10, 28, 12);
    expect(ago(now - 47 * 60000, now)).toBe("47 分鐘前");
    expect(ago(now - 3 * 3600000, now)).toBe("3 小時前");
  });
});
