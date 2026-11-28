import { Fragment, useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { api, type Person, type Summoner } from "../api";
import type { Encounter } from "../lib/encounters";
import { DUO_MIN, duoList, metList, type PeopleSort } from "../lib/people";
import { ago, pct, queueName } from "../lib/format";
import { champName, type StaticData } from "../lib/static";
import { Champ } from "./Icons";

const STEP = 100;

function History({ me, puuid, s }: { me: string; puuid: string; s: StaticData }) {
  const [games, setGames] = useState<Encounter[] | null>(null);
  useEffect(() => {
    invoke<Record<string, Encounter[]>>("encounters", { me, others: [puuid] })
      .then((r) => setGames(r[puuid] ?? []))
      .catch(() => setGames([]));
  }, [me, puuid]);
  if (!games) return <p className="sub">載入中…</p>;
  return (
    <div className="people-history">
      {games.map((e) => (
        <div key={e.matchId} className={e.myWin ? "ph-row win-text" : "ph-row loss-text"}>
          <span className="sub">{ago(e.creation)}</span>
          <span className="sub">{queueName(e.queueId, e.gameMode)}</span>
          <span>{e.ally ? "隊友" : "對手"}</span>
          <span>{e.myWin ? "我贏" : "我輸"}</span>
          <span className="who">
            <Champ s={s} id={e.myChampion} size={20} />
            <span className="sub">我</span>
          </span>
          <span className="who">
            <Champ s={s} id={e.theirChampion} size={20} />
            {champName(s, e.theirChampion)} <span className="sub">{e.theirKda.join("/")}</span>
          </span>
        </div>
      ))}
    </div>
  );
}

const rate = (wins: number, n: number) => (n ? `${pct(wins / n)}` : "—");

/** 「雙排」或「最近遇過」頁。資料只來自本機戰績，所以只算得到已經匯入的對局。 */
/** 雙排和最近遇過共用同一份資料：只算一次，有新對局才在背景重算（算好前先顯示舊的）。 */
export function usePeople(me: string | undefined, wanted: boolean) {
  const [all, setAll] = useState<Person[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => setAll(null), [me]);

  const load = useCallback(() => {
    if (!me || !wanted) return;
    api
      .people(me)
      .then((r) => (setAll(r), setError(null)))
      .catch((e) => setError(String(e)));
  }, [me, wanted]);
  useEffect(load, [load]);
  useEffect(() => {
    const off = api.onProgress((p) => p.puuid === me && p.done && p.added > 0 && load());
    return () => void off.then((f) => f());
  }, [me, load]);

  return { all, error };
}

export function People({ mode, me, s, onOpen, all, error }: {
  mode: "duo" | "met";
  me?: string;
  s: StaticData;
  onOpen: (p: Summoner) => void;
  all: Person[] | null;
  error: string | null;
}) {
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<PeopleSort>(mode === "duo" ? "games" : "last");
  const [open, setOpen] = useState<string | null>(null);
  const [shown, setShown] = useState(STEP);

  const rows = useMemo(() => (all ? (mode === "duo" ? duoList(all, sort) : metList(all, query, sort)) : []), [all, mode, query, sort]);

  if (!me) return <p className="sub">要先開客戶端登入一次，才知道你是誰。</p>;
  if (error) return <p className="error">{error}</p>;
  if (!all) return <p className="sub">計算中…</p>;

  const sorts: { key: PeopleSort; label: string }[] =
    mode === "duo"
      ? [{ key: "games", label: "一起打最多" }, { key: "winrate", label: "勝率" }, { key: "last", label: "最近" }]
      : [{ key: "last", label: "最近遇到" }, { key: "games", label: "遇過最多" }, { key: "winrate", label: "我的勝率" }];

  return (
    <section className="people">
      <div className="row between">
        <div>
          <h2>{mode === "duo" ? "雙排" : "最近遇過"}</h2>
          <p className="sub">
            {mode === "duo"
              ? `本機戰績裡當你隊友 ${DUO_MIN} 次以上的人。對局紀錄沒有組隊資料，常一起出現的隊友多半是一起排的。共 ${rows.length} 人`
              : `本機戰績裡跟你同場過 2 次以上的人，共 ${rows.length} 人。點一列看每一場。`}
          </p>
        </div>
        <div className="row">
          {mode === "met" && (
            <input value={query} onChange={(e) => (setQuery(e.target.value), setShown(STEP))} placeholder="搜尋名字#標籤" />
          )}
          <div className="seg small">
            {sorts.map((o) => (
              <button key={o.key} className={sort === o.key ? "on" : ""} onClick={() => setSort(o.key)}>
                {o.label}
              </button>
            ))}
          </div>
        </div>
      </div>

      {rows.length === 0 ? (
        <p className="sub">{query ? "找不到這個人。" : "還沒有資料，先到「戰績」按「從 SGP 更新」。"}</p>
      ) : (
        <table className="champ-table people-table">
          <thead>
            <tr>
              <th>玩家</th>
              {mode === "duo" ? (
                <>
                  <th className="num">一起打</th>
                  <th className="num">一起的勝率</th>
                </>
              ) : (
                <>
                  <th className="num">遇過</th>
                  <th className="num" title="當隊友的場數（一起贏的勝率）">當隊友</th>
                  <th className="num" title="當對手的場數（你贏的勝率）">當對手</th>
                </>
              )}
              <th className="num">上次</th>
            </tr>
          </thead>
          <tbody>
            {rows.slice(0, shown).map((p) => (
              <Fragment key={p.puuid}>
                <tr className={open === p.puuid ? "open" : ""} onClick={() => setOpen(open === p.puuid ? null : p.puuid)}>
                  <td>
                    <div className="who">
                      <Champ s={s} id={p.lastChampion} size={28} />
                      <button
                        className="link"
                        title="打開他的戰績"
                        onClick={(e) => {
                          e.stopPropagation();
                          onOpen({ puuid: p.puuid, gameName: p.gameName, tagLine: p.tagLine });
                        }}
                      >
                        {p.gameName || "（隱藏）"}
                        {p.tagLine && <span className="sub">#{p.tagLine}</span>}
                      </button>
                    </div>
                  </td>
                  {mode === "duo" ? (
                    <>
                      <td className="num">{p.ally}</td>
                      <td className={p.allyWins / p.ally >= 0.55 ? "num win-text" : p.allyWins / p.ally < 0.45 ? "num loss-text" : "num"}>
                        {rate(p.allyWins, p.ally)}
                        <div className="sub">{p.allyWins} 勝 {p.ally - p.allyWins} 敗</div>
                      </td>
                    </>
                  ) : (
                    <>
                      <td className="num">{p.ally + p.enemy}</td>
                      <td className="num">{p.ally ? `${p.ally}（${rate(p.allyWins, p.ally)}）` : "—"}</td>
                      <td className="num">{p.enemy ? `${p.enemy}（${rate(p.enemyWins, p.enemy)}）` : "—"}</td>
                    </>
                  )}
                  <td className="num">
                    {ago(p.last)}
                    <div className="sub">{p.lastAlly ? "隊友" : "對手"}</div>
                  </td>
                </tr>
                {open === p.puuid && (
                  <tr className="detail-row">
                    <td colSpan={mode === "duo" ? 4 : 5}>
                      <History me={me} puuid={p.puuid} s={s} />
                    </td>
                  </tr>
                )}
              </Fragment>
            ))}
          </tbody>
        </table>
      )}
      {rows.length > shown && (
        <button className="more-btn" onClick={() => setShown((n) => n + STEP)}>
          顯示更多（還有 {rows.length - shown} 人）
        </button>
      )}
    </section>
  );
}
