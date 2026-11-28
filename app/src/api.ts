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

export const api = {
  record: (puuid: string, queues: number[]) => invoke<{ games: number; wins: number }>("record", { puuid, queues }),
  people: (me: string) => invoke<Person[]>("people", { me }),
  status: () => invoke<Status>("status"),
  lookupPlayer: (riotId: string) => invoke<Summoner>("lookup_player", { riotId }),
  importHistory: (puuid?: string) => invoke<Progress>("import_history", { puuid: puuid ?? null }),
  listGames: (puuid: string, queues: number[], offset: number, limit: number) =>
    invoke<RawGame[]>("list_games", { puuid, queues, offset, limit }),
  queueCounts: (puuid: string) => invoke<QueueCount[]>("queue_counts", { puuid }),
  onProgress: (cb: (p: Progress) => void): Promise<UnlistenFn> =>
    listen<Progress>("import-progress", (e) => cb(e.payload)),
};
