// 大亂鬥：混亂的套路（mayhem-playbook 每天發布，後端 playbook.rs 定時抓）。
// 格式見 mayhem-playbook 的 publish.py：海克斯、裝備只有 ID，名稱和圖示用 Argus 自己的靜態資料。
import { listen } from "@tauri-apps/api/event";
import { invoke } from "./perf";

/** 一張卡對這隻英雄的分數：s = 比英雄平均勝率多幾個百分點（前 5% 玩家優先），p = 選取率（0–1），st = 只在第幾輪出現。 */
export interface PbAug {
  s: number;
  p: number;
  st?: number[];
}

export interface PbBuild {
  order: number[];
  /** 0 = 不買鞋 */
  boots: number | null;
  later: number[];
  /** 這套出裝是拿到哪張卡的玩家實際出的 */
  anchor: string | null;
  wr: number | null;
}

export interface PbTheme {
  name: string;
  goal: string;
  how: string;
  synergy: string;
  /** 寫說明的模型；null = 預設文字 */
  ai: string | null;
  opener: string;
  core: string[];
  follow: string[];
  avoid: string[];
  build: PbBuild | null;
}

export interface PbChamp {
  wr: number | null;
  wr_top: number | null;
  n: number | null;
  tier: string | null;
  augs: Record<string, PbAug>;
  themes: PbTheme[];
  generic: string[];
  traps: string[];
}

export interface Playbook {
  schema: number;
  generated: string;
  meta: string;
  champs: Record<string, PbChamp>;
}

export interface PlaybookState {
  data: Playbook | null;
  /** 伺服器上有這版 Argus 看不懂的新格式 */
  newerSchema: number | null;
}

let cache: Promise<PlaybookState> | null = null;
export const loadPlaybook = () =>
  (cache ??= invoke<PlaybookState>("playbook").catch((e) => ((cache = null), Promise.reject(e))));

/** 背景抓到新資料時重讀。 */
export const onPlaybookUpdated = (cb: (p: PlaybookState) => void) =>
  listen("playbook-updated", () => {
    cache = null;
    loadPlaybook().then(cb).catch(() => {});
  });

export type CardKind = "core" | "follow" | "generic" | "trap" | "avoid";

export interface CardTag {
  kind: CardKind | null;
  /** 屬於哪一套（themes 的索引） */
  theme: number | null;
  score: number | null;
}

/** 一張卡對這隻英雄的意義：核心（某一套的開局或核心卡）、可接、萬用、別拿。 */
export function cardTag(c: PbChamp | undefined, id: number): CardTag {
  if (!c) return { kind: null, theme: null, score: null };
  const k = String(id);
  const score = c.augs[k]?.s ?? null;
  for (const [i, t] of c.themes.entries()) {
    if (t.opener === k || t.core.includes(k)) return { kind: "core", theme: i, score };
  }
  if (c.traps.includes(k)) return { kind: "trap", theme: null, score };
  for (const [i, t] of c.themes.entries()) {
    if (t.avoid.includes(k)) return { kind: "avoid", theme: i, score };
  }
  for (const [i, t] of c.themes.entries()) {
    if (t.follow.includes(k)) return { kind: "follow", theme: i, score };
  }
  if (c.generic.includes(k)) return { kind: "generic", theme: null, score };
  return { kind: null, theme: null, score };
}

export const CARD_LABEL: Record<CardKind, string> = {
  core: "核心",
  follow: "可接",
  generic: "萬用",
  trap: "別拿",
  avoid: "這套別拿",
};

export const pct = (x: number | null | undefined) => (x == null ? "-" : `${(x * 100).toFixed(1)}%`);
export const signed = (x: number) => `${x > 0 ? "+" : ""}${x.toFixed(1)}`;
