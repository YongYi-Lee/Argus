//! 用真實資料庫量查詢速度：ARGUS_DB=路徑 cargo test --release --test bench_db -- --ignored --nocapture
//! 有設 ARGUS_OUT（資料夾）的話，順便把每個查詢的結果寫成 JSON，拿來比對改版前後是否一樣。
use argus_lib::db::Db;
use serde_json::Value;
use std::time::Instant;

#[test]
#[ignore]
fn bench() {
    let Ok(path) = std::env::var("ARGUS_DB") else { return };
    let out = std::env::var("ARGUS_OUT").ok();
    let t = Instant::now();
    let db = Db::open(path.as_ref()).unwrap();
    println!("open（含第一次升級）: {:?}", t.elapsed());
    let me: String = rusqlite::Connection::open(&path)
        .unwrap()
        .query_row("SELECT puuid FROM player_games GROUP BY puuid ORDER BY COUNT(*) DESC LIMIT 1", [], |r| r.get(0))
        .unwrap();
    let save = |name: &str, v: Value| {
        if let Some(dir) = &out {
            std::fs::write(format!("{dir}/{name}.json"), v.to_string()).unwrap();
        }
    };
    macro_rules! time {
        ($name:expr, $e:expr) => {{
            let t = Instant::now();
            let r = $e;
            let ms = t.elapsed();
            let v = serde_json::to_value(&r).unwrap();
            println!("{}: {:?} ({} bytes)", $name, ms, v.to_string().len());
            save($name, v.clone());
            v
        }};
    }
    time!("list_games", db.list_games(&me, &[], 0, 30).unwrap());
    time!("list_games_filtered", db.list_games(&me, &[2400], 30, 30).unwrap());
    time!("queue_counts", db.queue_counts(&me).unwrap());
    time!("record", db.record(&me, &[]).unwrap());
    time!("record_filtered", db.record(&me, &[2400, 450]).unwrap());
    let people = time!("people", db.people(&me, 2).unwrap());
    time!("compact_games", db.compact_games(&me, &[]).unwrap());
    time!("baseline_rows", db.baseline_rows(0).unwrap().1);
    let others: Vec<String> =
        people.as_array().unwrap().iter().take(20).map(|p| p["puuid"].as_str().unwrap().to_owned()).collect();
    time!(
        "encounters",
        others.iter().map(|o| db.encounters(&me, o, 5000).unwrap()).collect::<Vec<_>>()
    );
}
