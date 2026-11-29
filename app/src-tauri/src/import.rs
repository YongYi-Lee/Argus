//! 從 SGP 把一個人的戰績抓進本機。第一次抓滿（最多 1000 場），之後抓到看過的對局就停。

use crate::db::Db;
use crate::lcu::Lcu;
use crate::sgp::{MAX_GAMES, PAGE_SIZE, Sgp};
use anyhow::Result;
use serde::Serialize;
use std::sync::Mutex;

#[derive(Serialize, Clone, Debug, Default)]
pub struct Progress {
    pub puuid: String,
    pub fetched: u32,
    pub added: usize,
    pub done: bool,
    /// 這個人本機現在共有幾場。
    pub total: i64,
}

/// 已經完整同步過的人，第一頁先抓這麼多：通常只多了一兩場，不用每次抓 200 場。
pub const FIRST_PAGE: u32 = 20;

/// 這次要抓幾場：完整同步過的人第一頁抓一小頁，其他一次 200 場，而且不超過 SGP 的 1000 場上限。
pub fn page_size(full_sync: bool, start: u32) -> u32 {
    let n = if full_sync && start == 0 { FIRST_PAGE } else { PAGE_SIZE };
    n.min(MAX_GAMES.saturating_sub(start))
}

/// 抓完一頁之後要不要繼續抓下一頁（`asked` 是這頁要了幾場）。
/// - 這頁不滿：SGP 已經沒有更舊的了。
/// - 下一頁超過 1000 場：SGP 不給。
/// - 已經完整同步過，而且這頁有看過的對局：再往後都是舊的。
pub fn keep_going(page_len: usize, asked: u32, added: usize, full_sync: bool, next_start: u32) -> bool {
    page_len == asked as usize && next_start < MAX_GAMES && !(full_sync && added < page_len)
}

/// 是否已經走到 SGP 的盡頭（可以標記為完整同步）。
pub fn reached_end(page_len: usize, asked: u32, next_start: u32) -> bool {
    page_len < asked as usize || next_start >= MAX_GAMES
}

pub async fn run(
    db: &Mutex<Db>,
    lcu: &Lcu,
    sgp: &Sgp,
    puuid: &str,
    mut on_progress: impl FnMut(&Progress),
) -> Result<Progress> {
    let full_sync = db.lock().unwrap().full_sync(puuid)?;
    let mut p = Progress { puuid: puuid.to_owned(), ..Default::default() };
    let mut start = 0;
    loop {
        let asked = page_size(full_sync, start);
        let page = sgp.summary(lcu, puuid, start, asked).await?;
        let added = db.lock().unwrap().save_games(&page)?;
        start += asked;
        p.fetched += page.len() as u32;
        p.added += added;
        p.total = db.lock().unwrap().player_game_count(puuid)?;
        on_progress(&p);
        if reached_end(page.len(), asked, start) {
            db.lock().unwrap().mark_full_sync(puuid)?;
        }
        if !keep_going(page.len(), asked, added, full_sync, start) {
            break;
        }
    }
    p.done = true;
    on_progress(&p);
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_sync_reads_all_five_pages() {
        let mut starts = vec![0];
        while keep_going(200, page_size(false, *starts.last().unwrap()), 0, false, starts.last().unwrap() + 200) {
            starts.push(starts.last().unwrap() + 200);
        }
        assert_eq!(starts, vec![0, 200, 400, 600, 800]);
    }

    #[test]
    fn synced_player_starts_with_a_small_page() {
        assert_eq!(page_size(true, 0), FIRST_PAGE);
        assert_eq!(page_size(true, 20), 200);
        assert_eq!(page_size(false, 0), 200);
        assert_eq!(page_size(true, 820), 180); // 不超過 1000 場
        assert!(keep_going(20, 20, 20, true, 20)); // 一小頁全是新的，繼續抓
        assert!(!keep_going(20, 20, 1, true, 20)); // 碰到看過的，停
    }

    #[test]
    fn stops_on_short_page() {
        assert!(!keep_going(150, 200, 150, false, 200));
        assert!(reached_end(150, 200, 200));
        assert!(reached_end(5, 20, 20));
    }

    #[test]
    fn incremental_stops_at_first_known_game() {
        assert!(keep_going(200, 200, 200, true, 200)); // 整頁都是新的，繼續
        assert!(!keep_going(200, 200, 12, true, 200)); // 碰到看過的，停
    }

    #[test]
    fn unfinished_first_sync_keeps_going_past_known_games() {
        // 上次沒抓完就中斷：不能因為碰到看過的就停，否則更舊的永遠抓不到
        assert!(keep_going(200, 200, 0, false, 400));
    }

    #[test]
    fn never_asks_past_1000() {
        assert!(!keep_going(200, 200, 200, false, 1000));
        assert!(reached_end(200, 200, 1000));
    }
}
