import { describe, expect, it } from "vitest";
import { augmentTable, buildTable, championTable, itemTable, myGames, spellTable } from "./champStats";
import { toMatch, type RawGame } from "./match";
import type { StaticData } from "./static";

const S: StaticData = {
  version: "t",
  champions: { 1: { id: "A", name: "A", tags: ["Mage"] }, 2: { id: "B", name: "B", tags: ["Fighter"] } },
  items: {
    3089: { name: "死帽", tags: ["SpellDamage"], gold: 3600, into: false },
    1001: { name: "鞋子", tags: ["Boots"], gold: 300, into: true },
    2003: { name: "藥水", tags: ["Consumable"], gold: 50, into: false },
  },
  perks: {}, styles: {}, spells: {}, augments: {},
};

function game(id: number, me: RawGame, info: RawGame = {}): RawGame {
  const ps = Array.from({ length: 10 }, (_, i) => ({
    puuid: i === 0 ? "me" : `p${i}`, participantId: i + 1, teamId: i < 5 ? 100 : 200, championId: 2,
    kills: 2, deaths: 2, assists: 2, totalDamageDealtToChampions: 10000, goldEarned: 8000, win: i >= 5, challenges: {},
  }));
  Object.assign(ps[0], me);
  return { platformId: "TW2", gameId: id, queueId: 420, gameMode: "CLASSIC", mapId: 11, gameDuration: 1500, participants: ps, ...info };
}

const games = (raws: RawGame[]) => myGames(raws.map(toMatch), "me", S);

describe("championTable", () => {
  it("每隻英雄的場數、勝率、平均、KDA；場數多的在前", () => {
    const rows = championTable(games([
      game(1, { championId: 1, win: true, kills: 10, deaths: 2, assists: 4 }),
      game(2, { championId: 1, win: false, kills: 0, deaths: 6, assists: 2 }),
      game(3, { championId: 2, win: true }),
    ]));
    expect(rows.map((r) => [r.championId, r.games, r.winrate])).toEqual([[1, 2, 0.5], [2, 1, 1]]);
    expect(rows[0].kda).toBeCloseTo((10 + 0 + 4 + 2) / 8);
    expect(rows[0].k).toBe(5);
    expect(rows[0].score).not.toBeNull();
  });

  it("重開不算；競技場有平均名次", () => {
    const rows = championTable(games([
      game(1, { championId: 1, gameEndedInEarlySurrender: true }),
      game(2, { championId: 1, subteamPlacement: 2 }, { gameMode: "CHERRY", queueId: 1750, mapId: 30 }),
      game(3, { championId: 1, subteamPlacement: 4 }, { gameMode: "CHERRY", queueId: 1750, mapId: 30 }),
    ]));
    expect(rows[0].games).toBe(2);
    expect(rows[0].placement).toBe(3);
  });
});

describe("裝備、強化、技能、打法", () => {
  it("成裝勝率只算合成完的，鞋子、藥水不算", () => {
    const rows = itemTable(games([game(1, { item0: 3089, item1: 1001, item2: 2003, win: true }), game(2, { item0: 3089, win: false })]), S);
    expect(rows.map((r) => [r.key, r.games, r.winrate])).toEqual([[3089, 2, 0.5]]);
  });

  it("大亂鬥、競技場的裝備只算次數，不算勝率", () => {
    const rows = itemTable(games([game(1, { item0: 3089, win: true }, { gameMode: "KIWI", queueId: 2400, mapId: 12 })]), S);
    expect(rows[0].games).toBe(1);
    expect(rows[0].winrate).toBeNull();
  });

  it("強化只列次數和選取率，永遠不算勝率", () => {
    const rows = augmentTable(games([game(1, { playerAugment1: 7, playerAugment2: 8 }), game(2, { playerAugment1: 7 })]));
    expect(rows.map((r) => [r.key, r.games, r.rate, r.winrate])).toEqual([[7, 2, 1, null], [8, 1, 0.5, null]]);
  });

  it("召喚師技能不管順序算同一組", () => {
    const rows = spellTable(games([game(1, { spell1Id: 4, spell2Id: 7, win: true }), game(2, { spell1Id: 7, spell2Id: 4, win: false })]));
    expect(rows.map((r) => [r.key, r.games, r.winrate])).toEqual([[[4, 7], 2, 0.5]]);
  });

  it("打法依出裝判斷", () => {
    expect(buildTable(games([game(1, { item0: 3089 })])).map((r) => r.key)).toEqual(["AP"]);
  });
});
