// 對局標籤（★ = 全場最高，沒有 ★ = 隊上最高）。
// 規則與門檻移植自 LeagueAkari（MIT License, Copyright (c) 2026 Hanxven）
// src/renderer-shared/components/match-card/utils/tags.tsx；文字改成繁中、顏色改成色碼。

import type { Match, Participant, TeamStats } from "./match";

export interface Tag {
  label: string;
  color: string;
  content: string;
  priority: number;
}

const times = (label: string, n: number) => (n === 1 ? label : `${label}x${Math.round(n)}`);
const fmt = (n: number) => Math.round(n).toLocaleString();
const rate = (a: number, b: number) => ((a / (b || 1)) * 100).toFixed(1);

const C = {
  rose: ["#be123c", "#9f1239"],
  red: ["#b91c1c", "#991b1b"],
  slate: ["#475569", "#334155"],
  emerald: ["#047857", "#065f46"],
  stone: ["#57534e", "#44403c"],
  sky: ["#0369a1", "#075985"],
  indigo: ["#4338ca", "#3730a3"],
  amber: ["#b45309", "#92400e"],
  orange: ["#c2410c"],
  violet: ["#6d28d9", "#5b21b6"],
  cyan: ["#0e7490", "#155e75"],
  purple: ["#7e22ce"],
  fuchsia: ["#a21caf", "#86198f"],
  lime: ["#4d7c0f", "#3f6212"],
};

/** 全場最高 → ★ 標籤；只有隊上最高 → 一般標籤。 */
function best(
  value: number,
  allMax: number,
  teamMax: number,
  name: string,
  color: string[],
  priority: [number, number],
  content: (scope: string) => string,
): Tag[] {
  if (!value) return [];
  if (value === allMax) return [{ label: `★ ${name}`, color: color[1] ?? color[0], content: content("全場"), priority: priority[0] }];
  if (value === teamMax) return [{ label: name, color: color[0], content: content("隊伍"), priority: priority[1] }];
  return [];
}

export function computeTags(p: Participant, m: Match): Tag[] {
  const team: TeamStats = m.teamMap[p.teamKey];
  const all = m.all;
  if (!team) return [];
  const tags: Tag[] = [];

  // 多殺：五殺也會算進四殺、三殺、雙殺，扣掉重複的
  const quadra = p.quadraKills - p.pentaKills;
  const triple = p.tripleKills - (quadra + p.pentaKills);
  const double = p.doubleKills - (triple + quadra + p.pentaKills);
  const mk = C.rose[1];
  if (p.pentaKills) tags.push({ label: times("五殺", p.pentaKills), color: mk, content: `五殺 ${p.pentaKills} 次`, priority: 20000 });
  if (quadra > 0) tags.push({ label: times("四殺", quadra), color: mk, content: `四殺 ${quadra} 次`, priority: 1300 });
  if (triple > 0) tags.push({ label: times("三殺", triple), color: mk, content: `三殺 ${triple} 次`, priority: 300 + triple * 15 });
  if (double > 0) tags.push({ label: times("雙殺", double), color: mk, content: `雙殺 ${double} 次`, priority: 100 + double * 10 });

  // 越塔 / 塔下擊殺（只看召喚峽谷 11、嚎哭深淵 12）
  if (m.mapId === 11 || m.mapId === 12) {
    const minutes = m.duration / 60;
    const near = m.mapId === 11 ? 5 : 1.5;
    const under = m.mapId === 11 ? 6 : 1.5;
    if (p.killsNearEnemyTurret && p.killsNearEnemyTurret >= minutes / near)
      tags.push({ label: times("越塔", p.killsNearEnemyTurret), color: C.rose[0], content: `在敵方塔附近擊殺 ${p.killsNearEnemyTurret} 次`, priority: 1660 });
    if (p.killsUnderOwnTurret && p.killsUnderOwnTurret >= minutes / under)
      tags.push({ label: times("塔下", p.killsUnderOwnTurret), color: C.stone[0], content: `在我方塔下擊殺 ${p.killsUnderOwnTurret} 次`, priority: 1640 });
  }

  tags.push(...best(p.damage, all.maxDamage, team.maxDamage, "傷害", C.red, [1800, 1750],
    (s) => `${s}最高傷害 ${fmt(p.damage)}，佔隊伍 ${rate(p.damage, team.totalDamage)}%`));
  tags.push(...best(p.damageTaken, all.maxDamageTaken, team.maxDamageTaken, "承傷", C.slate, [1400, 1350],
    (s) => `${s}最高承受傷害 ${fmt(p.damageTaken)}，佔隊伍 ${rate(p.damageTaken, team.totalDamageTaken)}%`));
  tags.push(...best(p.totalHeal, all.maxHeal, team.maxHeal, "治療", C.emerald, [1600, 1550],
    (s) => `${s}最高治療 ${fmt(p.totalHeal)}，佔隊伍 ${rate(p.totalHeal, team.totalHeal)}%`));
  tags.push(...best(p.damageToTowers, all.maxDamageToTowers, team.maxDamageToTowers, "推塔", C.stone, [900, 850],
    (s) => `${s}最高推塔傷害 ${fmt(p.damageToTowers)}，佔隊伍 ${rate(p.damageToTowers, team.totalDamageToTowers)}%`));
  tags.push(...best(p.shieldOnTeammates, all.maxShieldOnTeammates, team.maxShieldOnTeammates, "護盾", C.sky, [1500, 1450],
    (s) => `${s}最高隊友護盾 ${fmt(p.shieldOnTeammates)}，佔隊伍 ${rate(p.shieldOnTeammates, team.totalShieldOnTeammates)}%`));

  if (p.soloKills && p.soloKills >= 2)
    tags.push({ label: times("單殺", p.soloKills), color: C.indigo[1], content: `單殺 ${p.soloKills} 次`, priority: 1700 });

  tags.push(...best(p.goldEarned, all.maxGoldEarned, team.maxGoldEarned, "經濟", C.amber, [700, 650],
    (s) => `${s}最高經濟 ${fmt(p.goldEarned)}，佔隊伍 ${rate(p.goldEarned, team.totalGoldEarned)}%`));

  // 傷害經濟效率：只有全場最高才是 1800，隊上最高是 930
  tags.push(...best(p.damageGoldEfficiency, all.maxDamageGoldEfficiency, team.maxDamageGoldEfficiency, "效率", C.lime, [1800, 930],
    (s) => `${s}最高傷害經濟比 ${(p.damageGoldEfficiency * 100).toFixed(1)}%（每 1 金造成的傷害）`));

  if (p.cs && p.cs === all.maxCs) tags.push({ label: "★ 補刀", color: C.orange[0], content: `全場最多補刀 ${p.cs}`, priority: 600 });

  if (p.maxCsAdvantageOnLaneOpponent && p.maxCsAdvantageOnLaneOpponent >= 40)
    tags.push({ label: times("補刀領先", p.maxCsAdvantageOnLaneOpponent), color: C.amber[0],
      content: `補刀最多領先對位 ${Math.round(p.maxCsAdvantageOnLaneOpponent)}`, priority: 750 + p.maxCsAdvantageOnLaneOpponent * 10 });

  tags.push(...best(p.kills, all.maxKills, team.maxKills, "擊殺", C.violet, [1200, 1150], (s) => `${s}最多擊殺 ${p.kills}`));
  tags.push(...best(p.killParticipation, all.maxKillParticipation, team.maxKillParticipation, "參團", C.cyan, [1100, 1050],
    (s) => `${s}最高參團率 ${(p.killParticipation * 100).toFixed(1)}%`));

  if (p.knockEnemyIntoTeamAndKill && p.knockEnemyIntoTeamAndKill >= 6)
    tags.push({ label: times("好鉤", p.knockEnemyIntoTeamAndKill), color: C.purple[0],
      content: `把敵方英雄擊飛或拉進我方後擊殺 ${p.knockEnemyIntoTeamAndKill} 次`, priority: 660 });

  tags.push(...best(p.timeCCingOthers, all.maxTimeCCingOthers, team.maxTimeCCingOthers, "控制", C.fuchsia, [1750, 1700],
    (s) => `${s}最長控場時間 ${p.timeCCingOthers} 秒`));

  return tags.sort((a, b) => b.priority - a.priority);
}
