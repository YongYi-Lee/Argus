import pytest

from lolstats import fake, stats
from lolstats.db import Cache
from lolstats.riot import KeyInvalid, NotFound, RateLimiter, RiotClient, parse_riot_id


class Clock:
    def __init__(self):
        self.t = 0.0
        self.slept = 0.0

    def now(self):
        return self.t

    def sleep(self, s):
        self.t += s
        self.slept += s


def test_rate_limiter_respects_both_windows():
    c = Clock()
    lim = RateLimiter(clock=c.now, sleep=c.sleep)
    for _ in range(20):
        lim.acquire()
    assert c.slept == 0
    lim.acquire()                 # 第 21 次要等 ~1 秒
    assert 0.9 < c.slept < 1.2
    for _ in range(79):
        lim.acquire()             # 共 100 次
    before = c.t
    lim.acquire()                 # 第 101 次要等到 2 分鐘視窗滑過
    assert c.t - before > 100
    assert lim.remaining_2min() >= 0


def test_parse_riot_id():
    assert parse_riot_id("Faker#KR1") == ("Faker", "KR1")
    assert parse_riot_id("名字 有空格#TW2") == ("名字 有空格", "TW2")
    assert parse_riot_id("abc") == ("abc", "TW2")


class Resp:
    def __init__(self, code, body=None, headers=None):
        self.status_code, self._b, self.headers, self.text = code, body, headers or {}, ""

    def json(self):
        return self._b


class Session:
    def __init__(self, responses):
        self.responses = list(responses)
        self.urls = []

    def get(self, url, params=None, headers=None, timeout=None):
        self.urls.append(url)
        return self.responses.pop(0)


def client(tmp_path, responses, key="RGAPI-x"):
    c = Clock()
    return RiotClient(key, "tw2", "sea", "asia", Cache(tmp_path / "db.sqlite"),
                      RateLimiter(clock=c.now, sleep=c.sleep), Session(responses))


def test_routing_and_cache(tmp_path):
    m = fake.make_match(1)
    cl = client(tmp_path, [Resp(200, m)])
    assert cl.match("TW2_1001")["metadata"]["matchId"] == "TW2_1001"
    assert cl.http.urls[0] == "https://sea.api.riotgames.com/lol/match/v5/matches/TW2_1001"
    cl.match("TW2_1001")          # 第二次走快取，不再打 API
    assert len(cl.http.urls) == 1


def test_errors_and_429_retry(tmp_path):
    cl = client(tmp_path, [Resp(429, headers={"Retry-After": "2"}), Resp(200, {"puuid": "p"})])
    assert cl.account_by_riot_id("a b", "TW2")["puuid"] == "p"
    assert cl.http.urls[-1].startswith("https://asia.api.riotgames.com/riot/account/v1/accounts/by-riot-id/a%20b/TW2")
    with pytest.raises(KeyInvalid):
        client(tmp_path, [Resp(403)]).summoner("p")
    with pytest.raises(NotFound):
        client(tmp_path, [Resp(404)]).summoner("p")
    assert client(tmp_path, [Resp(404)]).active_game("p") is None
    with pytest.raises(KeyInvalid):
        client(tmp_path, [], key="").summoner("p")


def test_stats_pipeline():
    sd = fake.static_data()
    ms = [fake.make_match(i) for i in range(30)]
    df = stats.my_rows(ms, fake.ME)
    assert len(df) == 30
    s = stats.summary(df)
    assert 0 <= s["winrate"] <= 1 and s["games"] == 30
    ct = stats.champion_table(df, sd)
    assert ct["場數"].sum() == 30 and set(ct.columns) >= {"英雄", "勝率", "KDA"}
    cid = ct["champion_id"].iloc[0]
    it = stats.item_table(df, sd, cid)
    assert not it.empty and set(it["item_id"]) <= {k for k, v in fake.ITEMS.items() if v[1]}
    rp = stats.rune_pages(df, cid)
    assert rp["場數"].sum() == ct["場數"].iloc[0]
    best = stats.best_rune_page(df, cid, min_games=1)
    assert len(best["perks"]) == 6 and len(best["shards"]) == 3
    assert not stats.spell_table(df, sd, cid).empty


def test_timeline_functions():
    sd = fake.static_data()
    m = fake.make_match(3)
    tl = fake.make_timeline(m)
    gc = stats.gold_curve(m, tl)
    assert len(gc) == len(tl["info"]["frames"]) and (gc["經濟差"] == gc["藍方"] - gc["紅方"]).all()
    ev = stats.key_events(m, tl, sd)
    assert {"擊殺", "野怪", "建築"} <= set(ev["事件"])
    # 中路塔被摧毀的是紅方（teamId 200）→ 功勞算藍方
    assert ev[ev["事件"] == "建築"]["隊伍"].iloc[0] == "藍"
    assert len(stats.build_order(tl, 1, sd)) == 3


def test_cache_queries(tmp_path):
    cache = Cache(tmp_path / "x.db")
    for i in range(10):
        cache.put_match(fake.make_match(i))
    assert cache.count_for(fake.ME) == 10
    aram = cache.matches_for(fake.ME, [450])
    assert aram and all(m["info"]["queueId"] == 450 for m in aram)
    times = [m["info"]["gameCreation"] for m in cache.matches_for(fake.ME)]
    assert times == sorted(times, reverse=True)


def test_arena():
    sd = fake.static_data()
    ms = [fake.make_arena_match(i) for i in range(8)]
    df = stats.my_rows(ms, fake.ME)
    assert len(df) == 8 and (df["placement"] > 0).all()
    assert (df["win"] == (df["placement"] <= 3)).all()
    s = stats.summary(df)
    assert 1 <= s["avg_placement"] <= 6
    ct = stats.champion_table(df, sd)
    assert "平均名次" in ct.columns
    cid = ct["champion_id"].iloc[0]
    assert stats.item_table(df, sd, cid).empty        # 政策：競技場不顯示裝備勝率
    assert stats.rune_pages(df, cid).empty            # 競技場沒有符文
    assert stats.best_rune_page(df, cid) is None
    # 參戰率只算同小隊（3 人）
    m = ms[0]
    me = stats.find_participant(m, fake.ME)
    mates = [p for p in m["info"]["participants"] if p["playerSubteamId"] == me["playerSubteamId"]]
    tk = sum(p["kills"] for p in mates)
    assert abs(df.iloc[[r == m["metadata"]["matchId"] for r in df["match_id"]]]["kp"].iloc[0] - (me["kills"] + me["assists"]) / tk) < 1e-9


def test_lcu_import(tmp_path):
    from lolstats.lcu_import import convert, import_history
    cache = Cache(tmp_path / "l.db")
    res = import_history(fake.FakeLCU(6), cache)
    assert res["scanned"] == 7 and res["imported"] == 6 and res["skipped_api"] == 1
    assert import_history(fake.FakeLCU(6), cache)["imported"] == 0          # 重複匯入會跳過
    m = cache.get_match("TW2_5003")
    assert m["source"] == "lcu" and len(m["info"]["participants"]) == 10
    df = stats.my_rows(cache.matches_for(fake.ME), fake.ME)
    assert len(df) == 6 and (df["source"] == "lcu").all()
    r = df.iloc[0]
    assert len(r["rune_perks"]) == 6 and r["rune_primary"] == 8100 and r["rune_shards"] == [5008, 5008, 5011]
    sd = fake.static_data()
    cid = df["champion_id"].iloc[0]
    assert stats.item_table(df, sd, cid).empty                              # Mayhem 不出裝備勝率
    assert not stats.rune_pages(df, cid).empty
    g = fake.make_lcu_game(0)
    c = convert(g)
    me = c["info"]["participants"][0]
    assert me["riotIdGameName"] == "我自己" and me["kills"] == g["participants"][0]["stats"]["kills"]
    assert me["playerAugment1"] == 101


def test_lcu_puuid_remap_and_no_paging(tmp_path):
    from lolstats.lcu_import import import_history
    cache = Cache(tmp_path / "r.db")
    # 先用原始 PUUID 匯入（模擬舊版）
    import_history(fake.FakeLCU(30), cache)
    assert cache.count_for(fake.ME) == 30
    # 新版：帶 puuid_map，舊資料會被改成 API 版 PUUID
    api = "API-ENCRYPTED-PUUID"
    res = import_history(fake.FakeLCU(30, no_paging=True), cache, max_games=200, puuid_map={fake.ME: api})
    assert res["scanned"] == 20                       # 不分頁 → 不會重複算成 200
    df = stats.my_rows(cache.matches_for(api), api)
    assert len(df) == 30 and (df["source"] == "lcu").all()


def test_config_roundtrip(tmp_path, monkeypatch):
    from lolstats import config
    monkeypatch.setattr(config, "ENV_PATH", tmp_path / ".env")
    monkeypatch.delenv("DEFAULT_RIOT_ID", raising=False)
    (tmp_path / ".env").write_text("LOL_DIR=C:\\\\Riot Games\\\\League of Legends\n", encoding="utf-8")
    config.save("DEFAULT_RIOT_ID", "闇魔陰帝#CCC")
    monkeypatch.delenv("DEFAULT_RIOT_ID", raising=False)   # 確認是從檔案讀回來
    assert config.load().default_riot_id == "闇魔陰帝#CCC"


def test_claim_by_riot_id(tmp_path):
    from lolstats.lcu_import import claim, import_history
    cache = Cache(tmp_path / "c.db")
    import_history(fake.FakeLCU(5), cache)                 # 存成原始 PUUID
    assert claim(cache, "API-X", "我自己", "tw2") == 5      # 大小寫不同也認得
    assert claim(cache, "API-X", "我自己", "TW2") == 0      # 已認領過
    assert len(stats.my_rows(cache.matches_for("API-X"), "API-X")) == 5


def test_augments():
    sd = fake.static_data()
    assert sd.aug_icon(101) == ("https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global/default/"
                                "assets/ux/cherry/augments/icons/eureka_small.png")
    assert sd.aug_rarity(101) == "稜彩" and sd.aug_name(999).startswith("海克斯")
    from lolstats.lcu_import import convert
    ms = [convert(fake.make_lcu_game(i)) for i in range(5)]
    df = stats.my_rows(ms, fake.ME)
    assert df["augments"].iloc[0] == [101, 202]
    at = stats.augment_table(df, sd)
    assert set(at["aug_id"]) == {101, 202} and "勝率" not in at.columns   # 政策：不算海克斯勝率


def test_lcu_raw_timeline_fullstats(tmp_path):
    from lolstats.lcu_import import import_history
    cache = Cache(tmp_path / "t.db")
    res = import_history(fake.FakeLCU(3), cache)
    assert res["timelines"] == 3
    m = cache.get_match("TW2_5001")
    assert "raw" in m and m["info"]["participants"][0]["totalHeal"] == 5000
    tl = cache.get_timeline("TW2_5001")
    assert len(stats.gold_curve(m, tl)) > 5 and len(stats.build_order(tl, 1, fake.static_data())) == 1
    fs = stats.full_stats(m, fake.static_data())
    assert "治療量" in fs.index and "自身減免傷害" in fs.index and fs.shape[1] == 10
    # 舊版匯入（沒有 raw）會自動補抓
    old = dict(m); old.pop("raw"); cache.put_match(old)
    assert import_history(fake.FakeLCU(3), cache)["imported"] == 1


def test_blame_flags_feeder_on_losing_team():
    m = fake.make_match(1)
    ps = m["info"]["participants"]
    for p in ps:   # 統一數據，只讓 3 號（藍方）明顯拖垮
        p.update(kills=5, deaths=5, assists=8, totalDamageDealtToChampions=20000, totalDamageTaken=20000)
        p["win"] = p["teamId"] == 200
    ps[2].update(kills=0, deaths=14, assists=2, totalDamageDealtToChampions=4000, totalDamageTaken=6000)
    b = stats.blame(m)
    blue = b[b["team_id"] == 100].set_index("participant_id")
    assert blue.loc[3, "tag"] == "戰犯"
    assert blue.loc[3, "score"] < stats.BLAME_FLOOR
    assert any("死 14 次" in c for c in blue.loc[3, "cons"])
    red = b[b["team_id"] == 200]
    assert "戰犯" not in red["tag"].values and (red["tag"] == "MVP").sum() == 1


def test_blame_rift_roles_and_timeline():
    m = fake.make_match(0)   # CLASSIC
    roles = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY"] * 2
    for p, r in zip(m["info"]["participants"], roles):
        p["teamPosition"] = r
    tl = fake.make_timeline(m)
    b = stats.blame(m, tl)
    assert len(b) == 10 and b["score"].ge(0).all()
    assert set(b["tag"]) <= {"", "MVP", "盡力了", "戰犯", "躺贏"}
    for _, g in b.groupby("team_id"):
        assert (g["tag"].isin(["MVP", "盡力了"])).sum() == 1


def test_blame_skips_arena():
    assert stats.blame(fake.make_arena_match(0)).empty


def test_blame_counts_heals_and_shields():
    m = fake.make_match(1)
    ps = m["info"]["participants"]
    for p in ps:
        p.update(kills=5, deaths=5, assists=8, totalDamageDealtToChampions=20000, totalDamageTaken=20000,
                 totalHealsOnTeammates=0, totalDamageShieldedOnTeammates=0)
        p["win"] = p["teamId"] == 200
    ps[2].update(kills=0, assists=20, totalDamageDealtToChampions=5000,
                 totalHealsOnTeammates=12000, totalDamageShieldedOnTeammates=15000)
    b = stats.blame(m).set_index("participant_id")
    assert b.loc[3, "tag"] != "戰犯" and b.loc[3, "score"] >= 100
    assert any("補血+護盾" in x for x in b.loc[3, "pros"])
    # 客戶端資料：只有 totalHeal / totalUnitsHealed → 估計
    assert stats._ally_support({"totalHeal": 10000, "totalUnitsHealed": 5}) == (5000, True)
    assert stats._ally_support({"totalHeal": 10000, "totalUnitsHealed": 1}) == (0, True)


def _mayhem(i, healer_cid=None):
    m = fake.make_match(i)
    m["info"].update(queueId=stats.MAYHEM, gameMode="KIWI", gameDuration=1200)
    for p in m["info"]["participants"]:
        p.update(kills=6, deaths=6, assists=12, totalDamageDealtToChampions=30000, totalDamageTaken=25000,
                 timeCCingOthers=10, totalHeal=2000, totalUnitsHealed=1)
        p["win"] = p["teamId"] == 200
    if healer_cid is not None:   # 1 號固定是補師：傷害低、補很多
        m["info"]["participants"][0].update(championId=healer_cid, totalDamageDealtToChampions=8000,
                                            totalHeal=40000, totalUnitsHealed=5)
    return m


def test_blame_vs_champion_baseline():
    HEAL = 9999
    hist = [_mayhem(i, HEAL) for i in range(20)]
    base = stats.champion_baseline(hist, lambda c: "Support" if c == HEAL else "Mage")
    m = _mayhem(99, HEAL)
    m["info"]["participants"][2].update(deaths=15, kills=1, assists=3, totalDamageDealtToChampions=9000)
    b = stats.blame(m, baseline=base).set_index("participant_id")
    assert b["base_n"].notna().all()
    assert b.loc[1, "tag"] != "戰犯" and 90 <= b.loc[1, "score"] <= 115   # 補師照平常打 → 約 100，不因傷害低被罵
    assert b.loc[3, "tag"] == "戰犯"
    assert any("平常" in c for c in b.loc[3, "cons"])
    # 這場自己在比較資料裡時要扣掉自己
    base2 = stats.champion_baseline(hist + [m], lambda c: "Mage")
    assert stats.blame(m, baseline=base2).set_index("participant_id").loc[3, "tag"] == "戰犯"


def test_blame_same_champion_different_builds():
    MILIO = 902
    build = lambda items: "輔助" if 6617 in items else ("AP" if 3089 in items else "")   # noqa: E731

    def game(i, ap: bool):
        m = _mayhem(i)
        p = m["info"]["participants"][0]
        p.update(championId=MILIO, item0=3089 if ap else 6617)
        if ap:   # AP 米里歐：傷害高、不補
            p.update(totalDamageDealtToChampions=45000, totalHeal=1000, totalUnitsHealed=1)
        else:    # 輔助米里歐：傷害低、補很多
            p.update(totalDamageDealtToChampions=8000, totalHeal=40000, totalUnitsHealed=5)
        return m

    hist = [game(i, ap=i % 2 == 0) for i in range(20)]
    base = stats.champion_baseline(hist, lambda c: "Support" if c == MILIO else "Mage", build)
    for ap in (True, False):   # 照各自打法平常的樣子打 → 都不該被當戰犯
        b = stats.blame(game(99, ap), baseline=base).set_index("participant_id")
        assert b.loc[1, "build"] == ("AP" if ap else "輔助")
        assert b.loc[1, "tag"] != "戰犯" and b.loc[1, "score"] >= 85, (ap, b.loc[1].to_dict())
    # 出 AP 卻打出輔助的傷害 → 要被罵
    m = game(98, ap=True)
    m["info"]["participants"][0].update(totalDamageDealtToChampions=9000)
    b = stats.blame(m, baseline=base).set_index("participant_id")
    assert b.loc[1, "tag"] == "戰犯" and any("（AP）" in c for c in b.loc[1, "cons"])
