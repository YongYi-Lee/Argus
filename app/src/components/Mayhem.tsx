import { useEffect, useMemo, useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { listen } from "@tauri-apps/api/event";
import { api, type MayhemBuild, type MayhemList, type StatRow } from "../api";
import { AUGMENT_RARITY, augmentName, champName, itemName, type StaticData } from "../lib/static";
import { Augment, Champ, Item, Spell } from "./Icons";
import { PlaybookSection } from "./PlaybookSection";
import { loadPlaybook, onPlaybookUpdated, type PlaybookState } from "../lib/playbook";

const OPGG = "https://op.gg/zh-tw/lol/modes/aram-mayhem";
const AUG_GRADE = ["S", "A", "B", "C", "D"];
const RARITIES: { key: string; label: string }[] = [
  { key: "", label: "全部" },
  { key: "kSilver", label: "銀牌" },
  { key: "kGold", label: "金牌" },
  { key: "kPrismatic", label: "稜鏡" },
];

const fmt = (n: number) => `${n.toFixed(2)}%`;
/// 背景每份資料超過 24 小時就重抓（opgg.rs 的 MAX_AGE），每 10 分鐘檢查一次
const MAX_AGE = 24 * 3600;
const span = (m: number) => (m < 60 ? `${m} 分鐘` : `${Math.round(m / 60)} 小時`);
const freshness = (sec: number, now: number) => {
  const age = Math.round((now - sec) / 60);
  const left = Math.round((sec + MAX_AGE - now) / 60);
  return `${age < 1 ? "剛剛" : `${span(age)}前`}更新・${left < 1 ? "即將自動更新" : `約 ${span(left)}後自動更新`}`;
};

function Items({ s, ids, size = 28 }: { s: StaticData; ids: number[]; size?: number }) {
  return (
    <span className="mh-items">
      {ids.map((id, i) => (
        <span key={i} className="mh-step">
          {i > 0 && <span className="mh-arrow">›</span>}
          <Item s={s} id={id} size={size} />
        </span>
      ))}
    </span>
  );
}

function StatTable({ s, rows, label, limit }: { s: StaticData; rows: StatRow[]; label: string; limit: number }) {
  if (!rows.length) return null;
  return (
    <section className="mh-card">
      <h3>{label}</h3>
      <table className="mh-table">
        <thead>
          <tr>
            <th />
            <th className="num">勝率</th>
            <th className="num">選用率</th>
            <th className="num">場次</th>
          </tr>
        </thead>
        <tbody>
          {rows.slice(0, limit).map((r, i) => (
            <tr key={i}>
              <td title={r.ids.map((id) => itemName(s, id)).join(" → ")}>
                <Items s={s} ids={r.ids} />
              </td>
              <td className="num">{fmt(r.winRate)}</td>
              <td className="num sub">{fmt(r.pickRate)}</td>
              <td className="num sub">{r.play.toLocaleString()}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

function Detail({ s, champ, build, pb }: { s: StaticData; champ: { id: number; key: string; tier: number; rank: number }; build: MayhemBuild; pb: PlaybookState | null }) {
  const [rarity, setRarity] = useState("");
  const [q, setQ] = useState("");
  const spellKey = (name: string) => Number(Object.entries(s.spells).find(([, v]) => v.id === name)?.[0] ?? 0);
  const augs = build.augments.filter(
    (a) => (!rarity || s.augments[a.id]?.rarity === rarity) && (!q || augmentName(s, a.id).includes(q)),
  );
  return (
    <div className="mh-detail">
      <section className="mh-card mh-head">
        <Champ s={s} id={champ.id} size={72} />
        <div className="mh-head-main">
          <h2>
            <span className={`mh-tier t${champ.tier}`}>{champ.tier}</span> {champName(s, champ.id)}
            <span className="sub"> 第 {champ.rank} 名</span>
          </h2>
          <div className="mh-head-grid">
            <div>
              <h4>召喚師技能</h4>
              <div className="mh-spells">
              {build.spells.map((pair, i) => (
                <div key={i} className="mh-items">
                  {pair.map((n) => <Spell key={n} s={s} id={spellKey(n)} size={28} />)}
                </div>
              ))}
              </div>
            </div>
            <div>
              <h4>技能加點　<b className="mh-prio">{build.skillPriority.join(" › ")}</b></h4>
              <div className="mh-skills">
                {build.skillOrder.map((k, i) => (
                  <span key={i} className={`mh-skill k${k}`}>{k}</span>
                ))}
              </div>
            </div>
          </div>
        </div>
      </section>

      <PlaybookSection s={s} champId={champ.id} pb={pb} />

      <div className="mh-cols">
        <div>
          <StatTable s={s} rows={build.coreBuilds} label="推薦裝備配置" limit={8} />
          <StatTable s={s} rows={build.boots} label="鞋子" limit={5} />
          <StatTable s={s} rows={build.starterItems} label="起始裝備" limit={5} />
        </div>
        <section className="mh-card">
          <h3>強化符文</h3>
          <div className="row mh-filter">
            {RARITIES.map((r) => (
              <button key={r.key} className={rarity === r.key ? "nav on" : "nav"} onClick={() => setRarity(r.key)}>
                {r.label}
              </button>
            ))}
            <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="搜尋強化符文" />
          </div>
          <div className="mh-augs">
            {augs.map((a) => {
              const color = AUGMENT_RARITY[s.augments[a.id]?.rarity ?? ""];
              return (
                <div key={a.id} className="mh-aug" title={`表現 ${a.performance.toFixed(1)}・熱門度 ${a.popular.toFixed(2)}`}>
                  <Augment s={s} id={a.id} size={28} />
                  <span style={{ color }}>{augmentName(s, a.id)}</span>
                  <b className={`mh-grade g${a.tier}`}>{AUG_GRADE[a.tier] ?? "—"}</b>
                </div>
              );
            })}
            {!augs.length && <p className="sub">沒有符合的強化。</p>}
          </div>
        </section>
      </div>
    </div>
  );
}

export function Mayhem({ s, focus }: { s: StaticData; focus?: { id: number; n: number } | null }) {
  const [list, setList] = useState<MayhemList | null>(null);
  const [listError, setListError] = useState<string | null>(null);
  const [sel, setSel] = useState<string | null>(null);
  const [builds, setBuilds] = useState<Record<string, MayhemBuild>>({});
  const [buildError, setBuildError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [q, setQ] = useState("");
  const [pb, setPb] = useState<PlaybookState | null>(null);
  useEffect(() => {
    loadPlaybook().then(setPb).catch(() => {});
    const un = onPlaybookUpdated(setPb);
    return () => void un.then((f) => f());
  }, []);

  // 每分鐘重算一次「幾小時前更新、幾小時後更新」
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now() / 1000), 60_000);
    return () => clearInterval(t);
  }, []);

  const loadList = () => {
    setListError(null);
    api.mayhemList().then((l) => {
      setList(l);
      setSel((k) => k ?? l.champions[0]?.key ?? null);
    }).catch((e) => setListError(String(e)));
  };
  useEffect(() => loadList(), []);

  const loadBuild = (key: string) => {
    setBuildError(null);
    setLoading(true);
    api.mayhemBuild(key)
      .then((b) => setBuilds((m) => ({ ...m, [key]: b })))
      .catch((e) => setBuildError(String(e)))
      .finally(() => setLoading(false));
  };
  useEffect(() => {
    if (sel && !builds[sel]) loadBuild(sel);
  }, [sel]);

  // 背景更新完一份就換上新的（只換已經看過的英雄，其他的點開時直接讀存檔）
  useEffect(() => {
    const un = listen<string>("mayhem-updated", ({ payload }) => {
      if (payload === "list") return loadList();
      setBuilds((m) => {
        if (m[payload]) api.mayhemBuild(payload).then((b) => setBuilds((n) => ({ ...n, [payload]: b }))).catch(() => {});
        return m;
      });
    });
    return () => void un.then((f) => f());
  }, []);

  // 對局中選的英雄：清掉搜尋、選起來、捲到清單裡看得到的地方
  // （每次通知只套一次，背景更新清單時不會蓋掉使用者自己點的英雄）
  const applied = useRef(0);
  useEffect(() => {
    const c = focus && focus.n !== applied.current && list?.champions.find((x) => x.id === focus.id);
    if (!c) return;
    applied.current = focus.n;
    setQ("");
    setSel(c.key);
    requestAnimationFrame(() => document.querySelector(`[data-mh="${c.key}"]`)?.scrollIntoView({ block: "nearest" }));
  }, [focus, list]);

  const champs = useMemo(
    () => (list?.champions ?? []).filter((c) => !q || champName(s, c.id).includes(q) || c.key.includes(q.toLowerCase())),
    [list, q, s],
  );
  const champ = list?.champions.find((c) => c.key === sel);
  const build = sel ? builds[sel] : undefined;

  return (
    <div className="mayhem">
      <p className="sub mh-source">
        資料來源：
        <button className="link" onClick={() => openUrl(sel ? `${OPGG}/${sel}/build` : OPGG)}>OP.GG 大亂鬥大混亂</button>
        {list && `・${list.patch} 版`}
        {list?.fetchedAt && `・${freshness(list.fetchedAt, now)}`}
      </p>
      {listError && <p className="error">{listError}</p>}
      {!list && !listError && <p className="sub">讀取 OP.GG 中…</p>}
      {list && (
        <div className="mh-layout">
          <aside className="mh-list">
            <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="搜尋英雄" />
            <div className="mh-rows">
              {champs.map((c) => (
                <button key={c.key} data-mh={c.key} className={c.key === sel ? "mh-row on" : "mh-row"} onClick={() => setSel(c.key)}>
                  <span className="mh-rank">{c.rank}</span>
                  <Champ s={s} id={c.id} size={28} />
                  <span className="mh-name">{champName(s, c.id)}</span>
                  <span className={`mh-tier t${c.tier}`}>{c.tier}</span>
                </button>
              ))}
            </div>
          </aside>
          <div className="mh-main">
            {buildError && <p className="error">{buildError}</p>}
            {loading && !build && <p className="sub">讀取 {champ ? champName(s, champ.id) : ""} 的出裝中…</p>}
            {champ && build && <Detail s={s} champ={champ} build={build} pb={pb} />}
          </div>
        </div>
      )}
    </div>
  );
}
