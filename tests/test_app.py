"""Streamlit 介面冒煙測試（假資料模式）。"""
import os
from pathlib import Path

import pytest
from streamlit.testing.v1 import AppTest

APP = str(Path(__file__).parents[1] / "src" / "lolstats" / "app.py")


@pytest.fixture(autouse=True)
def env(tmp_path, monkeypatch):
    monkeypatch.setenv("LOLSTATS_FAKE", "1")
    monkeypatch.setenv("LOLSTATS_DATA_DIR", str(tmp_path))
    monkeypatch.setenv("DEFAULT_RIOT_ID", "我自己#TW2")
    monkeypatch.setenv("RIOT_API_KEY", "RGAPI-test")


def run(page, setup=None):
    os.environ["LOLSTATS_START_PAGE"] = page
    at = AppTest.from_file(APP, default_timeout=60)
    if setup:
        setup(at)
    at.run()
    assert not at.exception, [e.value for e in at.exception]
    return at


def md(at):
    return "\n".join(m.value for m in at.markdown)


def test_profile():
    at = run("profile")
    assert "勝利" in md(at) or "落敗" in md(at)
    assert any(m.label == "勝率" for m in at.metric)
    # 點第一場「分析」→ 跳到單場分析
    at.button(key=next(b.key for b in at.button if (b.key or "").startswith("an_"))).click().run()
    assert not at.exception
    assert "藍方" in md(at)


def test_analysis():
    at = run("analysis", lambda a: a.session_state.__setitem__("match_id", "TW2_1005"))
    text = md(at)
    assert "藍方" in text and "紅方" in text and "→" in text
    assert len(at.dataframe) >= 1


def test_live():
    at = run("live")
    assert "瑟雷西" in md(at) or "安妮" in md(at) or "Emerald" in md(at)
    assert "Emerald II" in md(at)


def test_mystats_sync_and_tables():
    at = run("mystats")
    sync = next(b for b in at.button if b.label == "開始同步")
    sync.click().run()
    assert not at.exception, [e.value for e in at.exception]
    assert any("完成" in s.value for s in at.success)
    assert len(at.dataframe) >= 1
    assert "場 ·" in md(at)


def test_lcu_without_client():
    at = run("lcu")
    assert any("找不到 LoL 客戶端" in i.value for i in at.info)


def test_key_missing_message(monkeypatch):
    monkeypatch.setenv("LOLSTATS_FAKE", "0")
    monkeypatch.setenv("RIOT_API_KEY", "")
    at = run("profile")
    # 沒 key 時（且無法連網）只要不崩潰、有給錯誤訊息即可
    assert at.error or at.warning or at.info


def test_arena_analysis_and_filter():
    at = run("analysis", lambda a: a.session_state.__setitem__("match_id", "TW2_9003"))
    text = md(at)
    assert "第 1 名" in text and "第 6 名" in text and "藍方 —" not in text
    at = run("profile")
    at.selectbox[0].select("競技場").run()
    assert not at.exception
    assert "第 " in md(at) and any(m.label == "平均名次" for m in at.metric)


def test_lcu_filter_and_analysis():
    at = run("profile")
    at.selectbox[0].select("大亂鬥：混亂").run()
    assert not at.exception, [e.value for e in at.exception]
    assert "勝利" in md(at) or "落敗" in md(at)
    at = run("mystats")
    at.selectbox[0].select("大亂鬥：混亂").run()
    assert not at.exception, [e.value for e in at.exception]
    assert len(at.dataframe) >= 1


def test_augments_shown():
    at = run("mystats")
    at.selectbox[0].select("大亂鬥：混亂").run()
    assert not at.exception, [e.value for e in at.exception]
    assert "常拿的海克斯" in md(at) and "靈光一閃" in md(at)


def test_lcu_analysis_with_timeline():
    at = run("analysis", lambda a: a.session_state.__setitem__("match_id", "TW2_5002"))
    assert not at.exception, [e.value for e in at.exception]
    assert len(at.dataframe) >= 1
    assert any("經濟差" in h.value for h in at.subheader)


def test_analysis_blame():
    at = run("analysis", lambda a: a.session_state.__setitem__("match_id", "TW2_1005"))
    text = md(at)
    assert "戰犯分析" in "\n".join(s.value for s in at.subheader)
    assert "貢獻分" in text
