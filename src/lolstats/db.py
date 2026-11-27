"""本機 SQLite 快取。對局資料結束後不會再變，抓過一次就永久存著，省 API 額度。"""
from __future__ import annotations

import json
import sqlite3
import threading
from pathlib import Path

SCHEMA = """
CREATE TABLE IF NOT EXISTS matches (
    match_id      TEXT PRIMARY KEY,
    game_creation INTEGER,
    queue_id      INTEGER,
    data          TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS timelines (
    match_id TEXT PRIMARY KEY,
    data     TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS player_matches (
    puuid         TEXT NOT NULL,
    match_id      TEXT NOT NULL,
    game_creation INTEGER,
    queue_id      INTEGER,
    PRIMARY KEY (puuid, match_id)
);
CREATE INDEX IF NOT EXISTS idx_pm_puuid ON player_matches(puuid, game_creation DESC);
"""


class Cache:
    VERSION = 2   # 改了這個類別就加 1，讓執行中的網頁換用新物件
    def __init__(self, path: Path):
        path.parent.mkdir(parents=True, exist_ok=True)
        self._conn = sqlite3.connect(path, check_same_thread=False)
        self._lock = threading.Lock()
        with self._lock:
            self._conn.executescript(SCHEMA)

    # ---- matches
    def get_match(self, match_id: str) -> dict | None:
        with self._lock:
            row = self._conn.execute("SELECT data FROM matches WHERE match_id=?", (match_id,)).fetchone()
        return json.loads(row[0]) if row else None

    def has_match(self, match_id: str) -> bool:
        with self._lock:
            return self._conn.execute("SELECT 1 FROM matches WHERE match_id=?", (match_id,)).fetchone() is not None

    def put_match(self, match: dict) -> None:
        info = match["info"]
        mid = match["metadata"]["matchId"]
        created = info.get("gameCreation", 0)
        queue = info.get("queueId", 0)
        with self._lock, self._conn:
            self._conn.execute(
                "INSERT OR REPLACE INTO matches VALUES (?,?,?,?)",
                (mid, created, queue, json.dumps(match, ensure_ascii=False)),
            )
            self._conn.executemany(
                "INSERT OR IGNORE INTO player_matches VALUES (?,?,?,?)",
                [(p, mid, created, queue) for p in match["metadata"].get("participants", [])],
            )

    def matches_for(self, puuid: str, queues: list[int] | None = None, limit: int | None = None) -> list[dict]:
        sql = "SELECT m.data FROM player_matches pm JOIN matches m USING(match_id) WHERE pm.puuid=?"
        args: list = [puuid]
        if queues:
            sql += f" AND pm.queue_id IN ({','.join('?' * len(queues))})"
            args += queues
        sql += " ORDER BY pm.game_creation DESC"
        if limit:
            sql += " LIMIT ?"
            args.append(limit)
        with self._lock:
            rows = self._conn.execute(sql, args).fetchall()
        return [json.loads(r[0]) for r in rows]

    def lcu_matches(self) -> list[dict]:
        with self._lock:
            rows = self._conn.execute("SELECT data FROM matches WHERE data LIKE '%\"source\": \"lcu\"%'").fetchall()
        return [m for m in (json.loads(r[0]) for r in rows) if m.get("source") == "lcu"]

    def count_for(self, puuid: str) -> int:
        with self._lock:
            return self._conn.execute("SELECT COUNT(*) FROM player_matches WHERE puuid=?", (puuid,)).fetchone()[0]

    # ---- timelines
    def get_timeline(self, match_id: str) -> dict | None:
        with self._lock:
            row = self._conn.execute("SELECT data FROM timelines WHERE match_id=?", (match_id,)).fetchone()
        return json.loads(row[0]) if row else None

    def put_timeline(self, match_id: str, tl: dict) -> None:
        with self._lock, self._conn:
            self._conn.execute("INSERT OR REPLACE INTO timelines VALUES (?,?)", (match_id, json.dumps(tl)))
