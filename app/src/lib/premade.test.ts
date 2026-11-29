import { describe, expect, it } from "vitest";
import { groupTeam, isMayhem, myChampion, myParty, toCurrentGame, type RosterPlayer } from "./premade";

const p = (puuid: string, partyId: string | null): RosterPlayer => ({ puuid, championId: 1, name: puuid, partyId, raw: {} });

describe("groupTeam", () => {
  it.each([
    [["a"], ["單排"]],
    [["a", "a"], ["雙排"]],
    [["a", "a", "a"], ["三排"]],
    [["a", "a", "a", "a"], ["四排"]],
    [["a", "a", "a", "a", "a"], ["五排"]],
  ])("%j → %j", (ids, labels) => {
    expect(groupTeam(ids.map((id, i) => p(`p${i}`, id))).map((g) => g.label)).toEqual(labels);
  });

  it("混合：三排 + 雙排，人多的在前", () => {
    const gs = groupTeam([p("a", "2"), p("b", "1"), p("c", "1"), p("d", "2"), p("e", "1")]);
    expect(gs.map((g) => [g.label, g.players.map((x) => x.puuid)])).toEqual([
      ["三排", ["b", "c", "e"]],
      ["雙排", ["a", "d"]],
    ]);
  });

  it("缺編號的人各自標「未知」放最後，不合併", () => {
    const gs = groupTeam([p("a", null), p("b", "1"), p("c", "1"), p("d", null)]);
    expect(gs.map((g) => g.label)).toEqual(["雙排", "未知", "未知"]);
    expect(gs.filter((g) => !g.known).every((g) => g.size === 1)).toBe(true);
  });
});

describe("toCurrentGame", () => {
  const raw = {
    phase: "InProgress",
    gameId: 9,
    queueId: 2400,
    teamOne: [
      { puuid: "me", teamParticipantId: 7, summonerName: "我" },
      { puuid: "friend", teamParticipantId: 7, championId: 0 },
      { puuid: "x", teamParticipantId: 8 },
    ],
    teamTwo: [{ puuid: "y", teamParticipantId: "" }],
    selections: [{ puuid: "friend", championId: 103 }],
  };

  it("雙方分組，英雄從選角資料補上，空字串編號當作缺", () => {
    const g = toCurrentGame(raw);
    expect(g.teams.map((t) => t.groups.map((x) => x.label))).toEqual([["雙排", "單排"], ["未知"]]);
    expect(g.teams[0].groups[0].players[1].championId).toBe(103);
    expect(g.teams[0].groups[0].players[0].name).toBe("我");
  });

  it("找出跟我一起排的人", () => {
    expect(myParty(toCurrentGame(raw), "me")).toEqual(["friend"]);
    expect(myParty(toCurrentGame(raw), "y")).toEqual([]);
  });

  it("沒有對手資料時（選角階段）只顯示我方", () => {
    expect(toCurrentGame({ ...raw, teamTwo: [] }).teams).toHaveLength(1);
  });

  it("找出我的英雄、判斷大混亂", () => {
    const g = toCurrentGame(raw);
    expect(myChampion(g, "friend")).toBe(103);
    expect(myChampion(g, "nobody")).toBe(0);
    expect(isMayhem(g)).toBe(true);
    expect(isMayhem(toCurrentGame({ ...raw, queueId: 2450, gameMode: "KIWI_JADE" }))).toBe(true);
    expect(isMayhem(toCurrentGame({ ...raw, queueId: 450, gameMode: "ARAM" }))).toBe(false);
  });
});
