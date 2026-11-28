import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { RawGame } from "./lib/match";

export interface Summoner {
  puuid: string;
  gameName: string;
  tagLine: string;
}

export interface Status {
  connected: boolean;
  error: string | null;
  me: Summoner | null;
}

export interface Progress {
  puuid: string;
  fetched: number;
  added: number;
  done: boolean;
  total: number;
}

export interface QueueCount {
  queue_id: number;
  game_mode: string;
  count: number;
}

export interface Person {
  puuid: string;
  gameName: string;
  tagLine: string;
  ally: number;
  allyWins: number;
  enemy: number;
  enemyWins: number;
  last: number;
  lastAlly: boolean;
  lastChampion: number;
}

export interface MayhemList {
  patch: string;
  fetchedAt: number;
  champions: { id: number; key: string; tier: number; rank: number }[];
}

/** OP.GG 的統計列：pickRate、winRate 是百分比（0–100）。 */
export interface StatRow {
  ids: number[];
  play: number;
  pickRate: number;
  winRate: number;
}

export interface MayhemBuild {
  fetchedAt: number;
  /** 召喚師技能，用 Data Dragon 的英文 id（SummonerFlash）。 */
  spells: string[][];
  skillPriority: string[];
  skillOrder: string[];
  coreBuilds: StatRow[];
  boots: StatRow[];
  starterItems: StatRow[];
  /** tier 0–4 = S–D，5 = 樣本太少。 */
  augments: { id: number; tier: number; performance: number; popular: number }[];
}

export const api = {
  record: (puuid: string, queues: number[]) => invoke<{ games: number; wins: number }>("record", { puuid, queues }),
  people: (me: string) => invoke<Person[]>("people", { me }),
  status: () => invoke<Status>("status"),
  lookupPlayer: (riotId: string) => invoke<Summoner>("lookup_player", { riotId }),
  importHistory: (puuid?: string) => invoke<Progress>("import_history", { puuid: puuid ?? null }),
  listGames: (puuid: string, queues: number[], offset: number, limit: number) =>
    invoke<RawGame[]>("list_games", { puuid, queues, offset, limit }),
  queueCounts: (puuid: string) => invoke<QueueCount[]>("queue_counts", { puuid }),
  mayhemList: (force = false) => invoke<MayhemList>("mayhem_list", { force }),
  mayhemBuild: (key: string, force = false) => invoke<MayhemBuild>("mayhem_build", { key, force }),
  onProgress: (cb: (p: Progress) => void): Promise<UnlistenFn> =>
    listen<Progress>("import-progress", (e) => cb(e.payload)),
};
