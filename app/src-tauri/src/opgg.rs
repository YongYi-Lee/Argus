//! 大亂鬥大混亂（ARAM Mayhem）的英雄評級和出裝，讀 OP.GG 網頁（op.gg/zh-tw/lol/modes/aram-mayhem）。
//! 每個使用者自己抓、存在本機。畫面一律先用存檔（不管多舊），背景的 `refresh_loop` 把超過 24 小時的慢慢重抓。
//! 網頁沒有公開格式，OP.GG 改版就會壞：解析不到東西時回傳錯誤，不要默默顯示空白。

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};

const BASE: &str = "https://op.gg/zh-tw/lol/modes/aram-mayhem";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130 Safari/537.36";
const MAX_AGE: Duration = Duration::from_secs(24 * 3600);
/// 背景重抓時，每隻英雄之間的間隔，別一次打太多請求。
const GAP: Duration = Duration::from_millis(1200);

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).unwrap());
    };
}
re!(RSC_PUSH, r#"self\.__next_f\.push\(\[1,"((?:[^"\\]|\\.)*)"\]\)"#);
re!(PATCH, r"/meta/images/lol/(\d+\.\d+)\.\d+/champion/");
re!(CHAMP, r#"\{"key":"([a-z]+)","name":"[^"]*","image_url":"[^"]*","champion_id":(\d+),"id":\d+,"tier":(\d+),"rank":(\d+)\}"#);
re!(ROW, r"(?s)<tr[^>]*>(.*?)</tr>");
re!(SPELL, r"/spell/([A-Za-z0-9_]+)\.png");
re!(SKILL, r"<strong[^>]*>([QWER])</strong>");
re!(BLOCK, r#"\["\$","\$L[0-9a-f]+",null,\{"data""#);

/// Next.js 把頁面資料（RSC payload）切成很多段塞在 <script> 裡，接回一整串。
pub(crate) fn rsc(page: &str) -> String {
    RSC_PUSH
        .captures_iter(page)
        .filter_map(|c| serde_json::from_str::<String>(&format!("\"{}\"", &c[1])).ok())
        .collect()
}

/// 某個 <caption> 表格裡每一列的 HTML。
fn rows<'a>(page: &'a str, caption: &str) -> Vec<&'a str> {
    let tag = format!("<caption>{caption}</caption>");
    let mut out = vec![];
    let mut rest = page;
    while let Some(i) = rest.find(&tag) {
        rest = &rest[i + tag.len()..];
        let end = rest.find("</table>").unwrap_or(rest.len());
        let body = &rest[..end];
        let body = body.split_once("<tbody>").map_or(body, |(_, b)| b);
        out.extend(ROW.captures_iter(body).map(|c| c.get(1).unwrap().as_str()));
        rest = &rest[end..];
    }
    out
}

pub fn parse_list(page: &str) -> Result<Value> {
    let patch = PATCH.captures(page).context("OP.GG 頁面找不到版本號（可能改版了）")?[1].to_owned();
    let mut seen = std::collections::HashSet::new();
    let mut champs: Vec<Value> = CHAMP
        .captures_iter(&rsc(page))
        .filter(|c| seen.insert(c[1].to_owned()))
        .map(|c| json!({"key": &c[1], "id": c[2].parse::<u32>().unwrap_or(0),
                        "tier": c[3].parse::<u32>().unwrap_or(0), "rank": c[4].parse::<u32>().unwrap_or(0)}))
        .collect();
    if champs.is_empty() {
        bail!("OP.GG 頁面找不到英雄評級（可能改版了）");
    }
    champs.sort_by_key(|c| c["rank"].as_u64());
    Ok(json!({"patch": patch, "champions": champs}))
}

/// RSC 裡元件的 props，例如 `["$","$L6b",null,{"data":[...]}]`，取出每個 `{"data":...}` 物件。
fn blocks(data: &str) -> Vec<Value> {
    BLOCK
        .find_iter(data)
        .filter_map(|m| {
            let start = m.end() - r#"{"data""#.len();
            serde_json::Deserializer::from_str(&data[start..]).into_iter::<Value>().next()?.ok()
        })
        .collect()
}

fn stat_rows(rows: &[Value]) -> Vec<Value> {
    rows.iter()
        .map(|r| json!({"ids": r["ids"], "play": r["play"], "pickRate": r["pick_rate"], "winRate": r["win_rate"]}))
        .collect()
}

/// 出裝頁（/build）：召喚師技能和技能加點。
pub fn parse_build(page: &str) -> Result<Value> {
    let spells: Vec<Vec<String>> = rows(page, "SummonerSpells Table")
        .iter()
        .map(|r| SPELL.captures_iter(r).map(|c| c[1].to_owned()).collect())
        .collect();
    // 技能表：前 3 個字母是主升順序（圖示旁），後面是每一級的加點
    let letters: Vec<String> = rows(page, "SkillOrder Table")
        .first()
        .map(|r| SKILL.captures_iter(r).map(|c| c[1].to_owned()).collect())
        .unwrap_or_default();
    if letters.is_empty() {
        bail!("OP.GG 出裝頁找不到技能加點（可能改版了）");
    }
    let (priority, order) = letters.split_at(letters.len().min(3));
    Ok(json!({"spells": spells, "skillPriority": priority, "skillOrder": order}))
}

/// 裝備頁（/items）：核心裝組合、鞋子、起始裝，各自帶場數、選用率、勝率（百分比）。
pub fn parse_items(page: &str) -> Result<Value> {
    let (mut core, mut starter, mut singles) = (vec![], vec![], vec![]);
    for b in blocks(&rsc(page)) {
        let Some(rows) = b["data"].as_array().filter(|r| !r.is_empty()) else { continue };
        let first = &rows[0];
        if first.get("metaBuildItems").is_some() {
            core = stat_rows(rows);
        } else if first.get("metaStarterItems").is_some() {
            starter = stat_rows(rows);
        } else if first.get("metaItem").is_some() {
            singles.push(stat_rows(rows));
        }
    }
    if core.is_empty() {
        bail!("OP.GG 裝備頁找不到核心裝（可能改版了）");
    }
    // 單件裝備的表依序是鞋子、其他單件
    let boots = singles.into_iter().next().unwrap_or_default();
    Ok(json!({"coreBuilds": core, "boots": boots, "starterItems": starter}))
}

/// 強化符文頁（/augments）：全部強化，tier 0–4 = S–D，5 = 樣本太少。
pub fn parse_augments(page: &str) -> Result<Value> {
    let list = blocks(&rsc(page))
        .into_iter()
        .find_map(|b| {
            let rows = b["data"].as_array()?.clone();
            rows.first()?.get("performance")?;
            Some(rows)
        })
        .context("OP.GG 強化符文頁找不到資料（可能改版了）")?;
    let out: Vec<Value> = list
        .iter()
        .map(|a| json!({"id": a["id"], "tier": a["tier"], "performance": a["performance"], "popular": a["popular"]}))
        .collect();
    Ok(json!({"augments": out}))
}

fn age(path: &Path) -> Option<Duration> {
    let t = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    SystemTime::now().duration_since(t).ok()
}

pub(crate) async fn page(http: &reqwest::Client, url: &str) -> Result<String> {
    let r = http.get(url).header("Accept-Language", "zh-TW").send().await?.error_for_status()?;
    r.text().await.with_context(|| format!("讀取 OP.GG 失敗：{url}"))
}

pub(crate) fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().timeout(Duration::from_secs(30)).user_agent(UA).build()?)
}

fn fresh(dir: &Path, name: &str) -> bool {
    age(&dir.join(format!("{name}.json"))).is_some_and(|a| a < MAX_AGE)
}

/// 有存檔就直接用（不管多舊）；`force` 或沒有存檔才抓新的（加上 fetchedAt 秒數）存檔。抓失敗就退回舊檔。
async fn cached(dir: &Path, name: &str, force: bool, fetch: impl Future<Output = Result<Value>>) -> Result<Value> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{name}.json"));
    let read = || -> Result<Value> { Ok(serde_json::from_str(&std::fs::read_to_string(&path)?)?) };
    if !force {
        if let Ok(v) = read() {
            return Ok(v);
        }
    }
    match fetch.await {
        Ok(mut v) => {
            v["fetchedAt"] = json!(SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_secs());
            std::fs::write(&path, v.to_string())?;
            Ok(v)
        }
        Err(e) => match read() {
            Ok(v) => {
                eprintln!("OP.GG 更新失敗，用舊的：{e:#}");
                Ok(v)
            }
            Err(_) => Err(e),
        },
    }
}

/// 把排名和每隻英雄超過 24 小時（或還沒抓過）的資料重抓一遍。每抓完一份就呼叫 `updated`（"list" 或英雄代號）。
/// `busy()` 為 true（選角、遊戲中）就停下，剩下的等下一輪：一整輪要下載幾十 MB，不要跟遊戲搶網路。
/// 回傳這輪是不是被中斷。
pub async fn refresh_stale(dir: &Path, updated: impl Fn(&str), busy: impl Fn() -> bool) -> Result<bool> {
    if busy() {
        return Ok(true);
    }
    let stale = !fresh(dir, "mayhem_list");
    let list = tier_list(dir, stale).await?;
    if stale {
        updated("list");
    }
    for c in list["champions"].as_array().into_iter().flatten() {
        let Some(key) = c["key"].as_str() else { continue };
        if fresh(dir, &format!("mayhem_{key}")) {
            continue;
        }
        tokio::time::sleep(GAP).await;
        if busy() {
            return Ok(true);
        }
        match build(dir, key, true).await {
            Ok(_) => updated(key),
            Err(e) => eprintln!("OP.GG {key} 更新失敗：{e:#}"),
        }
    }
    Ok(false)
}

/// App 開著就一直跑：啟動後稍等一下先抓一輪，之後每 10 分鐘檢查一次有沒有過期的
/// （檢查只看檔案時間，不打網路；間隔短一點，畫面上「約 N 小時後更新」才準）。
/// 選角、遊戲中不抓（`busy`），被中斷的那輪在 perf.log 記 paused。
pub async fn refresh_loop(dir: std::path::PathBuf, updated: impl Fn(&str), busy: impl Fn() -> bool) {
    tokio::time::sleep(Duration::from_secs(5)).await;
    loop {
        let start = std::time::Instant::now();
        let r = refresh_stale(&dir, &updated, &busy).await;
        let ms = crate::perf::ms_since(start);
        match r {
            Ok(paused) => crate::perf::record("opgg_refresh", ms, true, if paused { serde_json::json!({ "paused": true }) } else { serde_json::Value::Null }),
            Err(e) => {
                crate::perf::record("opgg_refresh", ms, false, serde_json::json!({ "error": format!("{e:#}") }));
                eprintln!("OP.GG 背景更新失敗：{e:#}");
            }
        }
        tokio::time::sleep(Duration::from_secs(600)).await;
    }
}

/// 這些階段不在背景下載 OP.GG（選角、載入、遊戲中）。
pub fn busy_phase(phase: &str) -> bool {
    matches!(phase, "ChampSelect" | "GameStart" | "InProgress" | "Reconnect")
}

pub async fn tier_list(dir: &Path, force: bool) -> Result<Value> {
    cached(dir, "mayhem_list", force, async { parse_list(&page(&client()?, BASE).await?) }).await
}

/// 一隻英雄的出裝：同時抓 /build、/items、/augments 三頁合成一份。
pub async fn build(dir: &Path, key: &str, force: bool) -> Result<Value> {
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_lowercase()) {
        bail!("英雄代號不對：{key}");
    }
    cached(dir, &format!("mayhem_{key}"), force, async {
        let http = client()?;
        let [ub, ui, ua] = ["build", "items", "augments"].map(|p| format!("{BASE}/{key}/{p}"));
        let (b, i, a) = tokio::try_join!(page(&http, &ub), page(&http, &ui), page(&http, &ua))?;
        let mut v = parse_build(&b)?;
        for part in [parse_items(&i)?, parse_augments(&a)?] {
            for (k, x) in part.as_object().into_iter().flatten() {
                v[k] = x.clone();
            }
        }
        Ok(v)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push(s: &str) -> String {
        format!(r#"<script>self.__next_f.push([1,{}])</script>"#, serde_json::to_string(s).unwrap())
    }

    #[test]
    fn parses_tier_list() {
        let page = format!(
            r#"<img src="https://x/meta/images/lol/16.23.1/champion/Ashe.png"/>{}{}"#,
            push(r#"[{"key":"ashe","name":"艾希","image_url":"u","champion_id":22,"id":22,"tier":5,"rank":2},"#),
            push(r#"{"key":"twistedfate","name":"逆命","image_url":"u","champion_id":4,"id":4,"tier":1,"rank":1},{"key":"ashe","name":"艾希","image_url":"u","champion_id":22,"id":22,"tier":5,"rank":2}]"#),
        );
        let v = parse_list(&page).unwrap();
        assert_eq!(v["patch"], "16.23");
        assert_eq!(v["champions"].as_array().unwrap().len(), 2);
        assert_eq!(v["champions"][0]["key"], "twistedfate");
        assert_eq!(v["champions"][1]["tier"], 5);
        assert!(parse_list("<html></html>").is_err());
    }

    #[test]
    fn parses_build_page() {
        let img = |id: &str| format!(r#"<img src="https://x/lol/16.23.1/spell/{id}.png?v=1"/>"#);
        let page = format!(
            "<table><caption>SummonerSpells Table</caption><tbody><tr><td>{}{}</td></tr></tbody></table>\
             <table><caption>SkillOrder Table</caption><tbody><tr><td><strong>Q</strong><strong>W</strong><strong>E</strong>\
             <span><strong translate=\"no\">Q</strong></span><span><strong>W</strong></span><span><strong>R</strong></span></td></tr></tbody></table>",
            img("SummonerFlash"), img("SummonerHaste"),
        );
        let v = parse_build(&page).unwrap();
        assert_eq!(v["spells"], json!([["SummonerFlash", "SummonerHaste"]]));
        assert_eq!(v["skillPriority"], json!(["Q", "W", "E"]));
        assert_eq!(v["skillOrder"], json!(["Q", "W", "R"]));
        assert!(parse_build("<html></html>").is_err());
    }

    #[test]
    fn parses_items_page() {
        let page = push(concat!(
            r#"1:["$","$L6b",null,{"data":[{"ids":[6655,3094],"pick_rate":13.29,"play":359,"win_rate":55.9,"metaBuildItems":[]}],"mode":"aram"}]"#,
            r#"2:["$","$L6b",null,{"data":[{"ids":[3020],"pick_rate":53.5,"play":1551,"win_rate":54.6,"metaItem":{}}],"mode":"aram"}]"#,
            r#"3:["$","$L6c",null,{"data":[{"ids":[2031,3802],"pick_rate":40.9,"play":1290,"win_rate":55.4,"metaStarterItems":[]}]}]"#,
            r#"4:["$","$L6b",null,{"data":[{"ids":[3094],"pick_rate":62.6,"play":1976,"win_rate":51.4,"metaItem":{}}]}]"#,
        ));
        let v = parse_items(&page).unwrap();
        assert_eq!(v["coreBuilds"], json!([{"ids": [6655, 3094], "play": 359, "pickRate": 13.29, "winRate": 55.9}]));
        assert_eq!(v["boots"][0]["ids"], json!([3020]));
        assert_eq!(v["boots"].as_array().unwrap().len(), 1);
        assert_eq!(v["starterItems"][0]["play"], 1290);
        assert!(parse_items("<html></html>").is_err());
    }

    #[test]
    fn parses_augments_page() {
        let page = push(r#"6a:["$","$L6b",null,{"data":[{"id":3075,"tier":0,"performance":98.77,"popular":3.87,"name":"後座力"},{"id":1052,"tier":5,"performance":90.6,"popular":0.01}]}]"#);
        let v = parse_augments(&page).unwrap();
        assert_eq!(v["augments"][0], json!({"id": 3075, "tier": 0, "performance": 98.77, "popular": 3.87}));
        assert_eq!(v["augments"][1]["tier"], 5);
        assert!(parse_augments("<html></html>").is_err());
    }

    #[test]
    fn pauses_only_around_games() {
        for p in ["ChampSelect", "GameStart", "InProgress", "Reconnect"] {
            assert!(busy_phase(p), "{p}");
        }
        for p in ["", "None", "Lobby", "Matchmaking", "ReadyCheck", "WaitingForStats", "PreEndOfGame", "EndOfGame"] {
            assert!(!busy_phase(p), "{p}");
        }
    }

    /// 打真的 OP.GG：cargo test live_opgg -- --ignored --nocapture
    #[tokio::test]
    #[ignore]
    async fn live_opgg() {
        let dir = std::env::temp_dir().join("argus_opgg_test");
        let list = tier_list(&dir, true).await.unwrap();
        let n = list["champions"].as_array().unwrap().len();
        println!("patch {} champions {n} first {}", list["patch"], list["champions"][0]);
        assert!(n > 150);
        for key in ["twistedfate", "ashe"] {
            let b = build(&dir, key, true).await.unwrap();
            println!("{key}: spells {} skills {}/{} core {} boots {} starter {} augments {} first core {}",
                b["spells"], b["skillPriority"], b["skillOrder"].as_array().unwrap().len(),
                b["coreBuilds"].as_array().unwrap().len(), b["boots"].as_array().unwrap().len(),
                b["starterItems"].as_array().unwrap().len(), b["augments"].as_array().unwrap().len(), b["coreBuilds"][0]);
        }
    }
}
