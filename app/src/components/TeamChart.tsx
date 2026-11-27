import { useId, useMemo, useRef, useState } from "react";
import type { TeamPoint } from "../lib/timeline";

// 兩隊顏色已用 dataviz 的 validate_palette.js 檢查過（深色背景 #151922，色盲 ΔE 21.6，全部通過）
export const BLUE = "#4c8dff";
export const RED = "#f0506e";
const INK = "#8b93a5";
const GRID = "#ffffff14";

const W = 760;
const H = 220;
const PAD = { l: 52, r: 76, t: 12, b: 26 };

const fmt = (v: number, money: boolean) => (money && Math.abs(v) >= 1000 ? `${(v / 1000).toFixed(1)}k` : Math.round(v).toLocaleString());

function ticks(min: number, max: number, count = 4) {
  const span = max - min || 1;
  const raw = span / count;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].map((x) => x * mag).find((x) => x >= raw) ?? raw;
  const out = [];
  for (let v = Math.ceil(min / step) * step; v <= max + 1e-9; v += step) out.push(Math.round(v * 1e6) / 1e6);
  return out;
}

/**
 * mode "diff"：經濟差（藍 - 紅），零線以上藍、以下紅。
 * mode "both"：兩條線，藍方、紅方。
 */
export function TeamChart({ points, mode, label, money = true }: { points: TeamPoint[]; mode: "diff" | "both"; label: string; money?: boolean }) {
  const id = useId().replace(/:/g, "");
  const [hover, setHover] = useState<number | null>(null);
  const [table, setTable] = useState(false);
  const svg = useRef<SVGSVGElement>(null);

  const g = useMemo(() => {
    const xs = points.map((p) => p.minute);
    const xMax = Math.max(...xs, 1);
    const vals = mode === "diff" ? points.map((p) => p.diff) : points.flatMap((p) => [p.blue, p.red]);
    let lo = Math.min(...vals, 0);
    let hi = Math.max(...vals, 0);
    if (mode === "diff") {
      const m = Math.max(Math.abs(lo), Math.abs(hi), 1); // 零線置中，兩邊對稱好比較
      lo = -m;
      hi = m;
    }
    const x = (v: number) => PAD.l + (v / xMax) * (W - PAD.l - PAD.r);
    const y = (v: number) => PAD.t + (1 - (v - lo) / (hi - lo || 1)) * (H - PAD.t - PAD.b);
    const path = (f: (p: TeamPoint) => number) => points.map((p, i) => `${i ? "L" : "M"}${x(p.minute).toFixed(1)},${y(f(p)).toFixed(1)}`).join("");
    const xt = ticks(0, xMax, 6).filter((v) => v <= xMax);
    return { x, y, lo, hi, xMax, path, yt: ticks(lo, hi, 4), xt };
  }, [points, mode]);

  if (points.length < 2) return <p className="sub">時間軸資料不足。</p>;

  const onMove = (e: React.PointerEvent) => {
    const r = svg.current!.getBoundingClientRect();
    const px = ((e.clientX - r.left) / r.width) * W;
    const minute = ((px - PAD.l) / (W - PAD.l - PAD.r)) * g.xMax;
    let best = 0;
    points.forEach((p, i) => Math.abs(p.minute - minute) < Math.abs(points[best].minute - minute) && (best = i));
    setHover(best);
  };

  const last = points[points.length - 1];
  const h = hover === null ? null : points[hover];
  const zero = g.y(0);

  return (
    <figure className="chart">
      <figcaption className="row between">
        <span className="row">
          {label}
          {mode === "both" && (
            <span className="legend">
              <span><i style={{ background: BLUE }} />藍方</span>
              <span><i style={{ background: RED }} />紅方</span>
            </span>
          )}
        </span>
        <button className="link sub" onClick={() => setTable(!table)}>
          {table ? "看圖" : "看表格"}
        </button>
      </figcaption>
      {table ? (
        <div className="chart-table">
          <table className="detail-table">
            <thead>
              <tr>
                <th className="num">分鐘</th>
                <th className="num">藍方</th>
                <th className="num">紅方</th>
                <th className="num">差距（藍 - 紅）</th>
              </tr>
            </thead>
            <tbody>
              {points.map((p) => (
                <tr key={p.minute}>
                  <td className="num">{Math.round(p.minute)}</td>
                  <td className="num">{fmt(p.blue, money)}</td>
                  <td className="num">{fmt(p.red, money)}</td>
                  <td className="num">{fmt(p.diff, money)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <div className="chart-wrap">
          <svg ref={svg} viewBox={`0 0 ${W} ${H}`} onPointerMove={onMove} onPointerLeave={() => setHover(null)} role="img" aria-label={label}>
            <defs>
              <clipPath id={`above-${id}`}>
                <rect x={0} y={0} width={W} height={zero} />
              </clipPath>
              <clipPath id={`below-${id}`}>
                <rect x={0} y={zero} width={W} height={H} />
              </clipPath>
            </defs>
            {g.yt.map((v) => (
              <g key={v}>
                <line x1={PAD.l} x2={W - PAD.r} y1={g.y(v)} y2={g.y(v)} stroke={v === 0 && mode === "diff" ? INK : GRID} strokeWidth={1} />
                <text x={PAD.l - 6} y={g.y(v) + 4} textAnchor="end" fontSize={11} fill={INK}>
                  {fmt(v, money)}
                </text>
              </g>
            ))}
            {g.xt.map((v) => (
              <text key={v} x={g.x(v)} y={H - 8} textAnchor="middle" fontSize={11} fill={INK}>
                {v} 分
              </text>
            ))}
            {mode === "diff" ? (
              <>
                {(["above", "below"] as const).map((side) => (
                  <path
                    key={side}
                    d={`${g.path((p) => p.diff)}L${g.x(last.minute)},${zero}L${g.x(points[0].minute)},${zero}Z`}
                    fill={side === "above" ? BLUE : RED}
                    fillOpacity={0.28}
                    clipPath={`url(#${side}-${id})`}
                  />
                ))}
                <path d={g.path((p) => p.diff)} fill="none" stroke="#c9ced8" strokeWidth={2} strokeLinejoin="round" />
                <text x={W - PAD.r + 6} y={PAD.t + 10} fontSize={11} fill={INK}>藍方領先</text>
                <text x={W - PAD.r + 6} y={H - PAD.b - 2} fontSize={11} fill={INK}>紅方領先</text>
              </>
            ) : (
              <>
                <path d={g.path((p) => p.blue)} fill="none" stroke={BLUE} strokeWidth={2} strokeLinejoin="round" />
                <path d={g.path((p) => p.red)} fill="none" stroke={RED} strokeWidth={2} strokeLinejoin="round" />
                <text x={W - PAD.r + 6} y={g.y(last.blue) + 4} fontSize={11} fill="#e6e8ee">藍 {fmt(last.blue, money)}</text>
                <text x={W - PAD.r + 6} y={g.y(last.red) + (Math.abs(g.y(last.red) - g.y(last.blue)) < 14 ? 16 : 4)} fontSize={11} fill="#e6e8ee">
                  紅 {fmt(last.red, money)}
                </text>
              </>
            )}
            {h && (
              <g pointerEvents="none">
                <line x1={g.x(h.minute)} x2={g.x(h.minute)} y1={PAD.t} y2={H - PAD.b} stroke={INK} strokeWidth={1} />
                {mode === "diff" ? (
                  <circle cx={g.x(h.minute)} cy={g.y(h.diff)} r={4} fill="#c9ced8" stroke="#151922" strokeWidth={2} />
                ) : (
                  <>
                    <circle cx={g.x(h.minute)} cy={g.y(h.blue)} r={4} fill={BLUE} stroke="#151922" strokeWidth={2} />
                    <circle cx={g.x(h.minute)} cy={g.y(h.red)} r={4} fill={RED} stroke="#151922" strokeWidth={2} />
                  </>
                )}
              </g>
            )}
          </svg>
          {h && (
            <div className="tip" style={{ left: `${(g.x(h.minute) / W) * 100}%` }}>
              <div className="sub">{Math.round(h.minute)} 分</div>
              <div><i style={{ background: BLUE }} /><b>{fmt(h.blue, money)}</b> 藍方</div>
              <div><i style={{ background: RED }} /><b>{fmt(h.red, money)}</b> 紅方</div>
              <div><b>{h.diff > 0 ? "+" : ""}{fmt(h.diff, money)}</b> 差距</div>
            </div>
          )}
        </div>
      )}
    </figure>
  );
}
