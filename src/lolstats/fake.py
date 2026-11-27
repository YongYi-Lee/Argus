"""示範 / 測試用假資料（LOLSTATS_FAKE=1）。結構照 match-v5 / timeline / spectator-v5，不打任何 API。"""
from __future__ import annotations

import random

from .db import Cache
from .ddragon import StaticData
from .riot import NotFound

ME = "puuid-me"
CHAMPS = {1: ("Annie", "安妮"), 22: ("Ashe", "艾希"), 103: ("Ahri", "阿璃"), 222: ("Jinx", "吉茵珂絲"),
          86: ("Garen", "蓋倫"), 99: ("Lux", "拉克絲"), 157: ("Yasuo", "犽宿"), 412: ("Thresh", "瑟雷西")}
ITEMS = {3089: ("死亡之帽", True), 3157: ("中婭沙漏", True), 3031: ("無盡之刃", True), 3006: ("狂戰士脛甲", True),
         3020: ("法師之靴", True), 6655: ("路登回聲", True), 1056: ("多蘭之戒", False), 2003: ("治療藥水", False)}
STYLES = {8100: "主宰", 8200: "巫術", 8000: "精密"}
PERKS = {8112: "電刑", 8139: "嗜血", 8138: "眼球收集器", 8135: "寶物獵人",
         8214: "召喚艾莉", 8226: "法力流系帶", 8210: "超然", 8237: "灼燒",
         8005: "強攻", 9111: "凱旋", 9104: "傳奇：連斬", 8014: "致命一擊"}
TREES = {8100: [8112, 8139, 8138, 8135], 8200: [8214, 8226, 8210, 8237], 8000: [8005, 9111, 9104, 8014]}


def static_data() -> StaticData:
    sd = StaticData(version="99.1.1")
    sd.champions = {k: {"id": v[0], "name": v[1]} for k, v in CHAMPS.items()}
    sd.items = {k: {"name": v[0], "completed": v[1]} for k, v in ITEMS.items()}
    sd.styles = {k: {"name": v, "icon": f"perk-images/Styles/{k}.png"} for k, v in STYLES.items()}
    sd.perks = {k: {"name": v, "icon": f"perk-images/{k}.png"} for k, v in PERKS.items()}
    sd.augments = {101: {"name": "靈光一閃", "rarity": "kPrismatic", "icon": "/lol-game-data/assets/ASSETS/UX/Cherry/Augments/Icons/Eureka_small.png"},
                   202: {"name": "飲血", "rarity": "kSilver", "icon": "/lol-game-data/assets/ASSETS/UX/Cherry/Augments/Icons/GoreDrink_small.png"}}
    sd.spells = {4: {"id": "SummonerFlash", "name": "閃現"}, 14: {"id": "SummonerDot", "name": "點燃"},
                 32: {"id": "SummonerSnowball", "name": "標記"}}
    return sd


def _participant(rng, pid, puuid, team, win, champ, name):
    k, d, a = rng.randint(0, 15), rng.randint(0, 12), rng.randint(0, 25)
    prim, sub = rng.sample(list(TREES), 2)
    return {
        "participantId": pid, "puuid": puuid, "teamId": team, "win": win, "championId": champ,
        "riotIdGameName": name, "riotIdTagline": "TW2", "champLevel": rng.randint(12, 18),
        "kills": k, "deaths": d, "assists": a, "totalMinionsKilled": rng.randint(40, 250),
        "neutralMinionsKilled": rng.randint(0, 30), "totalDamageDealtToChampions": rng.randint(8000, 60000),
        "totalDamageTaken": rng.randint(10000, 50000), "goldEarned": rng.randint(8000, 18000),
        "visionScore": rng.randint(0, 40), "largestMultiKill": rng.randint(1, 3),
        **{f"item{i}": rng.choice(list(ITEMS) + [0]) for i in range(6)}, "item6": 3340,
        "summoner1Id": 4, "summoner2Id": rng.choice([14, 32]),
        "teamPosition": "", "gameEndedInEarlySurrender": False,
        "perks": {
            "statPerks": {"offense": 5008, "flex": 5008, "defense": 5011},
            "styles": [
                {"description": "primaryStyle", "style": prim,
                 "selections": [{"perk": p} for p in TREES[prim]]},
                {"description": "subStyle", "style": sub,
                 "selections": [{"perk": p} for p in TREES[sub][1:3]]},
            ],
        },
    }


def make_match(i: int) -> dict:
    rng = random.Random(i)
    mid = f"TW2_{1000 + i}"
    blue_win = rng.random() < 0.5
    queue = 450 if i % 3 else 420
    puuids = [ME] + [f"puuid-{i}-{j}" for j in range(1, 10)]
    champs = rng.sample(list(CHAMPS), 8) + [rng.choice(list(CHAMPS))] * 2
    parts = []
    for j, pu in enumerate(puuids):
        team = 100 if j < 5 else 200
        name = "我自己" if pu == ME else f"路人{i}-{j}"
        parts.append(_participant(rng, j + 1, pu, team, blue_win == (team == 100), champs[j], name))
    return {
        "metadata": {"matchId": mid, "participants": puuids},
        "info": {"gameCreation": 1795000000000 + i * 3_600_000, "gameEndTimestamp": 1, "gameDuration": rng.randint(900, 2100),
                 "queueId": queue, "gameMode": "ARAM" if queue == 450 else "CLASSIC", "gameVersion": "15.23.1",
                 "participants": parts},
    }


def make_timeline(match: dict) -> dict:
    rng = random.Random(match["metadata"]["matchId"])
    frames, gold = [], {p["participantId"]: 500 for p in match["info"]["participants"]}
    minutes = match["info"]["gameDuration"] // 60
    for m in range(minutes + 1):
        for pid in gold:
            gold[pid] += rng.randint(250, 500)
        events = []
        if m and m % 3 == 0:
            events.append({"type": "CHAMPION_KILL", "timestamp": m * 60000, "killerId": rng.randint(1, 10), "victimId": rng.randint(1, 10)})
        if m == 6:
            events.append({"type": "ELITE_MONSTER_KILL", "timestamp": m * 60000, "killerTeamId": 100, "monsterType": "DRAGON", "monsterSubType": "FIRE_DRAGON"})
        if m == 10:
            events.append({"type": "BUILDING_KILL", "timestamp": m * 60000, "teamId": 200, "buildingType": "TOWER_BUILDING", "laneType": "MID_LANE"})
        if m in (8, 15, 20):
            events.append({"type": "ITEM_PURCHASED", "timestamp": m * 60000, "participantId": 1, "itemId": rng.choice([3089, 3157, 6655])})
        frames.append({"timestamp": m * 60000, "events": events,
                       "participantFrames": {str(k): {"totalGold": v} for k, v in gold.items()}})
    return {"info": {"frames": frames}}


class FakeClient:
    N = 60

    def __init__(self, cache: Cache):
        self.cache = cache
        ms = [make_match(i) for i in range(self.N)] + [make_arena_match(i) for i in range(10)]
        self.matches = {m["metadata"]["matchId"]: m for m in ms}
        from .lcu_import import import_history
        import_history(FakeLCU(), cache)   # 模擬已從客戶端匯入過 Mayhem

    def account_by_riot_id(self, name, tag):
        if name == "不存在":
            raise NotFound(404, "x")
        return {"puuid": ME, "gameName": name, "tagLine": tag}

    def account_by_puuid(self, puuid):
        return {"puuid": puuid, "gameName": "路人", "tagLine": "TW2"}

    def summoner(self, puuid):
        return {"profileIconId": 1, "summonerLevel": 321}

    def league(self, puuid):
        return [{"queueType": "RANKED_SOLO_5x5", "tier": "EMERALD", "rank": "II", "leaguePoints": 42, "wins": 60, "losses": 55}]

    def match_ids(self, puuid, start=0, count=20, queue=None):
        ids = sorted(self.matches, key=lambda x: -self.matches[x]["info"]["gameCreation"])
        if queue:
            ids = [i for i in ids if self.matches[i]["info"]["queueId"] == queue]
        return ids[start:start + count]

    def match(self, mid):
        if (m := self.cache.get_match(mid)) is not None and mid not in self.matches:
            return m
        if mid not in self.matches:
            raise NotFound(404, "x")
        self.cache.put_match(self.matches[mid])
        return self.matches[mid]

    def timeline(self, mid):
        return make_timeline(self.match(mid))

    def recent_matches(self, puuid, count=20, queue=None, progress=None):
        return [self.match(m) for m in self.match_ids(puuid, 0, count, queue)]

    def sync(self, puuid, total, queue=None, progress=None):
        ids = self.match_ids(puuid, 0, total, queue)
        missing = [m for m in ids if not self.cache.has_match(m)]
        for i, m in enumerate(missing):
            self.match(m)
            if progress:
                progress(i + 1, len(missing), len(ids))
        return len(missing)

    def active_game(self, puuid):
        m = make_match(0)
        return {"gameQueueConfigId": 450, "gameMode": "ARAM", "gameLength": 125,
                "bannedChampions": [],
                "participants": [{"puuid": p["puuid"], "riotId": f"{p['riotIdGameName']}#TW2", "teamId": p["teamId"],
                                  "championId": p["championId"], "spell1Id": 4, "spell2Id": 32,
                                  "perks": {"perkIds": [8112]}} for p in m["info"]["participants"]]}


def make_arena_match(i: int) -> dict:
    """競技場：18 人、6 隊 × 3，前 3 名 win=True，沒有符文。"""
    rng = random.Random(10_000 + i)
    mid = f"TW2_{9000 + i}"
    puuids = [ME] + [f"puuid-a{i}-{j}" for j in range(1, 18)]
    places = list(range(1, 7))
    rng.shuffle(places)
    parts = []
    for j, pu in enumerate(puuids):
        sub = j // 3 + 1
        place = places[sub - 1]
        p = _participant(rng, j + 1, pu, 100 if place <= 3 else 200, place <= 3,
                         rng.choice(list(CHAMPS)), "我自己" if pu == ME else f"競技{i}-{j}")
        p.update(playerSubteamId=sub, placement=place, perks={"statPerks": {}, "styles": [{"style": 0, "selections": []}]})
        parts.append(p)
    return {
        "metadata": {"matchId": mid, "participants": puuids},
        "info": {"gameCreation": 1795100000000 + i * 3_600_000, "gameEndTimestamp": 1, "gameDuration": 1400,
                 "queueId": 1750, "gameMode": "CHERRY", "mapId": 30, "gameVersion": "16.23.1", "participants": parts},
    }


def make_lcu_game(i: int) -> dict:
    """客戶端對局紀錄格式（類 match-v4）的假資料，模擬官方 API 拿不到的模式。"""
    rng = random.Random(20_000 + i)
    blue_win = rng.random() < 0.5
    parts, idents = [], []
    for j in range(10):
        pid = j + 1
        team = 100 if j < 5 else 200
        puuid = ME if j == 0 else f"puuid-l{i}-{j}"
        idents.append({"participantId": pid, "player": {"puuid": puuid, "gameName": "我自己" if j == 0 else f"混亂{i}-{j}", "tagLine": "TW2"}})
        parts.append({"participantId": pid, "teamId": team, "championId": rng.choice(list(CHAMPS)), "spell1Id": 4, "spell2Id": 32,
                      "stats": {"win": blue_win == (team == 100), "kills": rng.randint(0, 20), "deaths": rng.randint(0, 15),
                                "assists": rng.randint(0, 30), "champLevel": 18, "totalMinionsKilled": rng.randint(20, 80),
                                "neutralMinionsKilled": 0, "totalDamageDealtToChampions": rng.randint(20000, 80000),
                                "goldEarned": rng.randint(10000, 20000), "visionScore": 0, "largestMultiKill": 2,
                                **{f"item{k}": rng.choice(list(ITEMS)) for k in range(6)}, "item6": 2052,
                                "perk0": 8112, "perk1": 8139, "perk2": 8138, "perk3": 8135, "perk4": 8226, "perk5": 8210,
                                "perkPrimaryStyle": 8100, "perkSubStyle": 8200, "statPerk0": 5008, "statPerk1": 5008, "statPerk2": 5011,
                                "playerAugment1": 101, "playerAugment2": 202,
                                "physicalDamageDealtToChampions": 1000, "totalHeal": 5000, "damageSelfMitigated": 7000,
                                "timeCCingOthers": 12, "doubleKills": 1, "firstBloodKill": False}})
    return {"gameId": 5000 + i, "platformId": "TW2", "gameCreation": 1795600000000 + i * 3_600_000, "gameDuration": 1100,
            "queueId": 2400, "gameMode": "FAKEMAYHEM", "mapId": 12, "gameVersion": "16.23.1",
            "participants": parts, "participantIdentities": idents}


class FakeLCU:
    def __init__(self, n=6, no_paging=False):
        self.no_paging = no_paging
        self.games = {g["gameId"]: g for g in (make_lcu_game(i) for i in range(n))}
        # 一場官方 API 拿得到的模式（單雙排），匯入時應被跳過
        self.games[1] = {"gameId": 1, "platformId": "TW2", "queueId": 420, "gameMode": "CLASSIC"}

    def match_history(self, beg=0, end=20, puuid=None):
        if self.no_paging:            # 模擬客戶端忽略分頁參數、永遠回同一批
            return list(self.games.values())[:20]
        return list(self.games.values())[beg:end]

    def game(self, gid):
        return self.games[gid]

    def game_timeline(self, gid):
        g = self.games[gid]
        frames = []
        for m in range(g.get("gameDuration", 600) // 60 + 1):
            frames.append({"timestamp": m * 60000,
                           "participantFrames": {str(i): {"participantId": i, "totalGold": 500 + m * (300 + i * 10)}
                                                 for i in range(1, 11)},
                           "events": [{"type": "ITEM_PURCHASED", "timestamp": m * 60000, "participantId": 1, "itemId": 3089}]
                           if m == 5 else []})
        return {"frames": frames}
