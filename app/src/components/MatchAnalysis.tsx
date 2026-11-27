import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Match, RawGame } from "../lib/match";
import { CURVES, buildOrder, fullStats, keyEvents, teamCurve, type CurveMetric, type EventKind } from "../lib/timeline";
import { champName, itemName, type StaticData } from "../lib/static";
import { mmss } from "../lib/format";
import { Champ, Item } from "./Icons";
import { BLUE, RED, TeamChart } from "./TeamChart";

type Tab = "curve" | "build" | "events" | "full";
const TABS: [Tab, string][] = [
  ["curve", "經濟曲線"],
  ["build", "出裝順序"],
  ["events", "事件"],
  ["full", "完整數據"],
];

/** 單場分析：展開對局後的其他分頁。時間軸第一次看時才向 SGP 抓，之後存在本機。 */
export function MatchAnalysis({ m, s, me, timeline, setTimeline, children }: {
  m: Match;
  s: StaticData;
  me: string;
  timeline: RawGame | null;
  setTimeline: (t: RawGame) => void;
  children: React.ReactNode;
}) {
  const [tab, setTab] = useState<Tab | "table">("table");
  const [error, setError] = useState<string | null>(null);
  const needsTimeline = tab === "curve" || tab === "build" || tab === "events";

  useEffect(() => {
    if (!needsTimeline || timeline) return;
    invoke<RawGame>("timeline", { matchId: m.matchId }).then(setTimeline).catch((e) => setError(String(e)));
  }, [needsTimeline, timeline, m.matchId, setTimeline]);

  return (
    <div className="analysis">
      <div className="seg small">
        <button className={tab === "table" ? "on" : ""} onClick={() => setTab("table")}>
          數據
        </button>
        {TABS.map(([k, label]) => (
          <button key={k} className={tab === k ? "on" : ""} onClick={() => setTab(k)}>
            {label}
          </button>
        ))}
      </div>
      {tab === "table" && children}
      {tab === "full" && <FullStats m={m} s={s} me={me} />}
      {needsTimeline && !timeline && <p className="sub">{error ?? "載入時間軸中…（要開著客戶端）"}</p>}
      {needsTimeline && timeline && tab === "curve" && <Curves m={m} timeline={timeline} />}
      {needsTimeline && timeline && tab === "build" && <Builds m={m} s={s} me={me} timeline={timeline} />}
      {needsTimeline && timeline && tab === "events" && <Events m={m} s={s} timeline={timeline} />}
    </div>
  );
}

function Curves({ m, timeline }: { m: Match; timeline: RawGame }) {
  const [metric, setMetric] = useState<CurveMetric>("totalGold");
  if (m.isArena) return <p className="sub">競技場沒有兩隊，不畫經濟曲線。</p>;
  return (
    <div className="curves">
      <TeamChart points={teamCurve(m, timeline)} mode="diff" label="經濟差（藍方 - 紅方）" />
      <div className="row">
        <span className="sub">雙方總和：</span>
        <div className="seg small">
          {(Object.keys(CURVES) as CurveMetric[]).map((k) => (
            <button key={k} className={metric === k ? "on" : ""} onClick={() => setMetric(k)}>
              {CURVES[k]}
            </button>
          ))}
        </div>
      </div>
      <TeamChart key={metric} points={teamCurve(m, timeline, metric)} mode="both" label={`雙方${CURVES[metric]}`} money={metric !== "level"} />
    </div>
  );
}

function Builds({ m, s, me, timeline }: { m: Match; s: StaticData; me: string; timeline: RawGame }) {
  return (
    <table className="detail-table builds">
      <tbody>
        {m.participants.map((p) => (
          <tr key={p.participantId} className={p.puuid === me ? "me-row" : ""}>
            <td>
              <div className="who">
                <span className="team-dot" style={{ background: p.teamId === 100 ? BLUE : RED }} />
                <Champ s={s} id={p.championId} size={24} />
                <span className="sub">{p.gameName}</span>
              </div>
            </td>
            <td>
              <div className="build-steps">
                {buildOrder(timeline, p.participantId, s).map((b, i) => (
                  <span key={i} className="build-step" title={`${mmss(b.minute * 60)} ${itemName(s, b.itemId)}`}>
                    <Item s={s} id={b.itemId} size={26} />
                    <span className="sub">{Math.round(b.minute)}′</span>
                  </span>
                ))}
              </div>
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function Events({ m, s, timeline }: { m: Match; s: StaticData; timeline: RawGame }) {
  const all = useMemo(() => keyEvents(m, timeline, s), [m, timeline, s]);
  const [kinds, setKinds] = useState<Set<EventKind>>(new Set(["野怪", "建築", "擊殺"]));
  const [multiOnly, setMultiOnly] = useState(true);
  const shown = all.filter((e) => kinds.has(e.kind) && (e.kind !== "擊殺" || !multiOnly || (e.multi ?? 0) >= 2));
  const toggle = (k: EventKind) => setKinds((old) => {
    const next = new Set(old);
    if (next.has(k)) next.delete(k);
    else next.add(k);
    return next;
  });
  const kills = all.filter((e) => e.kind === "擊殺");
  return (
    <div>
      <div className="row event-filters">
        {(["擊殺", "野怪", "建築"] as EventKind[]).map((k) => (
          <label key={k} className="switch small">
            <input type="checkbox" checked={kinds.has(k)} onChange={() => toggle(k)} />
            <span>{k}（{all.filter((e) => e.kind === k).length}）</span>
          </label>
        ))}
        {kinds.has("擊殺") && (
          <label className="switch small">
            <input type="checkbox" checked={multiOnly} onChange={() => setMultiOnly(!multiOnly)} />
            <span>擊殺只看多殺</span>
          </label>
        )}
        <span className="sub">
          藍方擊殺 {kills.filter((e) => e.team === 100).length}、紅方 {kills.filter((e) => e.team === 200).length}
        </span>
      </div>
      {shown.length === 0 ? (
        <p className="sub">沒有符合的事件。</p>
      ) : (
        <ul className="events">
          {shown.map((e, i) => (
            <li key={i}>
              <span className="num sub">{mmss(e.minute * 60)}</span>
              <span className="team-dot" style={{ background: e.team === 100 ? BLUE : e.team === 200 ? RED : "#6b7280" }} title={e.team === 100 ? "藍方" : e.team === 200 ? "紅方" : ""} />
              <span className="sub">{e.team === 100 ? "藍" : e.team === 200 ? "紅" : ""}</span>
              <span className="ev-kind">{e.kind}</span>
              <span>
                {e.text}
                {(e.multi ?? 0) >= 2 && <b className="multi">{["", "", "雙殺", "三殺", "四殺", "五殺"][e.multi!] ?? `${e.multi} 殺`}</b>}
              </span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function FullStats({ m, s, me }: { m: Match; s: StaticData; me: string }) {
  const rows = useMemo(() => fullStats(m), [m]);
  const [q, setQ] = useState("");
  const shown = rows.filter((r) => !q || r.label.includes(q) || r.key.toLowerCase().includes(q.toLowerCase()));
  return (
    <div>
      <input className="full-search" value={q} onChange={(e) => setQ(e.target.value)} placeholder={`搜尋 ${rows.length} 項數據`} />
      <div className="full-wrap">
        <table className="detail-table full">
          <thead>
            <tr>
              <th />
              {m.participants.map((p) => (
                <th key={p.participantId} className={p.puuid === me ? "num me-col" : "num"} title={`${champName(s, p.championId)}（${p.gameName}）`}>
                  <span className="team-dot" style={{ background: p.teamId === 100 ? BLUE : RED }} />
                  <Champ s={s} id={p.championId} size={22} />
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {shown.map((r) => {
              const max = Math.max(...r.values);
              return (
                <tr key={r.key}>
                  <td title={r.key}>{r.label}</td>
                  {r.values.map((v, i) => (
                    <td key={i} className={v === max && max > 0 ? "num top" : "num"}>
                      {Number.isInteger(v) ? v.toLocaleString() : v.toFixed(2)}
                    </td>
                  ))}
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </div>
  );
}
