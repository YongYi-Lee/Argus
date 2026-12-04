// 遊戲中覆蓋層：技能推薦（技能列上方）和出裝分析（右側）。平常整個視窗滑鼠穿透，只負責顯示；
// 滑鼠移到面板上時才接收滑鼠（後端判斷），面板隨時可以拖，位置存在 localStorage。
// 資料來源是 OP.GG 大亂鬥：混亂，所以只在 KIWI 系列模式顯示。
import { useEffect, useMemo, useRef, useState } from "react";
import { invoke, record } from "../lib/perf";
import { listen } from "@tauri-apps/api/event";
import { api, type MayhemBuild, type MayhemList } from "../api";
import { advise, type Tip } from "../lib/buildAdvice";
import { parseLive, type RawLive } from "../lib/live";
import { nextSkill } from "../lib/skill";
import { AUGMENT_RARITY, augmentIcon, augmentName, itemName, loadStatic, type StaticData } from "../lib/static";
import { clickKind, matchCards, mergeCards, misses, pick, ranks, spacing, type Card, type OcrLine } from "../lib/augmentMatch";
import { Img, Item } from "./Icons";
import { CARD_LABEL, cardTag, loadPlaybook, onPlaybookUpdated, type PbChamp, type PlaybookState } from "../lib/playbook";

type OverlaySettings = { overlayAugment: boolean; overlaySkill: boolean; overlayBuild: boolean; overlayRank: boolean };

const GRADE = ["S", "A", "B", "C", "D"];
const HOLD_MS = 1500;
const REROLL_CHECK_MS = 1500;

/**
 * 海克斯選卡：每張卡上方一條資訊列（圖示、名稱、推薦標籤、等級字母），跟 OP.GG 一樣。
 * 位置從 OCR 讀到的卡名推算：卡片間距當卡寬，資訊列放在卡名上方約一張卡高的地方。
 * 整條滑鼠穿透，不會擋到點卡。
 */
function AugmentBars({ s, cards, skip, noBest, build, pc }: {
  s: StaticData;
  cards: Card[];
  /** 剛被骰掉、新卡還沒讀到的卡：不畫。 */
  skip: Set<number>;
  /** 有卡位在等新卡時不標推薦，免得只在剩下的卡裡選。 */
  noBest: boolean;
  build: MayhemBuild | null;
  /** 這隻英雄的套路（mayhem-playbook），沒有就不標 */
  pc?: PbChamp;
}) {
  const rated = build?.augments ?? [];
  const best = noBest ? null : pick(cards, rated);
  const rank = ranks(rated);
  const d = spacing(cards, window.innerWidth / window.innerHeight); // 卡片間距（佔畫面寬），用全部卡位算才不會因為少一張變寬
  return (
    <>
      {cards.filter((c) => !skip.has(c.id)).map((c) => {
        const a = rated.find((r) => r.id === c.id);
        const grade = a ? (GRADE[a.tier] ?? "—") : "—";
        const style: React.CSSProperties = {
          left: `${c.cx * 100}vw`,
          // 資訊列下緣在卡名上方約一張卡高；放不下就貼著畫面頂端（2.8em ≈ 資訊列高度）
          top: `max(0.5vh, calc(${c.top * 100}vh - ${d * 0.72 * 100}vw - 2.8em))`,
          width: `${d * 0.92 * 100}vw`,
        };
        return (
          <div key={c.id} className={c.id === best ? "ov-aug best" : "ov-aug"} style={style}>
            <span className="ov-aug-icon" style={{ borderColor: AUGMENT_RARITY[s.augments[c.id]?.rarity ?? ""] ?? "transparent" }}>
              <Img src={augmentIcon(s, c.id)} size={28} />
            </span>
            <b>{augmentName(s, c.id)}</b>
            {c.id === best && <i>推薦</i>}
            <PbTag pc={pc} id={c.id} />
            {rank.has(c.id) && <small>{rank.get(c.id)}/{rated.length}</small>}
            <em className={`g${a?.tier ?? 5}`}>{grade}</em>
          </div>
        );
      })}
    </>
  );
}

/** 資訊列上的套路標籤：核心（第幾套）、可接、萬用、別拿。 */
function PbTag({ pc, id }: { pc?: PbChamp; id: number }) {
  const t = cardTag(pc, id);
  if (!pc || !t.kind) return null;
  const theme = t.theme != null ? pc.themes[t.theme] : null;
  const text = t.kind === "core" || t.kind === "follow" ? `${CARD_LABEL[t.kind]}・${theme?.name ?? ""}` : CARD_LABEL[t.kind];
  return <u className={`ov-pb ${t.kind}`}>{text}</u>;
}

const PB_OPEN_KEY = "overlay-playbook-open";

/** 這隻英雄的套路：開局卡、核心卡、出裝。正在選的卡屬於哪一套，那套就亮起來。 */
function PlaybookPanel({ s, pc, offered }: { s: StaticData; pc: PbChamp; offered: number[] }) {
  const [open, setOpen] = useState(() => localStorage.getItem(PB_OPEN_KEY) !== "0");
  const toggle = () =>
    setOpen((o) => {
      localStorage.setItem(PB_OPEN_KEY, o ? "0" : "1");
      return !o;
    });
  const hot = new Set(offered.map((id) => cardTag(pc, id)).filter((t) => t.kind === "core" || t.kind === "follow").map((t) => t.theme));
  return (
    <>
      <button className="ov-pb-title" onClick={toggle} title={open ? "收合" : "展開"}>
        {open ? "▾" : "▸"} 套路
      </button>
      {open && pc.themes.map((t, i) => (
        <div key={i} className={hot.has(i) ? "ov-pb-theme now" : "ov-pb-theme"}>
          <b>{t.name}</b>
          <div className="ov-pb-augs">
            {[t.opener, ...t.core.filter((id) => id !== t.opener)].map((id) => (
              <Img key={id} src={augmentIcon(s, Number(id))} size={20} />
            ))}
          </div>
          {t.build && (
            <div className="ov-pb-items">
              {t.build.order.map((id) => <Item key={id} s={s} id={id} size={22} />)}
            </div>
          )}
        </div>
      ))}
      {open && !pc.themes.length && <p className="ov-pb-none">沒有明顯的套路，拿萬用好卡</p>}
    </>
  );
}

function TipRow({ s, tip, big }: { s: StaticData; tip: Tip; big?: boolean }) {
  return (
    <div className={big ? "ov-tip big" : "ov-tip"}>
      <Item s={s} id={tip.id} size={big ? 36 : 28} />
      <div>
        <b>{itemName(s, tip.id)}</b>
        <span>{tip.why}</span>
      </div>
    </div>
  );
}

const RARITIES = [
  { key: "", label: "全部" },
  { key: "kSilver", label: "銀" },
  { key: "kGold", label: "金" },
  { key: "kPrismatic", label: "稜鏡" },
];
const RANK_OPEN_KEY = "overlay-rank-open";

/** 這隻英雄全部海克斯的排名（跟主頁大亂鬥的強化符文表一樣），可收合、可依稀有度篩選；正在選的卡加框。 */
function RankList({ s, build, offered }: { s: StaticData; build: MayhemBuild; offered: Set<number> }) {
  const [open, setOpen] = useState(() => localStorage.getItem(RANK_OPEN_KEY) !== "0");
  const [rarity, setRarity] = useState("");
  const toggle = () =>
    setOpen((o) => {
      localStorage.setItem(RANK_OPEN_KEY, o ? "0" : "1");
      return !o;
    });
  const rank = ranks(build.augments);
  const rows = [...build.augments]
    .filter((a) => !rarity || s.augments[a.id]?.rarity === rarity)
    .sort((a, b) => (rank.get(a.id) ?? 0) - (rank.get(b.id) ?? 0));
  return (
    <>
      <div className="ov-rank-head">
        <button className="ov-rank-title" onClick={toggle} title={open ? "收合" : "展開"}>
          {open ? "▾" : "▸"} 海克斯排名
        </button>
        {open &&
          RARITIES.map((r) => (
            <button key={r.key} className={rarity === r.key ? "on" : ""} onClick={() => setRarity(r.key)}>
              {r.label}
            </button>
          ))}
      </div>
      {open && (
        <div className="ov-rank-list">
          {rows.map((a) => (
            <div key={a.id} className={offered.has(a.id) ? "ov-rank-row now" : "ov-rank-row"}>
              <small>{rank.get(a.id)}</small>
              <Img src={augmentIcon(s, a.id)} size={18} />
              <b style={{ color: AUGMENT_RARITY[s.augments[a.id]?.rarity ?? ""] }}>{augmentName(s, a.id)}</b>
              <em className={`g${a.tier}`}>{GRADE[a.tier] ?? "—"}</em>
            </div>
          ))}
          {!rows.length && <p>沒有資料</p>}
        </div>
      )}
    </>
  );
}

type Pos = { x: number; y: number }; // 面板左上角，佔視窗寬高的比例（遊戲視窗大小變了位置也對）
const POS_KEY = "overlay-pos";
const loadPos = (): Record<string, Pos> => {
  try {
    return JSON.parse(localStorage.getItem(POS_KEY) ?? "{}");
  } catch {
    return {};
  }
};

/** 隨時可以直接拖的面板；沒拖過的用 CSS 預設位置，雙擊回到預設位置。 */
function Panel({ id, className, pos, onMove, children }: {
  id: string;
  className: string;
  pos?: Pos;
  onMove: (id: string, p: Pos | null) => void;
  children: React.ReactNode;
}) {
  const down = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    // 按鈕要能點：拖曳會搶走 pointer capture，click 就到不了按鈕
    if ((e.target as HTMLElement).closest("button")) return;
    const el = e.currentTarget;
    const r = el.getBoundingClientRect();
    const dx = e.clientX - r.left;
    const dy = e.clientY - r.top;
    el.setPointerCapture(e.pointerId);
    el.classList.add("dragging");
    const move = (ev: PointerEvent) => {
      const W = window.innerWidth;
      const H = window.innerHeight;
      const x = Math.min(Math.max(ev.clientX - dx, 0), W - r.width);
      const y = Math.min(Math.max(ev.clientY - dy, 0), H - r.height);
      onMove(id, { x: x / W, y: y / H });
    };
    const up = () => {
      el.classList.remove("dragging");
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  };
  const style: React.CSSProperties | undefined = pos
    ? { left: `${pos.x * 100}%`, top: `${pos.y * 100}%`, right: "auto", bottom: "auto", transform: "none" }
    : undefined;
  return (
    <div className={`${className} ov-panel`} style={style} onPointerDown={down} onDoubleClick={() => onMove(id, null)} title="拖曳移動・雙擊還原位置">
      {children}
    </div>
  );
}

/** 把面板位置回報給後端：滑鼠在面板上時覆蓋層才接收滑鼠，其他地方穿透到遊戲。 */
function useReportRegions() {
  const last = useRef("");
  const report = () => {
    const rects = [...document.querySelectorAll(".ov-panel")].map((el) => {
      const r = el.getBoundingClientRect();
      return [r.left, r.top, r.width, r.height].map(Math.round);
    });
    const j = JSON.stringify(rects);
    if (j === last.current) return;
    last.current = j;
    invoke("overlay_regions", { rects }).catch(() => {});
  };
  useEffect(report); // 每次畫面更新（拖曳、內容變了）
  useEffect(() => {
    const id = setInterval(report, 500); // 視窗大小變了之類的保險
    return () => clearInterval(id);
  }, []);
}

export function Overlay() {
  const [pos, setPos] = useState<Record<string, Pos>>(loadPos);
  const move = (id: string, p: Pos | null) =>
    setPos((m) => {
      const n = { ...m };
      if (p) n[id] = p;
      else delete n[id];
      localStorage.setItem(POS_KEY, JSON.stringify(n));
      return n;
    });
  useReportRegions();

  const [s, setS] = useState<StaticData | null>(null);
  const [list, setList] = useState<MayhemList | null>(null);
  const [raw, setRaw] = useState<RawLive | null>(null);
  const [build, setBuild] = useState<{ key: string; b: MayhemBuild } | null>(null);
  const [ocr, setOcr] = useState<OcrLine[]>([]);
  const [cards, setCards] = useState<Card[]>([]);
  const cardsRef = useRef(cards);
  const clickedAt = useRef(0); // 最後一次點卡的時間（毫秒，後端時鐘）
  /** 選好卡了：這幾張之後再讀到（淡出中）也不顯示，直到出現別的卡或整排消失。 */
  const picked = useRef<Set<number> | null>(null);
  /** 這輪被骰掉的卡：動畫中還讀得到也不加回來。 */
  const gone = useRef(new Set<number>());
  /** 剛重骰、新卡還沒讀到的卡位（x）；這段時間不顯示推薦，免得只在兩張裡選。 */
  const [pending, setPending] = useState<number | null>(null);
  const [hidden, setHidden] = useState(false);
  const latest = useRef<Card[]>([]); // 最近一次 OCR 比對到的卡（沒過濾被骰掉的）
  cardsRef.current = cards;
  const sRef = useRef(s); // 事件 listener 只在掛載時建一次，用 ref 拿最新的靜態資料
  sRef.current = s;
  /** 各部分的開關（主頁設定），改了後端會送 overlay-settings 過來。 */
  const [show, setShow] = useState<OverlaySettings>({ overlayAugment: true, overlaySkill: true, overlayBuild: true, overlayRank: true });
  const [pb, setPb] = useState<PlaybookState | null>(null);

  useEffect(() => {
    loadStatic().then(setS).catch(() => {});
    loadPlaybook().then(setPb).catch(() => {});
    api.mayhemList().then(setList).catch(() => {});
    invoke<OverlaySettings>("get_settings").then(setShow).catch(() => {});
    const offs = [
      onPlaybookUpdated(setPb),
      listen<OverlaySettings>("overlay-settings", (e) => setShow(e.payload)),
      listen<RawLive | null>("live-game", (e) => setRaw(e.payload)),
      // 點卡之前截的圖（點的當下還在辨識中、晚一點才送到）不用，不然收掉的資訊列會被叫回來
      listen<{ at: number; lines: OcrLine[] }>("augment-ocr", (e) => {
        if (e.payload.at < clickedAt.current) return;
        // 截圖會截到覆蓋層自己的面板（海克斯排名的名稱會被當成卡），中心落在面板裡的文字丟掉
        const W = window.innerWidth;
        const H = window.innerHeight;
        const panels = [...document.querySelectorAll(".ov-panel")].map((el) => el.getBoundingClientRect());
        const inPanel = (l: OcrLine) => {
          const x = (l.x + l.w / 2) * W;
          const y = (l.y + l.h / 2) * H;
          return panels.some((r) => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom);
        };
        setOcr(e.payload.lines.filter((l) => !inPanel(l)));
      }),
      // 左鍵點卡：點卡面 = 選好了，全部馬上收掉；點下面的重骰 = 只收那一張，等新卡讀到再顯示。點空白處不理會。
      listen<[number, number, number]>("overlay-click", (e) => {
        const [x, y, at] = e.payload;
        const now = cardsRef.current;
        if (!now.length) return;
        const hit = clickKind(now, x, y, window.innerWidth / window.innerHeight);
        record("augment_click", 0, true, { x: +x.toFixed(3), y: +y.toFixed(3), kind: hit?.kind ?? null });
        if (!hit) return;
        clickedAt.current = at;
        if (hit.kind === "pick") {
          picked.current = new Set(now.map((c) => c.id));
          setHidden(true);
          // 後端停止截圖，等下一次。金屬卡（重金屬地圖的技能強化，圖示都是 Pentakill）讓後端知道 18 級還有一次
          const metal = now.some((c) => sRef.current?.augments[c.id]?.icon.includes("/Pentakill_") ?? false);
          invoke("ocr_picked", { metal }).catch(() => {});
        } else {
          // 卡位記憶留著（間距、點擊範圍才算得對），只是不畫；同位置讀到新卡時 mergeCards 會換掉
          const old = hit.card;
          gone.current.add(old.id);
          setPending(old.cx);
          invoke("ocr_burst").catch(() => {}); // 後端密集截圖，新卡一出來就讀到
          // 沒骰到（沒點到按鈕、遊戲沒反應）：REROLL_CHECK_MS 後同位置還是舊卡，就顯示回來
          setTimeout(() => {
            if (!gone.current.has(old.id)) return;
            if (!latest.current.some((c) => c.id === old.id)) return;
            gone.current.delete(old.id);
            setPending((x) => (x === old.cx ? null : x));
          }, REROLL_CHECK_MS);
        }
      }),
    ];
    return () => offs.forEach((p) => void p.then((f) => f()));
  }, []);

  const game = useMemo(() => (raw && s ? parseLive(raw, s) : null), [raw, s]);
  const key = list?.champions.find((c) => c.id === game?.me.champ)?.key;
  const pc = game ? pb?.data?.champs[String(game.me.champ)] : undefined;

  useEffect(() => {
    if (!key || build?.key === key) return;
    api.mayhemBuild(key).then((b) => setBuild({ key, b })).catch(() => {});
  }, [key]);

  const b = build && build.key === key ? build.b : null;
  const matched = useMemo(() => {
    if (!s || !ocr.length) return [];
    // 比對的名單：這隻英雄 OP.GG 有資料的海克斯；還沒載到就用全部
    const ids = b?.augments.length ? b.augments.map((a) => a.id) : Object.keys(s.augments).map(Number);
    return matchCards(ocr, ids.map((id) => ({ id, name: s.augments[id]?.name ?? "" })));
  }, [ocr, s, b]);
  // OCR 常常有幾幀讀不到（滑鼠移上去的卡有金框、動畫）：每個卡位分開記，讀不到的位置保留舊的，
  // 同位置讀到別張（重骰）馬上換；整排都讀不到超過 HOLD_MS 才收掉
  const sig = matched.map((c) => c.id).join();
  latest.current = matched;
  // 同一排有像卡名卻沒對上的字（讀錯字）：後端存一張截圖，之後補對照表。同樣的字後端只存一次
  useEffect(() => {
    const m = misses(ocr, matched);
    if (m.length) invoke("ocr_miss", { texts: m }).catch(() => {});
  }, [ocr]);
  // 比對結果變了就記（對上哪幾張、候選名單用哪個），查「OCR 有讀到、卻沒對上」
  useEffect(() => {
    if (!s || !ocr.length) return;
    record("augment_match", 0, true, {
      cards: matched.map((c) => s.augments[c.id]?.name ?? c.id),
      champ: key ?? null,
      cands: b?.augments.length ?? 0, // 0 = 這隻英雄的 OP.GG 資料還沒載到，用全部海克斯比對
    });
  }, [sig]);
  // 資訊列出現時記覆蓋層的實際大小（實體像素），查「資訊列重疊、切一次視窗模式就好」：大小跟遊戲畫面不合就是覆蓋層沒跟著縮放
  const shown = cards.length > 0;
  useEffect(() => {
    if (!shown) return;
    const r = window.devicePixelRatio;
    record("augment_bar", 0, true, { w: Math.round(window.innerWidth * r), h: Math.round(window.innerHeight * r), dpr: r, n: cards.length });
  }, [shown]);
  // 選卡至少三張：對上的卡少於三張、或中間空了卡位，而且 3 秒都一樣（不是重骰動畫）：中間那張整個沒讀到，存截圖
  useEffect(() => {
    if (!s || matched.length < 2) return;
    const d = spacing(matched, window.innerWidth / window.innerHeight);
    const slots = Math.round((matched[matched.length - 1].cx - matched[0].cx) / d) + 1;
    if (matched.length >= Math.max(3, slots)) return;
    const names = matched.map((c) => s.augments[c.id]?.name ?? c.id).join("-");
    const t = setTimeout(() => invoke("ocr_miss", { texts: [`少卡-${names}`] }).catch(() => {}), 3000);
    return () => clearTimeout(t);
  }, [sig]);
  useEffect(() => {
    const m = matched.filter((c) => !gone.current.has(c.id));
    if (m.length) {
      const p = picked.current;
      if (p) {
        if (m.every((c) => p.has(c.id))) return; // 選好後還讀到同樣的卡：淡出中，不顯示
        picked.current = null; // 出現別的卡：新的一輪
        gone.current.clear();
        setHidden(false);
        setCards(m);
        return;
      }
      setCards((prev) => mergeCards(prev, m));
      setPending((x) => (x !== null && m.some((c) => Math.abs(c.cx - x) < 0.05) ? null : x));
      return;
    }
    if (matched.length) return; // 只讀到被骰掉的卡（動畫中）：不動
    const t = setTimeout(() => {
      setCards([]);
      setHidden(false);
      setPending(null);
      picked.current = null;
      gone.current.clear();
    }, HOLD_MS);
    return () => clearTimeout(t);
  }, [sig]);

  if (!s || !game || !game.gameMode.startsWith("KIWI")) return null;
  const hint = b ? nextSkill(b.skillOrder, b.skillPriority, game.levels, game.me.level) : null;
  const adv = advise(s, game.me, game.enemies, b);
  const phys = Math.round(adv.physical * 100);
  const offered = hidden ? [] : cards.filter((c) => !gone.current.has(c.id)).map((c) => c.id);

  return (
    <>
      {show.overlayAugment && cards.length > 0 && !hidden && <AugmentBars s={s} cards={cards} skip={gone.current} noBest={pending !== null} build={b} pc={pc} />}
      {show.overlaySkill && hint?.skill && (
        <Panel id="skill" pos={pos.skill} onMove={move} className={hint.pending > 0 ? "ov-skill now" : "ov-skill"}>
          <span>{hint.pending > 0 ? "點" : "下一級點"}</span>
          <b className={`k${hint.skill}`}>{hint.skill}</b>
          {b && b.skillPriority.length > 0 && <small>主升 {b.skillPriority.join(" › ")}</small>}
        </Panel>
      )}
      {show.overlayBuild && <Panel id="build" pos={pos.build} onMove={move} className="ov-build">
        <div className="ov-dmg">
          <span>敵方傷害</span>
          <div className="ov-bar">
            <i className="ad" style={{ width: `${phys}%` }} />
            <i className="ap" style={{ width: `${100 - phys}%` }} />
          </div>
          <small>物理 {phys}%・魔法 {100 - phys}%</small>
        </div>
        {adv.next && (
          <>
            <h4>下一件</h4>
            <TipRow s={s} tip={adv.next} big />
          </>
        )}
        {adv.tips.length > 0 && (
          <>
            <h4>這場建議</h4>
            {adv.tips.map((t) => <TipRow key={t.id} s={s} tip={t} />)}
          </>
        )}
      </Panel>}
      {show.overlayRank && b && b.augments.length > 0 && (
        <Panel id="rank" pos={pos.rank} onMove={move} className="ov-rank">
          <RankList s={s} build={b} offered={new Set(offered)} />
        </Panel>
      )}
      {show.overlayRank && pc && (
        <Panel id="playbook" pos={pos.playbook} onMove={move} className="ov-playbook">
          <PlaybookPanel s={s} pc={pc} offered={offered} />
        </Panel>
      )}
    </>
  );
}
