import { useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";

type State =
  | { kind: "idle" }
  | { kind: "checking" }
  | { kind: "latest" }
  | { kind: "available"; update: Update }
  | { kind: "downloading"; percent: number | null }
  | { kind: "error"; message: string };

/** 側欄底部：目前版本、檢查更新、一鍵更新。開啟時自動檢查一次。 */
export function Updater() {
  const [version, setVersion] = useState("");
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = async (silent: boolean) => {
    setState({ kind: "checking" });
    try {
      const update = await check();
      setState(update ? { kind: "available", update } : silent ? { kind: "idle" } : { kind: "latest" });
    } catch (e) {
      // 開啟時的自動檢查失敗（沒網路之類）不吵使用者
      setState(silent ? { kind: "idle" } : { kind: "error", message: String(e) });
    }
  };

  useEffect(() => {
    getVersion().then(setVersion).catch(() => {});
    run(true);
  }, []);

  const install = async (update: Update) => {
    let total = 0;
    let got = 0;
    setState({ kind: "downloading", percent: null });
    try {
      await update.downloadAndInstall((e) => {
        if (e.event === "Started") total = e.data.contentLength ?? 0;
        if (e.event === "Progress") {
          got += e.data.chunkLength;
          setState({ kind: "downloading", percent: total ? Math.round((got / total) * 100) : null });
        }
      });
      await relaunch();
    } catch (e) {
      setState({ kind: "error", message: String(e) });
    }
  };

  return (
    <div className="updater">
      {state.kind === "available" ? (
        <button onClick={() => install(state.update)}>更新到 v{state.update.version}</button>
      ) : state.kind === "downloading" ? (
        <span>下載中{state.percent !== null ? ` ${state.percent}%` : "…"}</span>
      ) : (
        <button className="link" disabled={state.kind === "checking"} onClick={() => run(false)}>
          {state.kind === "checking" ? "檢查中…" : "檢查更新"}
        </button>
      )}
      {state.kind === "latest" && <span>已是最新版</span>}
      {state.kind === "error" && (
        <span className="error" title={state.message}>
          更新失敗
        </span>
      )}
      <span className="sub">v{version}</span>
    </div>
  );
}
