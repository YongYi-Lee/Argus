import { Component, useEffect, useMemo, useState, type ReactNode } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { action, invoke, record } from "../lib/perf";
import {
  carriers,
  generality,
  itemIcon,
  itemName,
  needs,
  plans,
  roleLabel,
  slotKey,
  traitIcon,
  traitName,
  unitIcon,
  unitName,
  type Bag,
  type Plan,
  type TftComp,
  type TftData,
} from "../lib/tftItems";
import { augIcon, augmentsFor, RARITIES, RARITY_LABEL, tierList, TIERS, type AugData } from "../lib/tftAugments";

const OPGG = "https://op.gg/zh-tw/tft/meta-trends/comps";
const pct = (x: number | null | undefined, digits = 1) => (x == null ? "—" : `${(x * 100).toFixed(digits)}%`);
const TIER_CLASS: Record<string, string> = { S: "t1", A: "t2", B: "t3", C: "t4" };
const DIFFICULTY = ["", "容易", "普通", "困難"];
const AUG_TIER_CLASS: Record<string, string> = { S: "t1", A: "t2", B: "t3", C: "t4", D: "t5" };

interface Tier {
  item: string;
  delta: number | null;
  hold: number | null;
  count: number;
  avg: number | null;
}
interface Detail {
  positioning: { available: boolean; columns: number; rows: number; units: { unit: string; cell: number; concentration: number }[] };
  variants: { units: string[]; added: string[]; removed: string[]; share: number; count: number; avg: number; label: string | null; role: string }[];
  situational: { unit: string; share: number; count: number; avg: number }[];
  itemPriority: { unit: string; priority: number; dependency: number; core: Tier[]; important: Tier[]; optional: Tier[]; artifact: Tier[]; radiant: Tier[] }[];
  coreComponents: { item: string; copies: number }[];
  artifacts: { item: string; unit: string; hold: number; avg: number; count: number }[];
  emblems: {
    items: string[];
    share: number | null;
    count: number | null;
    delta: number | null;
    avg: number | null;
    wearers: { unit: string; avg: number | null; count: number | null }[];
  }[];
  timeline: { level: number; stage: string; rolls: number; units: { unit: string; rate: number }[] }[];
  finalBoard: { count: number; avg: number; level: number };
  completion: { level: number; reachRate: number; rollGold: number; levelGold: number };
  units: Record<string, { name: string; img: string; cost?: number }>;
  items: Record<string, { name: string; img: string }>;
}

function Icon({ src, title, size = 28, round, className }: { src: string; title: string; size?: number; round?: boolean; className?: string }) {
  const [bad, setBad] = useState(false);
  const style = { width: size, height: size, borderRadius: round ? "50%" : 4 };
  const cls = `tft-icon ${className ?? ""}`;
  return bad || !src ? (
    <span className={`${cls} text`} style={style} title={title}>
      {title.slice(0, 2)}
    </span>
  ) : (
    <img className={cls} src={src} title={title} alt={title} style={style} loading="lazy" onError={() => setBad(true)} />
  );
}

/** 詳細頁裡有、清單裡沒有的英雄、裝備（例如變化裡才出現的），用詳細頁帶回來的名稱表補上。 */
const withDetail = (d: TftData, det: Detail | null): TftData =>
  det ? { ...d, units: { ...det.units, ...d.units }, opItems: { ...det.items, ...d.opItems } } : d;

const ItemIcon = ({ d, id, size = 24 }: { d: TftData; id: string; size?: number }) => <Icon src={itemIcon(d, id)} title={itemName(d, id)} size={size} />;
const UnitIcon = ({ d, id, size = 40, className }: { d: TftData; id: string; size?: number; className?: string }) => (
  <Icon src={unitIcon(d, id)} title={unitName(d, id)} size={size} className={`cost${d.units[id]?.cost ?? 0} ${className ?? ""}`} />
);

function Stars({ n }: { n: number }) {
  return n > 1 ? <span className={`tft-stars s${n}`}>{"★".repeat(n)}</span> : <span className="tft-stars" />;
}

function CompHeader({ d, c }: { d: TftData; c: TftComp }) {
  return (
    <section className="mh-card tft-head">
      <div className="tft-head-top">
        <span className={`mh-tier ${TIER_CLASS[c.tier] ?? ""} tft-tier-big`}>{c.tier}</span>
        <div className="tft-head-name">
          <h2>{c.name}</h2>
          <span className="row">
            <span className="tft-chip">{c.reroll ? `${c.strategyLevel} 級重抽` : `快速升等 ${c.strategyLevel}`}</span>
            {DIFFICULTY[c.difficulty] && <span className="tft-chip">{DIFFICULTY[c.difficulty]}</span>}
            {c.badges.map((b, i) => (
              <span key={i} className="tft-chip warn" title={b.desc}>
                必備：{b.name}
              </span>
            ))}
            {c.small && <span className="tft-chip">樣本少</span>}
          </span>
        </div>
        <div className="tft-stats">
          <div>
            <span className="sub">平均排名</span>
            <b>{c.avg.toFixed(2)}</b>
          </div>
          <div>
            <span className="sub">選擇率</span>
            <b>{c.pick.toFixed(2)}</b>
          </div>
          <div>
            <span className="sub">勝率</span>
            <b>{pct(c.win, 2)}</b>
          </div>
          <div>
            <span className="sub">前四率</span>
            <b>{pct(c.top4, 2)}</b>
          </div>
          <div>
            <span className="sub">場</span>
            <b>{c.count.toLocaleString()}</b>
          </div>
        </div>
      </div>
      <div className="tft-traits">
        {c.traits.map((t) => (
          <span key={t.trait} className={`tft-trait st${t.style}`} title={traitName(d, t.trait)}>
            <Icon src={traitIcon(d, t.trait)} title={traitName(d, t.trait)} size={16} />
            {t.count}
          </span>
        ))}
      </div>
      <div className="tft-units">
        {c.units.map((u, i) => (
          <div key={i} className="tft-unit">
            <Stars n={u.star} />
            <UnitIcon d={d} id={u.unit} size={48} />
            <span className="tft-unit-items">
              {u.items.map((it, k) => (
                <ItemIcon key={k} d={d} id={it} size={16} />
              ))}
            </span>
            <span className="tft-unit-name">{unitName(d, u.unit)}</span>
          </div>
        ))}
      </div>
    </section>
  );
}

function Board({ d, p }: { d: TftData; p: Detail["positioning"] }) {
  if (!p.available || !p.units.length) return <p className="sub">尚無站位資料。</p>;
  const at = new Map(p.units.map((u) => [u.cell, u]));
  return (
    <div className="tft-board">
      {Array.from({ length: p.rows }, (_, r) => (
        <div key={r} className={r % 2 ? "tft-hex-row odd" : "tft-hex-row"}>
          {Array.from({ length: p.columns }, (_, col) => {
            const u = at.get(r * p.columns + col);
            return (
              <span key={col} className={u ? "tft-hex on" : "tft-hex"} title={u ? `${unitName(d, u.unit)}（${pct(u.concentration, 0)} 的人放這格）` : ""}>
                {u && <UnitIcon d={d} id={u.unit} size={44} className="hex" />}
                {u && <span className="tft-hex-name">{unitName(d, u.unit)}</span>}
              </span>
            );
          })}
        </div>
      ))}
      <p className="sub tft-legend">上面是前排</p>
    </div>
  );
}

function DetailView({ d, det }: { d: TftData; det: Detail }) {
  const base = det.variants.find((v) => v.role === "base") ?? det.variants[0];
  return (
    <>
      <div className="tft-two">
        <section className="mh-card">
          <div className="row between">
            <h3>最終陣容變化</h3>
            <span className="sub">
              平均排名 {det.finalBoard.avg?.toFixed(2)}・{det.finalBoard.count?.toLocaleString()} 場
            </span>
          </div>
          {det.variants.map((v, i) => (
            <div key={i} className="tft-variant">
              <div className="tft-variant-head">
                <b className={v.role === "base" ? "accent" : ""}>{v.role === "base" ? "基礎陣容" : `變體 ${i}`}</b>
                {v.label && <span className="tft-chip">{v.label}</span>}
                <span className="sub">
                  {pct(v.share)}・{v.count.toLocaleString()} 場・平均 <b className={v.avg < (base?.avg ?? 4) ? "good" : "bad"}>{v.avg.toFixed(2)}</b>
                </span>
              </div>
              <div className="tft-variant-units">
                {v.units.map((u) => (
                  <UnitIcon key={u} d={d} id={u} size={32} className={v.added.includes(u) ? "added" : ""} />
                ))}
                {v.removed.length > 0 && (
                  <span className="sub">
                    少了
                    {v.removed.map((u) => (
                      <UnitIcon key={u} d={d} id={u} size={22} className="removed" />
                    ))}
                  </span>
                )}
              </div>
            </div>
          ))}
          {det.situational.length > 0 && (
            <>
              <h4 className="tft-sub-h">視情況加入</h4>
              <div className="tft-situational">
                {det.situational.map((s) => (
                  <span key={s.unit} className="tft-sit" title={`${s.count.toLocaleString()} 場，平均 ${s.avg.toFixed(2)}`}>
                    <UnitIcon d={d} id={s.unit} size={30} />
                    {pct(s.share)}
                  </span>
                ))}
              </div>
            </>
          )}
        </section>

        <section className="mh-card">
          <h3>站位</h3>
          <Board d={d} p={det.positioning} />
        </section>
      </div>

      <div className="tft-two">
        <section className="mh-card">
          <h3>裝備優先度</h3>
          <h4>百分比是這隻英雄帶這件的比例；綠色數字是帶了平均名次進步多少</h4>
          {det.itemPriority.map((p) => (
            <div key={p.unit} className="tft-prio">
              <UnitIcon d={d} id={p.unit} size={32} />
              {(
                [
                  ["core", "核心"],
                  ["important", "重要"],
                  ["optional", "可選"],
                ] as const
              ).map(
                ([k, label]) =>
                  p[k].length > 0 && (
                    <span key={k} className={`tft-prio-group ${k}`}>
                      <span className="tft-prio-label">{label}</span>
                      {p[k].map((t) => (
                        <span key={t.item} className="tft-prio-item" title={itemName(d, t.item)}>
                          <ItemIcon d={d} id={t.item} size={26} />
                          <span className="sub">{pct(t.hold, 0)}</span>
                          {t.delta != null && <span className={t.delta > 0 ? "good" : "bad"}>{(t.delta > 0 ? "+" : "") + t.delta.toFixed(2)}</span>}
                        </span>
                      ))}
                    </span>
                  ),
              )}
            </div>
          ))}
        </section>

        <div className="mh-detail">
          <section className="mh-card">
            <h3>核心基礎裝備</h3>
            <div className="tft-core">
              {det.coreComponents.map((c) => (
                <span key={c.item} className="tft-core-item">
                  <ItemIcon d={d} id={c.item} size={32} />×{c.copies}
                </span>
              ))}
            </div>
          </section>
          {(det.artifacts.length > 0 || det.emblems.length > 0) && (
            <section className="mh-card">
              <h3>陣容神器、徽章</h3>
              {det.artifacts.map((a, i) => (
                <div key={i} className="tft-carry">
                  <UnitIcon d={d} id={a.unit} size={28} />
                  <ItemIcon d={d} id={a.item} size={28} />
                  <span className="sub">
                    {itemName(d, a.item)}・帶的比例 {pct(a.hold)}・平均 {a.avg?.toFixed(2)}
                  </span>
                </div>
              ))}
              {det.emblems.map((e, i) => (
                <div key={`e${i}`} className="tft-carry">
                  {e.items.map((it) => (
                    <ItemIcon key={it} d={d} id={it} size={28} />
                  ))}
                  <span className="sub">
                    {e.items.map((it) => itemName(d, it)).join("＋")}・{pct(e.share)}
                    {e.avg != null && `・平均 ${e.avg.toFixed(2)}`}
                    {e.delta != null && (
                      <b className={e.delta < 0 ? "good" : "bad"}>
                        （{(e.delta > 0 ? "+" : "") + e.delta.toFixed(2)}）
                      </b>
                    )}
                  </span>
                  {e.wearers.map((w) => (
                    <span key={w.unit} className="tft-sit" title={`${unitName(d, w.unit)} 戴：${w.count?.toLocaleString() ?? "—"} 場，平均 ${w.avg?.toFixed(2) ?? "—"}`}>
                      <UnitIcon d={d} id={w.unit} size={24} />
                      <span className="sub">{w.avg?.toFixed(2)}</span>
                    </span>
                  ))}
                </div>
              ))}
            </section>
          )}
          <section className="mh-card">
            <h3>營運</h3>
            <h4>
              {det.completion.level} 級達成率 {pct(det.completion.reachRate, 0)}・平均刷 {det.completion.rollGold} 金、升等 {det.completion.levelGold} 金
            </h4>
            {det.timeline.map((l) => (
              <div key={l.level} className="tft-step-row">
                <span className="tft-level">
                  <b>{l.level} 級</b>
                  <span className="sub">{l.stage}</span>
                </span>
                <span className="tft-step-units">
                  {l.units.slice(0, 9).map((u) => (
                    <span key={u.unit} className="tft-sit" title={`${unitName(d, u.unit)} ${pct(u.rate, 0)}`}>
                      <UnitIcon d={d} id={u.unit} size={26} />
                      <span className="sub">{pct(u.rate, 0)}</span>
                    </span>
                  ))}
                </span>
              </div>
            ))}
          </section>
        </div>
      </div>
    </>
  );
}

function PlanView({ d, plan, comp }: { d: TftData; plan: Plan; comp: TftComp | null }) {
  const gen = useMemo(() => generality(d), [d]);
  return (
    <div className="tft-plan">
      {plan.crafted.map((c, i) => (
        <div key={`c${i}`} className="tft-step">
          <span className="tft-badge now">現在合</span>
          <ItemIcon d={d} id={c.from[0]} size={22} />+<ItemIcon d={d} id={c.from[1]} size={22} />→<ItemIcon d={d} id={c.item} size={28} />
          <b>{itemName(d, c.item)}</b>
          <span className="sub">
            {c.target
              ? `給${unitName(d, c.target.unit)}（${roleLabel(c.target.role, c.target.rank)}）`
              : (gen[c.item] ?? 0) > 0
                ? `通用裝，${pct(gen[c.item])} 的對局有人帶${comp ? "（這套用不到，但比留著好）" : ""}`
                : "這套用不到，但比留著好"}
          </span>
        </div>
      ))}
      {plan.held.map((h, i) => (
        <div key={`h${i}`} className="tft-step">
          <span className="tft-badge hold">先留</span>
          <ItemIcon d={d} id={h.component} size={22} />
          <b>{itemName(d, h.component)}</b>
          <span className="sub">
            {h.target && h.missing
              ? `${unitName(d, h.target.unit)}的${itemName(d, h.target.item)}還差${itemName(d, h.missing)}`
              : "留著比較有彈性，等確定套路或湊到更好的合法"}
          </span>
        </div>
      ))}
    </div>
  );
}

function ItemHelper({ d, comp }: { d: TftData; comp: TftComp | null }) {
  const [bag, setBag] = useState<Bag>({});
  const [early, setEarly] = useState(false);
  // 已經做好的成裝（點套路裡的成裝切換），換套路就重來
  const [owned, setOwned] = useState<{ comp: string | null; keys: string[] }>({ comp: null, keys: [] });
  const done = useMemo(() => new Set(owned.comp === (comp?.id ?? null) ? owned.keys : []), [owned, comp]);
  const toggle = (unit: string, k: number) => {
    const key = slotKey(unit, k);
    action("tft_owned", { key, on: !done.has(key) });
    setOwned({ comp: comp?.id ?? null, keys: done.has(key) ? [...done].filter((x) => x !== key) : [...done, key] });
  };
  const result = useMemo(() => plans(d, bag, comp, early, 3, done), [d, bag, comp, early, done]);
  const need = useMemo(() => needs(d, bag, comp, done), [d, bag, comp, done]);
  const add = (id: string, n: number) => {
    action("tft_bag", { id, n });
    setBag((b) => ({ ...b, [id]: Math.max(0, (b[id] ?? 0) + n) }));
  };
  const count = Object.values(bag).reduce((s, n) => s + n, 0);
  const [best, ...others] = result;
  const list = comp ? carriers(comp) : [];

  return (
    <section className="mh-card tft-helper">
      <div className="row between">
        <h3>裝備助手{comp ? `：${comp.name}` : "（沒選套路，只推通用裝）"}</h3>
        <span className="row">
          <label className="switch">
            <input type="checkbox" checked={early} onChange={(e) => setEarly(e.target.checked)} />
            第 1、2 階段（先合裝省血）
          </label>
          <button disabled={!count && !done.size} onClick={() => (setBag({}), setOwned({ comp: null, keys: [] }))}>
            清空
          </button>
        </span>
      </div>
      <h4>手上有幾個散件就點幾下：左鍵加一個、右鍵減一個</h4>
      <div className="tft-bag">
        {d.components.map((c) => (
          <span key={c.id} className={bag[c.id] ? "tft-comp on" : "tft-comp"}>
            <button
              className="tft-comp-add"
              onClick={() => add(c.id, 1)}
              onContextMenu={(e) => (e.preventDefault(), add(c.id, -1))}
              title={`${c.name}：左鍵加一個、右鍵減一個`}
            >
              <ItemIcon d={d} id={c.id} size={36} />
              {bag[c.id] ? <b className="tft-count">{bag[c.id]}</b> : null}
            </button>
            <span className="tft-comp-name">{c.name}</span>
          </span>
        ))}
      </div>

      {count > 0 && best && (
        <>
          <h4 className="tft-sub-h">建議</h4>
          <PlanView d={d} plan={best} comp={comp} />
          {others.length > 0 && count > 1 && (
            <details className="tft-alt">
              <summary className="sub">其他合法</summary>
              {others.map((p, i) => (
                <div key={i} className="tft-alt-row">
                  {p.crafted.length ? p.crafted.map((c, k) => <ItemIcon key={k} d={d} id={c.item} size={24} />) : <span className="sub">全部先留</span>}
                  <span className="sub">
                    分數 {Math.round(p.score)}（最佳 {Math.round(best.score)}）
                  </span>
                </div>
              ))}
            </details>
          )}
        </>
      )}

      {comp && list.length > 0 && (
        <>
          <h4 className="tft-sub-h">這套要的裝備：綠框是手上有的散件，紅框是還缺的（散件先分給順位前面的）；已經做好的成裝點一下標成「已有」，再點一下取消</h4>
          {list.map((u, r) => (
            <div key={u.unit} className="tft-carry">
              <UnitIcon d={d} id={u.unit} size={32} />
              <span className="tft-carry-name">
                <b>{unitName(d, u.unit)}</b>
                <span className="sub">{roleLabel(u.role, r)}</span>
              </span>
              {u.items.map((it, k) => {
                const n = need.find((x) => x.target.unit === u.unit && x.target.slot === k);
                const has = done.has(slotKey(u.unit, k));
                return (
                  <button
                    key={k}
                    className={has ? "tft-need owned" : "tft-need"}
                    title={`${itemName(d, it)}：${has ? "已經有了，點一下取消" : "已經做好了就點一下"}`}
                    onClick={() => toggle(u.unit, k)}
                  >
                    <ItemIcon d={d} id={it} size={30} />
                    {has ? (
                      <span className="tft-parts tft-owned">已有</span>
                    ) : n ? (
                      <span className="tft-parts">
                        {n.parts.map((p, j) => (
                          <span key={j} className={p.have ? "have" : "miss"}>
                            <ItemIcon d={d} id={p.id} size={16} />
                          </span>
                        ))}
                      </span>
                    ) : (
                      <span className="sub tft-parts">不能合</span>
                    )}
                  </button>
                );
              })}
            </div>
          ))}
        </>
      )}
    </section>
  );
}

const METATFT = "https://www.metatft.com/augments";

/** 外部網站的資料格式隨時會變；某一塊畫不出來時只顯示錯誤，不要讓整個 App 黑屏。 */
class Guard extends Component<{ name: string; children: ReactNode }, { error: string | null }> {
  state = { error: null as string | null };
  static getDerivedStateFromError(e: unknown) {
    return { error: String(e) };
  }
  componentDidCatch(e: unknown) {
    record(`tft_render:${this.props.name}`, 0, false, { error: String(e).slice(0, 300) });
  }
  render() {
    return this.state.error ? (
      <p className="error">
        {this.props.name}顯示失敗（資料格式可能改了）：{this.state.error}
      </p>
    ) : (
      this.props.children
    );
  }
}

function Aug({ a, id, tier }: { a: AugData; id: string; tier?: string | null }) {
  const x = a.augments[id];
  const name = x?.name ?? id.replace(/^DA_/, "");
  const t = tier ?? x?.tier;
  return (
    <div className={`tft-aug ${(x?.rarity ?? "").toLowerCase()}`} title={x?.desc}>
      {t && <span className={`mh-tier ${AUG_TIER_CLASS[t] ?? ""}`}>{t}</span>}
      <Icon src={augIcon(id)} title={name} size={32} />
      <span className="tft-aug-text">
        <b>{name}</b>
        <span className="sub">{x?.desc}</span>
      </span>
    </div>
  );
}

/** 選了套路：MetaTFT 給對應那一群的推薦海克斯。 */
function CompAugments({ a, comp }: { a: AugData; comp: TftComp }) {
  const m = augmentsFor(a, comp.units.map((u) => u.unit));
  return (
    <section className="mh-card">
      <div className="row between">
        <h3>推薦海克斯</h3>
        {m && (
          <span className="sub" title="MetaTFT 的套路和 OP.GG 不是同一套分法，用英雄重疊度對過去">
            MetaTFT「{m.comp.title}」・英雄重疊 {pct(m.similarity, 0)}
          </span>
        )}
      </div>
      {m ? (
        <div className="tft-aug-grid">
          {m.comp.augments.map((x) => (
            <Aug key={x.id} a={a} id={x.id} tier={x.tier} />
          ))}
        </div>
      ) : (
        <p className="sub">MetaTFT 沒有這套的推薦，可以看下面的海克斯分級。</p>
      )}
    </section>
  );
}

/** 全部海克斯的分級（MetaTFT 人工整理）。 */
function AugmentTiers({ a }: { a: AugData }) {
  const [q, setQ] = useState("");
  const [rarity, setRarity] = useState<string | null>(null);
  const list = useMemo(() => tierList(a, q, rarity), [a, q, rarity]);
  const [open, setOpen] = useState(false);
  return (
    <section className="mh-card">
      <div className="row between">
        <h3>海克斯分級</h3>
        <span className="sub">
          <button className="link" onClick={() => openUrl(METATFT)}>
            MetaTFT
          </button>
          {a.author && `・${a.author} 整理`}・人工分級，不是勝率統計
        </span>
      </div>
      <div className="row tft-aug-filter">
        <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="搜尋名稱、效果" />
        <span className="seg">
          {[null, ...RARITIES].map((r) => (
            <button key={r ?? "all"} className={rarity === r ? "on" : ""} onClick={() => setRarity(r)}>
              {r ? RARITY_LABEL[r] : "全部"}
            </button>
          ))}
        </span>
      </div>
      {TIERS.map((t) => {
        const rows = list.filter((x) => x.tier === t);
        if (!rows.length || (!open && !q && (t === "C" || t === "D"))) return null;
        return (
          <div key={t} className="tft-aug-tier">
            <h4>
              {t} 級・{rows.length} 個
            </h4>
            <div className="tft-aug-grid">
              {rows.map((x) => (
                <Aug key={x.id} a={a} id={x.id} />
              ))}
            </div>
          </div>
        );
      })}
      {!open && !q && (
        <button className="link" onClick={() => setOpen(true)}>
          顯示 C、D 級
        </button>
      )}
      {list.length === 0 && <p className="sub">找不到符合的海克斯</p>}
    </section>
  );
}

/** 跟 tft.rs 的 GONE 一樣：套路詳細頁 404。 */
const GONE = "OP.GG 已經拿掉這套";
/** 只列這些等級的套路；C、D 級不列。 */
const SHOWN_TIERS = new Set(["S", "A", "B"]);

export function Tft() {
  const [base, setBase] = useState<TftData | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const load = (force: boolean) => {
    setLoading(true);
    return invoke<TftData>("tft_data", { force })
      .then((v) => (setBase({ ...v, comps: v.comps.filter((c) => SHOWN_TIERS.has(c.tier)) }), setError(null)))
      .catch((e) => setError(String(e)))
      .finally(() => setLoading(false));
  };
  // 先顯示存檔，再在背景重抓（約 1 秒）：OP.GG 會不定時拿掉套路，舊清單點下去會 404
  useEffect(() => void load(false).then(() => load(true)), []);

  // 海克斯是另一個來源（MetaTFT），失敗不影響套路和裝備
  const [aug, setAug] = useState<{ v: AugData | null; error?: string }>({ v: null });
  const loadAug = (force: boolean) =>
    invoke<AugData>("tft_augments", { force })
      .then((v) => setAug({ v }))
      .catch((e) => setAug((old) => ({ v: old.v, error: String(e) })));
  useEffect(() => void loadAug(false), []);

  const [compId, setCompId] = useState<string | null>(null);
  const [q, setQ] = useState("");
  const [det, setDet] = useState<{ id: string; v: Detail | null; error?: string } | null>(null);
  const [gone, setGone] = useState<string | null>(null);

  const comp = base?.comps.find((c) => c.id === compId) ?? null;
  useEffect(() => {
    if (!compId) return;
    let live = true;
    setGone(null);
    setDet({ id: compId, v: null });
    invoke<Detail>("tft_detail", { id: compId })
      .then((v) => live && setDet({ id: compId, v }))
      .catch((e) => {
        if (!live) return;
        // OP.GG 更新了清單，這套的代號已經失效：重抓清單，請使用者重選
        if (String(e).includes(GONE)) {
          setGone(comp?.name ?? "這套");
          setCompId(null);
          load(true);
        } else setDet({ id: compId, v: null, error: String(e) });
      });
    return () => {
      live = false;
    };
  }, [compId]);

  const detail = det?.id === compId ? det : null;
  const d = useMemo(() => (base ? withDetail(base, detail?.v ?? null) : null), [base, detail]);

  if (error && !base) return <p className="error">戰棋資料載入失敗：{error}</p>;
  if (!d) return <p className="sub">載入戰棋資料中…</p>;

  const shown = d.comps.filter((c) => !q || c.name.includes(q) || c.units.some((u) => unitName(d, u.unit).includes(q)));
  const updated = new Date(d.updatedAt);

  return (
    <div>
      <p className="sub mh-source">
        <button className="link" onClick={() => openUrl(OPGG)}>
          OP.GG
        </button>{" "}
        全球所有段位・{d.patch} 版・{d.gameCount?.toLocaleString()} 場・
        {isNaN(updated.getTime()) ? "" : `${updated.toLocaleString("zh-TW", { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit" })} 更新`}{" "}
        <button className="link" disabled={loading} onClick={() => (load(true), loadAug(true))}>
          {loading ? "更新中…" : "重新抓"}
        </button>
        {error && <span className="error">　更新失敗：{error}</span>}
      </p>

      <div className="mh-layout">
        <aside className="mh-list">
          <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="搜尋套路、英雄" />
          <div className="mh-rows">
            <button className={!comp ? "mh-row tft-row on" : "mh-row tft-row"} onClick={() => setCompId(null)}>
              <span />
              <span />
              <span className="mh-name">不選套路（只看裝備助手）</span>
            </button>
            {shown.map((c) => {
              const carry = carriers(c)[0]?.unit ?? c.units[0]?.unit;
              return (
                <button
                  key={c.id}
                  className={c.id === compId ? "mh-row tft-row on" : "mh-row tft-row"}
                  onClick={() => (action("tft_comp", { id: c.id }), setCompId(c.id))}
                  title={c.units.map((u) => unitName(d, u.unit)).join("、")}
                >
                  <span className={`mh-tier ${TIER_CLASS[c.tier] ?? ""}`}>{c.tier}</span>
                  {carry ? <UnitIcon d={d} id={carry} size={28} /> : <span />}
                  <span className="mh-name">{c.name}</span>
                  <span className="mh-rank">
                    {c.avg.toFixed(2)}
                    <br />
                    {pct(c.top4, 0)}
                  </span>
                </button>
              );
            })}
          </div>
          <p className="sub tft-legend">右邊：平均排名、前四率</p>
        </aside>

        <div className="mh-detail">
          {gone && !comp && <p className="error">OP.GG 更新了套路清單，「{gone}」已經不在上面了。清單已重新抓，請重選。</p>}
          {comp && (
            <Guard key={`h${comp.id}`} name="套路">
              <CompHeader d={d} c={comp} />
            </Guard>
          )}
          {comp && detail?.error && <p className="error">套路詳細載入失敗：{detail.error}</p>}
          {comp && detail && !detail.v && !detail.error && <p className="sub">載入套路詳細中…</p>}
          {comp && aug.v && (
            <Guard key={`a${comp.id}`} name="推薦海克斯">
              <CompAugments a={aug.v} comp={comp} />
            </Guard>
          )}
          {comp && detail?.v && (
            <Guard key={`d${comp.id}`} name="套路詳細">
              <DetailView d={d} det={detail.v} />
            </Guard>
          )}
          <Guard name="裝備助手">
            <ItemHelper d={d} comp={comp} />
          </Guard>
          {aug.error && <p className="error">海克斯資料載入失敗：{aug.error}</p>}
          {!comp && aug.v && (
            <Guard name="海克斯分級">
              <AugmentTiers a={aug.v} />
            </Guard>
          )}
        </div>
      </div>
    </div>
  );
}
