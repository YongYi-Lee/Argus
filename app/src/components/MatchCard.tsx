import { useEffect, useMemo, useState } from "react";
import { invoke, measure } from "../lib/perf";
import type { Match, Participant, RawGame } from "../lib/match";
import { computeTags, type Tag } from "../lib/tags";
import { ago, mapName, mmss, pct, queueName, short } from "../lib/format";
import type { StaticData } from "../lib/static";
import { Augment, Champ, Item, Perk, Spell } from "./Icons";
import { blame, type Baseline, type BlameResult } from "../lib/blame";
import { MatchAnalysis } from "./MatchAnalysis";

const BLAME_COLOR: Record<string, string> = { 戰犯: "#dc2626", 躺贏: "#6b7280", MVP: "#d97706", 盡力了: "#2563eb" };

function BlameChip({ r }: { r?: BlameResult }) {
  if (!r) return null;
  const how = r.baseN === null ? "跟隊友比" : `跟${r.build ? `同打法（${r.build}）` : "同英雄"}平常比，樣本 ${r.baseN} 場`;
  const why = [...r.cons.map((c) => `✗ ${c}`), ...r.pros.map((p) => `✓ ${p}`)].join("\n");
  return (
    <span className="chip blame" style={{ background: BLAME_COLOR[r.tag] ?? "#ffffff1f" }} title={`評分 ${r.score}（${how}）\n${why}`}>
      {r.tag ? `${r.tag} ` : ""}
      {r.score}
    </span>
  );
}

function Reasons({ r }: { r?: BlameResult }) {
  if (!r || (!r.cons.length && !r.pros.length)) return null;
  return (
    <div className="reasons">
      {r.cons.slice(0, 2).map((c) => (
        <span key={c} className="con">
          ✗ {c}
        </span>
      ))}
      {r.pros.slice(0, 2).map((p) => (
        <span key={p} className="pro">
          ✓ {p}
        </span>
      ))}
    </div>
  );
}

export interface OpenPlayer {
  (p: { puuid: string; gameName: string; tagLine: string }): void;
}

const RESULT: Record<string, string> = { win: "勝利", loss: "失敗", remake: "重開", abort: "中止" };

function resultLabel(p: Participant, m: Match) {
  if (m.isArena && p.placement) return `第 ${p.placement} 名`;
  if (p.result === "loss" && p.isSurrender) return "投降";
  return RESULT[p.result];
}

function resultClass(p: Participant, m: Match) {
  if (p.result === "remake" || p.result === "abort") return "neutral";
  if (m.isArena) return p.placement && p.placement <= 4 ? "win" : "loss";
  return p.win ? "win" : "loss";
}

function TagChip({ t }: { t: Tag }) {
  return (
    <span className="chip" style={{ background: t.color }} title={t.content}>
      {t.label}
    </span>
  );
}

function Name({ p, isMe, onOpen }: { p: Participant; isMe: boolean; onOpen: OpenPlayer }) {
  return (
    <button className={isMe ? "link me-name" : "link"} title={`${p.gameName}#${p.tagLine}`} onClick={() => onOpen(p)}>
      {p.gameName || "（隱藏）"}
    </button>
  );
}

function Details({ m, s, me, onOpen, scores }: {
  m: Match;
  s: StaticData;
  me: string;
  onOpen: OpenPlayer;
  scores: Map<number, BlameResult>;
}) {
  const maxDamage = Math.max(...m.participants.map((p) => p.damage), 1);
  return (
    <div className="details">
      {m.teams.map((t) => (
        <table key={t.teamKey} className="detail-table">
          <thead>
            <tr>
              <th className={t.win ? "win-text" : "loss-text"}>
                {m.isArena ? `第 ${t.placement} 名` : t.win ? "勝利" : "失敗"}　{t.totalKills}/{t.totalDeaths}/{t.totalAssists}
              </th>
              <th className="num">評分</th>
              <th className="num">KDA</th>
              <th>傷害</th>
              <th className="num">承傷</th>
              <th className="num">補隊友</th>
              <th className="num">經濟</th>
              <th className="num">補刀</th>
              <th className="num">控場</th>
              <th>裝備</th>
            </tr>
          </thead>
          <tbody>
            {m.participants
              .filter((p) => p.teamKey === t.teamKey)
              .map((p) => (
                <tr key={p.participantId} className={p.puuid === me ? "me-row" : ""}>
                  <td>
                    <div className="who">
                      <Champ s={s} id={p.championId} size={28} />
                      <div>
                        <Name p={p} isMe={p.puuid === me} onOpen={onOpen} />
                        <div className="chips small">
                          {computeTags(p, m).slice(0, 4).map((tag) => (
                            <TagChip key={tag.label} t={tag} />
                          ))}
                        </div>
                        <Reasons r={scores.get(p.participantId)} />
                      </div>
                    </div>
                  </td>
                  <td className="num">
                    <BlameChip r={scores.get(p.participantId)} />
                  </td>
                  <td className="num">
                    {p.kills}/{p.deaths}/{p.assists}
                    <div className="sub">{p.kda.toFixed(2)}</div>
                  </td>
                  <td className="dmg">
                    {short(p.damage)}
                    <div className="bar">
                      <i style={{ width: `${(p.damage / maxDamage) * 100}%` }} />
                    </div>
                  </td>
                  <td className="num">{short(p.damageTaken)}</td>
                  <td className="num" title={`補血 ${p.healsOnTeammates.toLocaleString()}／護盾 ${p.shieldOnTeammates.toLocaleString()}`}>
                    {short(p.healsOnTeammates + p.shieldOnTeammates)}
                  </td>
                  <td className="num">{short(p.goldEarned)}</td>
                  <td className="num">{p.cs}</td>
                  <td className="num">{p.timeCCingOthers}s</td>
                  <td>
                    <div className="items">
                      {p.items.map((id, i) => (
                        <Item key={i} s={s} id={id} size={20} />
                      ))}
                    </div>
                  </td>
                </tr>
              ))}
          </tbody>
        </table>
      ))}
    </div>
  );
}

export function MatchCard({ m, s, me, onOpen, bases }: {
  m: Match;
  s: StaticData;
  me: string;
  onOpen: OpenPlayer;
  bases?: Map<number, Baseline>;
}) {
  const [open, setOpen] = useState(false);
  const p = m.participants.find((x) => x.puuid === me);
  const tags = useMemo(() => (p ? computeTags(p, m) : []), [p, m]);
  // 召喚峽谷才需要時間軸（前期死亡、14 分對位經濟差）；後端抓過就存在本機
  const [timeline, setTimeline] = useState<RawGame | null>(null);
  useEffect(() => {
    if (m.gameMode !== "CLASSIC") return;
    invoke<RawGame>("timeline", { matchId: m.matchId }).then(setTimeline).catch(() => {});
  }, [m.gameMode, m.matchId]);
  const scores = useMemo(
    () => measure("blame", () => new Map(blame(m, bases, timeline).map((r) => [r.participantId, r])), { timeline: Boolean(timeline), base: Boolean(bases) }),
    [m, bases, timeline],
  );
  if (!p) return null;
  const team = m.teamMap[p.teamKey];
  const cls = resultClass(p, m);

  return (
    <article className={`match ${cls}`}>
      <div className="match-main">
        <div className="champ-col">
          <div className="champ-big">
            <Champ s={s} id={p.championId} size={56} />
            <span className="lvl">{p.level}</span>
          </div>
          <b className={`result ${cls}`}>{resultLabel(p, m)}</b>
        </div>

        <div className="loadout">
          <div className="pair">
            <Spell s={s} id={p.spells[0]} size={24} />
            <Spell s={s} id={p.spells[1]} size={24} />
          </div>
          {p.keystone > 0 && ( // 大亂鬥、競技場沒有符文
            <div className="pair">
              <Perk s={s} id={p.keystone} size={24} />
              <Perk s={s} id={p.subStyle} size={24} />
            </div>
          )}
        </div>

        <div className="center">
          <div className="row">
            <div className="kda">
              <b>
                {p.kills} / <span className="loss-text">{p.deaths}</span> / {p.assists}
              </b>
              <span className="sub">
                {p.kda.toFixed(2)}（{pct(p.killParticipation)}）
              </span>
            </div>
            <div className="kda">
              <b>{pct(p.damage / (team.totalDamage || 1))}</b>
              <span className="sub">{p.damage.toLocaleString()} 傷害</span>
            </div>
          </div>
          <div className="items">
            {p.items.map((id, i) => (
              <Item key={i} s={s} id={id} size={26} />
            ))}
            {p.augments.length > 0 && <span className="sep" />}
            {p.augments.map((id) => (
              <Augment key={id} s={s} id={id} size={22} />
            ))}
          </div>
          <div className="chips">
            <BlameChip r={scores.get(p.participantId)} />
            {tags.slice(0, 5).map((t) => (
              <TagChip key={t.label} t={t} />
            ))}
            {tags.length > 5 && (
              <span className="chip more" title={tags.slice(5).map((t) => t.label).join("、")}>
                +{tags.length - 5}
              </span>
            )}
          </div>
          <div className="sub meta">
            {queueName(m.queueId, m.gameMode)} · {mmss(m.duration)} · {ago(m.creation)} · {mapName(m.mapId, m.gameMode, m.mutators)}
          </div>
        </div>

        <div className={m.isArena ? "roster arena" : "roster"}>
          {m.teams.map((t) => (
            <div key={t.teamKey} className="roster-team">
              {m.participants
                .filter((x) => x.teamKey === t.teamKey)
                .map((x) => (
                  <div key={x.participantId} className="roster-row">
                    <Champ s={s} id={x.championId} size={18} />
                    <Name p={x} isMe={x.puuid === me} onOpen={onOpen} />
                  </div>
                ))}
            </div>
          ))}
        </div>

        <button className="expand" onClick={() => setOpen(!open)} aria-label={open ? "收合" : "展開"}>
          {open ? "▲" : "▼"}
        </button>
      </div>
      {open && (
        <MatchAnalysis m={m} s={s} me={me} timeline={timeline} setTimeline={setTimeline}>
          <Details m={m} s={s} me={me} onOpen={onOpen} scores={scores} />
        </MatchAnalysis>
      )}
    </article>
  );
}
