"""桌面版進入點：背景啟動 Streamlit，用原生視窗（pywebview / WebView2）顯示，關掉視窗就整個結束。

桌面捷徑用 .venv\\Scripts\\pythonw.exe -m lolstats.desktop 啟動（setup_desktop.bat 會建好）。
"""
from __future__ import annotations

import html
import os
import socket
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

import psutil

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
DATA_DIR = Path(os.environ.get("LOLSTATS_DATA_DIR", ROOT / "data"))
LOG_PATH = DATA_DIR / "desktop.log"
ICON_PATH = ROOT / "assets" / "lolstats.ico"
PREFERRED_PORT = 8502
APP_ID = "lolstats.desktop"

LOADING_HTML = """<!doctype html><html><body style="margin:0;height:100vh;display:flex;align-items:center;
justify-content:center;background:#0e1117;color:#c8aa6e;font:18px 'Microsoft JhengHei',sans-serif">
<div>載入中…</div></body></html>"""

# 本機連線不要走系統 proxy（公司網路常設 proxy，會把 127.0.0.1 也轉出去）
_opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def pick_port() -> int:
    """8502 空著就用（跟 run.bat 一樣）；被佔用（例如 run.bat 還開著）就換一個空的。"""
    for port in (PREFERRED_PORT, 0):
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
            try:
                s.bind(("127.0.0.1", port))
                return s.getsockname()[1]
            except OSError:
                continue
    raise RuntimeError("找不到可用的 port")


def _console_python() -> str:
    """子行程用 python.exe（pythonw 沒有 stdout，Streamlit 會出問題），視窗由 CREATE_NO_WINDOW 藏起來。"""
    exe = Path(sys.executable)
    if exe.name.lower() == "pythonw.exe":
        cand = exe.with_name("python.exe")
        if cand.exists():
            return str(cand)
    return str(exe)


def start_server(port: int) -> subprocess.Popen:
    DATA_DIR.mkdir(parents=True, exist_ok=True)
    log = open(LOG_PATH, "w", encoding="utf-8")
    cmd = [
        _console_python(), "-m", "streamlit", "run", str(HERE / "app.py"),
        "--server.port", str(port),
        "--server.address", "127.0.0.1",
        "--server.headless", "true",
        "--browser.gatherUsageStats", "false",
        "--client.toolbarMode", "minimal",
    ]
    env = {**os.environ, "PYTHONIOENCODING": "utf-8", "PYTHONUTF8": "1"}
    flags = subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0
    return subprocess.Popen(cmd, cwd=ROOT, stdin=subprocess.DEVNULL, stdout=log,
                            stderr=subprocess.STDOUT, env=env, creationflags=flags)


def wait_ready(proc: subprocess.Popen, port: int, timeout: float = 90) -> bool:
    url = f"http://127.0.0.1:{port}/_stcore/health"
    deadline = time.time() + timeout
    while time.time() < deadline:
        if proc.poll() is not None:
            return False
        try:
            with _opener.open(url, timeout=1) as r:
                if r.status == 200:
                    return True
        except OSError:
            pass
        time.sleep(0.3)
    return False


def stop_server(proc: subprocess.Popen) -> None:
    """連子行程一起收掉（uv 的 venv python.exe 在 Windows 上會再開一層子行程）。"""
    try:
        parent = psutil.Process(proc.pid)
    except psutil.NoSuchProcess:
        return
    procs = parent.children(recursive=True) + [parent]
    for p in procs:
        try:
            p.terminate()
        except psutil.NoSuchProcess:
            pass
    _, alive = psutil.wait_procs(procs, timeout=3)
    for p in alive:
        try:
            p.kill()
        except psutil.NoSuchProcess:
            pass


def _error_html() -> str:
    try:
        tail = LOG_PATH.read_text(encoding="utf-8", errors="replace")[-4000:]
    except OSError:
        tail = "（沒有 log）"
    return f"""<!doctype html><html><body style="background:#0e1117;color:#ddd;font:14px 'Microsoft JhengHei',sans-serif;padding:20px">
<h3 style="color:#e84057">啟動失敗</h3><div>完整 log：{html.escape(str(LOG_PATH))}</div>
<pre style="white-space:pre-wrap;background:#1a1d24;padding:12px">{html.escape(tail)}</pre></body></html>"""


def _set_app_id() -> None:
    """讓工作列顯示自己的圖示，不跟 python 混在一起。"""
    if os.name == "nt":
        try:
            import ctypes
            ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID(APP_ID)
        except Exception:
            pass


def main() -> None:
    import webview

    _set_app_id()
    port = pick_port()
    proc = start_server(port)
    window = webview.create_window("LoL 戰績", html=LOADING_HTML, width=1440, height=900,
                                   min_size=(960, 640), background_color="#0E1117")

    def boot():
        if wait_ready(proc, port):
            window.load_url(f"http://127.0.0.1:{port}/")
        else:
            window.load_html(_error_html())

    try:
        webview.start(boot, icon=str(ICON_PATH) if ICON_PATH.exists() else None)
    finally:
        stop_server(proc)


if __name__ == "__main__":
    main()
