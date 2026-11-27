import { invoke } from "@tauri-apps/api/core";
import { buildBaselines, type Baseline, type BaselineGame } from "./blame";
import type { StaticData } from "./static";

// 同英雄基準用本機全部對局算一次就好；匯入新對局後要重算。
let cache: Promise<Map<number, Baseline>> | null = null;

export function getBaselines(s: StaticData) {
  cache ??= invoke<BaselineGame[]>("baseline_rows")
    .then((rows) => buildBaselines(rows, s))
    .catch((e) => {
      cache = null;
      throw e;
    });
  return cache;
}

export const invalidateBaselines = () => void (cache = null);
