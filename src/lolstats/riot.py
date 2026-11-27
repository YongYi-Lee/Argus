"""Riot 官方 API 用戶端：限流、錯誤處理、對局快取。"""
from __future__ import annotations

import threading
import time
from collections import deque
from typing import Callable
from urllib.parse import quote

import requests

from .db import Cache

# 開發 / 個人 key 的應用層上限：每 1 秒 20 次、每 2 分鐘 100 次（依地區分開算）
DEFAULT_LIMITS = [(20, 1.0), (100, 120.0)]


class RiotError(Exception):
    def __init__(self, status: int, msg: str):
        super().__init__(f"[{status}] {msg}")
        self.status = status


class KeyInvalid(RiotError):
    pass


class NotFound(RiotError):
    pass


class RateLimiter:
    """滑動視窗限流。所有請求共用一個（保守做法，不分地區）。"""

    def __init__(self, limits=DEFAULT_LIMITS, clock=time.monotonic, sleep=time.sleep):
        self.limits = limits
        self._hist: deque[float] = deque()
        self._lock = threading.Lock()
        self._clock, self._sleep = clock, sleep
        self.on_wait: Callable[[float], None] | None = None  # UI 顯示「等待額度」用

    def wait_time(self) -> float:
        now = self._clock()
        longest = max(w for _, w in self.limits)
        while self._hist and now - self._hist[0] >= longest:
            self._hist.popleft()
        wait = 0.0
        for n, window in self.limits:
            recent = [t for t in self._hist if now - t < window]
            if len(recent) >= n:
                wait = max(wait, window - (now - recent[-n]) + 0.05)
        return wait

    def acquire(self) -> None:
        with self._lock:
            while (w := self.wait_time()) > 0:
                if self.on_wait:
                    self.on_wait(w)
                self._sleep(w)
            self._hist.append(self._clock())

    def penalize(self, seconds: float) -> None:
        """收到 429 時，暫停一段時間。"""
        if self.on_wait:
            self.on_wait(seconds)
        self._sleep(seconds)

    def remaining_2min(self) -> int:
        now = self._clock()
        n, window = self.limits[-1]
        return n - sum(1 for t in self._hist if now - t < window)


class RiotClient:
    def __init__(self, api_key: str, platform: str, region: str, account_region: str,
                 cache: Cache, limiter: RateLimiter, session: requests.Session | None = None):
        self.key = api_key
        self.platform, self.region, self.account_region = platform, region, account_region
        self.cache = cache
        self.limiter = limiter
        self.http = session or requests.Session()

    # ------------------------------------------------------------------ core
    def _get(self, host: str, path: str, params: dict | None = None):
        if not self.key:
            raise KeyInvalid(401, "還沒設定 RIOT_API_KEY")
        url = f"https://{host}.api.riotgames.com{path}"
        for _ in range(4):
            self.limiter.acquire()
            r = self.http.get(url, params=params, headers={"X-Riot-Token": self.key}, timeout=15)
            if r.status_code == 200:
                return r.json()
            if r.status_code == 429:
                self.limiter.penalize(float(r.headers.get("Retry-After", 5)))
                continue
            if r.status_code in (401, 403):
                raise KeyInvalid(r.status_code, "API key 無效或已過期（開發用 key 每 24 小時失效）")
            if r.status_code == 404:
                raise NotFound(404, "查無資料")
            if r.status_code >= 500:
                time.sleep(1)
                continue
            raise RiotError(r.status_code, r.text[:200])
        raise RiotError(r.status_code, "重試多次仍失敗")

    # ------------------------------------------------------------------ account / summoner / league
    def account_by_riot_id(self, game_name: str, tag: str) -> dict:
        return self._get(self.account_region,
                         f"/riot/account/v1/accounts/by-riot-id/{quote(game_name)}/{quote(tag)}")

    def account_by_puuid(self, puuid: str) -> dict:
        return self._get(self.account_region, f"/riot/account/v1/accounts/by-puuid/{puuid}")

    def summoner(self, puuid: str) -> dict:
        return self._get(self.platform, f"/lol/summoner/v4/summoners/by-puuid/{puuid}")

    def league(self, puuid: str) -> list[dict]:
        return self._get(self.platform, f"/lol/league/v4/entries/by-puuid/{puuid}")

    # ------------------------------------------------------------------ matches
    def match_ids(self, puuid: str, start: int = 0, count: int = 20, queue: int | None = None) -> list[str]:
        params = {"start": start, "count": count}
        if queue:
            params["queue"] = queue
        return self._get(self.region, f"/lol/match/v5/matches/by-puuid/{puuid}/ids", params)

    def match(self, match_id: str) -> dict:
        if (m := self.cache.get_match(match_id)) is not None:
            return m
        m = self._get(self.region, f"/lol/match/v5/matches/{match_id}")
        self.cache.put_match(m)
        return m

    def timeline(self, match_id: str) -> dict:
        if (t := self.cache.get_timeline(match_id)) is not None:
            return t
        t = self._get(self.region, f"/lol/match/v5/matches/{match_id}/timeline")
        self.cache.put_timeline(match_id, t)
        return t

    def recent_matches(self, puuid: str, count: int = 20, queue: int | None = None,
                       progress: Callable[[int, int], None] | None = None) -> list[dict]:
        ids = self.match_ids(puuid, 0, count, queue)
        out = []
        for i, mid in enumerate(ids):
            out.append(self.match(mid))
            if progress:
                progress(i + 1, len(ids))
        return out

    def sync(self, puuid: str, total: int, queue: int | None = None,
             progress: Callable[[int, int, int], None] | None = None) -> int:
        """把最近 total 場對局抓進本機快取，已存在的跳過。回傳新抓的場數。"""
        ids: list[str] = []
        start = 0
        while start < total:
            batch = self.match_ids(puuid, start, min(100, total - start), queue)
            ids += batch
            if len(batch) < min(100, total - start):
                break
            start += len(batch)
        missing = [m for m in ids if not self.cache.has_match(m)]
        for i, mid in enumerate(missing):
            try:
                self.match(mid)
            except NotFound:
                pass
            if progress:
                progress(i + 1, len(missing), len(ids))
        return len(missing)

    # ------------------------------------------------------------------ live game
    def active_game(self, puuid: str) -> dict | None:
        try:
            return self._get(self.platform, f"/lol/spectator/v5/active-games/by-summoner/{puuid}")
        except NotFound:
            return None


def parse_riot_id(text: str, default_tag: str = "TW2") -> tuple[str, str]:
    text = text.strip()
    if "#" in text:
        name, tag = text.rsplit("#", 1)
        return name.strip(), tag.strip() or default_tag
    return text, default_tag
