//! 本機 SQLite：對局只增不刪，所以場數可以累積超過 SGP 給的 1000 場。

use anyhow::{Result, anyhow};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;
use std::path::Path;

pub struct Db {
    conn: Connection,
}

#[derive(Serialize, Default, Debug, PartialEq)]
pub struct Coverage {
    pub games: i64,
    /// queue 2400（大亂鬥）的參賽者筆數，和其中有 challenges / 補隊友補血欄位的筆數。
    pub mayhem_rows: i64,
    pub mayhem_with_challenges: i64,
    pub mayhem_with_ally_heal: i64,
    pub by_queue: Vec<(i64, i64)>,
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Encounter {
    pub match_id: String,
    pub creation: i64,
    pub queue_id: i64,
    pub game_mode: String,
    /// 同隊（隊友）還是對手
    pub ally: bool,
    pub my_win: bool,
    pub my_champion: i64,
    pub their_champion: i64,
    pub their_kda: [i64; 3],
}

/// 「雙排」「最近遇過」頁：一個人在我本機戰績裡跟我同場的總計。
#[derive(Serialize, Debug, PartialEq, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub puuid: String,
    /// 最近一次同場時的名字
    pub game_name: String,
    pub tag_line: String,
    pub ally: i64,
    pub ally_wins: i64,
    pub enemy: i64,
    /// 當對手時我贏的場數
    pub enemy_wins: i64,
    pub last: i64,
    pub last_ally: bool,
    /// 最近一次同場他用的英雄
    pub last_champion: i64,
}

/// `{platformId}_{gameId}`，跟 match-v5 的 matchId 一樣。
pub fn match_id(info: &Value) -> Result<String> {
    let platform = info.get("platformId").and_then(Value::as_str).filter(|s| !s.is_empty());
    let game = info.get("gameId").and_then(Value::as_u64);
    match (platform, game) {
        (Some(p), Some(g)) => Ok(format!("{p}_{g}")),
        _ => Err(anyhow!("對局缺 platformId 或 gameId")),
    }
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::init(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS games(
               match_id TEXT PRIMARY KEY, game_creation INTEGER NOT NULL, queue_id INTEGER NOT NULL, info TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS player_games(
               puuid TEXT NOT NULL, match_id TEXT NOT NULL REFERENCES games(match_id), PRIMARY KEY(puuid, match_id));
             CREATE INDEX IF NOT EXISTS player_games_match ON player_games(match_id);
             CREATE TABLE IF NOT EXISTS timelines(match_id TEXT PRIMARY KEY, data TEXT NOT NULL);
             -- full_sync = 1：這個人在 SGP 上的所有對局都抓過一次，之後只要抓到看過的就可以停。
             CREATE TABLE IF NOT EXISTS sync_state(puuid TEXT PRIMARY KEY, full_sync INTEGER NOT NULL DEFAULT 0);",
        )?;
        Ok(Self { conn })
    }

    /// 存一頁對局，回傳新增幾場。參賽者一律記到 player_games（之後「最近遇過」要用）。
    pub fn save_games(&mut self, games: &[Value]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut added = 0;
        for info in games {
            let Ok(id) = match_id(info) else { continue };
            let parts = info.get("participants").and_then(Value::as_array);
            if parts.is_none_or(|p| p.is_empty()) {
                continue; // 沒有參賽者的紀錄（例如自訂房殘留），存了也不能用
            }
            added += tx.execute(
                "INSERT OR IGNORE INTO games(match_id, game_creation, queue_id, info) VALUES(?1, ?2, ?3, ?4)",
                params![
                    id,
                    info.get("gameCreation").and_then(Value::as_i64).unwrap_or(0),
                    info.get("queueId").and_then(Value::as_i64).unwrap_or(0),
                    info.to_string()
                ],
            )?;
            for p in parts.into_iter().flatten() {
                if let Some(puuid) = p.get("puuid").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    tx.execute("INSERT OR IGNORE INTO player_games(puuid, match_id) VALUES(?1, ?2)", params![puuid, id])?;
                }
            }
        }
        tx.commit()?;
        Ok(added)
    }

    pub fn full_sync(&self, puuid: &str) -> Result<bool> {
        Ok(self
            .conn
            .query_row("SELECT full_sync FROM sync_state WHERE puuid = ?1", [puuid], |r| r.get::<_, i64>(0))
            .optional()?
            .unwrap_or(0)
            == 1)
    }

    pub fn mark_full_sync(&self, puuid: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sync_state(puuid, full_sync) VALUES(?1, 1) ON CONFLICT(puuid) DO UPDATE SET full_sync = 1",
            [puuid],
        )?;
        Ok(())
    }

    pub fn player_game_count(&self, puuid: &str) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM player_games WHERE puuid = ?1", [puuid], |r| r.get(0))?)
    }

    pub fn timeline(&self, match_id: &str) -> Result<Option<Value>> {
        let text: Option<String> = self
            .conn
            .query_row("SELECT data FROM timelines WHERE match_id = ?1", [match_id], |r| r.get(0))
            .optional()?;
        Ok(text.map(|t| serde_json::from_str(&t)).transpose()?)
    }

    pub fn save_timeline(&self, match_id: &str, data: &Value) -> Result<()> {
        self.conn
            .execute("INSERT OR REPLACE INTO timelines(match_id, data) VALUES(?1, ?2)", params![match_id, data.to_string()])?;
        Ok(())
    }

    /// 這個人的對局，新的在前。`queues` 為空 = 全部模式。
    pub fn list_games(&self, puuid: &str, queues: &[i64], offset: i64, limit: i64) -> Result<Vec<Value>> {
        let filter = if queues.is_empty() {
            String::new()
        } else {
            format!(" AND g.queue_id IN ({})", queues.iter().map(i64::to_string).collect::<Vec<_>>().join(","))
        };
        let sql = format!(
            "SELECT g.info FROM player_games p JOIN games g USING(match_id)
             WHERE p.puuid = ?1{filter} ORDER BY g.game_creation DESC LIMIT ?2 OFFSET ?3"
        );
        let mut q = self.conn.prepare(&sql)?;
        let rows = q.query_map(params![puuid, limit, offset], |r| r.get::<_, String>(0))?;
        rows.map(|t| Ok(serde_json::from_str(&t?)?)).collect()
    }

    /// 英雄統計用：這個人全部的對局，但每場只留畫面和戰犯分析要的欄位（完整資料一場約 100 KB，
    /// 1000 場全部傳給前端太大）。`queues` 為空 = 全部模式。
    pub fn compact_games(&self, puuid: &str, queues: &[i64]) -> Result<Vec<Value>> {
        const GAME: &[&str] = &[
            "platformId", "gameId", "queueId", "gameMode", "mapId", "gameDuration", "gameCreation", "gameModeMutators",
            "endOfGameResult",
        ];
        const PLAYER: &[&str] = &[
            "puuid", "participantId", "riotIdGameName", "riotIdTagline", "summonerName", "championId", "champLevel", "teamId",
            "playerSubteamId", "teamPosition", "item0", "item1", "item2", "item3", "item4", "item5", "item6",
            "playerAugment1", "playerAugment2", "playerAugment3", "playerAugment4", "playerAugment5", "playerAugment6",
            "spell1Id", "spell2Id", "summoner1Id", "summoner2Id", "kills", "deaths", "assists", "totalDamageDealtToChampions",
            "totalDamageTaken", "damageSelfMitigated", "goldEarned", "totalMinionsKilled", "neutralMinionsKilled", "visionScore",
            "totalHeal", "totalHealsOnTeammates", "totalDamageShieldedOnTeammates", "damageDealtToTurrets",
            "damageDealtToObjectives", "timeCCingOthers", "doubleKills", "tripleKills", "quadraKills", "pentaKills", "win",
            "gameEndedInEarlySurrender", "gameEndedInSurrender", "teamEarlySurrendered", "subteamPlacement", "placement",
        ];
        const CHALLENGES: &[&str] = &[
            "soloKills", "knockEnemyIntoTeamAndKill", "saveAllyFromDeath", "killsNearEnemyTurret", "killsUnderOwnTurret",
            "maxCsAdvantageOnLaneOpponent",
        ];
        let pick = |v: &Value, keys: &[&str]| -> serde_json::Map<String, Value> {
            keys.iter().filter_map(|k| Some(((*k).to_owned(), v.get(*k)?.clone()))).collect()
        };
        let mut out = Vec::new();
        for info in self.list_games(puuid, queues, 0, i64::MAX)? {
            let mut g = pick(&info, GAME);
            let ps: Vec<Value> = info["participants"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| {
                    let mut o = pick(p, PLAYER);
                    o.insert("challenges".into(), Value::Object(pick(&p["challenges"], CHALLENGES)));
                    Value::Object(o)
                })
                .collect();
            g.insert("participants".into(), Value::Array(ps));
            out.push(Value::Object(g));
        }
        Ok(out)
    }

    /// 這個人各模式的場數，第二欄是那個模式的 gameMode（沒有中文名稱時拿來猜）。
    pub fn queue_counts(&self, puuid: &str) -> Result<Vec<(i64, String, i64)>> {
        let mut q = self.conn.prepare(
            "SELECT g.queue_id, MAX(json_extract(g.info, '$.gameMode')), COUNT(*)
             FROM player_games p JOIN games g USING(match_id) WHERE p.puuid = ?1
             GROUP BY g.queue_id ORDER BY 3 DESC",
        )?;
        let rows = q.query_map([puuid], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default(), r.get(2)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 這個人在本機的（場數, 勝場），`queues` 為空 = 全部模式。不用把對局傳到前端就能算整體勝率。
    pub fn record(&self, puuid: &str, queues: &[i64]) -> Result<(i64, i64)> {
        let filter = if queues.is_empty() {
            String::new()
        } else {
            format!(" AND g.queue_id IN ({})", queues.iter().map(i64::to_string).collect::<Vec<_>>().join(","))
        };
        let sql = format!(
            "SELECT COUNT(*), COALESCE(SUM(json_extract(j.value, '$.win')), 0)
             FROM player_games p JOIN games g USING(match_id), json_each(g.info, '$.participants') j
             WHERE p.puuid = ?1 AND json_extract(j.value, '$.puuid') = ?1{filter}"
        );
        Ok(self.conn.query_row(&sql, [puuid], |r| Ok((r.get(0)?, r.get(1)?)))?)
    }

    /// 我本機戰績裡每個跟我同場過的人（不含我），只留同場至少 `min_games` 場的，最近同場的在前。
    pub fn people(&self, me: &str, min_games: i64) -> Result<Vec<Person>> {
        let mut q = self.conn.prepare(
            "SELECT g.match_id, g.game_creation, json_extract(g.info, '$.gameMode'),
                    json_extract(j.value, '$.puuid'), json_extract(j.value, '$.teamId'),
                    json_extract(j.value, '$.playerSubteamId'), json_extract(j.value, '$.win'),
                    COALESCE(json_extract(j.value, '$.riotIdGameName'), json_extract(j.value, '$.summonerName')),
                    json_extract(j.value, '$.riotIdTagline'), json_extract(j.value, '$.championId')
             FROM player_games p JOIN games g USING(match_id), json_each(g.info, '$.participants') j
             WHERE p.puuid = ?1 ORDER BY g.game_creation DESC, g.match_id",
        )?;
        struct Row {
            match_id: String,
            creation: i64,
            puuid: String,
            team: Option<i64>,
            win: bool,
            name: String,
            tag: String,
            champion: i64,
        }
        let rows = q.query_map([me], |r| {
            let arena = r.get::<_, Option<String>>(2)?.as_deref() == Some("CHERRY");
            Ok(Row {
                match_id: r.get(0)?,
                creation: r.get(1)?,
                puuid: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                // 競技場要看小隊，其他看陣營
                team: if arena { r.get(5)? } else { r.get(4)? },
                win: r.get::<_, Option<i64>>(6)?.unwrap_or(0) == 1,
                name: r.get::<_, Option<String>>(7)?.unwrap_or_default(),
                tag: r.get::<_, Option<String>>(8)?.unwrap_or_default(),
                champion: r.get::<_, Option<i64>>(9)?.unwrap_or(0),
            })
        })?;
        let mut order: Vec<String> = Vec::new();
        let mut map: std::collections::HashMap<String, Person> = std::collections::HashMap::new();
        let mut flush = |game: &mut Vec<Row>| {
            let Some(mine) = game.iter().find(|r| r.puuid == me) else { return game.clear() };
            let (my_team, my_win) = (mine.team, mine.win);
            for r in game.drain(..).filter(|r| !r.puuid.is_empty() && r.puuid != me) {
                let ally = my_team.is_some() && r.team == my_team;
                let p = map.entry(r.puuid.clone()).or_insert_with(|| {
                    order.push(r.puuid.clone());
                    // 新的在前，所以第一次看到就是最近一次
                    Person {
                        puuid: r.puuid.clone(),
                        game_name: r.name.clone(),
                        tag_line: r.tag.clone(),
                        last: r.creation,
                        last_ally: ally,
                        last_champion: r.champion,
                        ..Default::default()
                    }
                });
                if ally {
                    p.ally += 1;
                    p.ally_wins += my_win as i64;
                } else {
                    p.enemy += 1;
                    p.enemy_wins += my_win as i64;
                }
            }
        };
        let mut game: Vec<Row> = Vec::new();
        for row in rows {
            let row = row?;
            if game.first().is_some_and(|g| g.match_id != row.match_id) {
                flush(&mut game);
            }
            game.push(row);
        }
        flush(&mut game);
        Ok(order
            .into_iter()
            .filter_map(|id| map.remove(&id))
            .filter(|p| p.ally + p.enemy >= min_games)
            .collect())
    }

    /// 「最近遇過」：`me` 跟 `other` 以前同場的對局，新的在前，最多 `limit` 場。
    pub fn encounters(&self, me: &str, other: &str, limit: i64) -> Result<Vec<Encounter>> {
        let mut q = self.conn.prepare(
            "SELECT g.match_id, g.info FROM player_games a
             JOIN player_games b ON b.match_id = a.match_id AND b.puuid = ?2
             JOIN games g ON g.match_id = a.match_id
             WHERE a.puuid = ?1 ORDER BY g.game_creation DESC LIMIT ?3",
        )?;
        let rows = q.query_map(params![me, other, limit], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (match_id, info) = row?;
            let info: Value = serde_json::from_str(&info)?;
            let find = |puuid: &str| {
                info["participants"].as_array().and_then(|ps| ps.iter().find(|p| p["puuid"].as_str() == Some(puuid))).cloned()
            };
            let (Some(a), Some(b)) = (find(me), find(other)) else { continue };
            // 競技場要看小隊，其他看陣營
            let team = |p: &Value| match info["gameMode"].as_str() {
                Some("CHERRY") => p["playerSubteamId"].as_i64(),
                _ => p["teamId"].as_i64(),
            };
            out.push(Encounter {
                match_id,
                creation: info["gameCreation"].as_i64().unwrap_or(0),
                queue_id: info["queueId"].as_i64().unwrap_or(0),
                game_mode: info["gameMode"].as_str().unwrap_or_default().to_owned(),
                ally: team(&a).is_some() && team(&a) == team(&b),
                my_win: a["win"].as_bool().unwrap_or(false),
                my_champion: a["championId"].as_i64().unwrap_or(0),
                their_champion: b["championId"].as_i64().unwrap_or(0),
                their_kda: [b["kills"].as_i64().unwrap_or(0), b["deaths"].as_i64().unwrap_or(0), b["assists"].as_i64().unwrap_or(0)],
            });
        }
        Ok(out)
    }

    /// 戰犯分析「跟同英雄平常比」用的資料：本機所有對局（不只自己）的每個參賽者，只留算分要的欄位。
    /// 回傳 `[{m: matchId, q: queueId, d: 秒數, p: [參賽者...]}]`。
    pub fn baseline_rows(&self) -> Result<Vec<Value>> {
        const KEEP: &[&str] = &[
            "championId", "item0", "item1", "item2", "item3", "item4", "item5", "item6", "kills", "deaths", "assists",
            "totalDamageDealtToChampions", "totalHealsOnTeammates", "totalDamageShieldedOnTeammates", "totalDamageTaken",
            "damageSelfMitigated", "timeCCingOthers", "damageDealtToTurrets", "goldEarned", "doubleKills", "tripleKills",
            "quadraKills", "pentaKills", "totalMinionsKilled", "neutralMinionsKilled",
        ];
        const KEEP_CHALLENGES: &[&str] = &[
            "knockEnemyIntoTeamAndKill", "soloKills", "saveAllyFromDeath", "maxCsAdvantageOnLaneOpponent",
            "killsNearEnemyTurret", "killsUnderOwnTurret",
        ];
        let mut q = self.conn.prepare("SELECT match_id, queue_id, info FROM games")?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (id, queue, info) = row?;
            let info: Value = serde_json::from_str(&info)?;
            let ps: Vec<Value> = info["participants"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| {
                    let mut o: serde_json::Map<String, Value> =
                        KEEP.iter().filter_map(|k| Some(((*k).to_owned(), p.get(*k)?.clone()))).collect();
                    let c: serde_json::Map<String, Value> =
                        KEEP_CHALLENGES.iter().filter_map(|k| Some(((*k).to_owned(), p["challenges"].get(*k)?.clone()))).collect();
                    o.insert("challenges".into(), Value::Object(c));
                    Value::Object(o)
                })
                .collect();
            out.push(serde_json::json!({"m": id, "q": queue, "d": info["gameDuration"], "p": ps}));
        }
        Ok(out)
    }

    /// 這個人的對局統計，用來驗收欄位是否完整。
    pub fn coverage(&self, puuid: &str) -> Result<Coverage> {
        let mut c = Coverage { games: self.player_game_count(puuid)?, ..Default::default() };
        let mut q = self.conn.prepare(
            "SELECT g.queue_id, COUNT(*) FROM player_games p JOIN games g USING(match_id)
             WHERE p.puuid = ?1 GROUP BY g.queue_id ORDER BY 2 DESC",
        )?;
        c.by_queue = q.query_map([puuid], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        let mut q = self.conn.prepare(
            "SELECT g.info FROM player_games p JOIN games g USING(match_id) WHERE p.puuid = ?1 AND g.queue_id = 2400",
        )?;
        for info in q.query_map([puuid], |r| r.get::<_, String>(0))? {
            let info: Value = serde_json::from_str(&info?)?;
            for p in info.get("participants").and_then(Value::as_array).into_iter().flatten() {
                c.mayhem_rows += 1;
                c.mayhem_with_challenges += p.get("challenges").is_some_and(|v| v.as_object().is_some_and(|o| !o.is_empty())) as i64;
                c.mayhem_with_ally_heal += p.get("totalHealsOnTeammates").is_some() as i64;
            }
        }
        Ok(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn game(id: u64, queue: i64, players: &[&str]) -> Value {
        json!({
            "platformId": "TW2", "gameId": id, "gameCreation": id as i64, "queueId": queue,
            "participants": players.iter().map(|p| json!({
                "puuid": p, "totalHealsOnTeammates": 1, "challenges": {"knockEnemyIntoTeamAndKill": 1}
            })).collect::<Vec<_>>()
        })
    }

    #[test]
    fn saving_twice_adds_nothing_and_keeps_old_games() {
        let mut db = Db::in_memory().unwrap();
        assert_eq!(db.save_games(&[game(1, 2400, &["me", "a"]), game(2, 2400, &["me"])]).unwrap(), 2);
        assert_eq!(db.save_games(&[game(2, 2400, &["me"]), game(3, 420, &["me"])]).unwrap(), 1);
        assert_eq!(db.player_game_count("me").unwrap(), 3);
        assert_eq!(db.player_game_count("a").unwrap(), 1);
    }

    #[test]
    fn skips_games_without_participants_or_ids() {
        let mut db = Db::in_memory().unwrap();
        let empty = json!({"platformId": "TW2", "gameId": 9, "participants": []});
        let no_id = json!({"participants": [{"puuid": "me"}]});
        assert_eq!(db.save_games(&[empty, no_id]).unwrap(), 0);
    }

    #[test]
    fn full_sync_flag_round_trips() {
        let db = Db::in_memory().unwrap();
        assert!(!db.full_sync("me").unwrap());
        db.mark_full_sync("me").unwrap();
        db.mark_full_sync("me").unwrap();
        assert!(db.full_sync("me").unwrap());
    }

    #[test]
    fn coverage_counts_mayhem_fields() {
        let mut db = Db::in_memory().unwrap();
        let mut bare = game(5, 2400, &["me"]);
        bare["participants"][0] = json!({"puuid": "me"});
        db.save_games(&[game(4, 2400, &["me", "a"]), bare, game(6, 420, &["me"])]).unwrap();
        let c = db.coverage("me").unwrap();
        assert_eq!((c.games, c.mayhem_rows, c.mayhem_with_challenges, c.mayhem_with_ally_heal), (3, 3, 2, 2));
        assert_eq!(c.by_queue, vec![(2400, 2), (420, 1)]);
    }

    #[test]
    fn lists_newest_first_with_queue_filter_and_paging() {
        let mut db = Db::in_memory().unwrap();
        db.save_games(&[game(1, 2400, &["me"]), game(3, 420, &["me"]), game(2, 2400, &["me", "a"])]).unwrap();
        let ids = |v: Vec<Value>| v.iter().map(|g| g["gameId"].as_u64().unwrap()).collect::<Vec<_>>();
        assert_eq!(ids(db.list_games("me", &[], 0, 10).unwrap()), vec![3, 2, 1]);
        assert_eq!(ids(db.list_games("me", &[2400], 0, 10).unwrap()), vec![2, 1]);
        assert_eq!(ids(db.list_games("me", &[], 1, 1).unwrap()), vec![2]);
        assert_eq!(ids(db.list_games("a", &[], 0, 10).unwrap()), vec![2]);
        let mut counts = db.queue_counts("me").unwrap();
        counts.sort();
        assert_eq!(counts, vec![(420, String::new(), 1), (2400, String::new(), 2)]);
    }

    #[test]
    fn compact_games_keep_needed_fields_only() {
        let mut db = Db::in_memory().unwrap();
        let mut g = game(1, 2400, &["me"]);
        g["participants"][0]["missions"] = json!({"big": "blob"});
        g["participants"][0]["challenges"]["abilityUses"] = json!(500);
        db.save_games(&[g, game(2, 420, &["me"])]).unwrap();
        let rows = db.compact_games("me", &[2400]).unwrap();
        assert_eq!(rows.len(), 1);
        let p = &rows[0]["participants"][0];
        assert_eq!(rows[0]["gameId"], 1);
        assert_eq!(p["puuid"], "me");
        assert!(p.get("missions").is_none());
        assert_eq!(p["challenges"]["knockEnemyIntoTeamAndKill"], 1);
        assert!(p["challenges"].get("abilityUses").is_none());
    }

    #[test]
    fn encounters_mark_ally_or_enemy_newest_first() {
        let mut db = Db::in_memory().unwrap();
        let mut g1 = game(1, 2400, &["me", "x"]);
        g1["participants"][0]["teamId"] = json!(100);
        g1["participants"][1]["teamId"] = json!(200);
        let mut g2 = game(2, 2400, &["me", "x"]);
        g2["participants"][0]["teamId"] = json!(100);
        g2["participants"][1]["teamId"] = json!(100);
        g2["participants"][0]["win"] = json!(true);
        db.save_games(&[g1, g2, game(3, 2400, &["me"]), game(4, 2400, &["x"])]).unwrap();
        let e = db.encounters("me", "x", 10).unwrap();
        assert_eq!(e.iter().map(|x| (x.match_id.as_str(), x.ally, x.my_win)).collect::<Vec<_>>(), vec![("TW2_2", true, true), ("TW2_1", false, false)]);
        assert_eq!(db.encounters("me", "x", 1).unwrap().len(), 1);
        assert!(db.encounters("me", "nobody", 10).unwrap().is_empty());
    }

    #[test]
    fn encounters_in_arena_use_subteams() {
        let mut db = Db::in_memory().unwrap();
        let mut g = game(1, 1750, &["me", "x", "y"]);
        g["gameMode"] = json!("CHERRY");
        for (i, sub) in [1, 1, 2].iter().enumerate() {
            g["participants"][i]["teamId"] = json!(100); // 競技場的 teamId 不代表同隊
            g["participants"][i]["playerSubteamId"] = json!(sub);
        }
        db.save_games(&[g]).unwrap();
        assert!(db.encounters("me", "x", 10).unwrap()[0].ally);
        assert!(!db.encounters("me", "y", 10).unwrap()[0].ally);
    }

    #[test]
    fn record_counts_wins_with_queue_filter() {
        let mut db = Db::in_memory().unwrap();
        let mut g1 = game(1, 2400, &["me", "a"]);
        g1["participants"][0]["win"] = json!(true);
        let mut g2 = game(2, 420, &["me"]);
        g2["participants"][0]["win"] = json!(true);
        db.save_games(&[g1, g2, game(3, 2400, &["me"])]).unwrap();
        assert_eq!(db.record("me", &[]).unwrap(), (3, 2));
        assert_eq!(db.record("me", &[2400]).unwrap(), (2, 1));
        assert_eq!(db.record("a", &[]).unwrap(), (1, 0));
        assert_eq!(db.record("nobody", &[]).unwrap(), (0, 0));
    }

    #[test]
    fn people_split_ally_and_enemy_newest_name_first() {
        let mut db = Db::in_memory().unwrap();
        let mk = |id: u64, me_team: i64, x_team: i64, win: bool, name: &str| {
            let mut g = game(id, 2400, &["me", "x", "y"]);
            g["participants"][0]["teamId"] = json!(me_team);
            g["participants"][0]["win"] = json!(win);
            g["participants"][1]["teamId"] = json!(x_team);
            g["participants"][1]["riotIdGameName"] = json!(name);
            g["participants"][1]["championId"] = json!(id);
            g["participants"][2]["teamId"] = json!(200);
            g
        };
        db.save_games(&[mk(1, 100, 100, true, "舊名"), mk(2, 100, 200, true, "舊名"), mk(3, 100, 100, false, "新名")]).unwrap();
        db.save_games(&[game(4, 2400, &["x", "z"])]).unwrap(); // 沒有我的對局不算
        let ps = db.people("me", 1).unwrap();
        let x = ps.iter().find(|p| p.puuid == "x").unwrap();
        assert_eq!((x.ally, x.ally_wins, x.enemy, x.enemy_wins), (2, 1, 1, 1));
        assert_eq!((x.game_name.as_str(), x.last, x.last_ally, x.last_champion), ("新名", 3, true, 3));
        let y = ps.iter().find(|p| p.puuid == "y").unwrap();
        assert_eq!((y.ally, y.enemy), (0, 3));
        assert!(ps.iter().all(|p| p.puuid != "me" && p.puuid != "z"));
        assert_eq!(db.people("me", 4).unwrap(), vec![]);
    }

    #[test]
    fn people_in_arena_use_subteams() {
        let mut db = Db::in_memory().unwrap();
        let mut g = game(1, 1750, &["me", "x", "y"]);
        g["gameMode"] = json!("CHERRY");
        for (i, sub) in [1, 1, 2].iter().enumerate() {
            g["participants"][i]["teamId"] = json!(100);
            g["participants"][i]["playerSubteamId"] = json!(sub);
        }
        db.save_games(&[g]).unwrap();
        let ps = db.people("me", 1).unwrap();
        assert_eq!(ps.iter().find(|p| p.puuid == "x").unwrap().ally, 1);
        assert_eq!(ps.iter().find(|p| p.puuid == "y").unwrap().enemy, 1);
    }

    #[test]
    fn baseline_rows_keep_only_scoring_fields() {
        let mut db = Db::in_memory().unwrap();
        db.save_games(&[game(1, 2400, &["me", "a"])]).unwrap();
        let rows = db.baseline_rows().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0]["m"].as_str(), rows[0]["q"].as_i64()), (Some("TW2_1"), Some(2400)));
        let p = &rows[0]["p"][0];
        assert_eq!(p["totalHealsOnTeammates"], 1);
        assert_eq!(p["challenges"]["knockEnemyIntoTeamAndKill"], 1);
        assert!(p.get("puuid").is_none()); // 不帶身分資料
    }

    #[test]
    fn timeline_cache() {
        let db = Db::in_memory().unwrap();
        assert!(db.timeline("TW2_1").unwrap().is_none());
        db.save_timeline("TW2_1", &json!({"frames": []})).unwrap();
        assert_eq!(db.timeline("TW2_1").unwrap(), Some(json!({"frames": []})));
    }
}
