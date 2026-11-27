"""LoL 客戶端本機 API（LCU）。只在你電腦上、客戶端開著時能用。

端點依社群文件（hextechdocs、lcu-driver），未在實機測試。
"""
from __future__ import annotations

import re
from pathlib import Path

import psutil
import requests
import urllib3

urllib3.disable_warnings(urllib3.exceptions.InsecureRequestWarning)  # 本機自簽憑證


class LCUNotRunning(Exception):
    pass


def find_credentials(lol_dir: str) -> tuple[int, str]:
    """先從 LeagueClientUx 行程參數找 port / token，找不到再讀 lockfile。"""
    for proc in psutil.process_iter(["name", "cmdline"]):
        try:
            if (proc.info["name"] or "").lower().startswith("leagueclientux"):
                cmd = " ".join(proc.info["cmdline"] or [])
                port = re.search(r"--app-port=(\d+)", cmd)
                token = re.search(r"--remoting-auth-token=([\w-]+)", cmd)
                if port and token:
                    return int(port.group(1)), token.group(1)
        except (psutil.AccessDenied, psutil.NoSuchProcess):
            continue
    lock = Path(lol_dir) / "lockfile"
    if lock.exists():
        # 格式：LeagueClient:pid:port:password:https
        parts = lock.read_text().strip().split(":")
        if len(parts) >= 5:
            return int(parts[2]), parts[3]
    raise LCUNotRunning("找不到 LoL 客戶端（沒開，或安裝路徑不是預設，可在 .env 設 LOL_DIR）")


class LCU:
    def __init__(self, lol_dir: str):
        port, token = find_credentials(lol_dir)
        self.base = f"https://127.0.0.1:{port}"
        self.s = requests.Session()
        self.s.auth = ("riot", token)
        self.s.verify = False

    def _req(self, method: str, path: str, **kw):
        r = self.s.request(method, self.base + path, timeout=5, **kw)
        if r.status_code >= 400:
            raise RuntimeError(f"LCU {method} {path} → {r.status_code} {r.text[:200]}")
        return r.json() if r.content else None

    def phase(self) -> str:
        return self._req("GET", "/lol-gameflow/v1/gameflow-phase") or ""

    def current_summoner(self) -> dict:
        return self._req("GET", "/lol-summoner/v1/current-summoner")

    def match_history(self, beg: int = 0, end: int = 20, puuid: str | None = None) -> list[dict]:
        """自己的對局清單（摘要，只含自己）。有 puuid 時用可分頁的端點，失敗再退回 current-summoner。"""
        params = {"begIndex": beg, "endIndex": end}
        r = None
        if puuid:
            try:
                r = self._req("GET", f"/lol-match-history/v1/products/lol/{puuid}/matches", params=params)
            except RuntimeError:
                r = None
        if r is None:
            r = self._req("GET", "/lol-match-history/v1/products/lol/current-summoner/matches", params=params)
        return ((r or {}).get("games") or {}).get("games") or []

    def game(self, game_id: int) -> dict:
        """單場完整資料（10 人）。"""
        return self._req("GET", f"/lol-match-history/v1/games/{game_id}")

    def game_timeline(self, game_id: int) -> dict | None:
        """單場時間軸（每分鐘經濟、事件）。端點依社群文件，未查證；拿不到回 None。"""
        try:
            return self._req("GET", f"/lol-match-history/v1/game-timelines/{game_id}")
        except RuntimeError:
            return None

    def my_champion(self) -> int:
        """選角階段自己目前選的（或預選的）英雄 ID，沒有回 0。"""
        try:
            s = self._req("GET", "/lol-champ-select/v1/session")
        except RuntimeError:
            return 0
        me = next((p for p in s.get("myTeam", []) if p.get("cellId") == s.get("localPlayerCellId")), None)
        if not me:
            return 0
        return me.get("championId") or me.get("championPickIntent") or 0

    def apply_rune_page(self, name: str, primary: int, sub: int, perks: list[int]) -> None:
        """刪掉目前的符文頁（可刪的話）再建一頁新的並設為目前頁。"""
        try:
            cur = self._req("GET", "/lol-perks/v1/currentpage")
            if cur and cur.get("isDeletable", True) and cur.get("id"):
                self._req("DELETE", f"/lol-perks/v1/pages/{cur['id']}")
        except RuntimeError:
            pass
        self._req("POST", "/lol-perks/v1/pages", json={
            "name": name[:25],
            "primaryStyleId": int(primary),
            "subStyleId": int(sub),
            "selectedPerkIds": [int(x) for x in perks],
            "current": True,
        })
