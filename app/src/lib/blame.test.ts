// 移植自 Python 版 tests/test_core.py 的戰犯測試，另外加上新數據項目的測試。
import { describe, expect, it } from "vitest";
import { BLAME_FLOOR, blame, buildBaselines, buildType, type BaselineGame } from "./blame";
import { toMatch, type RawGame } from "./match";
import type { StaticData } from "./static";

const HEALER = 9999;
const MILIO = 902;
const S: StaticData = {
  version: "t",
  champions: {
    [HEALER]: { id: "Healer", name: "補師", tags: ["Support"] },
    [MILIO]: { id: "Milio", name: "米里歐", tags: ["Support"] },
    1: { id: "Mage", name: "法師", tags: ["Mage"] },
  },
  items: {
    6617: { name: "月之石", tags: ["SpellDamage", "ManaRegen"], gold: 2200, into: false },
    3089: { name: "死帽", tags: ["SpellDamage"], gold: 3600, into: false },
    3031: { name: "無盡", tags: ["Damage", "CriticalStrike"], gold: 3400, into: false },
    1001: { name: "鞋子", tags: ["Boots"], gold: 300, into: true },
  },
  perks: {},
  styles: {},
  spells: {},
  augments: {},
};

function player(id: number, over: RawGame = {}): RawGame {
  const teamId = id <= 5 ? 100 : 200;
  return {
    puuid: `p${id}`, participantId: id, teamId, championId: 1, riotIdGameName: `P${id}`,
    kills: 5, deaths: 5, assists: 8, totalDamageDealtToChampions: 20000, totalDamageTaken: 20000, goldEarned: 10000,
    totalHealsOnTeammates: 0, totalDamageShieldedOnTeammates: 0, timeCCingOthers: 10, win: teamId === 200,
    challenges: {}, ...over,
  };
}

function match(i: number, over: (ps: RawGame[]) => void = () => {}, info: RawGame = {}): RawGame {
  const ps = Array.from({ length: 10 }, (_, k) => player(k + 1));
  over(ps);
  return { platformId: "TW2", gameId: i, queueId: 420, gameMode: "ARAM", mapId: 12, gameDuration: 1500, participants: ps, ...info };
}

const byId = (g: RawGame, bases?: ReturnType<typeof buildBaselines>) =>
  new Map(blame(toMatch(g), bases).map((r) => [r.participantId, r]));

const toBase = (gs: RawGame[]): BaselineGame[] =>
  gs.map((g) => ({ m: `TW2_${g.gameId}`, q: g.queueId, d: g.gameDuration, p: g.participants }));

describe("跟隊友比", () => {
  it("輸的那隊明顯拖垮的人是戰犯，贏的那隊沒有戰犯、只有一個 MVP", () => {
    const g = match(1, (ps) => Object.assign(ps[2], { kills: 0, deaths: 14, assists: 2, totalDamageDealtToChampions: 4000, totalDamageTaken: 6000 }));
    const r = byId(g);
    expect(r.get(3)!.tag).toBe("戰犯");
    expect(r.get(3)!.score).toBeLessThan(BLAME_FLOOR);
    expect(r.get(3)!.cons.some((c) => c.includes("死 14 次"))).toBe(true);
    const red = [6, 7, 8, 9, 10].map((i) => r.get(i)!.tag);
    expect(red).not.toContain("戰犯");
    expect(red.filter((t) => t === "MVP")).toHaveLength(1);
  });

  it("召喚峽谷有分路時每隊剛好一個 MVP / 盡力了，分數不會是負的", () => {
    const roles = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY"];
    const g = match(2, (ps) => ps.forEach((p, i) => Object.assign(p, { teamPosition: roles[i % 5], visionScore: 20 + i, totalMinionsKilled: 100 + i * 10 })), { gameMode: "CLASSIC", mapId: 11 });
    const rs = blame(toMatch(g));
    expect(rs).toHaveLength(10);
    expect(rs.every((r) => r.score >= 0)).toBe(true);
    for (const team of [100, 200]) {
      const tags = rs.filter((r) => (r.participantId <= 5 ? 100 : 200) === team).map((r) => r.tag);
      expect(tags.filter((t) => t === "MVP" || t === "盡力了")).toHaveLength(1);
    }
  });

  it("競技場、重開不評分", () => {
    expect(blame(toMatch(match(3, () => {}, { gameMode: "CHERRY" })))).toEqual([]);
    expect(blame(toMatch(match(4, (ps) => ps.forEach((p) => (p.gameEndedInEarlySurrender = true)))))).toEqual([]);
  });

  it("補隊友+護盾很多的人不會因為傷害低被當戰犯", () => {
    const g = match(5, (ps) => Object.assign(ps[2], { kills: 0, assists: 20, totalDamageDealtToChampions: 5000, totalHealsOnTeammates: 12000, totalDamageShieldedOnTeammates: 15000 }));
    const r = byId(g).get(3)!;
    expect(r.tag).not.toBe("戰犯");
    expect(r.score).toBeGreaterThanOrEqual(100);
    expect(r.pros.some((x) => x.includes("補血+護盾"))).toBe(true);
  });

  it("新數據：好鉤和救隊友會加分", () => {
    const plain = byId(match(6)).get(1)!.score;
    const hooked = byId(match(6, (ps) => (ps[0].challenges = { knockEnemyIntoTeamAndKill: 12, saveAllyFromDeath: 3 }))).get(1)!;
    expect(hooked.score).toBeGreaterThan(plain);
    expect(hooked.pros).toEqual(expect.arrayContaining(["好鉤 12 次", "救了隊友 3 次"]));
  });

  it("新數據：推塔、單殺、多殺都會影響分數", () => {
    const plain = byId(match(7)).get(1)!.score;
    // [自己, 隊友]：隊友也有一點，這項才有平均可以比；每次只比同一項
    const cases: [RawGame, RawGame][] = [
      [{ damageDealtToTurrets: 8000 }, { damageDealtToTurrets: 100 }],
      [{ challenges: { soloKills: 4 } }, { challenges: { soloKills: 1 } }],
      [{ doubleKills: 3, tripleKills: 1 }, { doubleKills: 1 }],
    ];
    for (const [mine, mate] of cases) {
      const g = match(7, (ps) => {
        Object.assign(ps[0], mine);
        Object.assign(ps[1], mate);
      });
      expect(byId(g).get(1)!.score, JSON.stringify(mine)).toBeGreaterThan(plain);
    }
  });
});

describe("每個數據項目都會影響分數（跟隊友比）", () => {
  // [項目, 自己的數據, 隊友 2 號的數據（偶發事件要隊上有人做到才比）, 分數應該變高嗎]
  const cases: [string, RawGame, RawGame, boolean][] = [
    ["擊殺+助攻", { kills: 15, assists: 20 }, {}, true],
    ["傷害", { totalDamageDealtToChampions: 45000 }, {}, true],
    ["承受傷害", { totalDamageTaken: 50000, damageSelfMitigated: 30000 }, {}, true],
    ["控場", { timeCCingOthers: 60 }, {}, true],
    ["經濟", { goldEarned: 18000, totalDamageDealtToChampions: 36000 }, {}, true],
    ["傷害經濟效率", { goldEarned: 6000 }, {}, true],
    ["補隊友+護盾", { totalHealsOnTeammates: 20000, totalDamageShieldedOnTeammates: 10000 }, {}, true],
    ["推塔", { damageDealtToTurrets: 8000 }, { damageDealtToTurrets: 100 }, true],
    ["好鉤", { challenges: { knockEnemyIntoTeamAndKill: 10 } }, { challenges: { knockEnemyIntoTeamAndKill: 1 } }, true],
    ["單殺", { challenges: { soloKills: 4 } }, { challenges: { soloKills: 1 } }, true],
    ["救隊友", { challenges: { saveAllyFromDeath: 4 } }, { challenges: { saveAllyFromDeath: 1 } }, true],
    ["多殺", { doubleKills: 3, tripleKills: 1 }, { doubleKills: 1 }, true],
    ["對線補刀領先", { challenges: { maxCsAdvantageOnLaneOpponent: 60 } }, { challenges: { maxCsAdvantageOnLaneOpponent: 5 } }, true],
    ["越塔擊殺", { challenges: { killsNearEnemyTurret: 6 } }, { challenges: { killsNearEnemyTurret: 1 } }, true],
    ["塔下擊殺", { challenges: { killsUnderOwnTurret: 6 } }, { challenges: { killsUnderOwnTurret: 1 } }, true],
    ["死亡", { deaths: 15 }, {}, false],
  ];
  const plain = byId(match(20)).get(1)!.score;
  it.each(cases)("%s", (_, mine, mate, higher) => {
    const g = match(20, (ps) => {
      Object.assign(ps[0], mine);
      Object.assign(ps[1], mate);
    });
    const score = byId(g).get(1)!.score;
    if (higher) expect(score).toBeGreaterThan(plain);
    else expect(score).toBeLessThan(plain);
  });
});

describe("召喚峽谷", () => {
  const roles = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY"];
  const rift = (f: (ps: RawGame[]) => void = () => {}) =>
    match(30, (ps) => {
      ps.forEach((p, i) => Object.assign(p, { teamPosition: roles[i % 5], visionScore: 30, totalMinionsKilled: 200 }));
      f(ps);
    }, { gameMode: "CLASSIC", mapId: 11, gameDuration: 1800 });
  // 14 分時 1 號（藍方上路）經濟 4000、6 號（紅方上路）6500；1 號前期被殺 4 次
  const timeline = (gold1: number, deaths1: number) => ({
    frames: [
      { timestamp: 0, participantFrames: {}, events: [] },
      {
        timestamp: 14 * 60000,
        participantFrames: Object.fromEntries(Array.from({ length: 10 }, (_, i) => [String(i + 1), { totalGold: i === 0 ? gold1 : 5000 }])),
        events: Array.from({ length: deaths1 }, () => ({ type: "CHAMPION_KILL", timestamp: 5 * 60000, victimId: 1 })),
      },
      { timestamp: 20 * 60000, participantFrames: {}, events: [{ type: "CHAMPION_KILL", timestamp: 20 * 60000, victimId: 1 }] },
    ],
  });
  const one = (tl?: RawGame) => new Map(blame(toMatch(rift()), undefined, tl).map((r) => [r.participantId, r])).get(1)!;

  it("前 14 分鐘死太多扣分，14 分之後的死亡不算", () => {
    const r = one(timeline(5000, 4));
    expect(r.cons).toContain("前 14 分鐘死 4 次");
    expect(r.score).toBeLessThan(one().score);
  });

  it("14 分經濟落後對位扣分、領先加分", () => {
    expect(one(timeline(3000, 0)).cons).toContain("14 分經濟落後對位 2,000");
    expect(one(timeline(7000, 0)).pros).toContain("14 分經濟領先對位 2,000");
    expect(one(timeline(7000, 0)).score).toBeGreaterThan(one(timeline(3000, 0)).score);
  });

  it("補刀明顯比對位少會列出來", () => {
    const r = new Map(blame(toMatch(rift((ps) => (ps[0].totalMinionsKilled = 100)))).map((x) => [x.participantId, x])).get(1)!;
    expect(r.cons.some((c) => c.startsWith("CS/分"))).toBe(true);
  });
});

describe("跟同英雄平常比（大亂鬥）", () => {
  const mayhem = (i: number, f: (ps: RawGame[]) => void = () => {}) =>
    match(i, (ps) => {
      ps.forEach((p) => Object.assign(p, { kills: 6, deaths: 6, assists: 12, totalDamageDealtToChampions: 30000, totalDamageTaken: 25000 }));
      f(ps);
    }, { queueId: 2400, gameMode: "KIWI", gameDuration: 1200 });
  const healer = (ps: RawGame[]) =>
    Object.assign(ps[0], { championId: HEALER, totalDamageDealtToChampions: 8000, totalHealsOnTeammates: 30000, totalDamageShieldedOnTeammates: 10000, item0: 6617 });

  it("補師照平常打約 100 分，拖垮的人是戰犯；這場在基準裡時要扣掉自己", () => {
    const hist = Array.from({ length: 20 }, (_, i) => mayhem(i, healer));
    const g = mayhem(99, (ps) => {
      healer(ps);
      Object.assign(ps[2], { deaths: 15, kills: 1, assists: 3, totalDamageDealtToChampions: 9000 });
    });
    const r = byId(g, buildBaselines(toBase(hist), S));
    expect([...r.values()].every((x) => x.baseN !== null)).toBe(true);
    expect(r.get(1)!.tag).not.toBe("戰犯");
    expect(r.get(1)!.score).toBeGreaterThanOrEqual(90);
    expect(r.get(1)!.score).toBeLessThanOrEqual(115);
    expect(r.get(3)!.tag).toBe("戰犯");
    expect(r.get(3)!.cons.some((c) => c.includes("平常"))).toBe(true);
    expect(byId(g, buildBaselines(toBase([...hist, g]), S)).get(3)!.tag).toBe("戰犯");
  });

  it("同英雄不同打法分開比：AP 米里歐和輔助米里歐照各自平常打都不是戰犯", () => {
    const game = (i: number, ap: boolean) =>
      mayhem(i, (ps) =>
        Object.assign(ps[0], ap
          ? { championId: MILIO, item0: 3089, totalDamageDealtToChampions: 45000 }
          : { championId: MILIO, item0: 6617, totalDamageDealtToChampions: 8000, totalHealsOnTeammates: 30000, totalDamageShieldedOnTeammates: 10000 }));
    const bases = buildBaselines(toBase(Array.from({ length: 20 }, (_, i) => game(i, i % 2 === 0))), S);
    for (const ap of [true, false]) {
      const r = byId(game(99, ap), bases).get(1)!;
      expect(r.build).toBe(ap ? "AP" : "輔助");
      expect(r.tag).not.toBe("戰犯");
      expect(r.score).toBeGreaterThanOrEqual(85);
    }
    const bad = game(98, true);
    bad.participants[0].totalDamageDealtToChampions = 9000; // 出 AP 卻打出輔助的傷害
    const r = byId(bad, bases).get(1)!;
    expect(r.tag).toBe("戰犯");
    expect(r.cons.some((c) => c.includes("（AP）"))).toBe(true);
  });

  it("新數據在跟同英雄比時也會計分：偶發事件只算這隻英雄平常就會做的", () => {
    // 1 號（米里歐）平常每場好鉤 5 次；其他人（法師）從不好鉤
    const hook = (p: RawGame) => Object.assign(p, { championId: MILIO, challenges: { knockEnemyIntoTeamAndKill: 5 } });
    const hist = Array.from({ length: 20 }, (_, i) => mayhem(i, (ps) => hook(ps[0])));
    const bases = buildBaselines(toBase(hist), S);
    const score = (f: (p: RawGame) => void) =>
      byId(mayhem(99, (ps) => { hook(ps[0]); f(ps[0]); }), bases).get(1)!.score;
    const plain = score(() => {});
    expect(score((p) => (p.challenges.knockEnemyIntoTeamAndKill = 15))).toBeGreaterThan(plain);
    expect(score((p) => (p.goldEarned = 18000))).not.toBe(plain);
    // 2 號這隻英雄平常不好鉤：偶發一次不影響分數
    const other = (k: number) => byId(mayhem(98, (ps) => (ps[1].challenges = { knockEnemyIntoTeamAndKill: k })), bases).get(2)!.score;
    expect(other(3)).toBe(other(0));
  });

  it("基準資料太少時改跟隊友比", () => {
    const r = byId(mayhem(1), buildBaselines(toBase([mayhem(0)]), S));
    expect([...r.values()].every((x) => x.baseN === null)).toBe(true);
  });
});

describe("打法判斷", () => {
  it("補師裝、AP、AD，鞋子和沒合成的不算", () => {
    expect(buildType([6617, 1001], S)).toBe("輔助");
    expect(buildType([3089, 1001], S)).toBe("AP");
    expect(buildType([3031], S)).toBe("AD");
    expect(buildType([1001, 0], S)).toBe("");
  });
});
