"""從 match-v5 / timeline JSON 算統計。全部是純函式，方便測試。"""
from __future__ import annotations

from collections import defaultdict
from datetime import datetime, timezone, timedelta

import pandas as pd

from .ddragon import StaticData
from .queues import NO_ITEM_STATS, queue_name

TPE = timezone(timedelta(hours=8))

# 進階數據（API 和客戶端匯入都有的欄位）
EXTENDED = {
    "physicalDamageDealtToChampions": "物理傷害", "magicDamageDealtToChampions": "魔法傷害",
    "trueDamageDealtToChampions": "真實傷害", "totalHeal": "治療量", "damageSelfMitigated": "自身減免",
    "timeCCingOthers": "控場分數", "goldSpent": "花費金錢", "longestTimeSpentLiving": "最長存活秒數",
    "largestKillingSpree": "最大連殺",
}


def find_participant(match: dict, puuid: str) -> dict | None:
    for p in match["info"]["participants"]:
        if p.get("puuid") == puuid:
            return p
    return None


def _items(p: dict) -> list[int]:
    return [p.get(f"item{i}", 0) for i in range(7)]


def _perks(p: dict) -> dict:
    """回傳 {primary, sub, perks(6 個), shards(3 個), keystone}。"""
    perks = p.get("perks") or {}
    styles = perks.get("styles", [])
    prim = next((s for s in styles if s.get("description") == "primaryStyle"), styles[0] if styles else {})
    sub = next((s for s in styles if s.get("description") == "subStyle"), styles[1] if len(styles) > 1 else {})
    sel = [x["perk"] for x in prim.get("selections", [])] + [x["perk"] for x in sub.get("selections", [])]
    sp = perks.get("statPerks", {})
    shards = [sp.get("offense", 0), sp.get("flex", 0), sp.get("defense", 0)]
    return {
        "primary": prim.get("style", 0),
        "sub": sub.get("style", 0),
        "perks": sel,
        "shards": shards,
        "keystone": sel[0] if sel else 0,
    }


def player_row(match: dict, p: dict) -> dict:
    info = match["info"]
    dur = info.get("gameDuration", 0)
    # 舊版資料 gameDuration 是毫秒；新版是秒且有 gameEndTimestamp
    if "gameEndTimestamp" not in info and dur > 100000:
        dur //= 1000
    minutes = max(dur / 60, 1e-9)
    cs = p.get("totalMinionsKilled", 0) + p.get("neutralMinionsKilled", 0)
    k, d, a = p.get("kills", 0), p.get("deaths", 0), p.get("assists", 0)
    same_team = ("playerSubteamId", p["playerSubteamId"]) if p.get("playerSubteamId") else ("teamId", p.get("teamId"))
    team_kills = sum(x.get("kills", 0) for x in info["participants"] if x.get(same_team[0]) == same_team[1])
    pk = _perks(p)
    return {
        "match_id": match["metadata"]["matchId"],
        "source": match.get("source", "api"),
        "time": datetime.fromtimestamp(info.get("gameCreation", 0) / 1000, TPE),
        "queue_id": info.get("queueId", 0),
        "queue": queue_name(info.get("queueId", 0), info.get("gameMode", "")),
        "duration_s": dur,
        "remake": p.get("gameEndedInEarlySurrender", False) or dur < 300,
        "participant_id": p.get("participantId"),
        "puuid": p.get("puuid"),
        "riot_id": f"{p.get('riotIdGameName') or p.get('summonerName', '')}#{p.get('riotIdTagline', '')}".rstrip("#"),
        "team_id": p.get("teamId"),
        "subteam": p.get("playerSubteamId", 0),          # 競技場：小隊編號
        "placement": p.get("placement", 0),              # 競技場：名次（其他模式為 0）
        "win": bool(p.get("win")),
        "champion_id": p.get("championId"),
        "champ_level": p.get("champLevel", 0),
        "kills": k, "deaths": d, "assists": a,
        "kda": (k + a) / max(d, 1),
        "kp": (k + a) / team_kills if team_kills else 0.0,
        "cs": cs, "cs_min": cs / minutes,
        "damage": p.get("totalDamageDealtToChampions", 0),
        "damage_taken": p.get("totalDamageTaken", 0),
        "gold": p.get("goldEarned", 0),
        "vision": p.get("visionScore", 0),
        "items": _items(p),
        "spells": [p.get("summoner1Id", 0), p.get("summoner2Id", 0)],
        "position": p.get("teamPosition") or p.get("individualPosition") or "",
        "multikill": max(p.get("largestMultiKill", 0), 0),
        **{f"x_{k}": p.get(k, 0) or 0 for k in EXTENDED},
        "augments": [a for a in (p.get(f"playerAugment{i}", 0) for i in range(1, 7)) if a],   # 海克斯（競技場 / Mayhem）
        **{f"rune_{k_}": v for k_, v in pk.items()},
    }


def my_rows(matches: list[dict], puuid: str, include_remakes: bool = False) -> pd.DataFrame:
    rows = []
    for m in matches:
        p = find_participant(m, puuid)
        if p is None:
            continue
        r = player_row(m, p)
        if r["remake"] and not include_remakes:
            continue
        rows.append(r)
    return pd.DataFrame(rows)


def match_players(match: dict) -> pd.DataFrame:
    return pd.DataFrame([player_row(match, p) for p in match["info"]["participants"]])


def summary(df: pd.DataFrame) -> dict:
    if df.empty:
        return {"games": 0}
    return {
        "games": len(df),
        "wins": int(df["win"].sum()),
        "winrate": df["win"].mean(),
        "kills": df["kills"].mean(), "deaths": df["deaths"].mean(), "assists": df["assists"].mean(),
        "kda": (df["kills"].sum() + df["assists"].sum()) / max(df["deaths"].sum(), 1),
        "kp": df["kp"].mean(),
        "avg_placement": df.loc[df["placement"] > 0, "placement"].mean() if (df["placement"] > 0).any() else None,
    }


def champion_table(df: pd.DataFrame, sd: StaticData) -> pd.DataFrame:
    if df.empty:
        return pd.DataFrame()
    g = df.groupby("champion_id")
    out = pd.DataFrame({
        "場數": g.size(),
        "勝率": g["win"].mean(),
        "K": g["kills"].mean(), "D": g["deaths"].mean(), "A": g["assists"].mean(),
        "KDA": (g["kills"].sum() + g["assists"].sum()) / g["deaths"].sum().clip(lower=1),
        "傷害": g["damage"].mean(),
        "CS/分": g["cs_min"].mean(),
        "參戰率": g["kp"].mean(),
    }).reset_index()
    if (df["placement"] > 0).all():   # 競技場：加平均名次
        out.insert(3, "平均名次", g["placement"].mean().values)
    out.insert(0, "圖示", out["champion_id"].map(sd.champ_icon))
    out.insert(1, "英雄", out["champion_id"].map(sd.champ_name))
    return out.sort_values(["場數", "勝率"], ascending=False).reset_index(drop=True)


def item_table(df: pd.DataFrame, sd: StaticData, champion_id: int) -> pd.DataFrame:
    """該英雄最終出裝中的成裝，各自的出現場數與勝率。"""
    sub = df[(df["champion_id"] == champion_id) & (~df["queue_id"].isin(NO_ITEM_STATS)) & (df["source"] != "lcu")]
    if sub.empty:
        return pd.DataFrame()
    games, wins = defaultdict(int), defaultdict(int)
    for items, win in zip(sub["items"], sub["win"]):
        for iid in set(items):
            if iid and sd.is_completed_item(iid):
                games[iid] += 1
                wins[iid] += int(win)
    out = pd.DataFrame([
        {"圖示": sd.item_icon(i), "裝備": sd.item_name(i), "場數": n, "勝率": wins[i] / n,
         "出場率": n / len(sub), "item_id": i}
        for i, n in games.items()
    ])
    return out.sort_values(["場數", "勝率"], ascending=False).reset_index(drop=True) if not out.empty else out


def rune_pages(df: pd.DataFrame, champion_id: int) -> pd.DataFrame:
    """完整符文頁（主系 4 + 副系 2 + 碎片 3）分組統計。"""
    sub = df[(df["champion_id"] == champion_id) & (df["rune_primary"] > 0)]   # 競技場沒有符文
    if sub.empty:
        return pd.DataFrame()
    key = sub.apply(lambda r: (r["rune_primary"], r["rune_sub"], tuple(r["rune_perks"]), tuple(r["rune_shards"])), axis=1)
    g = sub.groupby(key)["win"]
    out = pd.DataFrame({"場數": g.size(), "勝場": g.sum()}).reset_index(names="page")
    out["勝率"] = out["勝場"] / out["場數"]
    out[["primary", "sub", "perks", "shards"]] = pd.DataFrame(out["page"].tolist(), index=out.index)
    out["keystone"] = out["perks"].map(lambda p: p[0] if p else 0)
    return out.drop(columns="page").sort_values(["場數", "勝率"], ascending=False).reset_index(drop=True)


def best_rune_page(df: pd.DataFrame, champion_id: int, min_games: int = 3) -> dict | None:
    """套用到客戶端用：先挑場數 >= min_games 中勝率最高的，沒有就挑最常用的。"""
    pages = rune_pages(df, champion_id)
    if pages.empty:
        return None
    enough = pages[pages["場數"] >= min_games]
    pick = (enough.sort_values(["勝率", "場數"], ascending=False) if not enough.empty else pages).iloc[0]
    return {k: pick[k] for k in ("primary", "sub", "perks", "shards", "場數", "勝率")}


def augment_table(df: pd.DataFrame, sd: StaticData, champion_id: int | None = None) -> pd.DataFrame:
    """海克斯選取次數。依 Riot 政策不算勝率，只列你拿過幾次。"""
    sub = df if champion_id is None else df[df["champion_id"] == champion_id]
    counts: dict[int, int] = defaultdict(int)
    for augs in sub["augments"]:
        for a in set(augs):
            counts[a] += 1
    if not counts:
        return pd.DataFrame()
    out = pd.DataFrame([{"圖示": sd.aug_icon(a), "海克斯": sd.aug_name(a), "階級": sd.aug_rarity(a),
                         "次數": n, "選取率": n / len(sub), "aug_id": a} for a, n in counts.items()])
    return out.sort_values("次數", ascending=False).reset_index(drop=True)


def spell_table(df: pd.DataFrame, sd: StaticData, champion_id: int) -> pd.DataFrame:
    sub = df[df["champion_id"] == champion_id]
    if sub.empty:
        return pd.DataFrame()
    key = sub["spells"].map(lambda s: tuple(sorted(s)))
    g = sub.groupby(key)["win"]
    out = pd.DataFrame({"場數": g.size(), "勝率": g.mean()}).reset_index(names="spells")
    out["技能"] = out["spells"].map(lambda s: " + ".join(sd.spells.get(x, {}).get("name", str(x)) for x in s))
    return out.sort_values("場數", ascending=False).reset_index(drop=True)


# ---------------------------------------------------------------- timeline
def gold_curve(match: dict, timeline: dict) -> pd.DataFrame:
    """每分鐘雙方總經濟與差距（藍 - 紅）。"""
    team_of = {p["participantId"]: p["teamId"] for p in match["info"]["participants"]}
    rows = []
    for fr in timeline["info"]["frames"]:
        blue = red = 0
        for pid, pf in fr["participantFrames"].items():
            if team_of.get(int(pid)) == 100:
                blue += pf.get("totalGold", 0)
            else:
                red += pf.get("totalGold", 0)
        rows.append({"分鐘": fr["timestamp"] / 60000, "藍方": blue, "紅方": red, "經濟差": blue - red})
    return pd.DataFrame(rows)


def player_gold(match: dict, timeline: dict, sd: StaticData) -> pd.DataFrame:
    names = {p["participantId"]: sd.champ_name(p["championId"]) for p in match["info"]["participants"]}
    rows = []
    for fr in timeline["info"]["frames"]:
        for pid, pf in fr["participantFrames"].items():
            rows.append({"分鐘": fr["timestamp"] / 60000, "英雄": names.get(int(pid), pid), "經濟": pf.get("totalGold", 0)})
    return pd.DataFrame(rows)


MONSTERS = {"DRAGON": "小龍", "BARON_NASHOR": "巴龍", "RIFTHERALD": "預示者", "HORDE": "虛空幼蟲", "ATAKHAN": "阿塔坎"}
BUILDINGS = {"TOWER_BUILDING": "防禦塔", "INHIBITOR_BUILDING": "兵營"}


def key_events(match: dict, timeline: dict, sd: StaticData) -> pd.DataFrame:
    champ = {p["participantId"]: sd.champ_name(p["championId"]) for p in match["info"]["participants"]}
    team_of = {p["participantId"]: p["teamId"] for p in match["info"]["participants"]}
    side = {100: "藍", 200: "紅"}
    rows = []
    for fr in timeline["info"]["frames"]:
        for e in fr.get("events", []):
            t, typ = e.get("timestamp", 0) / 60000, e.get("type")
            if typ == "CHAMPION_KILL":
                killer = e.get("killerId", 0)
                team = team_of.get(killer) or (300 - team_of.get(e.get("victimId"), 100))
                rows.append({"分鐘": t, "隊伍": side.get(team, "?"), "事件": "擊殺",
                             "內容": f"{champ.get(killer, '小兵/塔')} → {champ.get(e.get('victimId'), '?')}"})
            elif typ == "ELITE_MONSTER_KILL":
                rows.append({"分鐘": t, "隊伍": side.get(e.get("killerTeamId"), "?"), "事件": "野怪",
                             "內容": MONSTERS.get(e.get("monsterType"), e.get("monsterType", ""))
                             + (f"（{e['monsterSubType']}）" if e.get("monsterSubType") else "")})
            elif typ == "BUILDING_KILL":
                # teamId 是被摧毀建築的那一方
                rows.append({"分鐘": t, "隊伍": side.get(300 - e.get("teamId", 100), "?"), "事件": "建築",
                             "內容": f"{BUILDINGS.get(e.get('buildingType'), e.get('buildingType'))} {e.get('laneType', '')}"})
    return pd.DataFrame(rows)


def build_order(timeline: dict, participant_id: int, sd: StaticData) -> pd.DataFrame:
    """購買順序（只列成裝與鞋，扣掉賣掉 / 回復的）。"""
    rows = []
    for fr in timeline["info"]["frames"]:
        for e in fr.get("events", []):
            if e.get("participantId") != participant_id:
                continue
            typ = e.get("type")
            if typ == "ITEM_PURCHASED" and sd.is_completed_item(e.get("itemId", 0)):
                rows.append({"分鐘": e["timestamp"] / 60000, "item_id": e["itemId"], "裝備": sd.item_name(e["itemId"])})
            elif typ == "ITEM_UNDO" and rows and rows[-1]["item_id"] == e.get("beforeId"):
                rows.pop()
    df = pd.DataFrame(rows)
    if not df.empty:
        df["圖示"] = df["item_id"].map(sd.item_icon)
    return df


# ---------------------------------------------------------------- 完整數據
LABELS = {
    "kills": "擊殺", "deaths": "死亡", "assists": "助攻", "champLevel": "等級",
    "totalDamageDealtToChampions": "對英雄傷害", "physicalDamageDealtToChampions": "對英雄物理傷害",
    "magicDamageDealtToChampions": "對英雄魔法傷害", "trueDamageDealtToChampions": "對英雄真實傷害",
    "totalDamageDealt": "總傷害", "physicalDamageDealt": "物理傷害", "magicDamageDealt": "魔法傷害",
    "trueDamageDealt": "真實傷害", "largestCriticalStrike": "最大爆擊",
    "totalDamageTaken": "承受傷害", "physicalDamageTaken": "承受物理傷害", "magicalDamageTaken": "承受魔法傷害",
    "magicDamageTaken": "承受魔法傷害", "trueDamageTaken": "承受真實傷害", "damageSelfMitigated": "自身減免傷害",
    "totalHeal": "治療量", "totalHealsOnTeammates": "治療隊友", "totalUnitsHealed": "治療單位數",
    "totalDamageShieldedOnTeammates": "隊友護盾量",
    "timeCCingOthers": "控場分數", "totalTimeCrowdControlDealt": "控場總時間",
    "goldEarned": "獲得金錢", "goldSpent": "花費金錢",
    "totalMinionsKilled": "小兵", "neutralMinionsKilled": "野怪",
    "visionScore": "視野分數", "wardsPlaced": "插眼", "wardsKilled": "拆眼", "visionWardsBoughtInGame": "買真眼",
    "largestKillingSpree": "最大連殺", "killingSprees": "連殺次數", "largestMultiKill": "最大多殺",
    "doubleKills": "雙殺", "tripleKills": "三殺", "quadraKills": "四殺", "pentaKills": "五殺",
    "firstBloodKill": "首殺", "firstBloodAssist": "首殺助攻", "firstTowerKill": "首塔",
    "turretKills": "推塔", "inhibitorKills": "推兵營", "damageDealtToTurrets": "對塔傷害",
    "damageDealtToObjectives": "對目標傷害", "damageDealtToBuildings": "對建築傷害",
    "longestTimeSpentLiving": "最長存活（秒）", "totalTimeSpentDead": "死亡總時間（秒）",
    "spell1Casts": "Q 施放", "spell2Casts": "W 施放", "spell3Casts": "E 施放", "spell4Casts": "R 施放",
    "summoner1Casts": "召喚師技能 1 次數", "summoner2Casts": "召喚師技能 2 次數",
}
_SKIP = ("item", "perk", "statPerk", "playerAugment", "summoner1Id", "summoner2Id", "participantId", "teamId",
         "championId", "profileIcon", "playerSubteamId", "subteamPlacement", "placement", "playerScore")


def full_stats(match: dict, sd: StaticData) -> pd.DataFrame:
    """10 人的全部數值欄位：列 = 數據項目，欄 = 英雄。有中文名的排前面。"""
    ps = match["info"]["participants"]
    keys: list[str] = []
    for p in ps:
        for k, v in p.items():
            if k in keys or k.startswith(_SKIP) or isinstance(v, (dict, list, str)) or v is None:
                continue
            keys.append(k)
    keys.sort(key=lambda k: (k not in LABELS, list(LABELS).index(k) if k in LABELS else 0, k))
    cols = {}
    for p in ps:
        name = f"{sd.champ_name(p.get('championId', 0))}（{p.get('riotIdGameName', '')}）"
        cols[name] = [int(p[k]) if isinstance(p.get(k), bool) else p.get(k, "") for k in keys]
    df = pd.DataFrame(cols, index=[LABELS.get(k, k) for k in keys])
    return df[~df.index.duplicated()]


def extended_table(df: pd.DataFrame, sd: StaticData) -> pd.DataFrame:
    """每隻英雄的進階數據平均（每場）。"""
    if df.empty:
        return pd.DataFrame()
    cols = {f"x_{k}": v for k, v in EXTENDED.items() if f"x_{k}" in df}
    g = df.groupby("champion_id")
    out = g[list(cols)].mean().rename(columns=cols)
    out.insert(0, "場數", g.size())
    out = out.reset_index()
    out.insert(0, "英雄", out.pop("champion_id").map(sd.champ_name))
    return out.sort_values("場數", ascending=False).reset_index(drop=True)


CURVES = {"totalGold": "經濟", "level": "等級", "xp": "經驗", "minionsKilled": "小兵"}


def player_curve(match: dict, timeline: dict, sd: StaticData, metric: str = "totalGold") -> pd.DataFrame:
    names = {p["participantId"]: sd.champ_name(p["championId"]) for p in match["info"]["participants"]}
    rows = []
    for fr in timeline["info"]["frames"]:
        for pid, pf in fr["participantFrames"].items():
            rows.append({"分鐘": fr["timestamp"] / 60000, "英雄": names.get(int(pid), pid), CURVES[metric]: pf.get(metric, 0)})
    return pd.DataFrame(rows)


# ---------------------------------------------------------------- 戰犯分析
BLAME_FLOOR = 80        # 貢獻分（隊伍平均 = 100）低於這個才會被點名戰犯 / 躺贏
EARLY_MIN = 14          # 「前期」的分界（分鐘）


def _ratio(x: float, mean: float, cap: float = 2.5) -> float:
    return min(x / mean, cap) if mean > 0 else 1.0


def _early_stats(match: dict, timeline: dict) -> tuple[dict, dict]:
    """回傳 (前 14 分鐘死亡次數, 14 分時的經濟)，key 都是 participantId。"""
    deaths: dict[int, int] = defaultdict(int)
    gold: dict[int, int] = {}
    cut = EARLY_MIN * 60000
    for fr in timeline["info"]["frames"]:
        if fr.get("timestamp", 0) <= cut:
            gold = {int(k): v.get("totalGold", 0) for k, v in fr.get("participantFrames", {}).items()}
        for e in fr.get("events", []):
            if e.get("type") == "CHAMPION_KILL" and e.get("timestamp", 0) <= cut:
                deaths[e.get("victimId", 0)] += 1
    return deaths, gold


def _ally_support(p: dict) -> tuple[int, bool]:
    """給隊友的補血 + 護盾，回傳 (數值, 是否為估計)。

    官方 API 有 totalHealsOnTeammates / totalDamageShieldedOnTeammates；
    客戶端匯入的只有 totalHeal（含吸血、自己回血）和 totalUnitsHealed，
    治療過 3 個以上單位才當作有在補隊友，取一半當估計值（沒有護盾資料）。
    """
    if "totalHealsOnTeammates" in p or "totalDamageShieldedOnTeammates" in p:
        return p.get("totalHealsOnTeammates", 0) + p.get("totalDamageShieldedOnTeammates", 0), False
    if p.get("totalUnitsHealed", 0) >= 3:
        return int(p.get("totalHeal", 0) * 0.5), True
    return 0, True


# ---- 跟「同英雄平常的表現」比（大亂鬥：混亂）
MAYHEM = 2400
SHRINK_K = 5            # 樣本少時往上一層（職業 → 全體）平均靠的強度，約等於「借 5 場」
BASE_METRICS = ("ka", "dmg", "util", "tank", "cc", "deaths")
BASE_LABELS = {"ka": "擊殺+助攻", "dmg": "傷害", "util": "補血+護盾", "tank": "承受傷害", "cc": "控場"}
BASE_WEIGHTS = {"ka": 0.30, "dmg": 0.30, "util": 0.25, "tank": 0.15, "cc": 0.08}


def _per_min(p: dict, dur_s: float) -> dict:
    m = max(dur_s / 60, 1)
    return {
        "ka": (p.get("kills", 0) + p.get("assists", 0)) / m,
        "dmg": p.get("totalDamageDealtToChampions", 0) / m,
        "util": _ally_support(p)[0] / m,
        "tank": (p.get("totalDamageTaken", 0) + p.get("damageSelfMitigated", 0)) / m,
        "cc": p.get("timeCCingOthers", 0) / m,
        "deaths": p.get("deaths", 0) / m,
    }


def _duration(info: dict) -> float:
    dur = info.get("gameDuration", 0)
    return dur // 1000 if "gameEndTimestamp" not in info and dur > 100000 else dur


def _items_of(p: dict) -> list[int]:
    return [p.get(f"item{i}", 0) for i in range(7)]


def champion_baseline(matches: list[dict], champ_class, build_type=None, queue: int = MAYHEM) -> dict:
    """本機對局裡所有玩家（不只自己）的每分鐘數據總和，分五層：
    英雄+打法、英雄、打法（全部英雄）、職業、全體。build_type(items) -> "輔助" / "AP" / "AD" / "坦" / ""。

    存總和與場數，算某場時可以把那場自己扣掉（不拿自己跟自己比）。
    """
    zero = lambda: {"n": 0, **{k: 0.0 for k in BASE_METRICS}}   # noqa: E731
    build_type = build_type or (lambda items: "")
    base = {"queue": queue, "cb": defaultdict(zero), "champ": defaultdict(zero), "build": defaultdict(zero),
            "class": defaultdict(zero), "all": zero(), "ids": set(), "cls_of": {}, "build_type": build_type}
    for m in matches:
        info = m["info"]
        if info.get("queueId") != queue:
            continue
        dur = _duration(info)
        if dur < 300:
            continue
        base["ids"].add(m["metadata"]["matchId"])
        for p in info["participants"]:
            for bucket in _buckets(base, p, champ_class):
                bucket["n"] += 1
                v = _per_min(p, dur)
                for k in BASE_METRICS:
                    bucket[k] += v[k]
    return base


def _buckets(base: dict, p: dict, champ_class=None) -> list[dict]:
    cid = p.get("championId", 0)
    cls = base["cls_of"].setdefault(cid, (champ_class(cid) if champ_class else "") or "?")
    b = base["build_type"](_items_of(p))
    out = [base["champ"][cid], base["class"][cls], base["all"]]
    if b:
        out += [base["cb"][(cid, b)], base["build"][b]]
    return out


def _expected(base: dict, cid: int, build: str, own: dict | None) -> tuple[dict, dict, int]:
    """回傳 (這個人的期望值, 全體平均, 同英雄同打法的樣本數)。own = 這場自己的數據，要從總和扣掉。

    樣本少時一層一層往上借：英雄 → 職業 → 全體；英雄+打法 → (英雄 與 這種打法的全體英雄 各半)。
    """
    ks = BASE_METRICS

    def get(group, key):
        bucket = base[group].get(key) if group != "all" else base["all"]
        if not bucket:
            return 0, {k: 0.0 for k in ks}
        sub = 1 if own is not None and bucket["n"] > 0 else 0
        return bucket["n"] - sub, {k: bucket[k] - (own[k] if sub else 0) for k in ks}

    def shrink(group, key, prior):
        n, s = get(group, key)
        return n, {k: (s[k] + SHRINK_K * prior[k]) / (n + SHRINK_K) for k in ks}

    n_all, s_all = get("all", None)
    all_mean = {k: s_all[k] / n_all if n_all else 0.0 for k in ks}
    _, cls_mean = shrink("class", base["cls_of"].get(cid, "?"), all_mean)
    n_ch, ch_mean = shrink("champ", cid, cls_mean)
    if not build:
        return ch_mean, all_mean, n_ch
    _, b_mean = shrink("build", build, all_mean)
    prior = {k: (ch_mean[k] + b_mean[k]) / 2 for k in ks}
    n_cb, cb_mean = shrink("cb", (cid, build), prior)
    return cb_mean, all_mean, n_cb


def _score_vs_champ(p: dict, dur: float, base: dict, in_base: bool) -> tuple[float, list, list, int, str]:
    cid = p.get("championId", 0)
    build = base["build_type"](_items_of(p))
    v = _per_min(p, dur)
    exp, glob, n = _expected(base, cid, build, v if in_base else None)
    est = _ally_support(p)[1]
    who = f"這隻英雄（{build}）" if build else "這隻英雄"
    num = den = 0.0
    cons, pros = [], []
    for k, w in BASE_WEIGHTS.items():
        if exp[k] <= 1e-6 or glob[k] <= 1e-6:
            continue
        imp = min(max(exp[k] / glob[k], 0.3), 3.0)   # 這種打法平常多會做這件事 → 這項佔多重
        # 補血：出輔助裝才算；看不出打法時只算明顯是補師的英雄（客戶端估計值會混進鬥士吸血、自己回血，
        # 而且樣本少時期望值會混到同英雄其他打法的補血）。控場只算平常就會控人的
        if k == "util" and not ((build == "輔助" and imp >= 0.8) or (not build and imp >= 1.5)):
            continue
        if k == "cc" and imp < 1.0:
            continue
        r = _ratio(v[k], exp[k])
        num += w * imp * r
        den += w * imp
        label = BASE_LABELS[k] + ("（估）" if k == "util" and est else "")
        if imp >= 0.8 and r < 0.7:
            cons.append((r, f"{label}只有{who}平常的 {r:.0%}"))
        elif imp >= 0.8 and r >= 1.4:
            pros.append((-r, f"{label}是平常的 {r:.0%}"))
    score = num / den * 100 if den else 100.0
    d, ed = p.get("deaths", 0), exp["deaths"] * dur / 60
    if ed > 0:
        dr = _ratio(d, ed)
        score -= 30 * (dr - 1)
        if dr >= 1.5 and d >= 6:
            cons.append((0, f"死 {d} 次，{who}平常約 {ed:.0f} 次"))
        elif dr <= 0.6 and ed >= 4:
            pros.append((0, f"只死 {d} 次（平常約 {ed:.0f} 次）"))
    return score, [c for _, c in sorted(cons)], [x for _, x in sorted(pros)], n, build


def blame(match: dict, timeline: dict | None = None, baseline: dict | None = None) -> pd.DataFrame:
    """每個人在自己隊上的貢獻分（隊伍平均 = 100），分最低的就是戰犯。

    看的是跟隊友比：擊殺+助攻、對英雄傷害 + 給隊友的補血護盾、承受+減免傷害（坦）、控場、死亡（扣分）；
    召喚峽谷有分路時再加 CS、視野、打目標，輔助（或補盾型）改看視野不看傷害 / CS；
    有時間軸時再看前 14 分鐘死幾次、14 分時跟對位的經濟差。
    競技場和重開不算，回傳空表。
    """
    info = match["info"]
    ps = info["participants"]
    rows = [player_row(match, p) | {"_raw": p} for p in ps]
    if not rows or all(r["placement"] > 0 for r in rows) or all(r["remake"] for r in rows):
        return pd.DataFrame()
    roles = info.get("gameMode") == "CLASSIC" and all(r["position"] for r in rows)
    early_d, early_g = _early_stats(match, timeline) if timeline and roles else ({}, {})
    by_pos = {(r["team_id"], r["position"]): r for r in rows} if roles else {}
    use_base = baseline is not None and info.get("queueId") == baseline["queue"] and baseline["all"]["n"] > 10
    in_base = use_base and match["metadata"]["matchId"] in baseline["ids"]

    out = []
    for team in sorted({r["team_id"] for r in rows}):
        t = [r for r in rows if r["team_id"] == team]
        n = len(t)
        mean = lambda f: sum(f(r) for r in t) / n   # noqa: E731
        tank = lambda r: r["damage_taken"] + r["_raw"].get("damageSelfMitigated", 0)   # noqa: E731
        obj = lambda r: r["_raw"].get("damageDealtToObjectives", 0)   # noqa: E731
        util = lambda r: _ally_support(r["_raw"])[0]   # noqa: E731
        cc = lambda r: r["_raw"].get("timeCCingOthers", 0)   # noqa: E731
        out_ = lambda r: r["damage"] + util(r)   # 輸出 = 傷害 + 補血護盾   # noqa: E731
        m_ka, m_dmg, m_tank = mean(lambda r: r["kills"] + r["assists"]), mean(out_), mean(tank)
        m_util, m_cc = mean(util), mean(cc)
        m_d, m_kp, m_obj = mean(lambda r: r["deaths"]), mean(lambda r: r["kp"]), mean(obj)
        m_cs, m_vis = mean(lambda r: r["cs_min"]), mean(lambda r: r["vision"])
        m_ed = sum(early_d.get(r["participant_id"], 0) for r in t) / n
        team_dmg = max(sum(r["damage"] for r in t), 1)
        max_d = max(r["deaths"] for r in t)

        for r in t:
            u, u_est = _ally_support(r["_raw"])
            healer = u >= max(0.4 * r["damage"], 3000)          # 補盾型（不管有沒有分路）
            pos_sup = roles and r["position"] == "UTILITY"     # 視野 / CS 只看分路
            sup = pos_sup or healer
            parts = {   # 名稱: (權重, 比值)
                "ka": (0.30, _ratio(r["kills"] + r["assists"], m_ka)),
                "dmg": (0.30 if healer or not sup else 0.15, _ratio(out_(r), m_dmg)),
                "tank": (0.15, _ratio(tank(r), m_tank)),
                "cc": (0.08, _ratio(cc(r), m_cc)),
            }
            if roles:
                parts["obj"] = (0.10, _ratio(obj(r), m_obj))
                parts["vis"] = (0.25 if pos_sup else 0.08, _ratio(r["vision"], m_vis))
                if not pos_sup:
                    parts["cs"] = (0.12, _ratio(r["cs_min"], m_cs))
            score = sum(w * v for w, v in parts.values()) / sum(w for w, _ in parts.values()) * 100
            score -= 30 * (_ratio(r["deaths"], m_d) - 1) if m_d else 0

            cons, pros = [], []
            opp = by_pos.get((300 - team, r["position"])) if roles else None
            if r["deaths"] == max_d and r["deaths"] >= 1.4 * max(m_d, 1):
                cons.append(f"死 {r['deaths']} 次，隊上最多")
            share = r["damage"] / team_dmg
            if not sup and share < 0.6 / n:
                cons.append(f"傷害只佔隊伍 {share:.0%}")
            if r["kp"] < m_kp - 0.2:
                cons.append(f"參戰率 {r['kp']:.0%}（隊伍平均 {m_kp:.0%}）")
            if parts["dmg"][1] < 0.6 and parts["tank"][1] < 0.6:
                cons.append("沒輸出也沒坦")
            if opp is not None and not pos_sup and r["cs_min"] < opp["cs_min"] - 1.5:
                cons.append(f"CS/分 {r['cs_min']:.1f}，對位 {opp['cs_min']:.1f}")
            if pos_sup and r["vision"] < 0.7 * m_vis:
                cons.append(f"輔助視野只有 {r['vision']}")
            if early_g:   # 有時間軸
                ed = early_d.get(r["participant_id"], 0)
                if ed >= 3 and ed >= 1.5 * max(m_ed, 1):
                    cons.append(f"前 {EARLY_MIN} 分鐘死 {ed} 次")
                    score -= 4 * (ed - max(m_ed, 1))
                if opp is not None:
                    diff = early_g.get(r["participant_id"], 0) - early_g.get(opp["participant_id"], 0)
                    score += max(min(diff / 1000 * 4, 12), -12)
                    if diff <= -1500:
                        cons.append(f"{EARLY_MIN} 分經濟落後對位 {-diff:,}")
                    elif diff >= 1500:
                        pros.append(f"{EARLY_MIN} 分經濟領先對位 {diff:,}")
            if not cons and score < 100:   # 低於平均但沒有特別突出的問題 → 列出落後隊伍平均最多的項目
                labels = {"ka": "擊殺+助攻", "dmg": "傷害（含補血護盾）", "tank": "承受傷害", "cc": "控場",
                          "obj": "打目標", "vis": "視野", "cs": "CS"}
                for k, (_, v) in sorted(parts.items(), key=lambda kv: kv[1][1]):
                    if v < 0.8:
                        cons.append(f"{labels[k]}只有隊伍平均的 {v:.0%}")
                if m_d and r["deaths"] > 1.25 * m_d:
                    cons.append(f"死 {r['deaths']} 次，比隊伍平均 {m_d:.1f} 多")
            if u >= 3000 and _ratio(u, m_util) >= 1.5:
                pros.append(f"幫隊友補血（估）約 {u:,}" if u_est else f"幫隊友補血+護盾 {u:,}")
            if cc(r) >= 15 and _ratio(cc(r), m_cc) >= 1.8:
                pros.append(f"控場 {cc(r)} 秒")
            if share >= 1.4 / n:
                pros.append(f"傷害佔隊伍 {share:.0%}")
            if r["kp"] >= max(m_kp + 0.15, 0.6):
                pros.append(f"參戰率 {r['kp']:.0%}")
            if parts["tank"][1] >= 1.5:
                pros.append(f"扛了 {tank(r):,} 傷害")
            if r["deaths"] <= max(m_d * 0.5, 1) and m_d >= 3:
                pros.append(f"只死 {r['deaths']} 次")

            n_base, build = None, ""
            if use_base:   # 改跟同英雄平常比，隊友之間只看參戰率
                score, cons, pros, n_base, build = _score_vs_champ(r["_raw"], r["duration_s"], baseline, in_base)
                if r["kp"] < m_kp - 0.2:
                    cons.append(f"參戰率 {r['kp']:.0%}（隊伍平均 {m_kp:.0%}）")
                elif r["kp"] >= max(m_kp + 0.15, 0.6):
                    pros.append(f"參戰率 {r['kp']:.0%}")

            out.append({
                "participant_id": r["participant_id"], "puuid": r["puuid"], "riot_id": r["riot_id"],
                "champion_id": r["champion_id"], "team_id": team, "win": r["win"], "position": r["position"],
                "kills": r["kills"], "deaths": r["deaths"], "assists": r["assists"],
                "score": max(round(score), 0), "cons": cons, "pros": pros, "tag": "", "base_n": n_base, "build": build,
            })

    df = pd.DataFrame(out)
    for team, g in df.groupby("team_id"):
        worst, best = g["score"].idxmin(), g["score"].idxmax()
        won = bool(g["win"].iloc[0])
        df.loc[best, "tag"] = "MVP" if won else "盡力了"
        if df.loc[worst, "score"] < BLAME_FLOOR:
            df.loc[worst, "tag"] = "躺贏" if won else "戰犯"
    return df


def kill_positions(match: dict, timeline: dict, sd: StaticData) -> pd.DataFrame:
    """擊殺發生的位置（地圖座標）。"""
    champ = {p["participantId"]: sd.champ_name(p["championId"]) for p in match["info"]["participants"]}
    team_of = {p["participantId"]: p["teamId"] for p in match["info"]["participants"]}
    rows = []
    for fr in timeline["info"]["frames"]:
        for e in fr.get("events", []):
            pos = e.get("position") or {}
            if e.get("type") == "CHAMPION_KILL" and pos:
                k, v = e.get("killerId", 0), e.get("victimId", 0)
                rows.append({"x": pos.get("x", 0), "y": pos.get("y", 0), "分鐘": round(e.get("timestamp", 0) / 60000, 1),
                             "擊殺方": {100: "藍方", 200: "紅方"}.get(team_of.get(k), "其他"),
                             "內容": f"{champ.get(k, '小兵/塔')} → {champ.get(v, '?')}"})
    return pd.DataFrame(rows)
