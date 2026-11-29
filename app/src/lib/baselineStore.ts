import { invoke, measure } from "./perf";
import { buildBaselines, type Baseline, type BaselineGame } from "./blame";
import type { StaticData } from "./static";

// 同英雄基準用本機全部對局算。對局留在記憶體裡，匯入新對局後只跟後端要新的那幾場，再重算一次基準。
let rows: BaselineGame[] = [];
let last = 0;
let cache: Promise<Map<number, Baseline>> | null = null;

export function getBaselines(s: StaticData) {
  cache ??= invoke<{ last: number; rows: BaselineGame[] }>("baseline_rows", { after: last })
    .then((r) => {
      if (r.rows.length) rows = rows.concat(r.rows);
      last = r.last;
      return measure("buildBaselines", () => buildBaselines(rows, s), { games: rows.length, added: r.rows.length });
    })
    .catch((e) => {
      cache = null;
      throw e;
    });
  return cache;
}

export const invalidateBaselines = () => void (cache = null);
