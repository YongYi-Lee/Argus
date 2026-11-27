// 佇列 ID 沿用 Python 版 queues.py；1750、2400 用帳號實際資料確認過。
// 2450、3270 沒有中文名稱，從實際資料看都是 KIWI（大亂鬥：混亂）系列，所以依 gameMode 標示。
const QUEUES: Record<number, string> = {
  0: "自訂",
  400: "一般選角",
  420: "單雙排",
  430: "一般盲選",
  440: "彈性積分",
  450: "隨機單中",
  480: "快速對戰",
  490: "快速對戰",
  700: "Clash",
  900: "阿福快打",
  1700: "競技場",
  1740: "競技場",
  1750: "競技場",
  1900: "阿福快打",
  2400: "大亂鬥：混亂",
};

const MODES: Record<string, string> = {
  KIWI: "大亂鬥：混亂（其他）",
  KIWI_JADE: "大亂鬥：混亂（翡翠地圖）",
  CHERRY: "競技場",
  ARAM: "隨機單中",
  CLASSIC: "召喚峽谷",
};

/** 客戶端給的官方名稱（`client_names` 指令），有就優先用。 */
export interface ClientNames {
  queues: Record<string, string>;
  maps: { id: number; gameMode: string; mutator: string; name: string }[];
}
let names: ClientNames = { queues: {}, maps: [] };
export const setClientNames = (n: ClientNames) => void (names = n);

export const queueName = (id: number, gameMode = "") =>
  names.queues[id] ?? QUEUES[id] ?? MODES[gameMode] ?? `佇列 ${id}`;

const MAPS: Record<number, string> = { 11: "召喚峽谷", 12: "咆嘯深淵", 30: "競技場" };

/** 地圖名稱：先找同地圖、同模式、同造型（mutator）的，再找同模式沒造型的，最後只看地圖。 */
export function mapName(mapId: number, gameMode = "", mutators: string[] = []) {
  const muts = mutators.map((m) => m.toLowerCase());
  const same = names.maps.filter((m) => m.id === mapId);
  const hit =
    same.find((m) => m.mutator && muts.includes(m.mutator.toLowerCase())) ??
    same.find((m) => m.gameMode === gameMode && !m.mutator) ??
    same.find((m) => !m.mutator);
  return hit?.name ?? MAPS[mapId] ?? `地圖 ${mapId}`;
}

export const mmss = (sec: number) => `${Math.floor(sec / 60)}:${String(Math.floor(sec % 60)).padStart(2, "0")}`;

export function ago(ms: number, now = Date.now()) {
  const m = Math.max(0, Math.floor((now - ms) / 60000));
  if (m < 60) return `${m} 分鐘前`;
  const h = Math.floor(m / 60);
  if (h < 24) return `${h} 小時前`;
  const d = Math.floor(h / 24);
  if (d < 30) return `${d} 天前`;
  return new Date(ms).toLocaleDateString("zh-TW");
}

export const short = (n: number) => (n >= 10000 ? `${(n / 1000).toFixed(1)}k` : n.toLocaleString());
export const pct = (n: number) => `${Math.round(n * 100)}%`;
