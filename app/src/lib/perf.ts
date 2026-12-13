// 操作紀錄：前端每次呼叫後端指令、比較重的計算、使用者操作都記下來花多久，
// 每 3 秒批次丟給後端寫進 perf.log（見 src-tauri/src/perf.rs）。
// 所有元件都從這裡 import invoke，不要直接用 @tauri-apps/api/core 的。
import { invoke as rawInvoke, type InvokeArgs } from "@tauri-apps/api/core";

interface Entry {
  t: number;
  src: string;
  op: string;
  ms: number;
  ok: boolean;
  detail?: Record<string, unknown>;
}

const SRC = typeof location !== "undefined" && location.pathname.includes("overlay") ? "overlay" : "ui";
/** 呼叫太頻繁、本身沒什麼好量的。 */
const SKIP = new Set(["perf_log", "overlay_regions", "overlay_pong"]);
const FLUSH_MS = 3000;
const MAX_QUEUE = 2000;

const queue: Entry[] = [];
let timer: ReturnType<typeof setTimeout> | null = null;

function flush() {
  timer = null;
  if (!queue.length) return;
  rawInvoke("perf_log", { entries: queue.splice(0) }).catch(() => {});
}

export function record(op: string, ms: number, ok = true, detail?: Record<string, unknown>) {
  if (queue.length >= MAX_QUEUE) queue.shift();
  queue.push({ t: Date.now(), src: SRC, op, ms: Math.round(ms * 10) / 10, ok, ...(detail ? { detail } : {}) });
  timer ??= setTimeout(flush, FLUSH_MS);
}

/** 參數摘要：短字串留前 16 字、陣列只留長度，避免把大東西寫進紀錄。 */
function summarize(args?: InvokeArgs): Record<string, unknown> | undefined {
  if (!args || typeof args !== "object" || Array.isArray(args) || args instanceof ArrayBuffer || args instanceof Uint8Array) return undefined;
  const out: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(args)) {
    if (typeof v === "string") out[k] = v.length > 16 ? `${v.slice(0, 16)}…` : v;
    else if (Array.isArray(v)) out[k] = v.length <= 8 && v.every((x) => typeof x === "number") ? v : `[${v.length}]`;
    else if (typeof v === "number" || typeof v === "boolean" || v === null) out[k] = v;
  }
  return Object.keys(out).length ? out : undefined;
}

const size = (r: unknown) => (Array.isArray(r) ? r.length : undefined);

/** 只讀的指令：同樣的參數正在查的話，直接共用那一次的結果，不重複查（例如好幾個畫面同時要同一份資料）。 */
const SHARED = new Set([
  "list_games", "queue_counts", "record", "people", "compact_games", "baseline_rows", "encounters",
  "client_names", "static_data", "current_game", "summoner_by_puuid", "gameflow_phase", "status",
]);
const pending = new Map<string, Promise<unknown>>();

/** 跟 @tauri-apps/api/core 的 invoke 一樣，多了計時；只讀的指令同時重複呼叫會合併成一次。 */
export function invoke<T>(cmd: string, args?: InvokeArgs): Promise<T> {
  if (!SHARED.has(cmd)) return timedInvoke<T>(cmd, args);
  const key = `${cmd}\u0000${JSON.stringify(args ?? null)}`;
  const hit = pending.get(key);
  if (hit) {
    record(`shared:${cmd}`, 0);
    return hit as Promise<T>;
  }
  const p = timedInvoke<T>(cmd, args).finally(() => pending.delete(key));
  pending.set(key, p);
  return p;
}

/** 定時輪詢的指令：每幾秒一次，正常時不記，只記慢的（超過這麼多毫秒）或失敗的，免得紀錄被洗版。 */
const POLLED = new Set(["status", "current_game", "gameflow_phase", "champ_select"]);
const SLOW_MS = 200;

/** App 剛啟動時畫面可能比後端快：後端還在開資料庫（setup 還沒 `.manage()`），指令會回「state not managed」。
 *  這種錯誤等一下再試，最多等 READY_WAIT_MS，不要讓畫面一開就顯示載入失敗。 */
const READY_WAIT_MS = 15000;
const READY_STEP_MS = 100;
async function readyInvoke<T>(cmd: string, args?: InvokeArgs): Promise<T> {
  const deadline = performance.now() + READY_WAIT_MS;
  for (;;) {
    try {
      return await rawInvoke<T>(cmd, args);
    } catch (e) {
      if (!String(e).includes("state not managed") || performance.now() > deadline) throw e;
      await new Promise((r) => setTimeout(r, READY_STEP_MS));
    }
  }
}

async function timedInvoke<T>(cmd: string, args?: InvokeArgs): Promise<T> {
  if (SKIP.has(cmd)) return readyInvoke<T>(cmd, args);
  const start = performance.now();
  try {
    const r = await readyInvoke<T>(cmd, args);
    const n = size(r);
    const ms = performance.now() - start;
    if (POLLED.has(cmd) && ms < SLOW_MS) return r;
    record(cmd, ms, true, { ...summarize(args), ...(n !== undefined ? { rows: n } : {}) });
    return r;
  } catch (e) {
    record(cmd, performance.now() - start, false, { ...summarize(args), error: String(e).slice(0, 300) });
    throw e;
  }
}

/** 量一段同步計算（例如戰犯分析、基準計算）。 */
export function measure<T>(op: string, fn: () => T, detail?: Record<string, unknown>): T {
  const start = performance.now();
  try {
    return fn();
  } finally {
    record(op, performance.now() - start, true, detail);
  }
}

/** 使用者操作（切頁、查人…），不計時。 */
export const action = (op: string, detail?: Record<string, unknown>) => record(`action:${op}`, 0, true, detail);

if (typeof window !== "undefined") window.addEventListener("beforeunload", flush);
