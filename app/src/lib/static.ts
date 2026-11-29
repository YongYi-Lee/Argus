import { invoke } from "./perf";

const CDN = "https://ddragon.leagueoflegends.com";
const CDRAGON = "https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global";

export interface StaticData {
  version: string;
  /** attack、magic：官方 0–10 的物理、魔法傷害評分。 */
  champions: Record<string, { id: string; name: string; tags: string[]; attack?: number; magic?: number }>;
  /** ad、ap、armor、mr、hp：裝備給的固定數值；aram：咆嘯深淵買得到。 */
  items: Record<string, {
    name: string; tags: string[]; gold: number; into: boolean;
    ad?: number; ap?: number; armor?: number; mr?: number; hp?: number; aram?: boolean;
  }>;
  perks: Record<string, { name: string; icon: string; style: number }>;
  styles: Record<string, { name: string; icon: string }>;
  spells: Record<string, { id: string; name: string }>;
  augments: Record<string, { name: string; rarity: string; icon: string }>;
}

let cache: Promise<StaticData> | null = null;
export const loadStatic = () => (cache ??= invoke<StaticData>("static_data").catch((e) => ((cache = null), Promise.reject(e))));

export const champName = (s: StaticData, id: number) => s.champions[id]?.name ?? `#${id}`;
export const champIcon = (s: StaticData, id: number) =>
  s.champions[id] ? `${CDN}/cdn/${s.version}/img/champion/${s.champions[id].id}.png` : "";
export const itemIcon = (s: StaticData, id: number) => (id ? `${CDN}/cdn/${s.version}/img/item/${id}.png` : "");
export const itemName = (s: StaticData, id: number) => s.items[id]?.name ?? "";
export const spellIcon = (s: StaticData, id: number) =>
  s.spells[id] ? `${CDN}/cdn/${s.version}/img/spell/${s.spells[id].id}.png` : "";
export const spellName = (s: StaticData, id: number) => s.spells[id]?.name ?? "";
export const perkIcon = (s: StaticData, id: number) => {
  const p = s.perks[id] ?? s.styles[id];
  return p ? `${CDN}/cdn/img/${p.icon}` : "";
};
export const perkName = (s: StaticData, id: number) => (s.perks[id] ?? s.styles[id])?.name ?? "";
/** 強化的圖示路徑是 /lol-game-data/assets/ASSETS/...，換成 CommunityDragon 的網址（路徑要小寫）。 */
export const augmentIcon = (s: StaticData, id: number) => {
  const path = s.augments[id]?.icon;
  return path ? `${CDRAGON}/default/${path.split("/lol-game-data/assets/").pop()!.toLowerCase()}` : "";
};
export const augmentName = (s: StaticData, id: number) => s.augments[id]?.name ?? `強化 #${id}`;
export const AUGMENT_RARITY: Record<string, string> = { kSilver: "#a7b4c2", kGold: "#e5b64c", kPrismatic: "#c58cff" };
