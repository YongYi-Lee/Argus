// 聯盟戰棋海克斯：MetaTFT 的人工分級、各套路推薦海克斯（tft.rs 的 augments）。
// MetaTFT 的套路分群和 OP.GG 的套路是兩套東西，用英雄重疊度對過去。

export interface AugInfo {
  name: string;
  desc: string;
  /** Silver、Gold、Prismatic */
  rarity: string | null;
  /** S～D，沒有就是 null */
  tier: string | null;
}
export interface AugComp {
  cluster: string;
  /** MetaTFT 給這群的英文標題，例如「VAYNE > Lvl 8 push」 */
  title: string;
  units: string[];
  augments: { id: string; tier: string }[];
}
export interface AugData {
  author: string | null;
  updatedAt: string | null;
  fetchedAt: number;
  augments: Record<string, AugInfo>;
  comps: AugComp[];
}

/** 英雄重疊度（交集 / 聯集）低於這個就當作對不到，不要硬給別套的推薦。 */
export const MIN_SIMILARITY = 0.6;
export const TIERS = ["S", "A", "B", "C", "D"];
export const RARITY_LABEL: Record<string, string> = { Silver: "銀", Gold: "金", Prismatic: "稜彩" };
export const RARITIES = ["Silver", "Gold", "Prismatic"];

export const augIcon = (id: string) => `https://cdn.metatft.com/file/metatft/augments/${id.toLowerCase()}.png`;

const similarity = (a: Set<string>, b: string[]) => {
  const inter = b.filter((u) => a.has(u)).length;
  const union = a.size + b.length - inter;
  return union ? inter / union : 0;
};

/** 這套（OP.GG 的英雄清單）在 MetaTFT 推薦裡對到哪一群；對不到回傳 null。 */
export function augmentsFor(a: AugData, units: string[]): { comp: AugComp; similarity: number } | null {
  const mine = new Set(units);
  let best: { comp: AugComp; similarity: number } | null = null;
  for (const c of a.comps) {
    if (!c.augments.length) continue;
    const s = similarity(mine, c.units);
    if (!best || s > best.similarity) best = { comp: c, similarity: s };
  }
  return best && best.similarity >= MIN_SIMILARITY ? best : null;
}

/** 依分級排好的海克斯清單，可以用名稱、說明搜尋，或只看某種稀有度。 */
export function tierList(a: AugData, q = "", rarity: string | null = null) {
  return Object.entries(a.augments)
    .filter(([, x]) => x.tier && (!rarity || x.rarity === rarity) && (!q || x.name.includes(q) || x.desc.includes(q)))
    .map(([id, x]) => ({ id, ...x }))
    .sort((x, y) => TIERS.indexOf(x.tier!) - TIERS.indexOf(y.tier!) || RARITIES.indexOf(y.rarity ?? "") - RARITIES.indexOf(x.rarity ?? ""));
}
