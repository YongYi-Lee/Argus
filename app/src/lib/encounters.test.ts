import { describe, expect, it } from "vitest";
import { summarize, summaryText, type Encounter } from "./encounters";

const e = (id: number, ally: boolean, myWin: boolean, creation = id): Encounter => ({
  matchId: `TW2_${id}`, creation, queueId: 2400, gameMode: "KIWI", ally, myWin, myChampion: 1, theirChampion: 2, theirKda: [1, 2, 3],
});

describe("summarize", () => {
  it("分開算隊友、對手和我贏的場數", () => {
    const s = summarize([e(1, true, true), e(2, true, false), e(3, false, true)])!;
    expect([s.ally, s.allyWins, s.enemy, s.enemyWins, s.last]).toEqual([2, 1, 1, 1, 3]);
    expect(summaryText(s)).toBe("遇過 3 次：隊友 2 次（贏 1）、對手 1 次（我贏 1）");
  });

  it("排除這場本身；沒遇過回傳 null", () => {
    expect(summarize([e(9, true, true)], 9)).toBeNull();
    expect(summarize([])).toBeNull();
    expect(summarize([e(9, true, true), e(8, false, false)], 9)!.games.map((x) => x.matchId)).toEqual(["TW2_8"]);
  });

  it("gameId 只比結尾，不會把 19 當成 9", () => {
    expect(summarize([e(19, true, true)], 9)!.games).toHaveLength(1);
  });
});
