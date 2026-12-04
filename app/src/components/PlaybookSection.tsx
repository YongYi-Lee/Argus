// 大亂鬥分頁英雄詳情裡的「套路」區塊，內容同 mayhem-playbook 的 playbook.html。
import { AUGMENT_RARITY, augmentName, type StaticData } from "../lib/static";
import { pct, signed, type PbChamp, type PlaybookState } from "../lib/playbook";
import { Augment, Item } from "./Icons";

function Aug({ s, c, id }: { s: StaticData; c: PbChamp; id: string }) {
  const a = c.augs[id];
  const n = Number(id);
  return (
    <span className="pb-aug" title={a ? `選取率 ${pct(a.p)}` : undefined}>
      <Augment s={s} id={n} size={22} />
      <span style={{ color: AUGMENT_RARITY[s.augments[n]?.rarity ?? ""] }}>{augmentName(s, n)}</span>
      {a && <b className={a.s >= 0 ? "pos" : "neg"}>{signed(a.s)}</b>}
      {a?.st?.length ? <small>只在第 {a.st.join("、")} 輪</small> : null}
    </span>
  );
}

function Augs({ s, c, ids }: { s: StaticData; c: PbChamp; ids: string[] }) {
  return <span className="pb-augs">{ids.map((id) => <Aug key={id} s={s} c={c} id={id} />)}</span>;
}

function Items({ s, ids }: { s: StaticData; ids: number[] }) {
  return (
    <span className="mh-items">
      {ids.map((id, i) => (
        <span key={i} className="mh-step">
          {i > 0 && <span className="mh-arrow">›</span>}
          <Item s={s} id={id} size={26} />
        </span>
      ))}
    </span>
  );
}

export function PlaybookSection({ s, champId, pb }: { s: StaticData; champId: number; pb: PlaybookState | null }) {
  if (!pb) return null;
  const c = pb.data?.champs[String(champId)];
  const head = (
    <h3>
      套路
      <small className="sub">
        {pb.data ? `・資料 ${pb.data.generated.replace("T", " ")}` : ""}
        {pb.newerSchema != null && "・有新格式的資料，請更新 Argus"}
      </small>
    </h3>
  );
  if (!c) {
    return (
      <section className="mh-card pb">
        {head}
        <p className="sub">{pb.data ? "這隻英雄沒有套路資料。" : "還沒抓到套路資料（需要網路，啟動後幾秒會自動抓）。"}</p>
      </section>
    );
  }
  return (
    <section className="mh-card pb">
      {head}
      <p className="sub">
        勝率 {pct(c.wr)}・前 5% 玩家 {pct(c.wr_top)}
        {c.n ? `・${c.n.toLocaleString()} 場` : ""}
        {c.tier ? `・ARAMKit 評級 ${c.tier}` : ""}
      </p>
      {!c.themes.length && <p className="sub">這隻沒有明顯的套路，拿萬用好卡、出主流裝就好。</p>}
      {c.themes.map((t, i) => {
        const core = t.core.filter((id) => id !== t.opener);
        return (
          <div key={i} className="pb-theme">
            <h4>
              套路 {i + 1}：{t.name}
              {t.ai && <small className="sub">（說明由 {t.ai} 依數據撰寫）</small>}
            </h4>
            <p className="pb-goal">{t.goal}</p>
            <p className="pb-how">{t.how}</p>
            {t.synergy && <p className="pb-syn">★ {t.synergy}</p>}
            <div className="pb-row"><span className="k">開局找</span><Augs s={s} c={c} ids={[t.opener]} /></div>
            {core.length > 0 && <div className="pb-row"><span className="k">接著拿</span><Augs s={s} c={c} ids={core} /></div>}
            {t.follow.length > 0 && <div className="pb-row"><span className="k">也可以</span><Augs s={s} c={c} ids={t.follow} /></div>}
            {t.build && (
              <>
                <div className="pb-row"><span className="k">出裝</span><Items s={s} ids={t.build.order} /></div>
                {t.build.boots != null && (
                  <div className="pb-row">
                    <span className="k">鞋子</span>
                    {t.build.boots === 0 ? <span className="sub">不買鞋</span> : <Items s={s} ids={[t.build.boots]} />}
                  </div>
                )}
                {t.build.later.length > 0 && <div className="pb-row"><span className="k">後續</span><Items s={s} ids={t.build.later} /></div>}
                {t.build.anchor && (
                  <p className="sub pb-note">
                    （拿到「{augmentName(s, Number(t.build.anchor))}」的玩家實際出裝，出齊三件勝率 {pct(t.build.wr)}）
                  </p>
                )}
              </>
            )}
            {t.avoid.length > 0 && <div className="pb-row"><span className="k">這套別拿</span><Augs s={s} c={c} ids={t.avoid} /></div>}
          </div>
        );
      })}
      {c.generic.length > 0 && <div className="pb-row"><span className="k">萬用好卡</span><Augs s={s} c={c} ids={c.generic} /></div>}
      {c.traps.length > 0 && <div className="pb-row"><span className="k">別拿</span><Augs s={s} c={c} ids={c.traps} /></div>}
    </section>
  );
}
