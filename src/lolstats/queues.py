"""佇列 ID 對照。

已用你帳號實際資料確認：1750 = 競技場（gameMode CHERRY，6 隊 × 3 人）；2400 = 大亂鬥：混亂（ARAM: Mayhem，gameMode KIWI，官方 API 不提供，只能從客戶端匯入）。
其他輪替模式（900/1900/2400 等）的 ID 依訓練資料記憶，未查證。
"""

QUEUES = {
    400: "一般選角",
    420: "單雙排",
    430: "一般盲選",
    440: "彈性積分",
    450: "隨機單中",
    480: "快速對戰",
    490: "快速對戰",
    700: "Clash",
    900: "阿福快打",
    1700: "競技場",
    1740: "競技場",
    1750: "競技場",
    1900: "阿福快打",
    2400: "大亂鬥：混亂",
    0: "自訂",
}

ARAM = 450
ARENA = {1700, 1740, 1750}

MAYHEM_LABEL = "大亂鬥：混亂"
FILTERS = {   # 第一個是各頁的預設
    MAYHEM_LABEL: "lcu",   # 官方 API 拿不到，從客戶端匯入（目前客戶端匯入的全是這個模式）
    "全部": None,
    "隨機單中（ARAM）": [450],
    "競技場": sorted(ARENA),
    "單雙排": [420],
    "彈性積分": [440],
    "一般": [400, 430, 480, 490],
}

# 官方政策：不能顯示競技場模式的強化 / 裝備勝率 → 裝備統計時排除
NO_ITEM_STATS = ARENA   # 客戶端匯入的對局（Mayhem 等）另外在 stats.item_table 排除


def queue_name(qid: int, game_mode: str = "") -> str:
    if qid in QUEUES:
        return QUEUES[qid]
    return {"CHERRY": "競技場", "ARAM": "隨機單中"}.get(game_mode, game_mode or f"佇列 {qid}")
