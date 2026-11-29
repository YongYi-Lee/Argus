//! 繁中靜態資料：英雄、裝備、符文、召喚師技能（Data Dragon），海克斯強化（CommunityDragon，
//! 競技場和大亂鬥：混亂共用）。存在本機，12 小時內不重抓；網路失敗就用舊的。

use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const CDN: &str = "https://ddragon.leagueoflegends.com";
const CDRAGON: &str = "https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global";
const MAX_AGE: Duration = Duration::from_secs(12 * 3600);

fn fresh(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < MAX_AGE)
}

async fn cached(http: &reqwest::Client, path: PathBuf, url: &str, always_fresh: bool) -> Result<Value> {
    if path.exists() && (always_fresh || fresh(&path)) {
        return Ok(serde_json::from_str(&std::fs::read_to_string(&path)?)?);
    }
    match async { http.get(url).send().await?.error_for_status()?.json::<Value>().await }.await {
        Ok(v) => {
            std::fs::write(&path, v.to_string())?;
            Ok(v)
        }
        Err(e) if path.exists() => {
            eprintln!("靜態資料更新失敗，用舊的：{e}");
            Ok(serde_json::from_str(&std::fs::read_to_string(&path)?)?)
        }
        Err(e) => Err(e).with_context(|| format!("下載失敗：{url}")),
    }
}

/// 把 Data Dragon 的大檔整理成前端要的小表。
pub fn compact(version: &str, champ: &Value, item: &Value, runes: &Value, spell: &Value, augments: &Value) -> Value {
    let mut champions = Map::new();
    for c in champ["data"].as_object().into_iter().flat_map(|m| m.values()) {
        champions.insert(
            c["key"].as_str().unwrap_or_default().to_owned(),
            // info：官方 0–10 的物理（attack）、魔法（magic）傷害評分，出裝分析用來猜傷害類型
            json!({"id": c["id"], "name": c["name"], "tags": c["tags"],
                   "attack": c["info"]["attack"], "magic": c["info"]["magic"]}),
        );
    }
    let mut items = Map::new();
    for (id, it) in item["data"].as_object().into_iter().flatten() {
        let stat = |k: &str| it["stats"][k].as_f64().unwrap_or(0.0);
        items.insert(id.clone(), json!({"name": it["name"], "tags": it["tags"], "gold": it["gold"]["total"], "into": it.get("into").is_some(),
            "ad": stat("FlatPhysicalDamageMod"), "ap": stat("FlatMagicDamageMod"),
            "armor": stat("FlatArmorMod"), "mr": stat("FlatSpellBlockMod"), "hp": stat("FlatHPPoolMod"),
            // 地圖 12 = 咆嘯深淵（大亂鬥系列），有些裝備在那裡買不到
            "aram": it["maps"]["12"].as_bool().unwrap_or(true)}));
    }
    let (mut perks, mut styles) = (Map::new(), Map::new());
    for style in runes.as_array().into_iter().flatten() {
        styles.insert(style["id"].to_string(), json!({"name": style["name"], "icon": style["icon"]}));
        for slot in style["slots"].as_array().into_iter().flatten() {
            for p in slot["runes"].as_array().into_iter().flatten() {
                perks.insert(p["id"].to_string(), json!({"name": p["name"], "icon": p["icon"], "style": style["id"]}));
            }
        }
    }
    let mut spells = Map::new();
    for s in spell["data"].as_object().into_iter().flat_map(|m| m.values()) {
        spells.insert(s["key"].as_str().unwrap_or_default().to_owned(), json!({"id": s["id"], "name": s["name"]}));
    }
    let mut augs = Map::new();
    for a in augments.as_array().into_iter().flatten() {
        let name = a.get("nameTRA").filter(|v| v.as_str().is_some_and(|s| !s.is_empty())).or(a.get("simpleNameTRA"));
        augs.insert(a["id"].to_string(), json!({"name": name, "rarity": a["rarity"], "icon": a["augmentSmallIconPath"]}));
    }
    json!({"version": version, "champions": champions, "items": items, "perks": perks, "styles": styles,
           "spells": spells, "augments": augs})
}

pub async fn load(dir: &Path) -> Result<Value> {
    std::fs::create_dir_all(dir)?;
    let http = reqwest::Client::builder().timeout(Duration::from_secs(30)).build()?;
    let versions = cached(&http, dir.join("versions.json"), &format!("{CDN}/api/versions.json"), false).await?;
    let v = versions[0].as_str().context("Data Dragon 沒有版本")?.to_owned();
    // 有版本號的檔案內容不會變，抓過就一直用
    let get = |name: &str| {
        let (http, dir, v) = (http.clone(), dir.to_owned(), v.clone());
        let name = name.to_owned();
        async move { cached(&http, dir.join(format!("{v}_{name}.json")), &format!("{CDN}/cdn/{v}/data/zh_TW/{name}.json"), true).await }
    };
    let (champ, item, runes, spell) = (get("champion").await?, get("item").await?, get("runesReforged").await?, get("summoner").await?);
    let augments = cached(&http, dir.join("augments_zh_tw.json"), &format!("{CDRAGON}/zh_tw/v1/cherry-augments.json"), false)
        .await
        .unwrap_or(Value::Array(vec![]));
    Ok(compact(&v, &champ, &item, &runes, &spell, &augments))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compacts_each_table() {
        let champ = json!({"data": {"Ahri": {"key": "103", "id": "Ahri", "name": "阿璃", "tags": ["Mage"], "info": {"attack": 3, "magic": 8}}}});
        let item = json!({"data": {"1001": {"name": "鞋子", "tags": ["Boots"], "gold": {"total": 300}, "into": [3006]},
                                   "1029": {"name": "布甲", "tags": ["Armor"], "gold": {"total": 300}, "stats": {"FlatArmorMod": 15}, "maps": {"12": false}}}});
        let runes = json!([{"id": 8100, "name": "主宰", "icon": "s.png",
            "slots": [{"runes": [{"id": 8112, "name": "電刑", "icon": "e.png"}]}]}]);
        let spell = json!({"data": {"SummonerFlash": {"key": "4", "id": "SummonerFlash", "name": "閃現"}}});
        let aug = json!([{"id": 1, "nameTRA": "", "simpleNameTRA": "簡名", "rarity": "kGold", "augmentSmallIconPath": "/a.png"}]);
        let c = compact("16.23.1", &champ, &item, &runes, &spell, &aug);
        assert_eq!(c["champions"]["103"]["id"], "Ahri");
        assert_eq!(c["champions"]["103"]["magic"], 8);
        assert_eq!(c["items"]["1001"]["into"], true);
        assert_eq!(c["items"]["1029"]["armor"], 15.0);
        assert_eq!(c["items"]["1001"]["armor"], 0.0);
        assert_eq!(c["items"]["1001"]["aram"], true);
        assert_eq!(c["items"]["1029"]["aram"], false);
        assert_eq!(c["perks"]["8112"]["style"], 8100);
        assert_eq!(c["styles"]["8100"]["name"], "主宰");
        assert_eq!(c["spells"]["4"]["id"], "SummonerFlash");
        assert_eq!(c["augments"]["1"]["name"], "簡名");
    }
}
