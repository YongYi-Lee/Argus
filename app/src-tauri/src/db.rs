//! 本機 SQLite：對局只增不刪，所以場數可以累積超過 SGP 給的 1000 場。

use anyhow::{Result, anyhow};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;
use serde_json::value::RawValue;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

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

/// 存檔時從完整對局抄下來的摘要。勝率、雙排、最近遇過、英雄統計、戰犯基準都讀摘要，
/// 不用每次把整場（一場約 100 KB）重新解析一遍；點開單場還是讀完整的 `info`。
struct Summary {
    game_mode: Option<String>,
    /// 英雄統計用的精簡版對局（JSON）
    compact: String,
    /// 戰犯基準用的一列（JSON）
    base: String,
    players: Vec<PlayerRow>,
}

/// 一個參賽者在 player_games 裡的摘要欄位。
struct PlayerRow {
    puuid: String,
    win: bool,
    /// 競技場是小隊編號，其他是陣營
    team: Option<i64>,
    champion: i64,
    name: String,
    tag: String,
    kda: [i64; 3],
}

const COMPACT_GAME: &[&str] = &[
    "platformId", "gameId", "queueId", "gameMode", "mapId", "gameDuration", "gameCreation", "gameModeMutators",
    "endOfGameResult",
];
const COMPACT_PLAYER: &[&str] = &[
    "puuid", "participantId", "riotIdGameName", "riotIdTagline", "summonerName", "championId", "champLevel", "teamId",
    "playerSubteamId", "teamPosition", "item0", "item1", "item2", "item3", "item4", "item5", "item6",
    "playerAugment1", "playerAugment2", "playerAugment3", "playerAugment4", "playerAugment5", "playerAugment6",
    "spell1Id", "spell2Id", "summoner1Id", "summoner2Id", "kills", "deaths", "assists", "totalDamageDealtToChampions",
    "totalDamageTaken", "damageSelfMitigated", "goldEarned", "totalMinionsKilled", "neutralMinionsKilled", "visionScore",
    "totalHeal", "totalHealsOnTeammates", "totalDamageShieldedOnTeammates", "damageDealtToTurrets",
    "damageDealtToObjectives", "timeCCingOthers", "doubleKills", "tripleKills", "quadraKills", "pentaKills", "win",
    "gameEndedInEarlySurrender", "gameEndedInSurrender", "teamEarlySurrendered", "subteamPlacement", "placement",
];
const COMPACT_CHALLENGES: &[&str] = &[
    "soloKills", "knockEnemyIntoTeamAndKill", "saveAllyFromDeath", "killsNearEnemyTurret", "killsUnderOwnTurret",
    "maxCsAdvantageOnLaneOpponent",
];
const BASE_PLAYER: &[&str] = &[
    "championId", "item0", "item1", "item2", "item3", "item4", "item5", "item6", "kills", "deaths", "assists",
    "totalDamageDealtToChampions", "totalHealsOnTeammates", "totalDamageShieldedOnTeammates", "totalDamageTaken",
    "damageSelfMitigated", "timeCCingOthers", "damageDealtToTurrets", "goldEarned", "doubleKills", "tripleKills",
    "quadraKills", "pentaKills", "totalMinionsKilled", "neutralMinionsKilled",
];
const BASE_CHALLENGES: &[&str] = &[
    "knockEnemyIntoTeamAndKill", "soloKills", "saveAllyFromDeath", "maxCsAdvantageOnLaneOpponent",
    "killsNearEnemyTurret", "killsUnderOwnTurret",
];

fn pick(v: &Value, keys: &[&str]) -> serde_json::Map<String, Value> {
    keys.iter().filter_map(|k| Some(((*k).to_owned(), v.get(*k)?.clone()))).collect()
}

/// 只留 `keys` 的欄位，再加上 challenges 裡的 `challenges` 欄位。
fn pick_player(p: &Value, keys: &[&str], challenges: &[&str]) -> Value {
    let mut o = pick(p, keys);
    o.insert("challenges".into(), Value::Object(pick(&p["challenges"], challenges)));
    Value::Object(o)
}

fn summarize(match_id: &str, info: &Value) -> Summary {
    let parts: &[Value] = info["participants"].as_array().map(Vec::as_slice).unwrap_or_default();
    let game_mode = info["gameMode"].as_str().map(str::to_owned);
    let arena = game_mode.as_deref() == Some("CHERRY");

    let mut compact = pick(info, COMPACT_GAME);
    compact.insert(
        "participants".into(),
        Value::Array(parts.iter().map(|p| pick_player(p, COMPACT_PLAYER, COMPACT_CHALLENGES)).collect()),
    );
    let base = serde_json::json!({
        "m": match_id,
        "q": info["queueId"].as_i64().unwrap_or(0),
        "d": info["gameDuration"],
        "p": parts.iter().map(|p| pick_player(p, BASE_PLAYER, BASE_CHALLENGES)).collect::<Vec<_>>(),
    });

    let int = |p: &Value, k: &str| p[k].as_i64().unwrap_or(0);
    let players = parts
        .iter()
        .filter_map(|p| {
            let puuid = p["puuid"].as_str().filter(|s| !s.is_empty())?;
            Some(PlayerRow {
                puuid: puuid.to_owned(),
                win: p["win"].as_bool().unwrap_or(p["win"].as_i64() == Some(1)),
                team: if arena { p["playerSubteamId"].as_i64() } else { p["teamId"].as_i64() },
                champion: int(p, "championId"),
                name: p["riotIdGameName"].as_str().or(p["summonerName"].as_str()).unwrap_or_default().to_owned(),
                tag: p["riotIdTagline"].as_str().unwrap_or_default().to_owned(),
                kda: [int(p, "kills"), int(p, "deaths"), int(p, "assists")],
            })
        })
        .collect();
    Summary { game_mode, compact: Value::Object(compact).to_string(), base: base.to_string(), players }
}

/// 資料庫格式版本（PRAGMA user_version）。2：加了摘要（summaries 表、player_games 的摘要欄位）。
/// （1 是開發中的過渡版本，摘要放在 games 後面，升級時會拿掉。）
/// 摘要另外放一張表，不放在 games 後面：SQLite 讀一列時要先跳過前面的欄位，完整對局太大，跳過很慢。
const SCHEMA_VERSION: i64 = 2;

/// 存一場的摘要：summaries 和每個參賽者的 player_games。
fn write_summary(tx: &rusqlite::Transaction, match_id: &str, s: &Summary) -> Result<()> {
    tx.prepare_cached("INSERT OR REPLACE INTO summaries(match_id, game_mode, compact, base) VALUES(?1, ?2, ?3, ?4)")?
        .execute(params![match_id, s.game_mode, s.compact, s.base])?;
    let mut q = tx.prepare_cached(
        "INSERT INTO player_games(puuid, match_id, win, team, champion, name, tag, kills, deaths, assists)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(puuid, match_id) DO UPDATE SET win = excluded.win, team = excluded.team, champion = excluded.champion,
           name = excluded.name, tag = excluded.tag, kills = excluded.kills, deaths = excluded.deaths, assists = excluded.assists",
    )?;
    for p in &s.players {
        q.execute(params![p.puuid, match_id, p.win, p.team, p.champion, p.name, p.tag, p.kda[0], p.kda[1], p.kda[2]])?;
    }
    Ok(())
}

fn raw(s: String) -> Result<Box<RawValue>> {
    Ok(RawValue::from_string(s)?)
}

fn queue_filter(queues: &[i64]) -> String {
    if queues.is_empty() {
        String::new()
    } else {
        format!(" AND g.queue_id IN ({})", queues.iter().map(i64::to_string).collect::<Vec<_>>().join(","))
    }
}

/// 幾條只讀連線輪流用：讀取不用跟匯入（寫入）或其他讀取排隊。
pub struct Readers {
    conns: Vec<Mutex<Db>>,
    next: AtomicUsize,
}

impl Readers {
    pub fn open(path: &Path, n: usize) -> Result<Self> {
        let conns = (0..n.max(1)).map(|_| Db::open_reader(path).map(Mutex::new)).collect::<Result<_>>()?;
        Ok(Self { conns, next: AtomicUsize::new(0) })
    }

    /// 拿一條空著的連線；全部都在用就排其中一條。
    pub fn get(&self) -> MutexGuard<'_, Db> {
        for c in &self.conns {
            if let Ok(g) = c.try_lock() {
                return g;
            }
        }
        let i = self.next.fetch_add(1, Ordering::Relaxed) % self.conns.len();
        self.conns[i].lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::init(Connection::open(path)?)
    }

    /// 只讀的連線（要在 `open` 之後開，格式才是最新的）。WAL 模式下讀取可以跟寫入同時進行。
    pub fn open_reader(path: &Path) -> Result<Self> {
        use rusqlite::OpenFlags;
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        Ok(Self { conn })
    }

    #[cfg(test)]
    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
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
        let mut db = Self { conn };
        db.migrate()?;
        db.repair_summaries()?;
        Ok(db)
    }

    /// 補上缺摘要的對局：舊版 Argus（0.3.0 以前）也開同一個資料庫存過對局的話，那些對局沒有摘要。
    fn repair_summaries(&mut self) -> Result<()> {
        let tx = self.conn.transaction()?;
        let ids: Vec<String> = tx
            .prepare(
                "SELECT match_id FROM games WHERE match_id NOT IN (SELECT match_id FROM summaries)
                 UNION SELECT DISTINCT match_id FROM player_games WHERE win IS NULL",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for id in &ids {
            let info: String = tx.query_row("SELECT info FROM games WHERE match_id = ?1", [id], |r| r.get(0))?;
            write_summary(&tx, id, &summarize(id, &serde_json::from_str(&info)?))?;
        }
        tx.commit()?;
        if !ids.is_empty() {
            crate::perf::record("db_repair", 0.0, true, serde_json::json!({ "games": ids.len() }));
        }
        Ok(())
    }

    /// 舊資料庫升級：加摘要欄位，把已經存的對局補上摘要（只做一次）。
    fn migrate(&mut self) -> Result<()> {
        let version: i64 = self.conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version >= SCHEMA_VERSION {
            return Ok(());
        }
        let start = std::time::Instant::now();
        let tx = self.conn.transaction()?;
        let has = |table: &str, col: &str| -> Result<bool> {
            let n: i64 = tx.query_row(&format!("SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name = ?1"), [col], |r| r.get(0))?;
            Ok(n > 0)
        };
        if has("games", "compact")? {
            tx.execute_batch(
                "ALTER TABLE games DROP COLUMN game_mode; ALTER TABLE games DROP COLUMN compact; ALTER TABLE games DROP COLUMN base;",
            )?;
        }
        if !has("player_games", "win")? {
            tx.execute_batch(
                "ALTER TABLE player_games ADD COLUMN win INTEGER;
                 ALTER TABLE player_games ADD COLUMN team INTEGER;
                 ALTER TABLE player_games ADD COLUMN champion INTEGER;
                 ALTER TABLE player_games ADD COLUMN name TEXT;
                 ALTER TABLE player_games ADD COLUMN tag TEXT;
                 ALTER TABLE player_games ADD COLUMN kills INTEGER;
                 ALTER TABLE player_games ADD COLUMN deaths INTEGER;
                 ALTER TABLE player_games ADD COLUMN assists INTEGER;",
            )?;
        }
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS summaries(
               match_id TEXT PRIMARY KEY REFERENCES games(match_id), game_mode TEXT, compact TEXT NOT NULL, base TEXT NOT NULL);",
        )?;
        let ids: Vec<String> =
            tx.prepare("SELECT match_id FROM games")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        for id in &ids {
            let info: String = tx.query_row("SELECT info FROM games WHERE match_id = ?1", [id], |r| r.get(0))?;
            write_summary(&tx, id, &summarize(id, &serde_json::from_str(&info)?))?;
        }
        tx.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION}"))?;
        tx.commit()?;
        crate::perf::record("db_migrate", crate::perf::ms_since(start), true, serde_json::json!({ "games": ids.len() }));
        Ok(())
    }

    /// 存一頁對局，回傳新增幾場。參賽者一律記到 player_games（之後「最近遇過」要用），摘要一起算好。
    pub fn save_games(&mut self, games: &[Value]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut added = 0;
        for info in games {
            let Ok(id) = match_id(info) else { continue };
            if info.get("participants").and_then(Value::as_array).is_none_or(|p| p.is_empty()) {
                continue; // 沒有參賽者的紀錄（例如自訂房殘留），存了也不能用
            }
            let n = tx.execute(
                "INSERT OR IGNORE INTO games(match_id, game_creation, queue_id, info) VALUES(?1, ?2, ?3, ?4)",
                params![
                    id,
                    info.get("gameCreation").and_then(Value::as_i64).unwrap_or(0),
                    info.get("queueId").and_then(Value::as_i64).unwrap_or(0),
                    info.to_string()
                ],
            )?;
            if n > 0 {
                write_summary(&tx, &id, &summarize(&id, info))?;
            }
            added += n;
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

    /// 這個人的對局（完整資料，原樣傳給前端不重新解析），新的在前。`queues` 為空 = 全部模式。
    pub fn list_games(&self, puuid: &str, queues: &[i64], offset: i64, limit: i64) -> Result<Vec<Box<RawValue>>> {
        // 先挑出這頁的場次再拿完整資料；直接排序的話 SQLite 會把每場完整資料都讀進來一起排
        let sql = format!(
            "SELECT g.info FROM (
               SELECT g.match_id, g.game_creation FROM player_games p JOIN games g USING(match_id)
               WHERE p.puuid = ?1{} ORDER BY g.game_creation DESC LIMIT ?2 OFFSET ?3
             ) page JOIN games g USING(match_id) ORDER BY page.game_creation DESC",
            queue_filter(queues)
        );
        let mut q = self.conn.prepare(&sql)?;
        let rows = q.query_map(params![puuid, limit, offset], |r| r.get::<_, String>(0))?;
        rows.map(|t| raw(t?)).collect()
    }

    /// 英雄統計用：這個人全部的對局，但每場只留畫面和戰犯分析要的欄位（存檔時就算好了）。
    pub fn compact_games(&self, puuid: &str, queues: &[i64]) -> Result<Vec<Box<RawValue>>> {
        let sql = format!(
            "SELECT s.compact FROM player_games p JOIN games g USING(match_id) JOIN summaries s USING(match_id)
             WHERE p.puuid = ?1{} ORDER BY g.game_creation DESC",
            queue_filter(queues)
        );
        let mut q = self.conn.prepare(&sql)?;
        let rows = q.query_map([puuid], |r| r.get::<_, String>(0))?;
        rows.map(|t| raw(t?)).collect()
    }

    /// 這個人各模式的場數，第二欄是那個模式的 gameMode（沒有中文名稱時拿來猜）。
    pub fn queue_counts(&self, puuid: &str) -> Result<Vec<(i64, String, i64)>> {
        let mut q = self.conn.prepare(
            "SELECT g.queue_id, MAX(s.game_mode), COUNT(*)
             FROM player_games p JOIN games g USING(match_id) JOIN summaries s USING(match_id) WHERE p.puuid = ?1
             GROUP BY g.queue_id ORDER BY 3 DESC",
        )?;
        let rows = q.query_map([puuid], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default(), r.get(2)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 這個人在本機的（場數, 勝場），`queues` 為空 = 全部模式。不用把對局傳到前端就能算整體勝率。
    pub fn record(&self, puuid: &str, queues: &[i64]) -> Result<(i64, i64)> {
        let sql = format!(
            "SELECT COUNT(*), COALESCE(SUM(p.win), 0) FROM player_games p JOIN games g USING(match_id)
             WHERE p.puuid = ?1{}",
            queue_filter(queues)
        );
        Ok(self.conn.query_row(&sql, [puuid], |r| Ok((r.get(0)?, r.get(1)?)))?)
    }

    /// 我本機戰績裡每個跟我同場過的人（不含我），只留同場至少 `min_games` 場的，最近同場的在前。
    pub fn people(&self, me: &str, min_games: i64) -> Result<Vec<Person>> {
        let mut q = self.conn.prepare(
            "SELECT g.match_id, g.game_creation, o.puuid, o.team, o.win, o.name, o.tag, o.champion
             FROM player_games p JOIN games g USING(match_id) JOIN player_games o ON o.match_id = p.match_id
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
            Ok(Row {
                match_id: r.get(0)?,
                creation: r.get(1)?,
                puuid: r.get(2)?,
                team: r.get(3)?,
                win: r.get::<_, Option<bool>>(4)?.unwrap_or(false),
                name: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                tag: r.get::<_, Option<String>>(6)?.unwrap_or_default(),
                champion: r.get::<_, Option<i64>>(7)?.unwrap_or(0),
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
        let mut q = self.conn.prepare_cached(
            "SELECT g.match_id, g.game_creation, g.queue_id, s.game_mode, a.team, a.win, a.champion,
                    b.team, b.champion, b.kills, b.deaths, b.assists
             FROM player_games a
             JOIN player_games b ON b.match_id = a.match_id AND b.puuid = ?2
             JOIN games g ON g.match_id = a.match_id
             JOIN summaries s ON s.match_id = a.match_id
             WHERE a.puuid = ?1 ORDER BY g.game_creation DESC LIMIT ?3",
        )?;
        let rows = q.query_map(params![me, other, limit], |r| {
            let my_team: Option<i64> = r.get(4)?;
            let their_team: Option<i64> = r.get(7)?;
            let n = |i: usize| r.get::<_, Option<i64>>(i).map(Option::unwrap_or_default);
            Ok(Encounter {
                match_id: r.get(0)?,
                creation: r.get(1)?,
                queue_id: r.get(2)?,
                game_mode: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                ally: my_team.is_some() && my_team == their_team,
                my_win: r.get::<_, Option<bool>>(5)?.unwrap_or(false),
                my_champion: n(6)?,
                their_champion: n(8)?,
                their_kda: [n(9)?, n(10)?, n(11)?],
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 戰犯分析「跟同英雄平常比」用的資料：本機所有對局（不只自己）的每個參賽者，只留算分要的欄位。
    /// 只回傳編號大於 `after` 的對局（前端已經有的不重傳），和最後一場的編號。
    /// 每列是 `{m: matchId, q: queueId, d: 秒數, p: [參賽者...]}`。
    pub fn baseline_rows(&self, after: i64) -> Result<(i64, Vec<Box<RawValue>>)> {
        let mut q = self.conn.prepare("SELECT rowid, base FROM summaries WHERE rowid > ?1 ORDER BY rowid")?;
        let mut last = after;
        let mut out = Vec::new();
        for row in q.query_map([after], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
            let (id, base) = row?;
            last = id;
            out.push(raw(base)?);
        }
        Ok((last, out))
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

    fn parse(rows: Vec<Box<RawValue>>) -> Vec<Value> {
        rows.iter().map(|r| serde_json::from_str(r.get()).unwrap()).collect()
    }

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
        let ids = |v: Vec<Box<RawValue>>| parse(v).iter().map(|g| g["gameId"].as_u64().unwrap()).collect::<Vec<_>>();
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
        let rows = parse(db.compact_games("me", &[2400]).unwrap());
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
        let (last, rows) = db.baseline_rows(0).unwrap();
        let rows = parse(rows);
        assert_eq!(rows.len(), 1);
        db.save_games(&[game(2, 2400, &["me"])]).unwrap();
        let (last2, more) = db.baseline_rows(last).unwrap();
        assert_eq!((more.len(), parse(more)[0]["m"].as_str()), (1, Some("TW2_2"))); // 只給新的
        assert_eq!(db.baseline_rows(last2).unwrap().1.len(), 0);
        assert_eq!((rows[0]["m"].as_str(), rows[0]["q"].as_i64()), (Some("TW2_1"), Some(2400)));
        let p = &rows[0]["p"][0];
        assert_eq!(p["totalHealsOnTeammates"], 1);
        assert_eq!(p["challenges"]["knockEnemyIntoTeamAndKill"], 1);
        assert!(p.get("puuid").is_none()); // 不帶身分資料
    }

    #[test]
    fn old_database_gets_summaries_once() {
        // 舊格式：只有完整對局，沒有摘要欄位
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE games(match_id TEXT PRIMARY KEY, game_creation INTEGER NOT NULL, queue_id INTEGER NOT NULL, info TEXT NOT NULL);
             CREATE TABLE player_games(puuid TEXT NOT NULL, match_id TEXT NOT NULL REFERENCES games(match_id), PRIMARY KEY(puuid, match_id));",
        )
        .unwrap();
        let mut g = game(1, 2400, &["me", "x"]);
        g["gameMode"] = json!("KIWI");
        g["participants"][0]["win"] = json!(true);
        g["participants"][1]["riotIdGameName"] = json!("阿明");
        conn.execute("INSERT INTO games VALUES('TW2_1', 1, 2400, ?1)", [g.to_string()]).unwrap();
        conn.execute_batch("INSERT INTO player_games VALUES('me', 'TW2_1'); INSERT INTO player_games VALUES('x', 'TW2_1');").unwrap();
        let db = Db::init(conn).unwrap();
        assert_eq!(db.record("me", &[]).unwrap(), (1, 1));
        assert_eq!(db.queue_counts("me").unwrap(), vec![(2400, "KIWI".to_owned(), 1)]);
        assert_eq!(db.people("me", 1).unwrap()[0].game_name, "阿明");
        assert_eq!(parse(db.compact_games("me", &[]).unwrap())[0]["gameId"], 1);
        assert_eq!(db.baseline_rows(0).unwrap().1.len(), 1);
        let db = Db::init(db.conn).unwrap(); // 第二次開不會再升級
        assert_eq!(db.record("me", &[]).unwrap(), (1, 1));

        // 開發中的過渡格式（user_version 1，摘要放在 games 後面）也能升上來
        db.conn
            .execute_batch(
                "DROP TABLE summaries; ALTER TABLE games ADD COLUMN game_mode TEXT; ALTER TABLE games ADD COLUMN compact TEXT;
                 ALTER TABLE games ADD COLUMN base TEXT; UPDATE player_games SET win = NULL; PRAGMA user_version = 1;",
            )
            .unwrap();
        let db = Db::init(db.conn).unwrap();
        assert_eq!(db.record("me", &[]).unwrap(), (1, 1));
        assert_eq!(db.baseline_rows(0).unwrap().1.len(), 1);

        // 舊版 Argus 又存了一場（沒摘要）：下次開啟時補上
        let mut g2 = game(2, 2400, &["me"]);
        g2["participants"][0]["win"] = json!(true);
        db.conn.execute("INSERT INTO games VALUES('TW2_2', 2, 2400, ?1)", [g2.to_string()]).unwrap();
        db.conn.execute("INSERT INTO player_games(puuid, match_id) VALUES('me', 'TW2_2')", []).unwrap();
        let db = Db::init(db.conn).unwrap();
        assert_eq!(db.record("me", &[]).unwrap(), (2, 2));
        assert_eq!(db.compact_games("me", &[]).unwrap().len(), 2);
    }

    #[test]
    fn readers_see_writes() {
        let dir = std::env::temp_dir().join(format!("argus-test-{}", std::process::id()));
        let path = dir.join("t.db");
        let mut db = Db::open(&path).unwrap();
        let readers = Readers::open(&path, 2).unwrap();
        db.save_games(&[game(1, 2400, &["me"])]).unwrap();
        assert_eq!(readers.get().record("me", &[]).unwrap().0, 1);
        {
            let (a, b) = (readers.get(), readers.get()); // 同時拿兩條不會互等
            assert_eq!(a.record("me", &[]).unwrap(), b.record("me", &[]).unwrap());
        }
        drop((readers, db));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn timeline_cache() {
        let db = Db::in_memory().unwrap();
        assert!(db.timeline("TW2_1").unwrap().is_none());
        db.save_timeline("TW2_1", &json!({"frames": []})).unwrap();
        assert_eq!(db.timeline("TW2_1").unwrap(), Some(json!({"frames": []})));
    }
}
