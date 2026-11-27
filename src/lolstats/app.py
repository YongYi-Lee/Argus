"""Streamlit 介面。啟動：uv run lol-stats（或 run.bat）。"""
from __future__ import annotations

import html
import importlib
import os
import sys
import time
from datetime import datetime
from pathlib import Path


import psutil

_PROCESS_START = psutil.Process().create_time()


def _reload_changed_modules():
    """Streamlit 只會重跑 app.py，不保證重新載入其他模組；檔案有改就自己 reload，免得新舊程式混用。"""
    import lolstats
    seen = lolstats.__dict__.setdefault("_mtimes", {})
    order = ["queues", "config", "db", "ddragon", "stats", "riot", "lcu", "lcu_import", "fake"]
    for name in order:
        full = f"lolstats.{name}"
        f = Path(__file__).with_name(f"{name}.py")
        if not f.exists():
            continue
        mt = f.stat().st_mtime
        mod = sys.modules.get(full)
        prev = seen.get(full)
        # 第一次看到：檔案比伺服器啟動還新 → 代表舊版程式已經載入過，要重載
        if mod is not None and (prev != mt if prev is not None else mt > _PROCESS_START):
            importlib.reload(mod)
        seen[full] = mt


_reload_changed_modules()

import pandas as pd
import plotly.express as px
import plotly.graph_objects as go
import streamlit as st

from lolstats import config, ddragon, stats
from lolstats.db import Cache
from lolstats.queues import FILTERS, queue_name
from lolstats.riot import KeyInvalid, NotFound, RateLimiter, RiotClient, RiotError, parse_riot_id

st.set_page_config(page_title="LoL 戰績", page_icon="⚔️", layout="wide")

FAKE = os.environ.get("LOLSTATS_FAKE") == "1"   # 測試 / 示範模式，用假資料不打 API
S = config.load()

st.markdown("""
<style>
.mcard{display:flex;align-items:center;gap:14px;padding:8px 12px;border-radius:8px;margin:2px 0;
       border-left:6px solid #5383e8;background:rgba(83,131,232,.10)}
.mcard.lose{border-left-color:#e84057;background:rgba(232,64,87,.10)}
.mcard.remake{border-left-color:#888;background:rgba(128,128,128,.10)}
.mcard .meta{width:92px;font-size:12px;line-height:1.35}
.mcard .meta b{font-size:14px}
.mcard img{border-radius:4px;vertical-align:middle}
.mcard .kda{width:120px;text-align:center;line-height:1.3}
.mcard .kda b{font-size:16px}
.mcard .sub{font-size:12px;opacity:.75}
.mcard .items img{width:26px;height:26px;margin-right:2px;background:#222}
.ttab{width:100%;border-collapse:collapse;font-size:13px}
.ttab td,.ttab th{padding:3px 6px;border-bottom:1px solid rgba(128,128,128,.2);white-space:nowrap}
.ttab img{width:24px;height:24px;border-radius:3px;vertical-align:middle;margin-right:1px}
.ttab tr.me{background:rgba(255,200,0,.12)}
.bar{height:8px;background:#e84057;border-radius:4px}
.rank{padding:10px 14px;border-radius:8px;background:rgba(128,128,128,.10)}
.btag{display:inline-block;padding:1px 7px;border-radius:10px;font-size:12px;font-weight:700;color:#fff;margin-left:4px}
.btag.戰犯{background:#e84057}.btag.躺贏{background:#b8860b}.btag.MVP{background:#c8aa6e;color:#111}.btag.盡力了{background:#5383e8}
.blame td{vertical-align:top}
.blame .sbar{height:8px;border-radius:4px;background:#5383e8}
.blame .sbar.low{background:#e84057}
.blame .con{color:#e84057}.blame .pro{color:#4caf50}
</style>
""", unsafe_allow_html=True)


# ====================================================================== resources
# 快取的物件用「程式版本」當 key：程式更新後自動換新物件，不會拿到舊版的（之前 lcu_matches 那個錯）
@st.cache_resource
def _cache(version: int) -> Cache:
    return Cache(config.DATA_DIR / "lol.db")


def get_cache() -> Cache:
    return _cache(Cache.VERSION)


@st.cache_resource
def get_limiter() -> RateLimiter:
    return RateLimiter()


def get_static() -> ddragon.StaticData:
    return _static(ddragon.STATIC_VERSION)


@st.cache_resource(ttl=12 * 3600, show_spinner="載入英雄 / 裝備 / 海克斯資料…")
def _static(version: int) -> ddragon.StaticData:
    if FAKE:
        from lolstats import fake
        return fake.static_data()
    return ddragon.load(config.DATA_DIR / "ddragon")


def get_client():
    if FAKE:
        from lolstats import fake
        return fake.FakeClient(get_cache())
    s = config.load()
    return RiotClient(s.api_key, s.platform, s.region, s.account_region, get_cache(), get_limiter())


def resolve(riot_id: str) -> dict:
    """Riot ID → account（session 內快取）。"""
    cache = st.session_state.setdefault("_accounts", {})
    name, tag = parse_riot_id(riot_id, default_tag=S.platform.upper())
    k = f"{name}#{tag}".lower()
    if k not in cache:
        acc = get_client().account_by_riot_id(name, tag)
        # 客戶端匯入的對局存的是原始 PUUID，用 Riot ID 認領成 API 版，兩邊才對得起來
        from lolstats.lcu_import import claim
        claim(get_cache(), acc["puuid"], acc.get("gameName", name), acc.get("tagLine", tag))
        cache[k] = acc
    return cache[k]


def guarded(fn):
    """統一處理 key 過期 / 查無資料等錯誤。"""
    def wrapper():
        try:
            fn()
        except KeyInvalid as e:
            st.error(f"{e}\n\n到 https://developer.riotgames.com 重新產生 key，貼到左邊「設定」。")
        except NotFound:
            st.warning("查無此玩家或資料。Riot ID 格式：名字#標籤（例如 Faker#KR1）")
        except RiotError as e:
            st.error(f"Riot API 錯誤：{e}")
    wrapper.__name__ = fn.__name__
    return wrapper


# ====================================================================== small render helpers
def esc(x) -> str:
    return html.escape(str(x))


def img(url: str, size: int = 24, title: str = "") -> str:
    if not url:
        return f'<span style="display:inline-block;width:{size}px;height:{size}px;background:#222;border-radius:3px"></span>'
    return f'<img src="{esc(url)}" width="{size}" height="{size}" title="{esc(title)}">'


def ago(t: datetime) -> str:
    s = time.time() - t.timestamp()
    if s < 3600:
        return f"{int(s // 60)} 分鐘前"
    if s < 86400:
        return f"{int(s // 3600)} 小時前"
    return f"{int(s // 86400)} 天前"


def mmss(sec: int) -> str:
    return f"{sec // 60}:{sec % 60:02d}"


def pct(x: float) -> str:
    return f"{x * 100:.0f}%"


def aug_icons(augs: list[int], sd: ddragon.StaticData, size: int = 24) -> str:
    return "".join(img(sd.aug_icon(a), size, f"{sd.aug_name(a)}（{sd.aug_rarity(a)}）") for a in augs)


def match_card(r: dict, sd: ddragon.StaticData) -> str:
    cls = "remake" if r["remake"] else ("" if r["win"] else "lose")
    result = "重開" if r["remake"] else (f"第 {r['placement']} 名" if r.get("placement") else ("勝利" if r["win"] else "落敗"))
    items = "".join(img(sd.item_icon(i), 26, sd.item_name(i)) for i in r["items"])
    spells = "".join(img(sd.spell_icon(s), 20) for s in r["spells"])
    runes = img(sd.perk_icon(r["rune_keystone"]), 20, sd.perk_name(r["rune_keystone"])) + \
        img(sd.perk_icon(r["rune_sub"]), 20, sd.perk_name(r["rune_sub"])) if r["rune_keystone"] else ""
    augs = aug_icons(r.get("augments", []), sd, 26)
    multi = {2: "雙殺", 3: "三殺", 4: "四殺", 5: "五殺"}.get(r["multikill"], "")
    tag = f"<br><span class='btag {esc(r['blame_tag'])}' style='margin:2px 0 0'>{esc(r['blame_tag'])}</span>" if r.get("blame_tag") else ""
    return f"""
<div class="mcard {cls}">
  <div class="meta"><b>{result}</b>{tag}<br>{esc(r['queue'])}<br><span class="sub">{ago(r['time'])} · {mmss(r['duration_s'])}</span></div>
  <div>{img(sd.champ_icon(r['champion_id']), 48, sd.champ_name(r['champion_id']))}</div>
  <div style="width:44px;line-height:0">{spells}<br>{runes}</div>
  <div class="kda"><b>{r['kills']} / <span style="color:#e84057">{r['deaths']}</span> / {r['assists']}</b><br>
     <span class="sub">{r['kda']:.2f} KDA · 參戰 {pct(r['kp'])}</span></div>
  <div class="sub" style="width:120px">CS {r['cs']}（{r['cs_min']:.1f}）<br>傷害 {r['damage']:,}<br>{multi}</div>
  <div class="items">{items}</div>
  <div class="items" title="海克斯">{augs}</div>
</div>"""


def get_baseline() -> dict:
    """大亂鬥：混亂 每隻英雄平常的表現（本機所有客戶端匯入對局的 10 個人）。"""
    sd = get_static()
    return stats.champion_baseline(get_cache().lcu_matches(), sd.champ_class, sd.build_type)


def my_blame_tags(matches: list[dict], puuid: str) -> dict[str, str]:
    """match_id → 我在那場的標籤（戰犯 / 躺贏 / MVP / 盡力了），只用對局資料不打 API。"""
    out = {}
    base = get_baseline()
    for m in matches:
        try:
            b = stats.blame(m, baseline=base)
        except Exception:
            continue
        if b.empty:
            continue
        me = b[b["puuid"] == puuid]
        if not me.empty and me["tag"].iloc[0]:
            out[m["metadata"]["matchId"]] = me["tag"].iloc[0]
    return out


def blame_html(b: pd.DataFrame, sd: ddragon.StaticData, focus: str | None) -> str:
    top = max(b["score"].max(), 1)
    rows = []
    for r in b.sort_values("score").to_dict("records"):
        tag = f"<span class='btag {esc(r['tag'])}'>{esc(r['tag'])}</span>" if r["tag"] else ""
        low = "low" if r["score"] < stats.BLAME_FLOOR else ""
        notes = "".join(f"<div class='con'>✗ {esc(c)}</div>" for c in r["cons"][:3]) + \
            "".join(f"<div class='pro'>✓ {esc(p)}</div>" for p in r["pros"][:2])
        rows.append(
            f"<tr class='{'me' if r['puuid'] == focus else ''}'>"
            f"<td>{img(sd.champ_icon(r['champion_id']), 28, sd.champ_name(r['champion_id']))}</td>"
            f"<td>{esc(r['riot_id'])}{tag}<br><span class='sub'>{esc(sd.champ_name(r['champion_id']))}"
            + (f"（{esc(r['build'])}）" if r.get("build") else "") + " · "
            f""
            f"{r['kills']}/{r['deaths']}/{r['assists']}"
            + (f" · 同英雄同打法 {int(r['base_n'])} 場" if pd.notna(r.get("base_n")) else "") + "</span></td>"
            f"<td style='width:130px'><b>{r['score']}</b><div class='sbar {low}' style='width:{110 * r['score'] / top:.0f}px'></div></td>"
            f"<td style='white-space:normal'>{notes or '<span class=sub>—</span>'}</td></tr>")
    head = "<tr><th></th><th>玩家</th><th>貢獻分</th><th>原因</th></tr>"
    return f"<table class='ttab blame'>{head}{''.join(rows)}</table>"


def blame_section(match: dict, tl: dict | None, sd: ddragon.StaticData, focus: str | None):
    st.subheader("🕵️ 戰犯分析")
    base = get_baseline()
    b = stats.blame(match, tl, base)
    if b.empty:
        st.caption("競技場和重開的對局不分析戰犯。")
        return
    if b["base_n"].notna().any():
        st.caption(
            f"每個人跟「同一隻英雄、同一種打法平常的表現」比（每分鐘數據，平常 = 100）：擊殺+助攻、傷害、補血+護盾、承受傷害、控場、死亡。"
            f"打法看最終出裝（輔助 / AP / AD / 坦），每項的份量看這種打法平常多會做這件事，所以輔助米里歐主要看補盾，AP 米里歐主要看傷害。"
            f"比較資料來自本機 {len(base['ids'])} 場大亂鬥：混亂的全部玩家；樣本少時，會往同英雄、同打法的其他英雄、同職業、全體平均靠。"
            f"隊上最低且低於 {stats.BLAME_FLOOR} 才點名。客戶端資料沒有護盾、補血是估計值，只是數據推估。")
    else:
        st.caption(f"跟自己隊友比：隊伍平均 = 100，低於 {stats.BLAME_FLOOR} 且是隊上最低就點名。"
               "看擊殺+助攻、傷害＋給隊友的補血護盾、坦度、控場、死亡；峽谷再看 CS、視野、打目標"
               + ("，以及前 14 分鐘死亡和對位經濟差。" if tl else "。") + "只是數據推估，不看操作細節。")
    for team, label in ((100, "🔵 藍方"), (200, "🔴 紅方")):
        t = b[b["team_id"] == team]
        if t.empty:
            continue
        won = bool(t["win"].iloc[0])
        bad = t[t["tag"].isin(["戰犯", "躺贏"])]
        if not bad.empty:
            verdict = (f"{'戰犯' if not won else '躺贏的'}：<b>{esc(bad['riot_id'].iloc[0])}</b>"
                       f"（{esc(sd.champ_name(int(bad['champion_id'].iloc[0])))}）")
        else:
            verdict = "沒有明顯戰犯，" + ("贏得很平均" if won else "輸得很平均")
        st.markdown(f"#### {label} — {'勝利' if won else '落敗'}　<span style='font-size:15px;font-weight:400'>{verdict}</span>",
                    unsafe_allow_html=True)
        st.markdown(blame_html(t, sd, focus), unsafe_allow_html=True)


def load_timeline(client, match: dict, mid: str) -> tuple[dict | None, str]:
    """回傳 (時間軸, 拿不到時要顯示的說明)。"""
    if match.get("source") == "lcu":
        tl = get_cache().get_timeline(mid)
        return tl, "" if tl is not None else "這場是從客戶端匯入的，客戶端沒有給時間軸資料。"
    try:
        return client.timeline(mid), ""
    except NotFound:
        return None, "這場沒有時間軸資料。"


def local_lcu(puuid: str) -> list[dict]:
    return [m for m in get_cache().matches_for(puuid) if m.get("source") == "lcu"]


def fetch_matches(client, puuid: str, n: int, queues) -> list[dict]:
    if queues == "lcu":
        return local_lcu(puuid)[:n]
    out = _fetch_api(client, puuid, n, queues)
    if not queues:   # 「全部」：把客戶端匯入的也混進來
        out = sorted(out + local_lcu(puuid), key=lambda m: m["info"]["gameCreation"], reverse=True)[:n]
    return out


def _fetch_api(client, puuid: str, n: int, queues: list[int] | None) -> list[dict]:
    if not queues:
        ids = client.match_ids(puuid, 0, n)
    else:
        ids = []
        for q in queues:
            ids += client.match_ids(puuid, 0, n, q)
        ids = sorted(set(ids), key=lambda x: int(x.split("_")[-1]), reverse=True)[:n]
    bar = st.progress(0.0, text="抓對局資料…")
    out = []
    for i, mid in enumerate(ids):
        out.append(client.match(mid))
        bar.progress((i + 1) / max(len(ids), 1), text=f"抓對局資料… {i + 1}/{len(ids)}")
    bar.empty()
    return out


def go_analysis(match_id: str, puuid: str | None = None):
    st.session_state["match_id"] = match_id
    st.session_state["focus_puuid"] = puuid
    st.switch_page(PAGES["analysis"])


# ====================================================================== 客戶端匯入
def client_import(max_games: int = 200, progress=None) -> dict:
    """從開著的 LoL 客戶端匯入對局（Mayhem 等 API 拿不到的模式）。客戶端沒開會丟 LCUNotRunning。"""
    from lolstats.lcu import LCU
    from lolstats.lcu_import import import_history
    lcu = LCU(config.load().lol_dir)
    me = lcu.current_summoner()
    raw = me.get("puuid", "")
    # 客戶端的 PUUID 跟 API 的（每把 key 加密）不同 → 用 Riot ID 查 API 版對應起來
    api_puuid = resolve(f"{me.get('gameName', '')}#{me.get('tagLine', '')}")["puuid"]
    if not config.load().default_riot_id.split("#")[0].strip():   # 預設帳號沒填好 → 用客戶端登入的帳號
        config.save("DEFAULT_RIOT_ID", f"{me.get('gameName', '')}#{me.get('tagLine', '')}")
    return import_history(lcu, get_cache(), max_games, raw_puuid=raw, puuid_map={raw: api_puuid}, progress=progress)


def auto_import():
    """每次打開 lol-stats（每個瀏覽器分頁一次），客戶端有開就自動匯入新對局。"""
    if FAKE or st.session_state.get("_auto_imported"):
        return
    st.session_state["_auto_imported"] = True
    from lolstats.lcu import LCUNotRunning
    try:
        res = client_import()
    except LCUNotRunning:
        return                      # 客戶端沒開：安靜跳過
    except Exception as e:
        st.toast(f"自動匯入客戶端對局失敗：{e}", icon="⚠️")
        return
    if res["imported"]:
        st.toast(f"已自動從客戶端匯入 {res['imported']} 場新對局", icon="✅")


# ====================================================================== sidebar
def sidebar():
    with st.sidebar:
        st.subheader("設定")
        if FAKE:
            st.info("示範模式（假資料）")
        key_ok = bool(config.load().api_key)
        st.caption(("✅ 已設定 API key" if key_ok else "⚠️ 尚未設定 API key")
                   + f"　伺服器 {S.platform.upper()} / 路由 {S.region}")
        cur = config.load()
        if st.session_state.pop("_saved", False):
            st.success("已存到 .env，下次開也會記得。")
        if cur.default_riot_id and not cur.default_riot_id.split("#")[0].strip():
            st.warning(f"預設 Riot ID 少了名字（目前是「{cur.default_riot_id}」），請重新填。")
        with st.expander("API key / 預設帳號", expanded=not key_ok):
            if cur.api_key:
                st.caption(f"目前的 key：{cur.api_key[:6]}…{cur.api_key[-4:]}（為了安全不顯示全文）")
            k = st.text_input("換新的 API key（留空 = 不變）" if cur.api_key else "Riot API key",
                              type="password", placeholder="RGAPI-…",
                              help="developer.riotgames.com 登入後取得。Personal key 不會過期。")
            rid = st.text_input("預設 Riot ID", value=cur.default_riot_id, placeholder="名字#標籤，例如 闇魔陰帝#CCC")
            if st.button("儲存"):
                if k.strip():
                    config.save("RIOT_API_KEY", k.strip())
                config.save("DEFAULT_RIOT_ID", rid.strip())
                st.session_state["_saved"] = True
                st.rerun()
        lim = get_limiter()
        st.caption(f"API 額度：近 2 分鐘還剩 {lim.remaining_2min()} / 100 次")
        st.divider()
        st.caption("lol-stats isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games "
                   "or anyone officially involved in producing or managing Riot Games properties. Riot Games, and all "
                   "associated properties are trademarks or registered trademarks of Riot Games, Inc.")


# ====================================================================== page: 戰績查詢
@guarded
def page_profile():
    st.title("🔎 戰績查詢")
    sd = get_static()
    c1, c2, c3, c4 = st.columns([3, 2, 1, 1])
    rid = c1.text_input("Riot ID", value=st.session_state.get("search_id") or S.default_riot_id,
                        placeholder="名字#TW2", label_visibility="collapsed")
    qname = c2.selectbox("模式", list(FILTERS), label_visibility="collapsed")
    n = c3.selectbox("場數", [10, 20, 30, 50], index=1, label_visibility="collapsed")
    c4.button("查詢", type="primary", width="stretch")
    if not rid:
        st.info("輸入 Riot ID（名字#標籤）開始查詢。")
        return
    st.session_state["search_id"] = rid

    client = get_client()
    acc = resolve(rid)
    puuid = acc["puuid"]
    summ = client.summoner(puuid)
    league = client.league(puuid)

    h1, h2, h3 = st.columns([1, 2, 2])
    with h1:
        st.markdown(img(sd.profile_icon(summ.get("profileIconId", 0)), 84), unsafe_allow_html=True)
    with h2:
        st.markdown(f"### {esc(acc['gameName'])} <span style='opacity:.6'>#{esc(acc['tagLine'])}</span>",
                    unsafe_allow_html=True)
        st.caption(f"等級 {summ.get('summonerLevel', '?')}")
    with h3:
        names = {"RANKED_SOLO_5x5": "單雙排", "RANKED_FLEX_SR": "彈性"}
        parts = []
        for e in league:
            if e.get("queueType") in names:
                w, l_ = e.get("wins", 0), e.get("losses", 0)
                parts.append(f"<div class='rank'><b>{names[e['queueType']]}</b>　{e['tier'].title()} {e['rank']} · "
                             f"{e['leaguePoints']} LP<br><span class='sub'>{w}勝 {l_}敗（{pct(w / max(w + l_, 1))}）</span></div>")
        st.markdown("".join(parts) or "<div class='rank'>沒有積分紀錄</div>", unsafe_allow_html=True)

    matches = fetch_matches(client, puuid, n, FILTERS[qname])
    df = stats.my_rows(matches, puuid, include_remakes=True)
    if df.empty:
        st.info("這個模式最近沒有對局。" + ("先到「客戶端」頁匯入對局紀錄。" if FILTERS[qname] == "lcu" else ""))
        return
    real = df[~df["remake"]]
    sm = stats.summary(real)
    m = st.columns(5)
    m[0].metric("場數", sm["games"])
    m[1].metric("勝率", pct(sm["winrate"]) if sm["games"] else "-")
    m[2].metric("平均 KDA", f"{sm.get('kda', 0):.2f}")
    m[3].metric("K/D/A", f"{sm.get('kills', 0):.1f}/{sm.get('deaths', 0):.1f}/{sm.get('assists', 0):.1f}")
    if (real["placement"] > 0).all():
        m[4].metric("平均名次", f"{sm['avg_placement']:.2f}")
    else:
        m[4].metric("參戰率", pct(sm.get("kp", 0)))

    top = stats.champion_table(real, sd).head(5)
    if not top.empty:
        st.markdown("　".join(
            f"{img(r['圖示'], 28, r['英雄'])} {esc(r['英雄'])} {int(r['場數'])}場 {pct(r['勝率'])}"
            for _, r in top.iterrows()), unsafe_allow_html=True)
    st.divider()

    tags = my_blame_tags(matches, puuid)
    for r in df.to_dict("records"):
        r["blame_tag"] = tags.get(r["match_id"], "")
        a, b = st.columns([12, 1], vertical_alignment="center")
        a.markdown(match_card(r, sd), unsafe_allow_html=True)
        if b.button("分析", key=f"an_{r['match_id']}"):
            go_analysis(r["match_id"], puuid)


# ====================================================================== page: 單場分析
def team_table(players: pd.DataFrame, sd: ddragon.StaticData, focus: str | None) -> str:
    max_dmg = max(players["damage"].max(), 1)
    rows = []
    for r in players.to_dict("records"):
        items = "".join(img(sd.item_icon(i), 22, sd.item_name(i)) for i in r["items"])
        if r.get("augments"):
            items += "<br>" + aug_icons(r["augments"], sd, 22)
        spells = "".join(img(sd.spell_icon(s), 18) for s in r["spells"])
        rune = img(sd.perk_icon(r["rune_keystone"]), 18, sd.perk_name(r["rune_keystone"])) if r["rune_keystone"] else ""
        bar = f"<div class='bar' style='width:{70 * r['damage'] / max_dmg:.0f}px'></div>"
        rows.append(
            f"<tr class='{'me' if r['puuid'] == focus else ''}'>"
            f"<td>{img(sd.champ_icon(r['champion_id']), 28, sd.champ_name(r['champion_id']))}{spells}{rune}</td>"
            f"<td>{esc(r['riot_id'])}<br><span class='sub'>Lv{r['champ_level']}</span></td>"
            f"<td><b>{r['kills']}/{r['deaths']}/{r['assists']}</b><br><span class='sub'>{r['kda']:.2f}</span></td>"
            f"<td>{r['damage']:,}{bar}</td><td>{r['gold']:,}</td><td>{r['cs']}</td><td>{r['vision']}</td>"
            f"<td>{items}</td></tr>")
    head = "<tr><th>英雄</th><th>玩家</th><th>KDA</th><th>傷害</th><th>金錢</th><th>CS</th><th>視野</th><th>裝備 / 海克斯</th></tr>"
    return f"<table class='ttab'>{head}{''.join(rows)}</table>"


@guarded
def page_analysis():
    st.title("📊 單場分析")
    sd = get_static()
    client = get_client()
    mid = st.text_input("對局 ID", value=st.session_state.get("match_id", ""), placeholder="TW2_123456789")
    if not mid:
        st.info("從「戰績查詢」點某場的「分析」，或直接貼對局 ID。")
        return
    match = client.match(mid.strip())
    info = match["info"]
    players = stats.match_players(match)
    focus = st.session_state.get("focus_puuid")

    dur = players["duration_s"].iloc[0]
    st.caption(f"{queue_name(info.get('queueId', 0), info.get('gameMode', ''))} · {mmss(dur)} · "
               f"{players['time'].iloc[0]:%Y-%m-%d %H:%M} · 版本 {info.get('gameVersion', '')[:5]}")

    arena = bool((players["placement"] > 0).all())
    if arena:   # 競技場：依名次分小隊
        for place, t in players.sort_values("placement").groupby("placement", sort=True):
            st.markdown(f"#### 第 {place} 名　擊殺 {int(t['kills'].sum())}　金錢 {int(t['gold'].sum()):,}")
            st.markdown(team_table(t, sd, focus), unsafe_allow_html=True)
        team_label = players["placement"].map(lambda x: f"第{x}名")
        colors = None
    else:
        for team, label in ((100, "藍方"), (200, "紅方")):
            t = players[players["team_id"] == team]
            won = bool(t["win"].iloc[0]) if not t.empty else False
            kills = int(t["kills"].sum())
            st.markdown(f"#### {'🔵' if team == 100 else '🔴'} {label} — {'勝利' if won else '落敗'}　擊殺 {kills}　金錢 {int(t['gold'].sum()):,}")
            st.markdown(team_table(t, sd, focus), unsafe_allow_html=True)
        team_label = players["team_id"].map({100: "藍方", 200: "紅方"})
        colors = {"藍方": "#5383e8", "紅方": "#e84057"}

    tl, tl_msg = load_timeline(client, match, mid.strip())
    if not arena:
        blame_section(match, tl, sd, focus)

    st.subheader("對英雄傷害")
    dd = players.assign(英雄=players["champion_id"].map(sd.champ_name), 隊伍=team_label)
    fig = px.bar(dd.sort_values("damage"), x="damage", y="英雄", color="隊伍", orientation="h",
                 color_discrete_map=colors, labels={"damage": "傷害"})
    fig.update_layout(height=380 if not arena else 520, margin=dict(l=0, r=0, t=10, b=0))
    st.plotly_chart(fig, width="stretch")

    with st.expander("完整數據（全部欄位）"):
        st.dataframe(stats.full_stats(match, sd), width="stretch", height=560)

    if tl is None:
        st.caption(tl_msg)
        return

    if not arena:
        st.subheader("經濟差（藍 − 紅）")
        gc = stats.gold_curve(match, tl)
        fig = go.Figure()
        fig.add_scatter(x=gc["分鐘"], y=gc["經濟差"].clip(lower=0), fill="tozeroy", line_color="#5383e8", name="藍方領先")
        fig.add_scatter(x=gc["分鐘"], y=gc["經濟差"].clip(upper=0), fill="tozeroy", line_color="#e84057", name="紅方領先")
        fig.update_layout(height=300, margin=dict(l=0, r=0, t=10, b=0), xaxis_title="分鐘", yaxis_title="金錢差")
        st.plotly_chart(fig, width="stretch")

    c1, c2 = st.columns(2)
    with c1:
        st.subheader("個人曲線")
        metric = st.radio("項目", list(stats.CURVES), horizontal=True, format_func=stats.CURVES.get, label_visibility="collapsed")
        pg = stats.player_curve(match, tl, sd, metric)
        fig = px.line(pg, x="分鐘", y=stats.CURVES[metric], color="英雄")
        fig.update_layout(height=360, margin=dict(l=0, r=0, t=10, b=0))
        st.plotly_chart(fig, width="stretch")
    with c2:
        st.subheader("出裝順序")
        opts = players.to_dict("records")
        default = next((i for i, r in enumerate(opts) if r["puuid"] == focus), 0)
        who = st.selectbox("玩家", range(len(opts)), index=default,
                           format_func=lambda i: f"{sd.champ_name(opts[i]['champion_id'])}（{opts[i]['riot_id']}）")
        bo = stats.build_order(tl, opts[who]["participant_id"], sd)
        if bo.empty:
            st.caption("沒有成裝購買紀錄。")
        else:
            st.markdown(" → ".join(f"{img(r['圖示'], 30, r['裝備'])}<span class='sub'>{r['分鐘']:.0f}分</span>"
                                   for r in bo.to_dict("records")), unsafe_allow_html=True)
        if st.button(f"查 {opts[who]['riot_id']} 的戰績"):
            st.session_state["search_id"] = opts[who]["riot_id"]
            st.switch_page(PAGES["profile"])

    if arena:
        return
    kp = stats.kill_positions(match, tl, sd)
    if not kp.empty:
        st.subheader("擊殺位置")
        fig = px.scatter(kp, x="x", y="y", color="擊殺方", hover_data=["分鐘", "內容"],
                         color_discrete_map={"藍方": "#5383e8", "紅方": "#e84057", "其他": "#999"})
        fig.update_yaxes(scaleanchor="x", scaleratio=1, showticklabels=False, title=None)
        fig.update_xaxes(showticklabels=False, title=None)
        fig.update_layout(height=420, margin=dict(l=0, r=0, t=10, b=0))
        st.plotly_chart(fig, width="stretch")
    st.subheader("關鍵事件")
    ev = stats.key_events(match, tl, sd)
    if ev.empty:
        st.caption("沒有事件。")
    else:
        has_obj = ev["事件"].isin(["野怪"]).any()
        kinds = st.multiselect("篩選", ["擊殺", "野怪", "建築"], default=["野怪", "建築"] if has_obj else ["擊殺", "建築"])
        show = ev[ev["事件"].isin(kinds)].copy()
        show["時間"] = show["分鐘"].map(lambda m: mmss(int(m * 60)))
        st.dataframe(show[["時間", "隊伍", "事件", "內容"]], hide_index=True, width="stretch",
                     height=min(36 * (len(show) + 1) + 3, 400))


# ====================================================================== page: 即時對局
@guarded
def page_live():
    st.title("🟢 即時對局")
    sd = get_static()
    client = get_client()
    c1, c2 = st.columns([4, 1])
    rid = c1.text_input("Riot ID", value=S.default_riot_id, placeholder="名字#TW2", label_visibility="collapsed")
    c2.button("查詢", type="primary", width="stretch")
    if not rid:
        return
    acc = resolve(rid)
    game = client.active_game(acc["puuid"])
    if not game:
        st.info(f"{acc['gameName']}#{acc['tagLine']} 目前不在遊戲中（載入畫面開始後才查得到）。")
        return

    elapsed = max(int(game.get("gameLength", 0)), 0)
    st.caption(f"{queue_name(game.get('gameQueueConfigId', 0), game.get('gameMode', ''))} · 已進行 {mmss(elapsed)}")

    ranks = st.session_state.setdefault("_live_ranks", {})
    for team, label in ((100, "🔵 藍方"), (200, "🔴 紅方")):
        st.markdown(f"#### {label}")
        bans = [b for b in game.get("bannedChampions", []) if b.get("teamId") == team and b.get("championId", -1) > 0]
        if bans:
            st.markdown("禁用：" + "".join(img(sd.champ_icon(b["championId"]), 22, sd.champ_name(b["championId"])) for b in bans),
                        unsafe_allow_html=True)
        for p in [p for p in game.get("participants", []) if p.get("teamId") == team]:
            puuid = p.get("puuid")
            name = p.get("riotId") or ""
            if not name and puuid:
                a = client.account_by_puuid(puuid)
                name = f"{a.get('gameName')}#{a.get('tagLine')}"
            if puuid and puuid not in ranks:
                ranks[puuid] = client.league(puuid)
            solo = next((e for e in ranks.get(puuid, []) if e.get("queueType") == "RANKED_SOLO_5x5"), None)
            rank = (f"{solo['tier'].title()} {solo['rank']} {solo['leaguePoints']}LP · "
                    f"{solo['wins']}勝{solo['losses']}敗（{pct(solo['wins'] / max(solo['wins'] + solo['losses'], 1))}）"
                    if solo else "單雙排無牌位")
            spells = "".join(img(sd.spell_icon(p.get(f"spell{i}Id", 0)), 20) for i in (1, 2))
            perks = p.get("perks", {})
            ks = (perks.get("perkIds") or [0])[0]
            a, b = st.columns([10, 2], vertical_alignment="center")
            a.markdown(
                f"{img(sd.champ_icon(p.get('championId', 0)), 36, sd.champ_name(p.get('championId', 0)))} {spells}"
                f"{img(sd.perk_icon(ks), 20, sd.perk_name(ks))}　<b>{esc(name or '（隱藏）')}</b>"
                f"　<span class='sub'>{esc(sd.champ_name(p.get('championId', 0)))} · {esc(rank)}</span>",
                unsafe_allow_html=True)
            if puuid and b.button("最近 10 場", key=f"live_{puuid}"):
                st.session_state[f"live_recent_{puuid}"] = True
            if st.session_state.get(f"live_recent_{puuid}"):
                ms = client.recent_matches(puuid, 10)
                df = stats.my_rows(ms, puuid)
                s = stats.summary(df)
                same = df[df["champion_id"] == p.get("championId")] if not df.empty else df
                st.caption(f"　最近 {s['games']} 場：勝率 {pct(s.get('winrate', 0))}，KDA {s.get('kda', 0):.2f}；"
                           f"這隻英雄 {len(same)} 場" + (f"（勝率 {pct(same['win'].mean())}）" if len(same) else ""))


# ====================================================================== page: 我的英雄統計
@guarded
def page_mystats():
    st.title("📈 我的英雄統計")
    sd = get_static()
    client = get_client()
    cache = get_cache()
    c1, c2 = st.columns([3, 2])
    rid = c1.text_input("Riot ID", value=S.default_riot_id, placeholder="名字#TW2")
    qname = c2.selectbox("模式", list(FILTERS))
    if not rid:
        st.info("輸入 Riot ID，或在左邊設定預設帳號。")
        return
    acc = resolve(rid)
    puuid = acc["puuid"]
    queues = FILTERS[qname]
    if queues == "lcu":
        st.caption("這個模式官方 API 不提供，資料來自「客戶端」頁的匯入。")

    with st.expander(f"同步對局到本機（目前已存 {cache.count_for(puuid)} 場，各模式合計）",
                     expanded=cache.count_for(puuid) == 0 and queues != "lcu"):
        n = st.number_input("抓最近幾場", 20, 1000, 200, step=20)
        st.caption(f"新對局每場耗 1 次 API。個人 key 每 2 分鐘 100 次，{n} 場全新的大約要 {n * 1.2 / 60:.0f} 分鐘；已存過的會跳過。")
        if st.button("開始同步", type="primary"):
            bar = st.progress(0.0, text="取得對局清單…")
            note = st.empty()
            get_limiter().on_wait = lambda w: note.caption(f"等待 API 額度 {w:.0f} 秒…")
            try:
                new = 0
                for q in ([None] if queues in (None, "lcu") else queues):
                    new += client.sync(puuid, int(n), q, progress=lambda i, tot, all_: bar.progress(
                        i / max(tot, 1), text=f"下載新對局 {i}/{tot}（清單共 {all_} 場）"))
            finally:
                get_limiter().on_wait = None
            bar.empty()
            note.empty()
            st.success(f"完成，新增 {new} 場。")

    matches = local_lcu(puuid) if queues == "lcu" else cache.matches_for(puuid, queues)
    df = stats.my_rows(matches, puuid)
    if df.empty:
        st.info("本機還沒有這個模式的對局，" + ("先到「客戶端」頁匯入。" if queues == "lcu" else "先按上面的「開始同步」。"))
        return

    sm = stats.summary(df)
    m = st.columns(4)
    m[0].metric("場數（不含重開）", sm["games"])
    m[1].metric("勝率", pct(sm["winrate"]))
    m[2].metric("KDA", f"{sm['kda']:.2f}")
    m[3].metric("期間", f"{df['time'].min():%m/%d} – {df['time'].max():%m/%d}")
    if sm.get("avg_placement") is not None and (df["placement"] > 0).all():
        m[2].metric("平均名次", f"{sm['avg_placement']:.2f}")

    trend = df.sort_values("time").assign(場次=lambda d: range(1, len(d) + 1))
    trend["近 20 場勝率"] = trend["win"].rolling(20, min_periods=5).mean() * 100
    fig = px.line(trend, x="場次", y="近 20 場勝率")
    fig.add_hline(y=50, line_dash="dot", opacity=.4)
    fig.update_layout(height=220, margin=dict(l=0, r=0, t=10, b=0), yaxis_range=[0, 100])
    st.plotly_chart(fig, width="stretch")

    st.subheader("英雄")
    ct = stats.champion_table(df, sd)
    show = ct.drop(columns=["champion_id"]).copy()
    for c in ("勝率", "參戰率"):
        show[c] = show[c] * 100
    st.dataframe(show, hide_index=True, width="stretch", height=380, column_config={
        "圖示": st.column_config.ImageColumn("", width="small"),
        "勝率": st.column_config.ProgressColumn("勝率", min_value=0, max_value=100, format="%.0f%%"),
        "參戰率": st.column_config.NumberColumn(format="%.0f%%"),
        "K": st.column_config.NumberColumn(format="%.1f"),
        "D": st.column_config.NumberColumn(format="%.1f"),
        "A": st.column_config.NumberColumn(format="%.1f"),
        "KDA": st.column_config.NumberColumn(format="%.2f"),
        "傷害": st.column_config.NumberColumn(format="%.0f"),
        "CS/分": st.column_config.NumberColumn(format="%.1f"),
        "平均名次": st.column_config.NumberColumn(format="%.2f"),
    })
    if (df["placement"] > 0).all():
        st.caption("競技場的「勝率」= 前 3 名的比例（Riot 資料裡前 3 名標記為勝利）。")

    all_aug = stats.augment_table(df, sd)
    if not all_aug.empty:
        with st.expander(f"我最常拿的海克斯（共 {len(all_aug)} 種，只列次數）"):
            show_a = all_aug.drop(columns="aug_id").assign(選取率=lambda d: d["選取率"] * 100)
            st.dataframe(show_a, hide_index=True, width="stretch", column_config={
                "圖示": st.column_config.ImageColumn("", width="small"),
                "選取率": st.column_config.NumberColumn("出現率", format="%.0f%%"),
            })

    ext = stats.extended_table(df, sd)
    if not ext.empty:
        with st.expander("進階數據（每場平均）"):
            st.dataframe(ext, hide_index=True, width="stretch",
                         column_config={c: st.column_config.NumberColumn(format="%.0f") for c in ext.columns if c not in ("英雄", "場數")})

    st.subheader("單一英雄細節")
    champs = ct["champion_id"].tolist()
    cid = st.selectbox("英雄", champs, format_func=lambda c: f"{sd.champ_name(c)}（{int(ct.set_index('champion_id').loc[c, '場數'])} 場）")
    st.caption("樣本只有你自己的對局，場數少的數字參考就好。")
    a, b = st.columns(2)
    with a:
        st.markdown("**成裝勝率**（最終裝備欄裡有這件的場次）")
        it = stats.item_table(df, sd, cid)
        if it.empty:
            st.caption("沒有資料。競技場、Mayhem 對局不顯示裝備勝率（Riot 政策 / 官方不公開該模式統計）。")
        else:
            it = it.assign(勝率=it["勝率"] * 100, 出場率=it["出場率"] * 100).drop(columns="item_id")
            st.dataframe(it, hide_index=True, width="stretch", column_config={
                "圖示": st.column_config.ImageColumn("", width="small"),
                "勝率": st.column_config.ProgressColumn("勝率", min_value=0, max_value=100, format="%.0f%%"),
                "出場率": st.column_config.NumberColumn(format="%.0f%%"),
            })
    with b:
        st.markdown("**符文頁**")
        rp = stats.rune_pages(df, cid)
        at = stats.augment_table(df, sd, cid)
        if not at.empty:
            st.markdown("**常拿的海克斯**（依 Riot 政策只列次數，不算勝率）")
            for r in at.head(8).to_dict("records"):
                st.markdown(f"{img(r['圖示'], 26)} {esc(r['海克斯'])} <span class='sub'>{esc(r['階級'])}</span>"
                            f"　{int(r['次數'])} 次（{pct(r['選取率'])}）", unsafe_allow_html=True)
        elif rp.empty:
            st.caption("這個模式沒有符文資料。")
        for r in rp.head(5).to_dict("records"):
            icons = img(sd.perk_icon(r["keystone"]), 28) + "".join(img(sd.perk_icon(p), 20, sd.perk_name(p)) for p in r["perks"][1:]) \
                + "　" + img(sd.perk_icon(r["sub"]), 20, sd.perk_name(r["sub"]))
            st.markdown(f"{icons}　<b>{int(r['場數'])} 場 · {pct(r['勝率'])}</b><br>"
                        f"<span class='sub'>{esc(sd.perk_name(r['keystone']))} / {esc(sd.perk_name(r['sub']))}</span>",
                        unsafe_allow_html=True)
        st.markdown("**召喚師技能**")
        for r in stats.spell_table(df, sd, cid).head(3).to_dict("records"):
            st.markdown(f"{''.join(img(sd.spell_icon(s), 22) for s in r['spells'])} {esc(r['技能'])}　{int(r['場數'])} 場 · {pct(r['勝率'])}",
                        unsafe_allow_html=True)

    st.markdown("**這隻英雄的對局**")
    for r in df[df["champion_id"] == cid].head(10).to_dict("records"):
        x, y = st.columns([12, 1], vertical_alignment="center")
        x.markdown(match_card(r, sd), unsafe_allow_html=True)
        if y.button("分析", key=f"ms_{r['match_id']}"):
            go_analysis(r["match_id"], puuid)


# ====================================================================== page: 客戶端符文
def page_lcu():
    st.title("🧩 客戶端")
    st.caption("需要 LoL 客戶端開著並登入。（LCU 端點依社群文件，未實機測試）")

    st.subheader("匯入對局紀錄")
    st.caption("官方 API 不提供 ARAM: Mayhem 等模式的對局，這裡改從客戶端的對局紀錄匯入（只拿得到你自己的）。"
               "打開 lol-stats 時如果客戶端開著會自動匯入；這個按鈕是手動再匯一次。")
    n = st.number_input("最多看最近幾場", 20, 500, 200, step=20)
    if st.button("從客戶端匯入", type="primary"):
        from lolstats.lcu import LCUNotRunning
        try:
            bar = st.progress(0.0, text="讀取對局清單…")
            res = client_import(int(n), progress=lambda i, t: bar.progress(i / max(t, 1), text=f"匯入 {i}/{t}"))
            bar.empty()
            oldest = datetime.fromtimestamp(res["oldest"] / 1000).strftime("%m/%d") if res["oldest"] else "-"
            st.success(f"客戶端紀錄共 {res['scanned']} 場（最早到 {oldest}），新匯入 / 更新 {res['imported']} 場、"
                       f"時間軸 {res.get('timelines', 0)} 場"
                       f"（官方 API 拿得到的 {res['skipped_api']} 場已跳過）。"
                       f"到「戰績查詢」或「我的英雄統計」選模式「大亂鬥：混亂」查看（預設就是）。")
            st.session_state["lcu_modes"] = res["by_mode"]
        except LCUNotRunning as e:
            st.info(str(e))
        except Exception as e:
            st.error(f"匯入失敗：{e}")
    if st.session_state.get("lcu_modes"):
        st.caption("客戶端紀錄裡的模式分布：")
        st.dataframe(pd.DataFrame(sorted(st.session_state["lcu_modes"].items(), key=lambda x: -x[1]),
                                  columns=["模式 / 佇列", "場數"]), hide_index=True)

    st.divider()
    st.subheader("符文套用")
    st.caption("選角時自動讀你選的英雄，從你本機對局紀錄挑勝率最高的符文頁，一鍵寫進客戶端。")
    min_games = st.slider("符文頁至少要有幾場才算", 1, 10, 3)

    @st.fragment(run_every=3)
    def live_panel():
        from lolstats.lcu import LCU, LCUNotRunning
        sd = get_static()
        try:
            lcu = LCU(config.load().lol_dir)
            phase = lcu.phase()
        except LCUNotRunning as e:
            st.info(str(e))
            return
        except Exception as e:  # 客戶端剛開或剛關
            st.warning(f"連不上客戶端：{e}")
            return

        me = lcu.current_summoner()
        st.caption(f"已連線：{me.get('gameName', me.get('displayName', ''))}　狀態：{phase}")
        if phase != "ChampSelect":
            st.info("進入選角後會自動顯示。")
            return
        cid = lcu.my_champion()
        if not cid:
            st.info("還沒選英雄。")
            return

        api_puuid = resolve(f"{me.get('gameName', '')}#{me.get('tagLine', '')}")["puuid"]   # 客戶端 PUUID ≠ API PUUID
        df = stats.my_rows(get_cache().matches_for(api_puuid), api_puuid)
        page = stats.best_rune_page(df, cid, min_games) if not df.empty else None
        st.markdown(f"{img(sd.champ_icon(cid), 48)}　**{esc(sd.champ_name(cid))}**", unsafe_allow_html=True)
        if not page:
            st.warning("本機沒有你玩這隻英雄的紀錄。先到「我的英雄統計」同步對局。")
            return
        icons = "".join(img(sd.perk_icon(p), 26, sd.perk_name(p)) for p in page["perks"])
        st.markdown(f"{icons}<br><span class='sub'>{esc(sd.perk_name(page['primary']))} + {esc(sd.perk_name(page['sub']))}"
                    f"　{int(page['場數'])} 場 · 勝率 {pct(page['勝率'])}</span>", unsafe_allow_html=True)
        if st.button("套用到客戶端", type="primary"):
            try:
                lcu.apply_rune_page(f"lol-stats {sd.champ_name(cid)}", page["primary"], page["sub"],
                                    list(page["perks"]) + list(page["shards"]))
                st.success("已套用。")
            except Exception as e:
                st.error(f"套用失敗：{e}")

    live_panel()


# ====================================================================== nav
_SPEC = [  # key, 函式, 標題, 圖示
    ("profile", page_profile, "戰績查詢", "🔎"),
    ("analysis", page_analysis, "單場分析", "📊"),
    ("live", page_live, "即時對局", "🟢"),
    ("mystats", page_mystats, "我的英雄統計", "📈"),
    ("lcu", page_lcu, "客戶端", "🧩"),
]
_start = os.environ.get("LOLSTATS_START_PAGE", "profile")   # 測試用：指定開啟哪一頁
PAGES = {k: st.Page(fn, title=t, icon=i, url_path=k, default=(k == _start)) for k, fn, t, i in _SPEC}

sidebar()
auto_import()
st.navigation(list(PAGES.values())).run()
