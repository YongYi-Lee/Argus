//! 聯盟戰棋的套路和裝備助手資料。
//!
//! - 套路清單、套路詳細（站位、變化、裝備優先度、營運）：OP.GG 網頁（op.gg/zh-tw/tft/meta-trends/comps）。
//!   網頁沒有公開格式，改版就會壞：找不到資料時回傳錯誤，不要默默顯示空白。
//! - 散件和合成公式：MetaTFT 的名稱表（`data.metatft.com/lookups/<賽季>_latest_zh_tw.json`），
//!   OP.GG 只列套路用到的裝備，不夠排合成表。
//! - 海克斯分級、各套路推薦海克斯：MetaTFT 的 API（人工整理的分級，不是名次統計；統計的 API 不開放）。
//! - 整理成前端要的小表存在本機，12 小時內不重抓；網路失敗就用舊的。
//! - 程式不寫死任何英雄、裝備：散件是 tags 有 `Component` 的裝備，成裝是 composition 剛好兩個散件的裝備。

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const OPGG: &str = "https://op.gg/zh-tw/tft/meta-trends/comps";
const LOOKUP: &str = "https://data.metatft.com/lookups";
const METATFT: &str = "https://api-hc.metatft.com";
const MAX_AGE: Duration = Duration::from_secs(12 * 3600);
/// 這版 Argus 存的格式；改格式就加 1，舊存檔會被重抓。
const FORMAT: u64 = 3;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// 從 `marker` 後面接著的位置解析一個 JSON 值（後面多出來的字不管）。
fn value_after(text: &str, marker: &str) -> Option<Value> {
    let start = text.find(marker)? + marker.len();
    serde_json::Deserializer::from_str(&text[start..]).into_iter::<Value>().next()?.ok()
}

/// RSC 會把重複出現的東西換成 `$6a:props:...:initialDetail:data:comp:units:0` 這種參照，換回原本的值。
/// `anchor` 是 `root` 在參照路徑裡的名字（例如 `initialDetail:data:`）。
fn resolve(v: &Value, root: &Value, anchor: &str, depth: u32) -> Value {
    if depth > 30 {
        return v.clone();
    }
    match v {
        Value::String(s) if s.starts_with('$') && s.contains(anchor) => {
            let path = s.split_once(anchor).map(|x| x.1).unwrap_or("");
            let mut x = root;
            for p in path.split(':') {
                x = match p.parse::<usize>() {
                    Ok(i) if x.is_array() => &x[i],
                    _ => &x[p],
                };
            }
            resolve(x, root, anchor, depth + 1)
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| resolve(x, root, anchor, depth + 1)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), resolve(x, root, anchor, depth + 1))).collect()),
        _ => v.clone(),
    }
}

/// 名稱表：走過整份資料，把有 key 和圖片網址的英雄、裝備、羈絆收起來。
#[derive(Default)]
struct Names {
    units: Map<String, Value>,
    items: Map<String, Value>,
    traits: Map<String, Value>,
}

impl Names {
    fn collect(&mut self, v: &Value) {
        match v {
            Value::Object(o) => {
                if let (Some(key), Some(url)) = (o.get("key").and_then(Value::as_str), o.get("imageUrl").and_then(Value::as_str)) {
                    let map = if url.contains("/tft-champion/") {
                        Some(&mut self.units)
                    } else if url.contains("/tft-item/") || url.contains("/tft-augment/") {
                        Some(&mut self.items)
                    } else if url.contains("/tft-trait/") {
                        Some(&mut self.traits)
                    } else {
                        None
                    };
                    if let Some(m) = map {
                        let e = m.entry(key.to_owned()).or_insert_with(|| json!({"name": o.get("name"), "img": url}));
                        if let Some(cost) = o.get("cost").filter(|c| c.is_number()) {
                            e["cost"] = cost.clone();
                        }
                    }
                }
                o.values().for_each(|x| self.collect(x));
            }
            Value::Array(a) => a.iter().for_each(|x| self.collect(x)),
            _ => {}
        }
    }
}

/// 物件就拿它的 key，字串直接用。
fn key(v: &Value) -> Value {
    v.get("key").cloned().unwrap_or_else(|| v.clone())
}

fn arr(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

/// OP.GG 套路清單頁 → 套路（英雄、裝備用 key 表示）。
pub fn compact_list(page_rsc: &str) -> Result<Value> {
    let payload = value_after(page_rsc, r#""payload":"#).context("OP.GG 戰棋頁面找不到套路資料，可能改版了")?;
    let payload = resolve(&payload, &payload, "payload:", 0);
    let tables = &payload["tables"];
    let value = &payload["value"];
    let comps = value["comps"].as_array().context("OP.GG 戰棋頁面沒有套路，可能改版了")?;
    let pick = |table: &str, i: &Value| match i.as_u64() {
        Some(i) => tables[table][i as usize]["key"].clone(),
        None => key(i),
    };
    let out: Vec<Value> = comps
        .iter()
        .map(|c| {
            let s = &c["stats"];
            let units: Vec<Value> = arr(&c["units"])
                .iter()
                .map(|u| {
                    let items: Vec<Value> = arr(&u["items"]).iter().map(|i| pick("items", i)).collect();
                    json!({"unit": pick("champions", &u["champion"]), "star": u["star"], "items": items,
                           "core": u["isCore"], "priority": u["priority"], "role": u["role"]})
                })
                .collect();
            let traits: Vec<Value> = arr(&c["traits"])
                .iter()
                .map(|t| json!({"trait": pick("traits", &t["trait"]), "count": t["count"], "style": t["style"]}))
                .collect();
            let flex: Vec<Value> = arr(&c["flexUnits"]).iter().map(|u| pick("champions", u.get("champion").unwrap_or(u))).collect();
            let badges: Vec<Value> = arr(&c["requirementBadges"])
                .iter()
                .map(|b| json!({"type": b["type"], "name": b["name"], "img": b["imageUrl"], "desc": b["description"]}))
                .collect();
            json!({"id": c["id"], "name": c["name"], "tier": s["tier"], "avg": s["avgPlacement"], "top4": s["top4Rate"],
                   "win": s["winRate"], "pick": s["pickRatePerLobby"], "count": s["count"], "small": s["smallSample"],
                   "level": c["level"], "strategyLevel": c["strategyLevel"], "reroll": c["isReroll"], "difficulty": c["difficulty"],
                   "units": units, "traits": traits, "flex": flex, "badges": badges})
        })
        .collect();
    if out.is_empty() {
        bail!("OP.GG 戰棋頁面的套路是空的");
    }
    let mut names = Names::default();
    names.collect(&payload);
    Ok(json!({"set": value["generation"]["set"], "patch": value["generation"]["patch"],
              "updatedAt": value["metadata"]["updatedAt"], "gameCount": value["metadata"]["gameCount"],
              "comps": out, "units": names.units, "traits": names.traits, "opItems": names.items}))
}

/// MetaTFT 名稱表 → 散件和合成公式。
pub fn compact_recipes(lookup: &Value) -> Result<Value> {
    let raw = lookup["items"].as_array().context("名稱表沒有 items")?;
    let is_component = |it: &Value| it["tags"].as_array().is_some_and(|t| t.iter().any(|x| x == "Component"));
    let components: Vec<&Value> = raw.iter().filter(|it| is_component(it)).collect();
    let ids: HashSet<&str> = components.iter().filter_map(|it| it["apiName"].as_str()).collect();
    if ids.is_empty() {
        bail!("名稱表找不到散件");
    }
    let mut items = Map::new();
    for it in raw {
        let Some(id) = it["apiName"].as_str() else { continue };
        let from: Vec<&str> = it["composition"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
        let craftable = from.len() == 2 && from.iter().all(|c| ids.contains(c));
        items.insert(
            id.to_owned(),
            json!({"name": it["name"], "from": if craftable { json!(from) } else { json!([]) }, "emblem": id.contains("Emblem")}),
        );
    }
    let components: Vec<Value> = components.iter().map(|it| json!({"id": it["apiName"], "name": it["name"]})).collect();
    Ok(json!({"components": components, "items": items}))
}

/// OP.GG 套路詳細頁 → 站位、變化、視情況、裝備優先度、核心散件、神器、營運。
pub fn compact_detail(page_rsc: &str) -> Result<Value> {
    let detail = value_after(page_rsc, r#""initialDetail":"#).context("OP.GG 套路詳細找不到資料，可能改版了")?;
    let data = &detail["data"];
    if !data["guide"].is_object() {
        bail!("OP.GG 套路詳細沒有 guide，可能改版了");
    }
    let data = resolve(data, data, "initialDetail:data:", 0);
    let g = &data["guide"];
    let keys = |v: &Value| Value::Array(arr(v).iter().map(key).collect());

    let positioning = json!({
        "available": g["positioning"]["available"],
        "columns": g["positioning"]["columns"], "rows": g["positioning"]["rows"],
        "units": arr(&g["positioning"]["units"]).iter()
            .map(|u| json!({"unit": key(&u["unit"]), "cell": u["cell"], "concentration": u["concentration"]})).collect::<Vec<_>>(),
    });
    let summary: Vec<Value> = arr(&g["summary"]["units"])
        .iter()
        .map(|u| json!({"unit": key(u), "star": u["star"], "items": keys(&u["items"]), "role": u["role"], "core": u["isCore"]}))
        .collect();
    let variants: Vec<Value> = arr(&g["variants"])
        .iter()
        .map(|v| json!({"units": keys(&v["units"]), "added": keys(&v["addedUnits"]), "removed": keys(&v["removedUnits"]),
                        "share": v["share"], "count": v["count"], "avg": v["avgPlacement"], "label": v["label"], "role": v["role"]}))
        .collect();
    let situational: Vec<Value> = arr(&g["situationalUnits"])
        .iter()
        .map(|u| json!({"unit": key(&u["unit"]), "share": u["share"], "count": u["count"], "avg": u["avgPlacement"]}))
        .collect();
    let tier = |list: &Value| -> Vec<Value> {
        arr(list)
            .iter()
            .map(|i| json!({"item": key(&i["item"]), "delta": i["delta"], "hold": i["holdRate"], "count": i["count"], "avg": i["avgPlacement"]}))
            .collect()
    };
    let priority: Vec<Value> = arr(&g["itemPriority"])
        .iter()
        .map(|p| json!({"unit": key(&p["unit"]), "priority": p["priority"], "dependency": p["dependency"],
                        "core": tier(&p["core"]), "important": tier(&p["important"]), "optional": tier(&p["optional"]),
                        "artifact": tier(&p["artifact"]), "radiant": tier(&p["radiant"])}))
        .collect();
    let core_components: Vec<Value> = arr(&g["coreComponents"]).iter().map(|c| json!({"item": key(&c["item"]), "copies": c["copies"]})).collect();
    let artifacts: Vec<Value> = arr(&g["artifacts"])
        .iter()
        .map(|a| json!({"item": key(&a["item"]), "unit": key(&a["unit"]), "hold": a["holdRate"], "avg": a["avgPlacement"], "count": a["count"]}))
        .collect();
    // 徽章是組合：`item.items` 是一起帶的徽章（通常一個），`wearers` / `wearerStats` 是誰戴、戴的成績
    let emblems: Vec<Value> = arr(&g["emblems"])
        .iter()
        .filter_map(|e| {
            let c = e.get("item").filter(|x| x.is_object()).unwrap_or(e);
            let items: Vec<Value> = arr(&c["items"]).iter().map(key).filter(Value::is_string).collect();
            let items = if items.is_empty() { vec![key(c)].into_iter().filter(Value::is_string).collect() } else { items };
            if items.is_empty() {
                return None;
            }
            let stats = arr(&c["wearerStats"]);
            let wearers: Vec<Value> = arr(&c["wearers"])
                .iter()
                .enumerate()
                .filter_map(|(i, w)| {
                    let u = key(w);
                    u.is_string().then(|| json!({"unit": u, "avg": stats.get(i).map(|s| s["avgPlacement"].clone()), "count": stats.get(i).map(|s| s["count"].clone())}))
                })
                .collect();
            Some(json!({"items": items, "share": c["share"], "count": c["count"], "delta": c["delta"], "avg": c["avgPlacement"], "wearers": wearers}))
        })
        .collect();
    let timeline: Vec<Value> = arr(&g["timeline"]["levels"])
        .iter()
        .map(|l| json!({"level": l["level"], "stage": l["stage"], "rolls": l["averageRolls"],
                        "units": arr(&l["units"]).iter().map(|u| json!({"unit": key(&u["unit"]), "rate": u["appearanceRate"]})).collect::<Vec<_>>()}))
        .collect();
    let c = &g["completion"];
    let mut names = Names::default();
    names.collect(&data);
    Ok(json!({
        "positioning": positioning, "summary": summary, "variants": variants, "situational": situational,
        "itemPriority": priority, "coreComponents": core_components, "artifacts": artifacts, "emblems": emblems,
        "timeline": timeline,
        "finalBoard": {"count": g["finalBoard"]["count"], "avg": g["finalBoard"]["avgPlacement"], "level": g["finalBoard"]["level"]},
        "completion": {"level": c["level"], "reachRate": c["reachRate"], "rollGold": c["rollGold"], "levelGold": c["levelGold"]},
        "units": names.units, "items": names.items, "traits": names.traits,
    }))
}

/// 小數最多兩位，去掉多餘的 0。
fn num(x: f64) -> String {
    let r = (x * 100.0).round() / 100.0;
    if r.fract() == 0.0 { format!("{}", r as i64) } else { format!("{r}") }
}

/// 海克斯說明裡的 `<TFTCurveTable row="X" format="percent"/>` 換成數字，其他標籤拿掉只留文字。
fn fill_desc(desc: &str, curve: &Value) -> String {
    let attr = |tag: &str, name: &str| -> Option<String> {
        let start = tag.find(&format!("{name}=\""))? + name.len() + 2;
        Some(tag[start..].split('"').next()?.to_owned())
    };
    let mut out = String::new();
    let mut rest = desc;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('>') else {
            rest = &rest[i..];
            break;
        };
        let tag = &rest[i + 1..i + j];
        if tag.starts_with("TFTCurveTable") {
            let percent = attr(tag, "format").as_deref() == Some("percent");
            let values: Vec<String> = attr(tag, "row")
                .and_then(|r| curve[r.as_str()].as_array().cloned())
                .unwrap_or_default()
                .iter()
                .filter_map(|p| p[1].as_f64())
                .map(|x| if percent { format!("{}%", num(x * 100.0)) } else { num(x) })
                .collect();
            out.push_str(&if values.is_empty() { "?".to_owned() } else { values.join("/") });
        } else if tag.eq_ignore_ascii_case("rules") || tag.starts_with("br") {
            out.push('\n');
        }
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    out.replace("\r\n", "\n").trim().to_owned()
}

/// MetaTFT 的海克斯分級（人工整理）+ 各套路推薦海克斯 + 名稱表 → 前端要的小表。
/// `clusters` 是 MetaTFT 的套路分群（每群有英雄清單），前端用英雄重疊度把 OP.GG 的套路對過去。
pub fn compact_augments(tiers: &Value, comp_tiers: &Value, clusters: &Value, lookup: &Value) -> Result<Value> {
    let list = tiers["content"]["content"]["tierList"].as_array().context("MetaTFT 海克斯分級格式改了")?;
    let mut tier = Map::new();
    for t in list {
        for a in arr(&t["content"]) {
            if let Some(id) = a["id"].as_str() {
                tier.entry(id.to_owned()).or_insert_with(|| t["label"].clone());
            }
        }
    }
    if tier.is_empty() {
        bail!("MetaTFT 海克斯分級是空的");
    }
    let units: std::collections::HashMap<String, Vec<String>> = arr(&clusters["cluster_info"]["cluster_details"]["clusters"])
        .iter()
        .filter_map(|c| {
            let id = c["Cluster"].as_u64()?.to_string();
            let u = c["units_string"].as_str()?.split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect();
            Some((id, u))
        })
        .collect();
    let mut comps = Vec::new();
    let mut wanted: HashSet<String> = tier.keys().cloned().collect();
    if let Some(results) = comp_tiers["results"].as_object() {
        for (id, c) in results {
            let Some(u) = units.get(id) else { continue };
            let augs: Vec<Value> = arr(&c["augments"]).iter().map(|a| json!({"id": a["id"], "tier": a["tier"]})).collect();
            augs.iter().filter_map(|a| a["id"].as_str()).for_each(|a| {
                wanted.insert(a.to_owned());
            });
            comps.push(json!({"cluster": id, "title": c["source_title"], "units": u, "augments": augs}));
        }
    }
    let mut info = Map::new();
    for a in arr(&lookup["augments"]) {
        let Some(id) = a["apiName"].as_str().filter(|id| wanted.contains(*id)) else { continue };
        info.insert(
            id.to_owned(),
            json!({"name": a["name"], "desc": fill_desc(a["desc"].as_str().unwrap_or(""), &a["curveValues"]),
                   "rarity": a["rarity"], "tier": tier.get(id)}),
        );
    }
    Ok(json!({"author": tiers["content"]["author"]["gameName"], "updatedAt": tiers["content"]["updated_at"],
              "augments": info, "comps": comps}))
}

async fn get_json(http: &reqwest::Client, url: &str) -> Result<Value> {
    http.get(url).send().await?.error_for_status()?.json().await.with_context(|| format!("下載失敗：{url}"))
}

fn read_saved(path: &Path) -> Option<Value> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    (v["format"].as_u64() == Some(FORMAT)).then_some(v)
}

fn save(path: &Path, v: &Value) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, v.to_string())?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// 12 小時內的存檔就直接用；過期或 `force` 就重抓，抓失敗時有舊檔就用舊檔。
async fn cached<F, Fut>(path: PathBuf, force: bool, fetch: F) -> Result<Value>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Value>>,
{
    let saved = read_saved(&path);
    if let Some(v) = &saved
        && !force
        && now().saturating_sub(v["fetchedAt"].as_u64().unwrap_or(0)) < MAX_AGE.as_secs()
    {
        return Ok(v.clone());
    }
    match fetch().await {
        Ok(mut v) => {
            v["format"] = json!(FORMAT);
            v["fetchedAt"] = json!(now());
            save(&path, &v)?;
            Ok(v)
        }
        Err(e) => match saved {
            Some(v) => {
                eprintln!("戰棋資料更新失敗，用舊的：{e:#}");
                Ok(v)
            }
            None => Err(e),
        },
    }
}

/// 套路清單 + 合成公式。
pub async fn load(dir: &Path, force: bool) -> Result<Value> {
    std::fs::create_dir_all(dir)?;
    cached(dir.join("list.json"), force, || async {
        let http = crate::opgg::client()?;
        let page = crate::opgg::page(&http, OPGG).await?;
        let mut list = compact_list(&crate::opgg::rsc(&page))?;
        let set = list["set"].as_u64().context("OP.GG 沒有賽季編號")?;
        let url = format!("{LOOKUP}/TFTSet{set}_latest_zh_tw.json");
        let lookup: Value = http.get(&url).send().await?.error_for_status()?.json().await.with_context(|| format!("下載失敗：{url}"))?;
        let recipes = compact_recipes(&lookup)?;
        list["components"] = recipes["components"].clone();
        list["items"] = recipes["items"].clone();
        Ok(list)
    })
    .await
}

/// 套路已經不在 OP.GG 清單上（詳細頁 404）時的錯誤訊息，前端用它判斷要重抓清單。
pub const GONE: &str = "OP.GG 已經拿掉這套";

/// 某一套的詳細。`id` 是 OP.GG 的套路代號（十六進位）。
pub async fn detail(dir: &Path, id: &str, force: bool) -> Result<Value> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        bail!("套路代號不對：{id}");
    }
    let dir = dir.join("detail");
    std::fs::create_dir_all(&dir)?;
    let url = format!("{OPGG}?deckId={id}&region=global&tier=ALL");
    cached(dir.join(format!("{id}.json")), force, || async move {
        let http = crate::opgg::client()?;
        let page = match crate::opgg::page(&http, &url).await {
            // OP.GG 更新清單後舊的套路代號會消失。前端看到 GONE 會重抓清單。
            Err(e) if e.downcast_ref::<reqwest::Error>().and_then(|e| e.status()) == Some(reqwest::StatusCode::NOT_FOUND) => {
                bail!("{GONE}")
            }
            r => r?,
        };
        compact_detail(&crate::opgg::rsc(&page))
    })
    .await
}

/// 海克斯分級和各套路推薦海克斯（MetaTFT）。
pub async fn augments(dir: &Path, force: bool) -> Result<Value> {
    std::fs::create_dir_all(dir)?;
    cached(dir.join("augments.json"), force, || async {
        let http = crate::opgg::client()?;
        let tiers = get_json(&http, &format!("{METATFT}/tft-stat-api/augments_tiers")).await?;
        let comp_tiers = get_json(&http, &format!("{METATFT}/tft-comps-api/comp_augment_tiers")).await?;
        let clusters = get_json(&http, &format!("{METATFT}/tft-comps-api/latest_cluster_info")).await?;
        let set = clusters["tft_set"].as_str().context("MetaTFT 沒有賽季名稱")?;
        if !set.chars().all(|c| c.is_ascii_alphanumeric()) {
            bail!("MetaTFT 賽季名稱不對：{set}");
        }
        let lookup = get_json(&http, &format!("{LOOKUP}/{set}_latest_zh_tw.json")).await?;
        compact_augments(&tiers, &comp_tiers, &clusters, &lookup)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compacts_emblem_combos() {
        let data = json!({"guide": {"emblems": [
            {"item": {"items": [{"key": "Hit_Emblem"}], "share": 0.1, "count": 9, "delta": -1.5, "avgPlacement": 2.8,
                      "wearers": [{"key": "Jhin"}, {"key": "Mel"}],
                      "wearerStats": [{"avgPlacement": 2.1, "count": 5}, {"avgPlacement": 3.5, "count": 4}]}},
            {"item": {"items": []}}]}});
        let page = format!("x\"initialDetail\":{}", json!({"data": data}));
        let d = compact_detail(&page).unwrap();
        assert_eq!(d["emblems"].as_array().unwrap().len(), 1);
        assert_eq!(d["emblems"][0]["items"], json!(["Hit_Emblem"]));
        assert_eq!(d["emblems"][0]["wearers"][1]["unit"], "Mel");
        assert_eq!(d["emblems"][0]["wearers"][1]["avg"], 3.5);
    }

    #[test]
    fn fills_augment_descriptions() {
        let curve = json!({"Delay": [[1, 12]], "Heal": [[1, 0.125]], "Gold": [[1, 2], [2, 3]]});
        let d = r#"<TFTCurveTable row="Delay"/>秒後回復<TFTCurveTable row="Heal" format="percent"/>，<TFTCurveTable row="Gold"/>金<Rules>[限一次]</>"#;
        assert_eq!(fill_desc(d, &curve), "12秒後回復12.5%，2/3金\n[限一次]");
        assert_eq!(fill_desc(r#"<TFTCurveTable row="X"/>"#, &curve), "?");
    }

    #[test]
    fn compacts_augments() {
        let tiers = json!({"content": {"author": {"gameName": "A"}, "updated_at": "t",
            "content": {"tierList": [{"label": "S", "content": [{"id": "Aug1"}]}, {"label": "B", "content": [{"id": "Aug2"}]}]}}});
        let comp_tiers = json!({"results": {"7": {"source_title": "VAYNE", "augments": [{"id": "Aug3", "tier": "S"}]},
                                            "8": {"source_title": "沒有分群", "augments": []}}});
        let clusters = json!({"cluster_info": {"cluster_details": {"clusters": [{"Cluster": 7, "units_string": "U1, U2"}]}}});
        let lookup = json!({"augments": [
            {"apiName": "Aug1", "name": "一", "desc": "", "rarity": "Gold"},
            {"apiName": "Aug3", "name": "三", "desc": "x", "rarity": "Silver"},
            {"apiName": "Other", "name": "沒人用", "desc": "", "rarity": "Silver"}]});
        let v = compact_augments(&tiers, &comp_tiers, &clusters, &lookup).unwrap();
        assert_eq!(v["augments"]["Aug1"]["tier"], "S");
        assert_eq!(v["augments"]["Aug3"]["tier"], Value::Null);
        assert!(v["augments"]["Other"].is_null());
        assert_eq!(v["comps"].as_array().unwrap().len(), 1);
        assert_eq!(v["comps"][0]["units"], json!(["U1", "U2"]));
        assert!(compact_augments(&json!({}), &comp_tiers, &clusters, &lookup).is_err());
    }

    #[test]
    fn resolves_rsc_references() {
        let root = json!({"comp": {"units": [{"key": "A", "items": ["X"]}]}});
        let v = json!({"u": "$6a:props:initialDetail:data:comp:units:0", "i": ["$6a:props:initialDetail:data:comp:units:0:items:0"]});
        let r = resolve(&v, &root, "initialDetail:data:", 0);
        assert_eq!(r["u"]["key"], "A");
        assert_eq!(r["i"][0], "X");
    }

    #[test]
    fn compacts_list_with_table_indices() {
        let payload = json!({"tables": {
                "champions": [{"key": "Vayne", "name": "汎", "imageUrl": "https://x/tft-champion/v.jpg", "cost": 4}],
                "items": [{"key": "IE", "name": "無盡", "imageUrl": "https://x/tft-item/IE.png"}],
                "traits": [{"key": "T", "name": "射手", "imageUrl": "https://x/tft-trait/t.svg"}]},
            "value": {"generation": {"set": 19, "patch": "19.1b"}, "metadata": {"updatedAt": "t", "gameCount": 10},
                "comps": [{"id": "ab12", "name": "射手 汎", "stats": {"tier": "S", "avgPlacement": 4.06, "top4Rate": 0.6, "winRate": 0.1,
                    "pickRatePerLobby": 0.2, "count": 100},
                    "level": 9, "strategyLevel": 8, "isReroll": false, "difficulty": 2, "requirementBadges": [], "flexUnits": [],
                    "units": [{"champion": 0, "items": [0], "star": 2, "isCore": true, "priority": 1, "role": "carry"}],
                    "traits": [{"trait": 0, "count": 3, "style": 2}]}]}});
        let page = format!("junk\"payload\":{payload}]]");
        let v = compact_list(&page).unwrap();
        assert_eq!(v["set"], 19);
        assert_eq!(v["comps"][0]["units"][0]["unit"], "Vayne");
        assert_eq!(v["comps"][0]["units"][0]["items"], json!(["IE"]));
        assert_eq!(v["comps"][0]["traits"][0]["trait"], "T");
        assert_eq!(v["units"]["Vayne"]["cost"], 4);
        assert_eq!(v["traits"]["T"]["name"], "射手");
    }

    #[test]
    fn list_without_payload_is_an_error() {
        assert!(compact_list("<html>改版了</html>").is_err());
    }

    #[test]
    fn compacts_recipes() {
        let lookup = json!({"items": [
            {"apiName": "Sword", "name": "劍", "tags": ["Component"], "composition": []},
            {"apiName": "Glove", "name": "手套", "tags": ["Component"], "composition": []},
            {"apiName": "IE", "name": "無盡", "tags": [], "composition": ["Sword", "Glove"]},
            {"apiName": "TraitEmblem", "name": "徽章", "tags": [], "composition": []},
            {"apiName": "Weird", "name": "怪", "tags": [], "composition": ["Sword", "Orb"]}]});
        let v = compact_recipes(&lookup).unwrap();
        assert_eq!(v["components"].as_array().unwrap().len(), 2);
        assert_eq!(v["items"]["IE"]["from"], json!(["Sword", "Glove"]));
        assert_eq!(v["items"]["Weird"]["from"], json!([]));
        assert_eq!(v["items"]["TraitEmblem"]["emblem"], true);
        assert!(compact_recipes(&json!({"items": []})).is_err());
    }
}
