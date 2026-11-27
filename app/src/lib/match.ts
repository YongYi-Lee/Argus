// 把 SGP 回傳的對局（match-v5 的 info 形狀）整理成畫面要用的資料。
// 隊伍統計和勝負判定移植自 LeagueAkari（MIT License, Copyright (c) 2026 Hanxven）
// src/shared/data-adapter/match-history/{participants,teams,win-result,match-basic}.ts

/* eslint-disable @typescript-eslint/no-explicit-any */
export type RawGame = Record<string, any>;
export type WinResult = "win" | "loss" | "remake" | "abort";

export interface Participant {
  puuid: string;
  participantId: number;
  gameName: string;
  tagLine: string;
  championId: number;
  level: number;
  teamId: number;
  subteamId: number;
  teamKey: string;
  position: string;
  items: number[];
  augments: number[];
  spells: number[];
  keystone: number;
  subStyle: number;
  kills: number;
  deaths: number;
  assists: number;
  kda: number;
  killParticipation: number;
  damage: number;
  damageGoldEfficiency: number;
  damageTaken: number;
  selfMitigated: number;
  goldEarned: number;
  cs: number;
  visionScore: number;
  totalHeal: number;
  healsOnTeammates: number;
  shieldOnTeammates: number;
  damageToTowers: number;
  timeCCingOthers: number;
  doubleKills: number;
  tripleKills: number;
  quadraKills: number;
  pentaKills: number;
  soloKills: number | null;
  knockEnemyIntoTeamAndKill: number | null;
  saveAllyFromDeath: number | null;
  killsNearEnemyTurret: number | null;
  killsUnderOwnTurret: number | null;
  maxCsAdvantageOnLaneOpponent: number | null;
  win: boolean;
  result: WinResult;
  isSurrender: boolean;
  placement: number;
  raw: RawGame;
}

export interface TeamStats {
  teamKey: string;
  win: boolean;
  result: WinResult;
  isSurrender: boolean;
  placement: number;
  maxDamage: number;
  totalDamage: number;
  maxDamageTaken: number;
  totalDamageTaken: number;
  maxGoldEarned: number;
  totalGoldEarned: number;
  maxKills: number;
  totalKills: number;
  totalDeaths: number;
  totalAssists: number;
  maxCs: number;
  maxDamageToTowers: number;
  totalDamageToTowers: number;
  maxHeal: number;
  totalHeal: number;
  maxKillParticipation: number;
  maxTimeCCingOthers: number;
  maxDamageGoldEfficiency: number;
  maxShieldOnTeammates: number;
  totalShieldOnTeammates: number;
}

export interface Match {
  matchId: string;
  gameId: number;
  queueId: number;
  gameMode: string;
  mapId: number;
  /** 秒 */
  duration: number;
  creation: number;
  mutators: string[];
  endOfGameResult: string;
  isArena: boolean;
  participants: Participant[];
  teams: TeamStats[];
  teamMap: Record<string, TeamStats>;
  /** 全場（所有隊伍）的最大值，用來判斷「★ 全場最高」 */
  all: TeamStats;
}

const noZero = (n: number) => (n === 0 ? 1 : n);
const num = (v: unknown) => (typeof v === "number" ? v : 0);
const opt = (v: unknown) => (typeof v === "number" ? v : null);

export function winResult(
  endOfGameResult: string | undefined,
  p: { gameEndedInEarlySurrender?: boolean; gameEndedInSurrender?: boolean; teamEarlySurrendered?: boolean; win?: boolean },
): { result: WinResult; isSurrender: boolean } {
  if (endOfGameResult?.startsWith("Abort_")) return { result: "abort", isSurrender: false };
  if (p.gameEndedInEarlySurrender) return { result: "remake", isSurrender: true };
  if (p.teamEarlySurrendered) return { result: "loss", isSurrender: true };
  if (p.win) return { result: "win", isSurrender: false };
  return { result: "loss", isSurrender: Boolean(p.gameEndedInSurrender) };
}

function teamStats(teamKey: string, ps: Participant[]): TeamStats {
  const max = (f: (p: Participant) => number) => Math.max(...ps.map(f));
  const sum = (f: (p: Participant) => number) => ps.reduce((a, p) => a + f(p), 0);
  return {
    teamKey,
    win: ps[0].win,
    result: ps[0].result,
    isSurrender: ps[0].isSurrender,
    placement: ps[0].placement,
    maxDamage: max((p) => p.damage),
    totalDamage: sum((p) => p.damage),
    maxDamageTaken: max((p) => p.damageTaken),
    totalDamageTaken: sum((p) => p.damageTaken),
    maxGoldEarned: max((p) => p.goldEarned),
    totalGoldEarned: sum((p) => p.goldEarned),
    maxKills: max((p) => p.kills),
    totalKills: sum((p) => p.kills),
    totalDeaths: sum((p) => p.deaths),
    totalAssists: sum((p) => p.assists),
    maxCs: max((p) => p.cs),
    maxDamageToTowers: max((p) => p.damageToTowers),
    totalDamageToTowers: sum((p) => p.damageToTowers),
    maxHeal: max((p) => p.totalHeal),
    totalHeal: sum((p) => p.totalHeal),
    maxKillParticipation: max((p) => p.killParticipation),
    maxTimeCCingOthers: max((p) => p.timeCCingOthers),
    maxDamageGoldEfficiency: max((p) => p.damageGoldEfficiency),
    maxShieldOnTeammates: max((p) => p.shieldOnTeammates),
    totalShieldOnTeammates: sum((p) => p.shieldOnTeammates),
  };
}

function aggregate(teams: TeamStats[]): TeamStats {
  const max = (f: (t: TeamStats) => number) => Math.max(...teams.map(f));
  const sum = (f: (t: TeamStats) => number) => teams.reduce((a, t) => a + f(t), 0);
  return {
    teamKey: "TEAM-ALL",
    win: false,
    result: "loss",
    isSurrender: false,
    placement: 0,
    maxDamage: max((t) => t.maxDamage),
    totalDamage: sum((t) => t.totalDamage),
    maxDamageTaken: max((t) => t.maxDamageTaken),
    totalDamageTaken: sum((t) => t.totalDamageTaken),
    maxGoldEarned: max((t) => t.maxGoldEarned),
    totalGoldEarned: sum((t) => t.totalGoldEarned),
    maxKills: max((t) => t.maxKills),
    totalKills: sum((t) => t.totalKills),
    totalDeaths: sum((t) => t.totalDeaths),
    totalAssists: sum((t) => t.totalAssists),
    maxCs: max((t) => t.maxCs),
    maxDamageToTowers: max((t) => t.maxDamageToTowers),
    totalDamageToTowers: sum((t) => t.totalDamageToTowers),
    maxHeal: max((t) => t.maxHeal),
    totalHeal: sum((t) => t.totalHeal),
    maxKillParticipation: max((t) => t.maxKillParticipation),
    maxTimeCCingOthers: max((t) => t.maxTimeCCingOthers),
    maxDamageGoldEfficiency: max((t) => t.maxDamageGoldEfficiency),
    maxShieldOnTeammates: max((t) => t.maxShieldOnTeammates),
    totalShieldOnTeammates: sum((t) => t.totalShieldOnTeammates),
  };
}

export function toMatch(g: RawGame): Match {
  const isArena = g.gameMode === "CHERRY";
  const raw: RawGame[] = g.participants ?? [];
  const keyOf = (p: RawGame) => (isArena ? `CHERRY-${p.playerSubteamId}` : `TEAM-${p.teamId}`);
  const teamKills: Record<string, number> = {};
  for (const p of raw) teamKills[keyOf(p)] = (teamKills[keyOf(p)] ?? 0) + num(p.kills);

  const participants = raw.map<Participant>((p) => {
    const c = p.challenges ?? {};
    const styles = p.perks?.styles ?? [];
    const { result, isSurrender } = winResult(g.endOfGameResult, p);
    return {
      puuid: p.puuid,
      participantId: p.participantId,
      gameName: p.riotIdGameName || p.summonerName || "",
      tagLine: p.riotIdTagline || "",
      championId: num(p.championId),
      level: num(p.champLevel),
      teamId: num(p.teamId),
      subteamId: num(p.playerSubteamId),
      teamKey: keyOf(p),
      position: p.teamPosition || "",
      items: [0, 1, 2, 3, 4, 5, 6].map((i) => num(p[`item${i}`])),
      augments: [1, 2, 3, 4, 5, 6].map((i) => num(p[`playerAugment${i}`])).filter(Boolean),
      // SGP 叫 spell1Id / spell2Id，match-v5 叫 summoner1Id / summoner2Id
      spells: [num(p.spell1Id ?? p.summoner1Id), num(p.spell2Id ?? p.summoner2Id)],
      keystone: num(styles[0]?.selections?.[0]?.perk),
      subStyle: num(styles[1]?.style),
      kills: num(p.kills),
      deaths: num(p.deaths),
      assists: num(p.assists),
      kda: (num(p.kills) + num(p.assists)) / noZero(num(p.deaths)),
      killParticipation: (num(p.kills) + num(p.assists)) / noZero(teamKills[keyOf(p)]),
      damage: num(p.totalDamageDealtToChampions),
      damageGoldEfficiency: num(p.totalDamageDealtToChampions) / noZero(num(p.goldEarned)),
      damageTaken: num(p.totalDamageTaken),
      selfMitigated: num(p.damageSelfMitigated),
      goldEarned: num(p.goldEarned),
      cs: num(p.totalMinionsKilled) + num(p.neutralMinionsKilled),
      visionScore: num(p.visionScore),
      totalHeal: num(p.totalHeal),
      healsOnTeammates: num(p.totalHealsOnTeammates),
      shieldOnTeammates: num(p.totalDamageShieldedOnTeammates),
      damageToTowers: num(p.damageDealtToTurrets),
      timeCCingOthers: num(p.timeCCingOthers),
      doubleKills: num(p.doubleKills),
      tripleKills: num(p.tripleKills),
      quadraKills: num(p.quadraKills),
      pentaKills: num(p.pentaKills),
      soloKills: opt(c.soloKills),
      knockEnemyIntoTeamAndKill: opt(c.knockEnemyIntoTeamAndKill),
      saveAllyFromDeath: opt(c.saveAllyFromDeath),
      killsNearEnemyTurret: opt(c.killsNearEnemyTurret),
      killsUnderOwnTurret: opt(c.killsUnderOwnTurret),
      maxCsAdvantageOnLaneOpponent: opt(c.maxCsAdvantageOnLaneOpponent),
      win: Boolean(p.win),
      result,
      isSurrender,
      placement: num(p.subteamPlacement) || num(p.placement),
      raw: p,
    };
  });

  const grouped: Record<string, Participant[]> = {};
  for (const p of participants) (grouped[p.teamKey] ??= []).push(p);
  const teams = Object.entries(grouped).map(([k, ps]) => teamStats(k, ps));
  if (isArena) teams.sort((a, b) => (a.placement || 99) - (b.placement || 99));
  else teams.sort((a, b) => a.teamKey.localeCompare(b.teamKey));

  return {
    matchId: `${g.platformId}_${g.gameId}`,
    gameId: g.gameId,
    queueId: num(g.queueId),
    gameMode: g.gameMode ?? "",
    mapId: num(g.mapId),
    duration: num(g.gameDuration),
    creation: num(g.gameCreation),
    mutators: Array.isArray(g.gameModeMutators) ? g.gameModeMutators : [],
    endOfGameResult: g.endOfGameResult ?? "",
    isArena,
    participants,
    teams,
    teamMap: Object.fromEntries(teams.map((t) => [t.teamKey, t])),
    all: teams.length ? aggregate(teams) : teamStats("TEAM-ALL", participants),
  };
}
