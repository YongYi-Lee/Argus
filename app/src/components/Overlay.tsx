// 遊戲中覆蓋層：技能推薦（技能列上方）和出裝分析（右側）。平常整個視窗滑鼠穿透，只負責顯示；
// 滑鼠移到面板上時才接收滑鼠（後端判斷），面板隨時可以拖，位置存在 localStorage。
// 資料來源是 OP.GG 大亂鬥：混亂，所以只在 KIWI 系列模式顯示。
import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "../lib/perf";
import { listen } from "@tauri-apps/api/event";
import { api, type MayhemBuild, type MayhemList } from "../api";
import { advise, type Tip } from "../lib/buildAdvice";
import { parseLive, type RawLive } from "../lib/live";
import { nextSkill } from "../lib/skill";
import { AUGMENT_RARITY, augmentIcon, augmentName, itemName, loadStatic, type StaticData } from "../lib/static";
import { matchCards, pick, type Card, type OcrLine } from "../lib/augmentMatch";
import { Img, Item } from "./Icons";

const GRADE = ["S", "A", "B", "C", "D"];

/**
 * 海克斯選卡：每張卡上方一條資訊列（圖示、名稱、推薦標籤、等級字母），跟 OP.GG 一樣。
 * 位置從 OCR 讀到的卡名推算：卡片間距當卡寬，資訊列放在卡名上方約一張卡高的地方。
 * 整條滑鼠穿透，不會擋到點卡。
 */
function AugmentBars({ s, cards, build }: { s: StaticData; cards: Card[]; build: MayhemBuild | null }) {
  const rated = build?.augments ?? [];
  const best = pick(cards, rated);
  const gaps = cards.slice(1).map((c, i) => c.cx - cards[i].cx).sort((a, b) => a - b);
  const d = gaps[Math.floor(gaps.length / 2)] ?? 0.12; // 卡片間距（佔畫面寬）
  return (
    <>
      {cards.map((c) => {
        const a = rated.find((r) => r.id === c.id);
        const grade = a ? (GRADE[a.tier] ?? "—") : "—";
        const style: React.CSSProperties = {
          left: `${c.cx * 100}vw`,
          top: `max(0.5vh, calc(${c.top * 100}vh - ${d * 0.72 * 100}vw))`,
          width: `${d * 0.92 * 100}vw`,
        };
        return (
          <div key={c.id} className={c.id === best ? "ov-aug best" : "ov-aug"} style={style}>
            <span className="ov-aug-icon" style={{ borderColor: AUGMENT_RARITY[s.augments[c.id]?.rarity ?? ""] ?? "transparent" }}>
              <Img src={augmentIcon(s, c.id)} size={28} />
            </span>
            <b>{augmentName(s, c.id)}</b>
            {c.id === best && <i>推薦</i>}
            <em className={`g${a?.tier ?? 5}`}>{grade}</em>
          </div>
        );
      })}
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

  useEffect(() => {
    loadStatic().then(setS).catch(() => {});
    api.mayhemList().then(setList).catch(() => {});
    const offs = [
      listen<RawLive | null>("live-game", (e) => setRaw(e.payload)),
      listen<OcrLine[]>("augment-ocr", (e) => setOcr(e.payload)),
    ];
    return () => offs.forEach((p) => void p.then((f) => f()));
  }, []);

  const game = useMemo(() => (raw && s ? parseLive(raw, s) : null), [raw, s]);
  const key = list?.champions.find((c) => c.id === game?.me.champ)?.key;

  useEffect(() => {
    if (!key || build?.key === key) return;
    api.mayhemBuild(key).then((b) => setBuild({ key, b })).catch(() => {});
  }, [key]);

  if (!s || !game || !game.gameMode.startsWith("KIWI")) return null;
  const b = build && build.key === key ? build.b : null;
  const hint = b ? nextSkill(b.skillOrder, b.skillPriority, game.levels, game.me.level) : null;
  const adv = advise(s, game.me, game.enemies, b);
  const phys = Math.round(adv.physical * 100);
  // 比對的名單：這隻英雄 OP.GG 有資料的海克斯；還沒載到就用全部
  const ids = b?.augments.length ? b.augments.map((a) => a.id) : Object.keys(s.augments).map(Number);
  const cards = ocr.length ? matchCards(ocr, ids.map((id) => ({ id, name: s.augments[id]?.name ?? "" }))) : [];

  return (
    <>
      {cards.length > 0 && <AugmentBars s={s} cards={cards} build={b} />}
      {hint?.skill && (
        <Panel id="skill" pos={pos.skill} onMove={move} className={hint.pending > 0 ? "ov-skill now" : "ov-skill"}>
          <span>{hint.pending > 0 ? "點" : "下一級點"}</span>
          <b className={`k${hint.skill}`}>{hint.skill}</b>
          {b && b.skillPriority.length > 0 && <small>主升 {b.skillPriority.join(" › ")}</small>}
        </Panel>
      )}
      <Panel id="build" pos={pos.build} onMove={move} className="ov-build">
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
      </Panel>
    </>
  );
}
