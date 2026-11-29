// 雙排、三排判斷：遊戲流程資料裡每個玩家都有 teamParticipantId（組隊編號），編號相同就是同一組排進來的。
// 這是客戶端直接給的事實，不靠歷史紀錄猜；缺編號的人標成「未知」，不合併到任何組。
// 做法參考 lol-auto-accept 的 premade.js / currentPlayers.js（只學做法，程式自己寫）。

/* eslint-disable @typescript-eslint/no-explicit-any */
export interface RosterPlayer {
  puuid: string;
  championId: number;
  name: string;
  /** 組隊編號；沒有就是 null */
  partyId: string | null;
  raw: Record<string, any>;
}

export interface PartyGroup {
  /** 單排、雙排、三排、四排、五排，缺編號的是「未知」 */
  label: string;
  size: number;
  known: boolean;
  players: RosterPlayer[];
}

export interface CurrentGame {
  phase: string;
  gameId: number;
  queueId: number;
  gameMode: string;
  teams: { side: "teamOne" | "teamTwo"; groups: PartyGroup[] }[];
}

const LABELS = ["單排", "雙排", "三排", "四排", "五排"];

function toPlayer(p: Record<string, any>, selections: Map<string, Record<string, any>>): RosterPlayer {
  const sel = selections.get(p.puuid) ?? {};
  const id = p.teamParticipantId;
  const name = [p.gameName, p.summonerName, p.riotIdGameName].find((s) => typeof s === "string" && s) ?? "";
  return {
    puuid: p.puuid ?? "",
    championId: Number(p.championId || sel.championId || 0),
    name,
    partyId: id === undefined || id === null || id === "" ? null : String(id),
    raw: p,
  };
}

/** 依組隊編號分組，人多的組排前面；缺編號的人各自一組，標「未知」，放最後。 */
export function groupTeam(players: RosterPlayer[]): PartyGroup[] {
  const known = new Map<string, RosterPlayer[]>();
  const unknown: PartyGroup[] = [];
  for (const p of players) {
    if (p.partyId === null) unknown.push({ label: "未知", size: 1, known: false, players: [p] });
    else known.set(p.partyId, [...(known.get(p.partyId) ?? []), p]);
  }
  const groups = [...known.values()]
    .map((ps) => ({ label: LABELS[ps.length - 1] ?? `${ps.length} 人`, size: ps.length, known: true, players: ps }))
    .sort((a, b) => b.size - a.size);
  return [...groups, ...unknown];
}

/** 後端 `current_game` 的回傳 → 雙方分組。 */
export function toCurrentGame(raw: Record<string, any>): CurrentGame {
  const selections = new Map<string, Record<string, any>>(
    (Array.isArray(raw.selections) ? raw.selections : []).filter((s: any) => s?.puuid).map((s: any) => [s.puuid, s]),
  );
  const side = (key: "teamOne" | "teamTwo") => ({
    side: key,
    groups: groupTeam((Array.isArray(raw[key]) ? raw[key] : []).map((p: any) => toPlayer(p, selections))),
  });
  return {
    phase: raw.phase ?? "",
    gameId: Number(raw.gameId ?? 0),
    queueId: Number(raw.queueId ?? 0),
    gameMode: String(raw.gameMode ?? ""),
    teams: [side("teamOne"), side("teamTwo")].filter((t) => t.groups.length > 0),
  };
}

/** 這場是不是大亂鬥：混亂（2400，或 KIWI 系列的其他佇列）。 */
export const isMayhem = (g: CurrentGame) => g.queueId === 2400 || g.gameMode.startsWith("KIWI");

/** 我這場用的英雄；還沒選或名單裡沒有我就是 0。 */
export function myChampion(game: CurrentGame, me: string): number {
  for (const t of game.teams) for (const g of t.groups) for (const p of g.players) if (p.puuid === me) return p.championId;
  return 0;
}

/** 跟我一起排的人（不含我）。我沒有組隊編號就回傳空陣列。 */
export function myParty(game: CurrentGame, me: string): string[] {
  for (const t of game.teams)
    for (const g of t.groups)
      if (g.known && g.players.some((p) => p.puuid === me)) return g.players.filter((p) => p.puuid !== me).map((p) => p.puuid);
  return [];
}
