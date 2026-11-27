"""`uv run lol-stats` 的進入點：啟動 Streamlit（port 8502，避開 txf-monitor 的 8501）。"""
import sys
from pathlib import Path


def main():
    from streamlit.web import cli as stcli

    app = Path(__file__).with_name("app.py")
    sys.argv = ["streamlit", "run", str(app), "--server.port", "8502", "--browser.gatherUsageStats", "false"]
    sys.exit(stcli.main())


if __name__ == "__main__":
    main()
