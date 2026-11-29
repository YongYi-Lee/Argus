// Live Client Data API（遊戲中 127.0.0.1:2999/liveclientdata/allgamedata）整理成覆蓋層要用的樣子。
import type { StaticData } from "./static";
import type { Levels } from "./skill";

export interface RawLivePlayer {
  rawChampionName?: string;
  riotId?: string;
  summonerName?: string;
  team?: string;
  level?: number;
  items?: { itemID: number }[];
  scores?: { kills?: number; deaths?: number; assists?: number };
}

export interface RawLive {
  activePlayer?: {
    riotId?: string;
    summonerName?: string;
    level?: number;
    abilities?: Partial<Record<"Q" | "W" | "E" | "R", { abilityLevel?: number }>>;
  };
  allPlayers?: RawLivePlayer[];
  gameData?: { gameMode?: string; gameTime?: number };
}

export interface LivePlayer {
  /** Data Dragon 的數字 key（英雄 id）。對不到是 0。 */
  champ: number;
  team: string;
  level: number;
  items: number[];
  kills: number;
  deaths: number;
  assists: number;
}

export interface LiveGame {
  gameMode: string;
  me: LivePlayer;
  levels: Levels;
  allies: LivePlayer[];
  enemies: LivePlayer[];
}

/** rawChampionName 長這樣：game_character_displayname_MonkeyKing。 */
function champId(s: StaticData, raw = ""): number {
  const name = raw.split("_").pop()!.toLowerCase();
  const hit = Object.entries(s.champions).find(([, c]) => c.id.toLowerCase() === name);
  return hit ? Number(hit[0]) : 0;
}

export function parseLive(raw: RawLive, s: StaticData): LiveGame | null {
  const a = raw.activePlayer;
  const players = raw.allPlayers ?? [];
  const meRaw = players.find((p) => (a?.riotId && p.riotId === a.riotId) || (a?.summonerName && p.summonerName === a.summonerName));
  if (!a || !meRaw) return null; // 觀戰時沒有 activePlayer
  const conv = (p: RawLivePlayer): LivePlayer => ({
    champ: champId(s, p.rawChampionName),
    team: p.team ?? "",
    level: p.level ?? 1,
    items: (p.items ?? []).map((i) => i.itemID).filter(Boolean),
    kills: p.scores?.kills ?? 0,
    deaths: p.scores?.deaths ?? 0,
    assists: p.scores?.assists ?? 0,
  });
  const me = conv(meRaw);
  const ab = a.abilities ?? {};
  const levels: Levels = { Q: ab.Q?.abilityLevel ?? 0, W: ab.W?.abilityLevel ?? 0, E: ab.E?.abilityLevel ?? 0, R: ab.R?.abilityLevel ?? 0 };
  const rest = players.filter((p) => p !== meRaw).map(conv);
  return {
    gameMode: raw.gameData?.gameMode ?? "",
    me: { ...me, level: a.level ?? me.level },
    levels,
    allies: rest.filter((p) => p.team === me.team),
    enemies: rest.filter((p) => p.team !== me.team),
  };
}
