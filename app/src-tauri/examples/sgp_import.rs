//! 不開視窗，直接用 app 的匯入流程從 SGP 抓自己的戰績，印出驗收數字。
//! 用法：cargo run --example sgp_import -- <資料庫路徑>

use lolstats_lib::{db::Db, import, lcu::{DEFAULT_LOL_DIR, Lcu}, sgp::Sgp};
use serde_json::Value;
use std::sync::Mutex;
use std::time::Instant;

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).expect("要給資料庫路徑");
    let db = Mutex::new(Db::open(path.as_ref())?);
    let lcu = Lcu::connect(DEFAULT_LOL_DIR.as_ref())?;
    let me: Value = lcu.get("/lol-summoner/v1/current-summoner").await?;
    let puuid = me["puuid"].as_str().unwrap().to_owned();
    let sgp = Sgp::new(&lcu).await?;
    for round in 1..=2 {
        let t = Instant::now();
        let mut pages = 0;
        let p = import::run(&db, &lcu, &sgp, &puuid, |p| pages += !p.done as u32).await?;
        println!(
            "第 {round} 次：請求 {pages} 頁，抓 {} 場，新增 {} 場，本機共 {} 場，{:.1}s",
            p.fetched, p.added, p.total, t.elapsed().as_secs_f32()
        );
    }
    let c = db.lock().unwrap().coverage(&puuid)?;
    let pct = |n: i64| 100.0 * n as f64 / c.mayhem_rows.max(1) as f64;
    println!("本機 {} 場；大亂鬥參賽者 {} 筆，有 challenges {:.1}%，有補隊友補血 {:.1}%", c.games, c.mayhem_rows,
        pct(c.mayhem_with_challenges), pct(c.mayhem_with_ally_heal));
    println!("各模式：{:?}", c.by_queue);
    let first = sgp.summary(&lcu, &puuid, 0, 1).await?;
    let id = lolstats_lib::db::match_id(&first[0])?;
    let t = sgp.timeline(&lcu, &id).await?;
    let frames = t.get("frames").and_then(Value::as_array).map_or(0, Vec::len);
    println!("時間軸 {id}：{frames} 個 frame，第一個有 {} 個事件", t["frames"][0]["events"].as_array().map_or(0, Vec::len));
    Ok(())
}
