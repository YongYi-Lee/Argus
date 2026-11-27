"""從 LoL 客戶端（LCU）匯入對局紀錄，補官方 API 拿不到的模式（例如 ARAM: Mayhem）。

客戶端對局紀錄是舊版（類 match-v4）格式，這裡轉成 match-v5 的形狀，存進同一個快取，
其他頁面就能直接用。端點與欄位依社群文件 / 訓練資料，未實機驗證。
"""
from __future__ import annotations

from typing import Callable

from .db import Cache

# 官方 API 拿得到的佇列：這些用 API 同步（資料較完整），客戶端匯入時跳過
API_QUEUES = {400, 420, 430, 440, 450, 480, 490, 700, 900, 1700, 1740, 1750, 1900}


def convert(game: dict, puuid_map: dict[str, str] | None = None) -> dict:
    """客戶端 /lol-match-history/v1/games/{id} → match-v5 形狀。

    客戶端給的是原始 PUUID，官方 API 給的是「每把 key 各自加密」的 PUUID，兩者不同。
    puuid_map 把原始 → API 版，讓匯入的對局跟 API 抓的對到同一個人。
    """
    puuid_map = puuid_map or {}
    ident = {pi["participantId"]: pi.get("player", {}) for pi in game.get("participantIdentities", [])}
    participants, puuids = [], []
    for p in game.get("participants", []):
        s = p.get("stats", {})
        pl = ident.get(p.get("participantId"), {})
        puuid = puuid_map.get(pl.get("puuid", ""), pl.get("puuid", ""))
        puuids.append(puuid)
        perks = [s.get(f"perk{i}", 0) for i in range(6)]
        participants.append({
            **{k: v for k, v in s.items() if not k.startswith("perk") and not k.startswith("statPerk")},  # 全部原始數據
            "participantId": p.get("participantId"),
            "puuid": puuid,
            "riotIdGameName": pl.get("gameName") or pl.get("summonerName", ""),
            "riotIdTagline": pl.get("tagLine", ""),
            "teamId": p.get("teamId"),
            "championId": p.get("championId"),
            "summoner1Id": p.get("spell1Id", 0),
            "summoner2Id": p.get("spell2Id", 0),
            "win": bool(s.get("win")),
            "champLevel": s.get("champLevel", 0),
            "kills": s.get("kills", 0), "deaths": s.get("deaths", 0), "assists": s.get("assists", 0),
            "totalMinionsKilled": s.get("totalMinionsKilled", 0),
            "neutralMinionsKilled": s.get("neutralMinionsKilled", 0),
            "totalDamageDealtToChampions": s.get("totalDamageDealtToChampions", 0),
            "totalDamageTaken": s.get("totalDamageTaken", 0),
            "goldEarned": s.get("goldEarned", 0),
            "visionScore": s.get("visionScore", 0),
            "largestMultiKill": s.get("largestMultiKill", 0),
            "gameEndedInEarlySurrender": bool(s.get("gameEndedInEarlySurrender")),
            **{f"item{i}": s.get(f"item{i}", 0) for i in range(7)},
            **({"playerSubteamId": s["playerSubteamId"]} if s.get("playerSubteamId") else {}),
            **({"placement": s["subteamPlacement"]} if s.get("subteamPlacement") else {}),
            **{f"playerAugment{i}": s.get(f"playerAugment{i}", 0) for i in range(1, 7) if f"playerAugment{i}" in s},
            "perks": {
                "statPerks": {"offense": s.get("statPerk0", 0), "flex": s.get("statPerk1", 0), "defense": s.get("statPerk2", 0)},
                "styles": [
                    {"description": "primaryStyle", "style": s.get("perkPrimaryStyle", 0),
                     "selections": [{"perk": x} for x in perks[:4] if x]},
                    {"description": "subStyle", "style": s.get("perkSubStyle", 0),
                     "selections": [{"perk": x} for x in perks[4:] if x]},
                ],
            },
        })
    platform = game.get("platformId", "TW2")
    return {
        "metadata": {"matchId": f"{platform}_{game['gameId']}", "participants": puuids},
        "info": {
            "gameCreation": game.get("gameCreation", 0),
            "gameDuration": game.get("gameDuration", 0),     # 客戶端是秒
            "gameEndTimestamp": game.get("gameCreation", 0) + game.get("gameDuration", 0) * 1000,
            "queueId": game.get("queueId", 0),
            "gameMode": game.get("gameMode", ""),
            "mapId": game.get("mapId", 0),
            "gameVersion": game.get("gameVersion", ""),
            "platformId": platform,
            "participants": participants,
        },
        "source": "lcu",
        "raw": game,          # 客戶端原始資料整份保留，之後要新欄位不用重抓
    }


def convert_timeline(tl: dict) -> dict | None:
    """客戶端時間軸（類 match-v4）→ 跟 match-v5 timeline 一樣的 {'info': {'frames': [...]}}。"""
    frames = (tl or {}).get("frames")
    if not frames:
        return None
    out = []
    for fr in frames:
        pfs = fr.get("participantFrames") or {}
        if isinstance(pfs, list):   # 有的版本是 list
            pfs = {str(x.get("participantId")): x for x in pfs}
        out.append({"timestamp": fr.get("timestamp", 0), "events": fr.get("events") or [],
                    "participantFrames": {str(k): v for k, v in pfs.items()}})
    return {"info": {"frames": out}, "source": "lcu"}


def remap(match: dict, puuid_map: dict[str, str]) -> dict:
    """已匯入的對局，把原始 PUUID 換成 API 版（修正舊資料）。"""
    md = match["metadata"]
    md["participants"] = [puuid_map.get(p, p) for p in md["participants"]]
    for p in match["info"]["participants"]:
        p["puuid"] = puuid_map.get(p.get("puuid", ""), p.get("puuid", ""))
    return match


def claim(cache: Cache, api_puuid: str, game_name: str, tag: str) -> int:
    """用 Riot ID 認領客戶端匯入的對局：同名同標籤、但 PUUID 是原始版的，改成 API 版。回傳修正場數。"""
    want = (game_name.strip().lower(), tag.strip().lower())
    fixed = 0
    for m in cache.lcu_matches():
        for p in m["info"]["participants"]:
            if ((p.get("riotIdGameName") or "").strip().lower(), (p.get("riotIdTagline") or "").strip().lower()) == want \
                    and p.get("puuid") != api_puuid:
                cache.put_match(remap(m, {p["puuid"]: api_puuid}))
                fixed += 1
                break
    return fixed


def import_history(lcu, cache: Cache, max_games: int = 200, include_api_queues: bool = False,
                   progress: Callable[[int, int], None] | None = None,
                   puuid_map: dict[str, str] | None = None, raw_puuid: str | None = None) -> dict:
    """把客戶端對局紀錄匯入快取。回傳 {'scanned','imported','skipped_api','by_mode','oldest'}。"""
    puuid_map = puuid_map or {}
    summaries: list[dict] = []
    seen: set = set()
    page = 20
    beg = 0
    while beg < max_games:
        batch = lcu.match_history(beg, min(beg + page, max_games), puuid=raw_puuid)
        new = [g for g in batch if g.get("gameId") not in seen]
        if not new:          # 客戶端不分頁時會一直回同一批 → 停
            break
        seen.update(g.get("gameId") for g in new)
        summaries += new
        if len(batch) < page:
            break
        beg += page

    # 修正之前用原始 PUUID 存進去的對局
    if puuid_map:
        for raw, api in puuid_map.items():
            for m in cache.matches_for(raw):
                if m.get("source") == "lcu":
                    cache.put_match(remap(m, puuid_map))

    result = {"scanned": len(summaries), "imported": 0, "skipped_api": 0, "by_mode": {},
              "oldest": min((g.get("gameCreation", 0) for g in summaries), default=0)}
    todo = []
    for g in summaries:
        q = g.get("queueId", 0)
        key = f"{g.get('gameMode', '?')} / 佇列 {q}"
        result["by_mode"][key] = result["by_mode"].get(key, 0) + 1
        if q in API_QUEUES and not include_api_queues:
            result["skipped_api"] += 1
            continue
        mid = f"{g.get('platformId', 'TW2')}_{g['gameId']}"
        old = cache.get_match(mid)
        if old is not None and "raw" in old and cache.get_timeline(mid) is not None:
            continue                      # 已有完整資料
        todo.append(g)
    result["timelines"] = 0
    for i, g in enumerate(todo):
        full = lcu.game(g["gameId"])
        m = convert(full, puuid_map)
        cache.put_match(m)
        mid = m["metadata"]["matchId"]
        if cache.get_timeline(mid) is None and hasattr(lcu, "game_timeline"):
            tl = convert_timeline(lcu.game_timeline(g["gameId"]))
            if tl:
                cache.put_timeline(mid, tl)
                result["timelines"] += 1
        result["imported"] += 1
        if progress:
            progress(i + 1, len(todo))
    return result
