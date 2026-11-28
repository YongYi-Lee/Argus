// 「最近遇過」：這場的人以前跟我同場過幾次，當時是隊友還是對手、我贏了幾場。
export interface Encounter {
  matchId: string;
  creation: number;
  queueId: number;
  gameMode: string;
  ally: boolean;
  myWin: boolean;
  myChampion: number;
  theirChampion: number;
  theirKda: [number, number, number];
}

export interface EncounterSummary {
  games: Encounter[];
  ally: number;
  allyWins: number;
  enemy: number;
  enemyWins: number;
  last: number;
}

/** 排除這場本身（同一個 gameId）；一場都沒有就回傳 null。 */
export function summarize(list: Encounter[], currentGameId?: number): EncounterSummary | null {
  const games = list.filter((e) => !currentGameId || !e.matchId.endsWith(`_${currentGameId}`));
  if (!games.length) return null;
  const allies = games.filter((e) => e.ally);
  const enemies = games.filter((e) => !e.ally);
  return {
    games,
    ally: allies.length,
    allyWins: allies.filter((e) => e.myWin).length,
    enemy: enemies.length,
    enemyWins: enemies.filter((e) => e.myWin).length,
    last: Math.max(...games.map((e) => e.creation)),
  };
}

/**
 * 短期內遇過的標記：最近一次同場就是我的上一場 →「上一把」；同一天 →「今天」；其他 null。
 * `myLastCreation`：我上一場（不含這場）的開始時間。
 */
export function recency(s: EncounterSummary, myLastCreation?: number, now = Date.now()): "上一把" | "今天" | null {
  if (myLastCreation && s.last >= myLastCreation) return "上一把";
  if (new Date(s.last).toDateString() === new Date(now).toDateString()) return "今天";
  return null;
}

export function summaryText(s: EncounterSummary) {
  const parts = [];
  if (s.ally) parts.push(`隊友 ${s.ally} 次（贏 ${s.allyWins}）`);
  if (s.enemy) parts.push(`對手 ${s.enemy} 次（我贏 ${s.enemyWins}）`);
  return `遇過 ${s.games.length} 次：${parts.join("、")}`;
}
