import { describe, expect, it } from "vitest";
import { advise, nextCore, physicalRatio } from "./buildAdvice";
import { parseLive } from "./live";
import type { MayhemBuild } from "../api";
import type { LivePlayer } from "./live";
import type { StaticData } from "./static";

const item = (name: string, gold: number, o: Partial<StaticData["items"][string]> = {}) => ({ name, tags: [], gold, into: false, ...o });
const S = {
  version: "1",
  champions: {
    1: { id: "Ahri", name: "阿璃", tags: ["Mage"], attack: 3, magic: 8 },
    2: { id: "Zed", name: "劫", tags: ["Assassin"], attack: 9, magic: 1 },
    3: { id: "Darius", name: "達瑞斯", tags: ["Fighter"], attack: 9, magic: 0 },
    4: { id: "Soraka", name: "索拉卡", tags: ["Support"], attack: 2, magic: 7 },
    5: { id: "Aatrox", name: "厄薩斯", tags: ["Fighter"], attack: 8, magic: 3 },
    6: { id: "Malphite", name: "墨菲特", tags: ["Tank"], attack: 5, magic: 7 },
  },
  items: {
    1001: item("鞋子", 300, { tags: ["Boots"] }),
    3020: item("法師之靴", 1100, { tags: ["Boots"] }),
    3047: item("鍍板鋼蓋", 1200, { tags: ["Boots", "Armor"], armor: 25 }),
    3111: item("水星之靴", 1250, { tags: ["Boots"], mr: 20 }),
    3165: item("黑魔禁書", 2850, { ap: 75 }),
    3916: item("遺忘寶珠", 800, { ap: 25 }),
    3157: item("中婭沙漏", 3250, { ap: 105, armor: 50 }),
    3102: item("女妖面紗", 3000, { ap: 105, mr: 40 }),
    3135: item("虛空之杖", 3000, { ap: 95 }),
    3071: item("黑色切割者", 3000, { ad: 40 }),
    3075: item("荊棘之甲", 2450, { armor: 75 }),
    6333: item("死亡之舞", 3300, { ad: 60, armor: 50 }),
    3026: item("守護天使", 3200, { ad: 55, armor: 45, aram: false }),
    3153: item("殞落王者之劍", 3200, { ad: 40, tags: ["LifeSteal"] }),
    4401: item("自然之力", 2800, { mr: 55 }),
    6655: item("盧登的回音", 2750, { ap: 90 }),
    4645: item("影焰", 3200, { ap: 110 }),
  },
  perks: {}, styles: {}, spells: {}, augments: {},
} as unknown as StaticData;

const p = (champ: number, items: number[] = [], team = "CHAOS"): LivePlayer => ({ champ, team, level: 10, items, kills: 0, deaths: 0, assists: 0 });
const build = (rows: [number[], number][]): MayhemBuild => ({
  fetchedAt: 0, spells: [], skillPriority: [], skillOrder: [], boots: [], starterItems: [], augments: [],
  coreBuilds: rows.map(([ids, play]) => ({ ids, play, pickRate: 0, winRate: 0 })),
});

describe("physicalRatio", () => {
  it("uses champion ratings without items and items once bought", () => {
    expect(physicalRatio(S, p(2))).toBeCloseTo(0.9);
    expect(physicalRatio(S, p(1))).toBeCloseTo(3 / 11);
    // 阿璃出了純物理裝：0.3 * 3/11 + 0.7 * 1
    expect(physicalRatio(S, p(1, [3071]))).toBeCloseTo(0.3 * (3 / 11) + 0.7);
  });
});

describe("advise", () => {
  const me = p(1, [6655], "ORDER");

  it("suggests steelcaps and armor against a heavy physical team", () => {
    const a = advise(S, me, [p(2, [3071]), p(3, [3071]), p(5)], null);
    expect(a.physical).toBeGreaterThan(0.75);
    expect(a.tips.map((t) => t.id)).toEqual([3047, 3157]);
  });

  it("suggests mercury against a magic team, and skips boots once bought", () => {
    expect(advise(S, me, [p(1, [3165]), p(4), p(1)], null).tips[0].id).toBe(3111);
    expect(advise(S, p(1, [3020], "ORDER"), [p(1, [3165]), p(4), p(1)], null).tips.some((t) => t.id === 3111)).toBe(false);
  });

  it("suggests anti-heal for healers and lifesteal, matched to my damage type", () => {
    const a = advise(S, me, [p(4), p(5, [3153])], null);
    const t = a.tips.find((x) => x.id === 3165);
    expect(t?.why).toContain("索拉卡");
    expect(t?.why).toContain("厄薩斯");
    // 已經有重傷裝就不再提
    expect(advise(S, p(1, [3916], "ORDER"), [p(4), p(5, [3153])], null).tips.some((x) => x.id === 3165)).toBe(false);
  });

  it("does not suggest anti-heal for one healer alone", () => {
    expect(advise(S, me, [p(4), p(2)], null).tips.some((x) => x.id === 3165)).toBe(false);
  });

  it("suggests penetration when two enemies stack resistances", () => {
    const a = advise(S, me, [p(6, [4401, 3102]), p(3, [4401])], null);
    expect(a.tips.some((t) => t.id === 3135)).toBe(true);
  });

  it("skips items that cannot be bought on the ARAM map", () => {
    const ad = p(3, [3071], "ORDER");
    const a = advise(S, ad, [p(2, [3071]), p(3, [3071]), p(5, [3071])], null);
    expect(a.tips.map((t) => t.id)).toContain(6333);
    expect(a.tips.map((t) => t.id)).not.toContain(3026);
  });
});

describe("nextCore", () => {
  const b = build([[[6655, 4645, 3165], 1000], [[3165, 3157], 900], [[3135, 3102], 50]]);

  it("follows the most played build, or the one I already started", () => {
    expect(nextCore(b, new Set())?.id).toBe(6655);
    expect(nextCore(b, new Set([3165]))?.id).toBe(6655); // 兩組都有 3165，一樣像就挑場數多的
    expect(nextCore(b, new Set([3165, 3157]))?.id).toBe(6655); // 第二組出完了，改跟第一組
    expect(nextCore(b, new Set([6655]))?.id).toBe(4645);
  });

  it("ignores rare builds and finished builds", () => {
    expect(nextCore(b, new Set([3135]))?.id).toBe(6655); // 50 場那組太少
    expect(nextCore(b, new Set([6655, 4645, 3165]))?.id).toBe(3157);
    expect(nextCore(null, new Set())).toBeNull();
  });
});

describe("parseLive", () => {
  it("splits players into me, allies and enemies", () => {
    const g = parseLive({
      activePlayer: { riotId: "我#TW2", level: 7, abilities: { Q: { abilityLevel: 3 }, W: { abilityLevel: 1 }, E: { abilityLevel: 2 }, R: { abilityLevel: 1 } } },
      allPlayers: [
        { riotId: "我#TW2", rawChampionName: "game_character_displayname_Ahri", team: "ORDER", items: [{ itemID: 6655 }] },
        { riotId: "隊友#1", rawChampionName: "game_character_displayname_Darius", team: "ORDER" },
        { riotId: "敵人#1", rawChampionName: "game_character_displayname_Zed", team: "CHAOS", items: [{ itemID: 3071 }] },
      ],
      gameData: { gameMode: "KIWI" },
    }, S)!;
    expect(g.gameMode).toBe("KIWI");
    expect(g.me).toMatchObject({ champ: 1, level: 7, items: [6655] });
    expect(g.levels).toEqual({ Q: 3, W: 1, E: 2, R: 1 });
    expect(g.allies.map((x) => x.champ)).toEqual([3]);
    expect(g.enemies.map((x) => x.champ)).toEqual([2]);
    expect(parseLive({ allPlayers: [] }, S)).toBeNull();
  });
});
