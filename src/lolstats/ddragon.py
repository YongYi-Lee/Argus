"""Data Dragon 靜態資料（繁中英雄 / 裝備 / 符文 / 召喚師技能名稱與圖示），本機快取。"""
from __future__ import annotations

import json
import time
from dataclasses import dataclass, field
from pathlib import Path

import requests

CDN = "https://ddragon.leagueoflegends.com"
# 海克斯強化（競技場 + 大亂鬥：混亂共用一份）：Data Dragon 沒有，用 CommunityDragon
CDRAGON = "https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global"
AUGMENTS_URL = f"{CDRAGON}/zh_tw/v1/cherry-augments.json"
LANG = "zh_TW"

# 屬性碎片不在 runesReforged.json 裡（名稱為訓練資料記憶，未查證）
STAT_SHARDS = {
    5001: "生命成長", 5002: "護甲", 5003: "魔法抗性", 5005: "攻擊速度", 5007: "技能急速",
    5008: "適性之力", 5010: "移動速度", 5011: "生命值", 5013: "韌性與減緩抗性",
}


# 補師裝（月之石、熾灼魔器、贖罪神石、流水之杖、希利亞的迴響、破曉之核、蘇瑞亞的戰歌、米凱的祝福），
# 名稱已對 16.23.1 的 item.json 核對。帝王命令不算（不補不盾，AP 也常出）
ENCHANTER_ITEMS = {6617, 3504, 3107, 6616, 6620, 6621, 2065, 3222}

STATIC_VERSION = 4   # StaticData 欄位有變就加 1


@dataclass
class StaticData:
    version: str
    champions: dict[int, dict] = field(default_factory=dict)   # key -> {id, name}
    items: dict[int, dict] = field(default_factory=dict)       # id -> {name, completed}
    perks: dict[int, dict] = field(default_factory=dict)       # perk id -> {name, icon}
    styles: dict[int, dict] = field(default_factory=dict)      # style id -> {name, icon}
    spells: dict[int, dict] = field(default_factory=dict)      # key -> {id, name}
    augments: dict[int, dict] = field(default_factory=dict)    # 海克斯 id -> {name, rarity, icon}

    # ---- 名稱
    def champ_name(self, cid: int) -> str:
        return self.champions.get(cid, {}).get("name", f"#{cid}")

    def champ_class(self, cid: int) -> str:
        """主要職業（Data Dragon tags 第一個：Mage / Support / Tank / Fighter / Marksman / Assassin）。"""
        tags = self.champions.get(cid, {}).get("tags") or []
        return tags[0] if tags else ""

    def item_name(self, iid: int) -> str:
        return self.items.get(iid, {}).get("name", f"#{iid}")

    def perk_name(self, pid: int) -> str:
        if pid in STAT_SHARDS:
            return STAT_SHARDS[pid]
        return self.perks.get(pid, {}).get("name") or self.styles.get(pid, {}).get("name") or f"#{pid}"

    def aug_name(self, aid: int) -> str:
        return self.augments.get(aid, {}).get("name", f"海克斯 #{aid}")

    def aug_rarity(self, aid: int) -> str:
        return {"kSilver": "銀", "kGold": "金", "kPrismatic": "稜彩"}.get(self.augments.get(aid, {}).get("rarity", ""), "")

    def aug_icon(self, aid: int) -> str:
        path = self.augments.get(aid, {}).get("icon", "")
        # /lol-game-data/assets/ASSETS/... → CommunityDragon（路徑全小寫）
        return f"{CDRAGON}/default/{path.split('/lol-game-data/assets/', 1)[-1].lower()}" if path else ""

    def is_completed_item(self, iid: int) -> bool:
        return self.items.get(iid, {}).get("completed", False)

    def item_tags(self, iid: int) -> set[str]:
        return set(self.items.get(iid, {}).get("tags", []))

    def build_type(self, items: list[int]) -> str:
        """從最終出裝判斷打法：輔助 / AP / AD / 坦，看不出來回傳 ""。

        Data Dragon 的分類分不出補師裝（跟法師裝一樣是 SpellDamage + ManaRegen），所以補師裝直接列 ID。
        """
        n = {"輔助": 0, "AP": 0, "AD": 0, "坦": 0}
        for iid in items:
            if not iid or not self.is_completed_item(iid):
                continue
            tags = self.item_tags(iid)
            if "Boots" in tags:
                continue
            ap, ad = "SpellDamage" in tags, bool(tags & {"Damage", "CriticalStrike", "AttackSpeed"})
            if iid in ENCHANTER_ITEMS:
                n["輔助"] += 1
            elif ap and ad:            # 混合裝（例如鬼索）兩邊各算一半
                n["AP"] += 0.5
                n["AD"] += 0.5
            elif ap:
                n["AP"] += 1
            elif ad:
                n["AD"] += 1
            elif tags & {"Health", "Armor", "SpellBlock"}:
                n["坦"] += 1
        if n["輔助"] and n["輔助"] * 2 >= n["AP"] + n["AD"]:   # 補師裝至少是輸出裝的一半
            return "輔助"
        best = max(("AP", "AD", "坦"), key=lambda k: n[k])
        return best if n[best] else ""

    # ---- 圖示網址
    def champ_icon(self, cid: int) -> str:
        c = self.champions.get(cid)
        return f"{CDN}/cdn/{self.version}/img/champion/{c['id']}.png" if c else ""

    def item_icon(self, iid: int) -> str:
        return f"{CDN}/cdn/{self.version}/img/item/{iid}.png" if iid else ""

    def perk_icon(self, pid: int) -> str:
        p = self.perks.get(pid) or self.styles.get(pid)
        return f"{CDN}/cdn/img/{p['icon']}" if p else ""

    def spell_icon(self, sid: int) -> str:
        s = self.spells.get(sid)
        return f"{CDN}/cdn/{self.version}/img/spell/{s['id']}.png" if s else ""

    def profile_icon(self, icon_id: int) -> str:
        return f"{CDN}/cdn/{self.version}/img/profileicon/{icon_id}.png"


def _fetch(url: str):
    r = requests.get(url, timeout=20)
    r.raise_for_status()
    return r.json()


def _build(version: str, champ: dict, item: dict, runes: list, spell: dict) -> StaticData:
    sd = StaticData(version=version)
    for c in champ["data"].values():
        sd.champions[int(c["key"])] = {"id": c["id"], "name": c["name"], "tags": c.get("tags", [])}
    for iid, it in item["data"].items():
        tags = set(it.get("tags", []))
        gold = it.get("gold", {}).get("total", 0)
        completed = (not it.get("into")) and gold >= 900 and not tags & {"Consumable", "Trinket"}
        sd.items[int(iid)] = {"name": it["name"], "completed": completed, "tags": sorted(tags)}
    for style in runes:
        sd.styles[style["id"]] = {"name": style["name"], "icon": style["icon"]}
        for slot in style["slots"]:
            for p in slot["runes"]:
                sd.perks[p["id"]] = {"name": p["name"], "icon": p["icon"], "style": style["id"]}
    for s in spell["data"].values():
        sd.spells[int(s["key"])] = {"id": s["id"], "name": s["name"]}
    return sd


def load(cache_dir: Path, max_age: float = 12 * 3600) -> StaticData:
    """取最新版本的資料；網路失敗時退回本機快取。"""
    cache_dir.mkdir(parents=True, exist_ok=True)
    meta = cache_dir / "meta.json"
    version = None
    if meta.exists():
        m = json.loads(meta.read_text(encoding="utf-8"))
        if time.time() - m.get("checked", 0) < max_age:
            version = m["version"]
    if version is None:
        try:
            version = _fetch(f"{CDN}/api/versions.json")[0]
            meta.write_text(json.dumps({"version": version, "checked": time.time()}), encoding="utf-8")
        except Exception:
            if not meta.exists():
                raise
            version = json.loads(meta.read_text(encoding="utf-8"))["version"]

    files = {
        "champion": f"{CDN}/cdn/{version}/data/{LANG}/champion.json",
        "item": f"{CDN}/cdn/{version}/data/{LANG}/item.json",
        "runes": f"{CDN}/cdn/{version}/data/{LANG}/runesReforged.json",
        "spell": f"{CDN}/cdn/{version}/data/{LANG}/summoner.json",
    }
    loaded = {}
    for name, url in files.items():
        p = cache_dir / f"{version}_{name}.json"
        if not p.exists():
            p.write_text(json.dumps(_fetch(url), ensure_ascii=False), encoding="utf-8")
        loaded[name] = json.loads(p.read_text(encoding="utf-8"))
    sd = _build(version, loaded["champion"], loaded["item"], loaded["runes"], loaded["spell"])
    sd.augments = _load_augments(cache_dir, max_age)
    return sd


def _load_augments(cache_dir: Path, max_age: float) -> dict[int, dict]:
    p = cache_dir / "augments_zh_tw.json"
    try:
        if not p.exists() or time.time() - p.stat().st_mtime > max_age:
            p.write_text(json.dumps(_fetch(AUGMENTS_URL), ensure_ascii=False), encoding="utf-8")
    except Exception:
        if not p.exists():
            return {}
    data = json.loads(p.read_text(encoding="utf-8"))
    return {a["id"]: {"name": a.get("nameTRA") or a.get("simpleNameTRA", ""), "rarity": a.get("rarity", ""),
                      "icon": a.get("augmentSmallIconPath", "")} for a in data}
