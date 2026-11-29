import { useEffect, useRef, useState } from "react";
import { invoke } from "../lib/perf";
import { listen } from "@tauri-apps/api/event";
import { isMayhem, myChampion, myParty, toCurrentGame, type CurrentGame as Game, type RosterPlayer } from "../lib/premade";
import { recency, summarize, summaryText, type Encounter } from "../lib/encounters";
import { ago, queueName } from "../lib/format";
import { champName } from "../lib/static";
import type { StaticData } from "../lib/static";
import { api, type MayhemList, type Summoner } from "../api";
import { Champ } from "./Icons";

/** 有雙方名單的階段（選角、載入、遊戲中、結算前）。 */
const IN_GAME = new Set(["ChampSelect", "GameStart", "InProgress", "Reconnect", "WaitingForStats", "PreEndOfGame"]);
const GROUP_COLOR: Record<string, string> = { 雙排: "#d97706", 三排: "#9333ea", 四排: "#dc2626", 五排: "#be123c", 未知: "#4b5563" };

export function CurrentGame({ s, me, onOpen, onMayhemChampion }: {
  s: StaticData;
  me?: string;
  onOpen: (p: Summoner) => void;
  /** 大混亂對局裡我的英雄換了（選定、重抽、交換）時呼叫 */
  onMayhemChampion?: (championId: number) => void;
}) {
  const [phase, setPhase] = useState("");
  const [game, setGame] = useState<Game | null>(null);
  const [names, setNames] = useState<Record<string, Summoner>>({});
  const asked = useRef(new Set<string>());

  useEffect(() => {
    invoke<string>("gameflow_phase").then(setPhase).catch(() => {});
    const off = listen<{ phase: string }>("gameflow", (e) => setPhase(e.payload.phase));
    return () => void off.then((f) => f());
  }, []);

  // 對局中每 3 秒更新名單（選角時英雄會變）
  useEffect(() => {
    if (!IN_GAME.has(phase)) {
      setGame(null);
      return;
    }
    // 視窗縮到系統匣時不用一直查，回來時馬上補查一次
    const tick = () =>
      document.hidden ||
      invoke<Record<string, unknown> | null>("current_game")
        .then((g) => setGame(g ? toCurrentGame(g) : null))
        .catch(() => {});
    tick();
    const id = setInterval(tick, 3000);
    document.addEventListener("visibilitychange", tick);
    return () => {
      clearInterval(id);
      document.removeEventListener("visibilitychange", tick);
    };
  }, [phase]);

  // 大混亂：我的英雄有變才通知一次，之後使用者切去別頁不會一直被拉回來
  const myChamp = game && me && isMayhem(game) ? myChampion(game, me) : 0;
  const reported = useRef(0);
  const notify = useRef(onMayhemChampion);
  notify.current = onMayhemChampion;
  useEffect(() => {
    if (!myChamp || myChamp === reported.current) return;
    reported.current = myChamp;
    notify.current?.(myChamp);
  }, [myChamp]);
  useEffect(() => {
    if (!IN_GAME.has(phase)) reported.current = 0;
  }, [phase]);

  // 名單裡沒名字的人（隱藏名稱）用 PUUID 補查一次
  useEffect(() => {
    for (const p of game?.teams.flatMap((t) => t.groups.flatMap((g) => g.players)) ?? []) {
      if (!p.puuid || asked.current.has(p.puuid)) continue;
      asked.current.add(p.puuid);
      invoke<Summoner>("summoner_by_puuid", { puuid: p.puuid })
        .then((x) => setNames((n) => ({ ...n, [p.puuid]: x })))
        .catch(() => {});
    }
  }, [game]);

  // 最近遇過：名單裡每個人（排除我和跟我一起排的人）以前跟我同場的對局；名單有新的人才重查
  const [met, setMet] = useState<Record<string, Encounter[]>>({});
  const party = game && me ? myParty(game, me) : [];
  const others = (game?.teams.flatMap((t) => t.groups.flatMap((g) => g.players.map((p) => p.puuid))) ?? [])
    .filter((p) => p && p !== me && !party.includes(p))
    .sort()
    .join(",");
  // 戰績匯入有新增對局（例如上一把晚一點才抓到）就重查
  const [imported, setImported] = useState(0);
  useEffect(() => {
    const off = listen<{ done: boolean; added: number }>("import-progress", (e) => {
      if (e.payload.done && e.payload.added > 0) setImported((n) => n + 1);
    });
    return () => void off.then((f) => f());
  }, []);
  useEffect(() => {
    if (!me || !others) return;
    invoke<Record<string, Encounter[]>>("encounters", { me, others: others.split(",") }).then(setMet).catch(() => {});
  }, [me, others, imported]);

  // 我的上一場（不含這場）開始時間，用來標「上一把」
  const [myLast, setMyLast] = useState<number>();
  const gameId = game?.gameId;
  useEffect(() => {
    if (!me || !gameId) return;
    invoke<{ gameId: number; gameCreation: number }[]>("list_games", { puuid: me, queues: [], offset: 0, limit: 2 })
      .then((gs) => setMyLast(gs.find((g) => g.gameId !== gameId)?.gameCreation))
      .catch(() => {});
  }, [me, gameId, imported]);

  if (!game || game.teams.length === 0) return null;
  const pickable = phase === "ChampSelect" && isMayhem(game);

  const encounterLine = (p: RosterPlayer) => {
    if (party.includes(p.puuid)) return <div className="met sub">跟你一起排</div>;
    const sum = summarize(met[p.puuid] ?? [], game.gameId);
    if (!sum) return null;
    const detail = sum.games
      .slice(0, 20)
      .map((e) => `${ago(e.creation)}　${queueName(e.queueId, e.gameMode)}　${e.ally ? "隊友" : "對手"}　${e.myWin ? "我贏" : "我輸"}　他用 ${champName(s, e.theirChampion)} ${e.theirKda.join("/")}`)
      .join("\n");
    const tag = recency(sum, myLast);
    return (
      <div className="met" title={detail}>
        {tag && <span className={tag === "上一把" ? "met-tag last" : "met-tag today"}>{tag}</span>}
        {summaryText(sum)}　<span className="sub">上次 {ago(sum.last)}</span>
      </div>
    );
  };

  const who = (p: RosterPlayer): Summoner => names[p.puuid] ?? { puuid: p.puuid, gameName: p.name, tagLine: "" };
  const premades = game.teams.flatMap((t) => t.groups).filter((g) => g.known && g.size > 1).length;

  return (
    <section className="current-game">
      <div className="row between">
        <h3>這場對局</h3>
        <span className="sub">{premades ? `有 ${premades} 組組隊` : "沒有看到組隊"}</span>
      </div>
      {pickable && <ChampSelectTiers s={s} />}
      <div className="cg-teams">
        {game.teams.map((t) => (
          <div key={t.side} className="cg-team">
            <div className="sub">{t.side === "teamOne" ? "藍方" : "紅方"}</div>
            {t.groups.map((g, i) => (
              <div key={i} className={g.size > 1 || !g.known ? "cg-group party" : "cg-group"} style={{ borderColor: g.size > 1 ? GROUP_COLOR[g.label] : undefined }}>
                {(g.size > 1 || !g.known) && (
                  <span className="cg-label" style={{ background: GROUP_COLOR[g.label] ?? "#4b5563" }} title={g.known ? "同一個組隊編號" : "客戶端沒有給這個人的組隊編號"}>
                    {g.label}
                  </span>
                )}
                {g.players.map((p) => {
                  const w = who(p);
                  return (
                    <div key={p.puuid || p.name} className="cg-player">
                      <Champ s={s} id={p.championId} size={26} />
                      <div>
                        <button className={p.puuid === me ? "link me-name" : "link"} onClick={() => w.puuid && onOpen(w)} disabled={!w.puuid}>
                          {w.gameName || "（隱藏）"}
                          {w.tagLine && <span className="sub">#{w.tagLine}</span>}
                        </button>
                        {p.puuid !== me && encounterLine(p)}
                      </div>
                    </div>
                  );
                })}
              </div>
            ))}
          </div>
        ))}
      </div>
    </section>
  );
}

type Bench = { localCellId: number; bench: number[]; team: { cellId: number; championId: number }[] };
const SOURCE_LABEL = { me: "你的", bench: "板凳", team: "隊友" } as const;

/** 大混亂選角：我能拿到的英雄（自己的、板凳區、隊友的可以交換）和 OP.GG 的 tier，照排名排。 */
function ChampSelectTiers({ s }: { s: StaticData }) {
  const [list, setList] = useState<MayhemList | null>(null);
  const [cs, setCs] = useState<Bench | null>(null);
  useEffect(() => {
    api.mayhemList().then(setList).catch(() => {});
    const tick = () => document.hidden || invoke<Bench | null>("champ_select").then(setCs).catch(() => {});
    tick();
    const id = setInterval(tick, 3000);
    document.addEventListener("visibilitychange", tick);
    return () => {
      clearInterval(id);
      document.removeEventListener("visibilitychange", tick);
    };
  }, []);
  if (!list || !cs) return null;
  const opts: { id: number; from: keyof typeof SOURCE_LABEL }[] = [];
  for (const p of cs.team) if (p.championId) opts.push({ id: p.championId, from: p.cellId === cs.localCellId ? "me" : "team" });
  for (const id of cs.bench) if (id) opts.push({ id, from: "bench" });
  const info = new Map(list.champions.map((c) => [c.id, c]));
  const rows = opts
    .map((o) => ({ ...o, c: info.get(o.id) }))
    .sort((a, b) => (a.c?.rank ?? 9999) - (b.c?.rank ?? 9999));
  if (!rows.length) return null;
  return (
    <div className="cs-tiers">
      {rows.map((r) => (
        <div key={r.id} className={r.from === "me" ? "cs-opt me" : "cs-opt"} title={r.c ? `OP.GG 排名 ${r.c.rank}` : "OP.GG 沒有資料"}>
          <Champ s={s} id={r.id} size={32} />
          <div>
            <div>
              {r.c ? <span className={`mh-tier t${r.c.tier}`}>{r.c.tier}</span> : <span className="mh-tier">—</span>} {champName(s, r.id)}
            </div>
            <div className="sub">
              {SOURCE_LABEL[r.from]}
              {r.c && `・#${r.c.rank}`}
            </div>
          </div>
        </div>
      ))}
    </div>
  );
}
