"""設定：讀寫專案根目錄的 .env。"""
from __future__ import annotations

import os
from dataclasses import dataclass
from pathlib import Path

from dotenv import dotenv_values, set_key

ROOT = Path(__file__).resolve().parents[2]
ENV_PATH = ROOT / ".env"
DATA_DIR = Path(os.environ.get("LOLSTATS_DATA_DIR", ROOT / "data"))


@dataclass
class Settings:
    api_key: str
    platform: str          # 伺服器，例如 tw2（summoner / league / spectator 用）
    region: str            # 對戰資料路由，tw2 屬於 sea（match-v5 用）
    account_region: str    # account-v1 路由（americas / asia / europe 都可）
    default_riot_id: str   # 例如 名字#TW2
    lol_dir: str           # LoL 安裝路徑（找 lockfile 用）


def load() -> Settings:
    env = {**dotenv_values(ENV_PATH, encoding="utf-8")} if ENV_PATH.exists() else {}

    def get(name: str, default: str = "") -> str:
        return (os.environ.get(name) or env.get(name) or default).strip()

    return Settings(
        api_key=get("RIOT_API_KEY"),
        platform=get("PLATFORM", "tw2").lower(),
        region=get("REGION", "sea").lower(),
        account_region=get("ACCOUNT_REGION", "asia").lower(),
        default_riot_id=get("DEFAULT_RIOT_ID"),
        lol_dir=get("LOL_DIR", r"C:\Riot Games\League of Legends"),
    )


def save(name: str, value: str) -> None:
    """寫回 .env（沒有就建立），並同步到目前行程的環境變數。"""
    ENV_PATH.touch(exist_ok=True)
    # 加引號：值裡的 # 不會被當成註解；明確用 UTF-8，中文 Riot ID 才不會壞
    set_key(str(ENV_PATH), name, value, quote_mode="always", encoding="utf-8")
    os.environ[name] = value
