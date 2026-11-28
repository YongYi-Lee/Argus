// 「雙排」「最近遇過」頁的篩選和排序。資料是後端 `people` 給的：我本機戰績裡跟我同場過 2 場以上的人。
import type { Person } from "../api";

/** 對局紀錄沒有組隊資料。隨機配到同一個隊友 3 次以上很少見，所以當隊友這麼多次的多半是一起排的。 */
export const DUO_MIN = 3;

export type PeopleSort = "last" | "games" | "winrate";

const games = (p: Person) => p.ally + p.enemy;

/** 雙排：當隊友至少 DUO_MIN 次，一起打最多的在前。 */
export function duoList(list: Person[], sort: PeopleSort = "games"): Person[] {
  const key: Record<PeopleSort, (p: Person) => number> = {
    games: (p) => p.ally,
    last: (p) => p.last,
    winrate: (p) => p.allyWins / p.ally,
  };
  return list.filter((p) => p.ally >= DUO_MIN).sort((a, b) => key[sort](b) - key[sort](a) || b.last - a.last);
}

/** 最近遇過：可以用名字搜尋，預設最近遇到的在前。 */
export function metList(list: Person[], query = "", sort: PeopleSort = "last"): Person[] {
  const q = query.trim().toLowerCase();
  const key: Record<PeopleSort, (p: Person) => number> = {
    last: (p) => p.last,
    games,
    winrate: (p) => (p.allyWins + p.enemyWins) / games(p),
  };
  return list
    .filter((p) => !q || `${p.gameName}#${p.tagLine}`.toLowerCase().includes(q))
    .sort((a, b) => key[sort](b) - key[sort](a) || b.last - a.last);
}
