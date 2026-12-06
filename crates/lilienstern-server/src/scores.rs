//! Small leaderboards for the games' daily challenges (Rider's first): plain HTTP on the server's
//! port, see docs/SCORES.md.
//!
//! * `GET /scores/<game>/<board>`: the board's top scores, `{board, top: [{name, score, n}], count}`;
//! * `POST /scores/<game>/<board>` with `{name, score, n, token}`: a score. One line a player
//!   (`token`, a random string the browser keeps) a board, its best; answers `{ok, rank, count, best}`.
//!
//! The server cannot check a score (it runs no game): it only keeps the numbers within bounds and
//! the traffic within limits. A game names its boards (Rider: `daily-YYYYMMDD`); a board nobody has
//! touched for `KEEP_DAYS` days is forgotten. With `LIL_DATA` set, boards are kept on disk
//! (`<data>/scores/<game>--<board>.json`), else in memory only.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

/// Scores kept a board (the best).
pub const MAX_ENTRIES: usize = 500;
/// Boards in memory at once (the least recently used go back to disk).
pub const MAX_BOARDS: usize = 1_000;
/// Scores shown by a GET.
pub const TOP: usize = 20;
/// Posts a minute from one address, and from everyone.
pub const PER_ADDR: u32 = 6;
pub const PER_MINUTE: u32 = 600;
/// The largest score and deliveries a post may have.
pub const MAX_SCORE: i64 = 10_000_000;
pub const MAX_N: u64 = 10_000;
/// A request body's largest size.
pub const MAX_BODY: usize = 1024;
/// Days a board is kept untouched.
pub const KEEP_DAYS: u64 = 30;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub score: i64,
    pub n: u64,
    /// The FNV-1a hash of the player's token (the token itself is never kept).
    pub who: String,
    pub at: u64,
}

pub struct Board {
    pub entries: Vec<Entry>,
    pub used: Instant,
}

pub struct Scores {
    dir: Option<PathBuf>,
    boards: HashMap<String, Board>,
    addrs: HashMap<String, (Instant, u32)>,
    minute: (Instant, u32),
}

/// A refusal: the HTTP status and a word for it.
pub type Refusal = (u16, &'static str);

fn valid_id(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A board's key from the path's parts, if they are acceptable names.
pub fn key(game: &str, board: &str) -> Option<String> {
    (valid_id(game, 24) && valid_id(board, 40)).then(|| format!("{game}--{board}"))
}

fn fnv(s: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A player's name, cleaned: no control characters, spaces collapsed, at most 20 characters.
pub fn clean_name(s: &str) -> Option<String> {
    let s: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s: String = s.chars().take(20).collect();
    (!s.is_empty()).then_some(s)
}

impl Scores {
    pub fn new(data: Option<&Path>) -> Self {
        let dir = data.map(|d| d.join("scores"));
        if let Some(d) = &dir {
            let _ = fs::create_dir_all(d);
        }
        Scores {
            dir,
            boards: HashMap::new(),
            addrs: HashMap::new(),
            minute: (Instant::now(), 0),
        }
    }

    fn file(&self, key: &str) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(format!("{key}.json")))
    }

    /// The board, from memory or disk (an empty one when there is none yet).
    fn board(&mut self, key: &str, now: Instant) -> &mut Board {
        if !self.boards.contains_key(key) {
            if self.boards.len() >= MAX_BOARDS {
                // The least recently used one goes (it is on disk already).
                if let Some(old) = self
                    .boards
                    .iter()
                    .min_by_key(|(_, b)| b.used)
                    .map(|(k, _)| k.clone())
                {
                    self.boards.remove(&old);
                }
            }
            let entries = self
                .file(key)
                .and_then(|f| fs::read_to_string(f).ok())
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .and_then(|v| v["entries"].as_array().cloned())
                .map(|a| {
                    a.iter()
                        .filter_map(|e| {
                            Some(Entry {
                                name: e["name"].as_str()?.to_string(),
                                score: e["score"].as_i64()?,
                                n: e["n"].as_u64().unwrap_or(0),
                                who: e["who"].as_str()?.to_string(),
                                at: e["at"].as_u64().unwrap_or(0),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            self.boards
                .insert(key.to_string(), Board { entries, used: now });
        }
        let b = self.boards.get_mut(key).expect("just inserted");
        b.used = now;
        b
    }

    fn save(&self, key: &str) {
        let (Some(f), Some(b)) = (self.file(key), self.boards.get(key)) else {
            return;
        };
        let v = json!({ "entries": b.entries.iter().map(|e| json!({ "name": e.name, "score": e.score, "n": e.n, "who": e.who, "at": e.at })).collect::<Vec<_>>() });
        let tmp = f.with_extension("json.tmp");
        if fs::write(&tmp, v.to_string()).is_ok() {
            let _ = fs::rename(&tmp, &f);
        }
    }

    /// The top of a board.
    pub fn top(&mut self, game: &str, board: &str, now: Instant) -> Result<Value, Refusal> {
        let k = key(game, board).ok_or((404, "no-board"))?;
        let b = self.board(&k, now);
        let top: Vec<Value> = b
            .entries
            .iter()
            .take(TOP)
            .map(|e| json!({ "name": e.name, "score": e.score, "n": e.n }))
            .collect();
        Ok(json!({ "board": board, "top": top, "count": b.entries.len() }))
    }

    /// A score posted from address `addr`.
    pub fn post(
        &mut self,
        game: &str,
        board: &str,
        body: &Value,
        addr: &str,
        now: Instant,
    ) -> Result<Value, Refusal> {
        let k = key(game, board).ok_or((404, "no-board"))?;
        // Limits: per address and for everyone, per minute.
        if now.duration_since(self.minute.0) >= Duration::from_secs(60) {
            self.minute = (now, 0);
            self.addrs
                .retain(|_, (t, _)| now.duration_since(*t) < Duration::from_secs(60));
        }
        let slot = self.addrs.entry(addr.to_string()).or_insert((now, 0));
        if now.duration_since(slot.0) >= Duration::from_secs(60) {
            *slot = (now, 0);
        }
        if slot.1 >= PER_ADDR || self.minute.1 >= PER_MINUTE {
            return Err((429, "rate"));
        }
        slot.1 += 1;
        self.minute.1 += 1;
        let name = body["name"]
            .as_str()
            .and_then(clean_name)
            .ok_or((400, "name"))?;
        let score = body["score"]
            .as_i64()
            .filter(|s| (0..=MAX_SCORE).contains(s))
            .ok_or((400, "score"))?;
        let n = body["n"].as_u64().unwrap_or(0);
        if n > MAX_N {
            return Err((400, "n"));
        }
        let token = body["token"]
            .as_str()
            .filter(|t| (8..=64).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric()))
            .ok_or((400, "token"))?;
        let who = fnv(token);
        let b = self.board(&k, now);
        let mut changed = true;
        match b.entries.iter_mut().find(|e| e.who == who) {
            Some(e) if e.score >= score => {
                changed = e.name != name;
                e.name = name;
            }
            Some(e) => {
                *e = Entry {
                    name,
                    score,
                    n,
                    who: who.clone(),
                    at: unix(),
                };
            }
            None => b.entries.push(Entry {
                name,
                score,
                n,
                who: who.clone(),
                at: unix(),
            }),
        }
        // Best first; equal scores: the earlier first.
        b.entries.sort_by(|a, c| {
            c.score
                .cmp(&a.score)
                .then(a.at.cmp(&c.at))
                .then(a.who.cmp(&c.who))
        });
        b.entries.truncate(MAX_ENTRIES);
        let rank = b.entries.iter().position(|e| e.who == who).map(|i| i + 1);
        let best = b.entries.iter().find(|e| e.who == who).map(|e| e.score);
        let count = b.entries.len();
        if changed {
            self.save(&k);
        }
        Ok(json!({ "ok": true, "rank": rank, "count": count, "best": best }))
    }

    /// Forgets boards nobody has touched for `KEEP_DAYS` days (in memory and on disk).
    pub fn prune(&mut self, now: Instant) {
        let limit = Duration::from_secs(KEEP_DAYS * 86_400);
        self.boards
            .retain(|_, b| now.duration_since(b.used) < limit);
        let Some(d) = &self.dir else { return };
        let Ok(entries) = fs::read_dir(d) else { return };
        for e in entries.flatten() {
            let old = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| SystemTime::now().duration_since(t).ok())
                .is_some_and(|age| age > limit);
            if old {
                let _ = fs::remove_file(e.path());
            }
        }
    }

    /// Numbers for the stats page.
    pub fn report(&self) -> Value {
        json!({ "boards": self.boards.len(), "entries": self.boards.values().map(|b| b.entries.len()).sum::<usize>() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(
        s: &mut Scores,
        board: &str,
        name: &str,
        score: i64,
        token: &str,
        addr: &str,
    ) -> Result<Value, Refusal> {
        s.post(
            "rider",
            board,
            &json!({ "name": name, "score": score, "n": 5, "token": token }),
            addr,
            Instant::now(),
        )
    }

    #[test]
    fn best_first_one_line_a_player() {
        let mut s = Scores::new(None);
        post(&mut s, "daily-20261206", "Anna", 1200, "tokenanna1", "a").unwrap();
        post(&mut s, "daily-20261206", "Bruno", 3400, "tokenbruno", "b").unwrap();
        let r = post(&mut s, "daily-20261206", "Anna", 2000, "tokenanna1", "a").unwrap();
        assert_eq!(r["rank"], 2);
        assert_eq!(r["count"], 2);
        // A worse score keeps the best.
        let r = post(&mut s, "daily-20261206", "Anna", 100, "tokenanna1", "a").unwrap();
        assert_eq!(r["best"], 2000);
        let top = s.top("rider", "daily-20261206", Instant::now()).unwrap();
        assert_eq!(top["top"][0]["name"], "Bruno");
        assert_eq!(top["top"][1]["score"], 2000);
        assert!(
            top.to_string().find("tokenanna1").is_none(),
            "tokens are never shown"
        );
    }

    #[test]
    fn limits() {
        let mut s = Scores::new(None);
        assert_eq!(
            post(&mut s, "Daily", "x", 1, "tokenaaaaa", "a")
                .unwrap_err()
                .1,
            "no-board"
        );
        assert_eq!(
            post(&mut s, "../etc", "x", 1, "tokenaaaaa", "a")
                .unwrap_err()
                .1,
            "no-board"
        );
        assert_eq!(
            post(&mut s, "d", "", 1, "tokenaaaaa", "b").unwrap_err().1,
            "name"
        );
        assert_eq!(
            post(&mut s, "d", "A", -1, "tokenaaaaa", "c").unwrap_err().1,
            "score"
        );
        assert_eq!(
            post(&mut s, "d", "A", MAX_SCORE + 1, "tokenaaaaa", "d")
                .unwrap_err()
                .1,
            "score"
        );
        assert_eq!(
            post(&mut s, "d", "A", 1, "short", "e").unwrap_err().1,
            "token"
        );
        assert_eq!(
            post(&mut s, "d", "A", 1, "bad token!", "f").unwrap_err().1,
            "token"
        );
        assert_eq!(
            clean_name("  Anna\u{0007}  Rossi della Valle Lunga e Larga ").unwrap(),
            "Anna Rossi della Val"
        );
        // Six posts a minute from one address.
        for i in 0..PER_ADDR {
            post(&mut s, "d", "A", i64::from(i), "tokenzzzzz", "same").unwrap();
        }
        assert_eq!(
            post(&mut s, "d", "A", 9, "tokenzzzzz", "same").unwrap_err(),
            (429, "rate")
        );
        assert!(
            post(&mut s, "d", "A", 9, "tokenyyyyy", "other").is_ok(),
            "another address is fine"
        );
        // A board keeps at most MAX_ENTRIES.
        let mut t = Scores::new(None);
        for i in 0..(MAX_ENTRIES + 20) {
            t.addrs.clear();
            t.minute.1 = 0;
            post(&mut t, "big", "P", i as i64, &format!("tok{i:08}"), "x").unwrap();
        }
        assert_eq!(
            t.top("rider", "big", Instant::now()).unwrap()["count"],
            MAX_ENTRIES
        );
        assert_eq!(
            t.top("rider", "big", Instant::now()).unwrap()["top"][0]["score"],
            (MAX_ENTRIES + 19) as i64
        );
    }

    #[test]
    fn boards_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("lil-scores-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        {
            let mut s = Scores::new(Some(&dir));
            post(&mut s, "daily-20261206", "Anna", 1500, "tokenanna1", "a").unwrap();
        }
        let mut s = Scores::new(Some(&dir));
        let top = s.top("rider", "daily-20261206", Instant::now()).unwrap();
        assert_eq!(top["top"][0]["name"], "Anna");
        assert_eq!(top["count"], 1);
        assert!(dir.join("scores/rider--daily-20261206.json").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
