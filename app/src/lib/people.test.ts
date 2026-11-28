import { describe, expect, it } from "vitest";
import type { Person } from "../api";
import { duoList, metList } from "./people";

const p = (puuid: string, o: Partial<Person>): Person => ({
  puuid,
  gameName: puuid,
  tagLine: "TW2",
  ally: 0,
  allyWins: 0,
  enemy: 0,
  enemyWins: 0,
  last: 0,
  lastAlly: false,
  lastChampion: 0,
  ...o,
});

const list = [
  p("duo", { ally: 20, allyWins: 12, last: 5 }),
  p("sometimes", { ally: 3, allyWins: 3, enemy: 1, last: 9 }),
  p("random", { ally: 2, enemy: 4, enemyWins: 1, last: 7, gameName: "隨機路人" }),
];

describe("duoList", () => {
  it("只留當隊友 3 次以上的，預設一起打最多的在前", () => {
    expect(duoList(list).map((x) => x.puuid)).toEqual(["duo", "sometimes"]);
  });
  it("可以照勝率或最近排", () => {
    expect(duoList(list, "winrate").map((x) => x.puuid)).toEqual(["sometimes", "duo"]);
    expect(duoList(list, "last").map((x) => x.puuid)).toEqual(["sometimes", "duo"]);
  });
});

describe("metList", () => {
  it("預設最近遇到的在前", () => {
    expect(metList(list).map((x) => x.puuid)).toEqual(["sometimes", "random", "duo"]);
  });
  it("用名字或標籤搜尋，不分大小寫", () => {
    expect(metList(list, "路人").map((x) => x.puuid)).toEqual(["random"]);
    expect(metList(list, "DUO#tw2").map((x) => x.puuid)).toEqual(["duo"]);
  });
  it("照場數排", () => {
    expect(metList(list, "", "games").map((x) => x.puuid)).toEqual(["duo", "random", "sometimes"]);
  });
});
