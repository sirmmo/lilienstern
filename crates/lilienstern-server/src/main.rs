//! lilienstern-server: online rooms for Lilienstern's browser games (Marches, Italia).
//!
//! Browsers connect over a WebSocket and speak JSON. One opens a room (`create`) and gets a
//! code; friends join with it (`hello`), pick a family (`pick`), and the host begins (`begin`).
//! From then on every browser runs the game itself, with the same engine on the same files: the
//! server only puts the players' commands in one order, keeps them, sends them to everyone, and
//! ends the days (when everyone has, or by the pace's clock). See room.rs for the rules of a
//! room and the messages.
//!
//! Settings, from the environment:
//!
//! * `LIL_ADDR`: where to listen (default `0.0.0.0:8080`);
//! * `LIL_DATA`: where rooms are kept, so that games survive a restart (default `data`; empty:
//!   in memory only);
//! * `LIL_ORIGINS`: the pages allowed to connect, comma-separated (default the game's site and
//!   local addresses; `*` for any);
//! * `LIL_VERSION`: what the stats page calls this build (the deploy sets the image's tag).
//!
//! Plain HTTP on the same port: `/` is a page of stats (stats.html), `/stats.json` its numbers,
//! `/health` says ok, and `/scores/<game>/<board>` the games' small leaderboards (scores.rs,
//! docs/SCORES.md: GET the top, POST a score; the same pages as the WebSockets may call them).
//!
//! The same process serves the realtime rooms (crate lilienstern-realtime, docs/REALTIME.md) at
//! `/rt`: for games where things move continuously, each browser publishes its own player's
//! state many times a second and shares the rest through an ordered stream of events and
//! first-come-wins claims. Every other WebSocket path is a lockstep room, as described above.
//!
//! With `LIL_TABULA=on`, it is also the home of Tabula's party logs (tabula.rs, crate
//! lilienstern-tabula, docs/TABULA.md): persistent, sequenced, hash-chained logs under
//! `/tabula/`, announced live in each party's realtime room, and a page to read them at
//! `/tabula/log/` (viewer.rs). Off, nothing of it runs.

mod room;
mod scores;
mod stats;
mod store;
mod tabula;
mod viewer;

use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;

use lilienstern_realtime as realtime;
use room::{Out, Room, PACES};

const MAX_MESSAGE: usize = 64 * 1024;
/// Rooms kept in memory (more wait on disk until someone comes back to them).
const MAX_ROOMS: usize = 5_000;
const MAX_PEERS: usize = 24;
/// Rooms each connection may open.
const MAX_CREATES: u32 = 10;
/// Messages a second a connection may send (and in a burst).
const RATE: f64 = 40.0;
const BURST: f64 = 80.0;
/// A room with nobody in it leaves memory after this (it stays on disk).
const IDLE: Duration = Duration::from_secs(6 * 3600);
const LETTERS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

struct Conn {
    tx: UnboundedSender<Message>,
    room: Option<String>,
    token: String,
    created: u32,
}

struct Hub {
    rooms: HashMap<String, Room>,
    conns: HashMap<u64, Conn>,
    data: Option<PathBuf>,
    random: RandomState,
    counter: u64,
    monitor: stats::Monitor,
}

impl Hub {
    fn deliver(&self, out: Out) {
        for (id, msg) in out {
            if let Some(c) = self.conns.get(&id) {
                let text = msg.to_string();
                stats::MESSAGES_OUT.add(1);
                stats::BYTES_OUT.add(text.len() as u64);
                let _ = c.tx.send(Message::Text(text));
            }
        }
    }

    /// The rooms in memory, in totals.
    fn rooms_report(&self) -> Value {
        let (mut lobby, mut under_way, mut paused, mut over) = (0, 0, 0, 0);
        let (mut people, mut seats, mut commands) = (0, 0, 0);
        let mut by_game: std::collections::BTreeMap<&str, usize> = Default::default();
        for r in self.rooms.values() {
            match (r.started, r.over) {
                (_, true) => over += 1,
                (true, _) => under_way += 1,
                _ => lobby += 1,
            }
            paused += usize::from(r.paused.is_some());
            people += r.peers.len();
            seats += r.seats.len();
            commands += r.log.len();
            *by_game.entry(r.game.as_str()).or_default() += 1;
        }
        json!({
            "in_memory": self.rooms.len(), "lobby": lobby, "under_way": under_way,
            "paused": paused, "over": over, "people": people, "seats": seats,
            "commands": commands, "by_game": by_game,
            "connections": self.conns.len(),
            "max_rooms": MAX_ROOMS,
        })
    }

    fn games_under_way(&self) -> usize {
        self.rooms.values().filter(|r| r.started && !r.over).count()
    }

    fn save(&mut self, code: &str) {
        if let (Some(dir), Some(r)) = (&self.data, self.rooms.get_mut(code)) {
            if let Err(e) = store::save(dir, r) {
                eprintln!("room {code}: could not save: {e}");
            }
        }
    }

    /// The room, from memory or from disk.
    fn find(&mut self, code: &str, now: Instant) -> Option<&mut Room> {
        if !self.rooms.contains_key(code) {
            let r = store::load(self.data.as_ref()?, code, now)?;
            self.rooms.insert(code.to_string(), r);
        }
        self.rooms.get_mut(code)
    }

    fn new_code(&mut self) -> String {
        loop {
            let mut h = self.random.build_hasher();
            self.counter += 1;
            h.write_u64(self.counter);
            let mut x = h.finish();
            let code: String = (0..5)
                .map(|_| {
                    let c = LETTERS[(x % LETTERS.len() as u64) as usize] as char;
                    x /= LETTERS.len() as u64;
                    c
                })
                .collect();
            let on_disk = self
                .data
                .as_ref()
                .is_some_and(|d| d.join(format!("{code}.json")).exists());
            if !self.rooms.contains_key(&code) && !on_disk {
                return code;
            }
        }
    }

    /// Takes connection `id` out of its room, if it is in one.
    fn leave(&mut self, id: u64, now: Instant) {
        let Some(code) = self.conns.get_mut(&id).and_then(|c| c.room.take()) else {
            return;
        };
        let mut out = Out::new();
        if let Some(r) = self.rooms.get_mut(&code) {
            r.leave(id, now, &mut out);
        }
        self.save(&code);
        self.deliver(out);
    }

    fn handle(&mut self, id: u64, msg: &Value, now: Instant) -> Result<(), String> {
        let t = msg["t"].as_str().unwrap_or("");
        let mut out = Out::new();
        let code = match t {
            "create" => {
                let token = token(msg)?;
                let game = word(&msg["game"], 24).ok_or("which game?")?;
                let params = msg["params"].clone();
                if !params.is_object() || params.to_string().len() > 4096 {
                    return Err("bad parameters".into());
                }
                let families: Vec<Value> = msg["families"]
                    .as_array()
                    .ok_or("which families?")?
                    .iter()
                    .take(32)
                    .filter_map(|f| {
                        Some(json!({
                            "i": f["i"].as_u64()?,
                            "name": short(&f["name"], 40)?,
                            "color": short(&f["color"], 16).unwrap_or_default(),
                        }))
                    })
                    .collect();
                let seat = msg["seat"].as_u64().ok_or("which family?")?;
                if !families.iter().any(|f| f["i"] == seat) {
                    return Err("that family does not play".into());
                }
                let pace = msg["pace"].as_str().unwrap_or("wait");
                if !PACES.contains(&pace) {
                    return Err("no such pace".into());
                }
                let conn = self.conns.get_mut(&id).ok_or("no connection")?;
                if conn.created >= MAX_CREATES {
                    return Err("Too many rooms from here.".into());
                }
                if self.rooms.len() >= MAX_ROOMS {
                    return Err("The server is full: try again later.".into());
                }
                conn.created += 1;
                stats::ROOMS_OPENED.add(1);
                self.leave(id, now);
                let code = self.new_code();
                let mut r = Room::new(
                    code.clone(),
                    game,
                    token.clone(),
                    params,
                    msg["seed"].as_u64().unwrap_or(1),
                    short(&msg["version"], 32).unwrap_or_default(),
                    families,
                    seat,
                    pace.to_string(),
                    now,
                );
                r.join(id, &token, 0, now, &mut out);
                self.rooms.insert(code.clone(), r);
                let conn = self.conns.get_mut(&id).ok_or("no connection")?;
                conn.room = Some(code.clone());
                conn.token = token;
                eprintln!("room {code} opened ({} rooms)", self.rooms.len());
                code
            }
            "hello" => {
                let token = token(msg)?;
                let code: String = msg["code"]
                    .as_str()
                    .unwrap_or("")
                    .to_ascii_uppercase()
                    .chars()
                    .filter(char::is_ascii_alphanumeric)
                    .take(8)
                    .collect();
                let game = msg["game"].as_str().unwrap_or("");
                let have = msg["have"].as_u64().unwrap_or(0) as usize;
                let already = self.conns.get(&id).and_then(|c| c.room.clone());
                if already.as_deref() != Some(code.as_str()) {
                    self.leave(id, now);
                }
                let r = self
                    .find(&code, now)
                    .filter(|r| r.game == game)
                    .ok_or("No room with that code is open.")?;
                if r.peers.len() >= MAX_PEERS && !r.peers.iter().any(|(_, t)| *t == token) {
                    return Err("The room is full.".into());
                }
                r.join(id, &token, have, now, &mut out);
                let conn = self.conns.get_mut(&id).ok_or("no connection")?;
                conn.room = Some(code.clone());
                conn.token = token;
                code
            }
            _ => {
                let conn = self.conns.get(&id).ok_or("no connection")?;
                let code = conn.room.clone().ok_or("Join a room first.")?;
                let token = conn.token.clone();
                let r = self.rooms.get_mut(&code).ok_or("The room is gone.")?;
                if !r.peers.iter().any(|(p, _)| *p == id) {
                    return Err("You have left the room: join again.".into());
                }
                let faction = || msg["faction"].as_u64().ok_or("which family?");
                match t {
                    "pick" => r.pick(id, &token, faction()?, now, &mut out),
                    "pace" => r.set_pace(id, &token, msg["pace"].as_str().unwrap_or(""), &mut out),
                    "begin" => r.begin(id, &token, now, &mut out),
                    "req" => r.request(id, &token, &msg["cmd"], &mut out),
                    "ready" => r.end_day(&token, now, &mut out),
                    "fp" => {
                        let seq = msg["seq"].as_u64().ok_or("which command?")? as usize;
                        let fp = short(&msg["fp"], 32).ok_or("which fingerprint?")?;
                        r.report(seq, &fp, &mut out);
                    }
                    "over" => r.finish(),
                    "pause" => r.pause(id, &token, now, &mut out),
                    "release" => r.release(id, &token, faction()?, now, &mut out),
                    "resync" => r.resync(id, &token, &mut out),
                    _ => return Err(format!("unknown message {t:?}")),
                }
                code
            }
        };
        self.save(&code);
        self.deliver(out);
        Ok(())
    }

    /// Every quarter of a second: the clocks. Now and then: rooms nobody is in leave memory.
    fn tick(&mut self, now: Instant, sweep: bool) {
        let mut out = Out::new();
        let codes: Vec<String> = self
            .rooms
            .iter()
            .filter(|(_, r)| r.deadline.is_some_and(|d| now >= d))
            .map(|(c, _)| c.clone())
            .collect();
        for code in codes {
            if let Some(r) = self.rooms.get_mut(&code) {
                r.tick(now, &mut out);
            }
            self.save(&code);
        }
        self.deliver(out);
        if sweep {
            let idle: Vec<String> = self
                .rooms
                .iter()
                .filter(|(_, r)| r.peers.is_empty() && now.duration_since(r.last_active) > IDLE)
                .map(|(c, _)| c.clone())
                .collect();
            for code in idle {
                self.save(&code);
                self.rooms.remove(&code);
            }
            let started = self.games_under_way();
            eprintln!(
                "{} rooms in memory ({started} games under way), {} connections",
                self.rooms.len(),
                self.conns.len()
            );
        }
    }
}

fn token(msg: &Value) -> Result<String, String> {
    msg["token"]
        .as_str()
        .filter(|t| (8..=64).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric()))
        .map(str::to_string)
        .ok_or_else(|| "who are you?".to_string())
}

fn word(v: &Value, max: usize) -> Option<String> {
    v.as_str()
        .filter(|s| {
            !s.is_empty()
                && s.len() <= max
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        .map(str::to_string)
}

fn short(v: &Value, max: usize) -> Option<String> {
    v.as_str().map(|s| s.chars().take(max).collect())
}

/// Is a page at `origin` allowed? An entry is an origin (any port of it too), `*`, or a scheme
/// and a wildcard host, `https://*.itch.zone`: any subdomain of it (game platforms serve each
/// game from its own).
fn allowed(origin: &str, origins: &[String]) -> bool {
    origins.iter().any(|a| {
        if a == "*" || origin == a || origin.starts_with(&format!("{a}:")) {
            return true;
        }
        match a.split_once("://*.") {
            Some((scheme, domain)) => origin
                .strip_prefix(&format!("{scheme}://"))
                .map(|host| host.split(':').next().unwrap_or(host))
                .is_some_and(|host| host.ends_with(&format!(".{domain}"))),
            None => false,
        }
    })
}

const STATS_PAGE: &str = include_str!("stats.html");

/// A header's value in a request's head (the first, case-insensitive).
fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().skip(1).find_map(|l| {
        l.split_once(':')
            .filter(|(k, _)| k.trim().eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim())
    })
}

/// Answers a plain HTTP request: the stats page and its numbers, the leaderboards.
#[allow(clippy::too_many_arguments)]
async fn http(
    mut stream: TcpStream,
    len: usize,
    method: &str,
    path: &str,
    hub: &Mutex<Hub>,
    rt: &Mutex<realtime::Hub>,
    scores: &Mutex<scores::Scores>,
    origins: &[String],
    tab: Option<&tabula::Service>,
) {
    let mut head = vec![0u8; len];
    if stream.read_exact(&mut head).await.is_err() {
        return;
    }
    let head = String::from_utf8_lossy(&head).to_string();
    if let Some(rest) = path.strip_prefix("/scores/") {
        return scores_http(stream, &head, method, rest, scores, origins).await;
    }
    if viewer::is_viewer(path) {
        return viewer::http(stream, &head, method, path, tab).await;
    }
    if path == "/tabula" || path.starts_with("/tabula/") {
        return tabula::http(stream, &head, method, path, tab, rt, origins).await;
    }
    let (status, kind, body) = match (method, path) {
        ("GET" | "HEAD", "/" | "/stats") => {
            stats::PAGE_VIEWS.add(1);
            ("200 OK", "text/html; charset=utf-8", STATS_PAGE.to_string())
        }
        ("GET" | "HEAD", "/stats.json") => {
            let h = hub.lock().unwrap();
            let mut r = stats::report(&h.monitor, h.rooms_report(), h.data.as_deref());
            drop(h);
            r["realtime"] = rt.lock().unwrap().report();
            r["scores"] = scores.lock().unwrap().report();
            r["tabula"] = tab.map_or_else(|| json!({ "enabled": false }), tabula::Service::report);
            ("200 OK", "application/json", r.to_string())
        }
        // Plain "ok" (and, when Tabula is served, a line for it); with ?json or an Accept of
        // JSON, the same as fields.
        ("GET" | "HEAD", "/health") => {
            let wants_json = tabula::query_of(&head).contains("json")
                || header(&head, "accept").is_some_and(|a| a.contains("application/json"));
            if wants_json {
                let t = tab.map_or_else(|| json!({ "enabled": false }), tabula::Service::report);
                (
                    "200 OK",
                    "application/json",
                    json!({ "ok": true, "tabula": t }).to_string(),
                )
            } else if tab.is_some() {
                ("200 OK", "text/plain", "ok\ntabula: on\n".to_string())
            } else {
                ("200 OK", "text/plain", "ok\n".to_string())
            }
        }
        ("GET" | "HEAD", _) => ("404 Not Found", "text/plain", "not here\n".to_string()),
        _ => ("405 Method Not Allowed", "text/plain", "no\n".to_string()),
    };
    let mut reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\
         Content-Security-Policy: default-src 'self'; script-src 'unsafe-inline'; \
         style-src 'unsafe-inline'\r\nConnection: close\r\n\r\n",
        body.len()
    );
    if method != "HEAD" {
        reply.push_str(&body);
    }
    let _ = stream.write_all(reply.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// `/scores/<game>/<board>`: GET its top, POST a score (JSON, at most scores::MAX_BODY bytes),
/// OPTIONS for a browser's preflight. Pages from the allowed origins get CORS headers.
async fn scores_http(
    mut stream: TcpStream,
    head: &str,
    method: &str,
    rest: &str,
    scores: &Mutex<scores::Scores>,
    origins: &[String],
) {
    let origin = header(head, "origin").filter(|o| allowed(o, origins));
    let cors = origin.map_or(String::new(), |o| {
        format!("Access-Control-Allow-Origin: {o}\r\nVary: Origin\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\nAccess-Control-Max-Age: 600\r\n")
    });
    let parts: Vec<&str> = rest.split('/').collect();
    let (game, board) = if parts.len() == 2 {
        (parts[0], parts[1])
    } else {
        ("", "")
    };
    let now = Instant::now();
    let refuse = |(code, word): scores::Refusal| (code, json!({ "error": word }));
    let (code, body) = match method {
        "OPTIONS" => (204, Value::Null),
        "GET" | "HEAD" => scores
            .lock()
            .unwrap()
            .top(game, board, now)
            .map_or_else(refuse, |v| (200, v)),
        "POST" => {
            let len = header(head, "content-length")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0);
            if len == 0 || len > scores::MAX_BODY {
                (413, json!({ "error": "size" }))
            } else {
                let mut body = vec![0u8; len];
                let read =
                    tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut body))
                        .await;
                match (read, serde_json::from_slice::<Value>(&body)) {
                    (Ok(Ok(_)), Ok(v)) => {
                        // Behind the proxy, the address is the one it forwards.
                        let peer = stream
                            .peer_addr()
                            .map(|a| a.ip().to_string())
                            .unwrap_or_default();
                        let addr = header(head, "x-forwarded-for")
                            .and_then(|v| v.rsplit(',').next())
                            .map_or(peer, |v| v.trim().to_string());
                        scores
                            .lock()
                            .unwrap()
                            .post(game, board, &v, &addr, now)
                            .map_or_else(refuse, |v| (200, v))
                    }
                    _ => (400, json!({ "error": "json" })),
                }
            }
        }
        _ => (405, json!({ "error": "method" })),
    };
    let status = match code {
        200 => "200 OK",
        204 => "204 No Content",
        400 => "400 Bad Request",
        404 => "404 Not Found",
        413 => "413 Payload Too Large",
        429 => "429 Too Many Requests",
        _ => "405 Method Not Allowed",
    };
    let text = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let mut reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n{cors}Connection: close\r\n\r\n",
        if method == "HEAD" { 0 } else { text.len() }
    );
    if method != "HEAD" {
        reply.push_str(&text);
    }
    let _ = stream.write_all(reply.as_bytes()).await;
    let _ = stream.shutdown().await;
}

// The handshake's refusal is tungstenite's own type, large as it is.
#[allow(clippy::result_large_err)]
async fn connection(
    stream: TcpStream,
    hub: Arc<Mutex<Hub>>,
    rt: Arc<Mutex<realtime::Hub>>,
    id: u64,
    origins: Arc<Vec<String>>,
    scores: Arc<Mutex<scores::Scores>>,
    tab: Option<Arc<tabula::Service>>,
) {
    let head = tokio::time::timeout(Duration::from_secs(10), peek_head(&stream)).await;
    let Ok(Some((len, method, path, ws, query, origin))) = head else {
        return;
    };
    if !ws {
        return http(
            stream,
            len,
            &method,
            &path,
            &hub,
            &rt,
            &scores,
            &origins,
            tab.as_deref(),
        )
        .await;
    }
    // `/rt` is a realtime room (lilienstern-realtime), anything else a lockstep room.
    let is_realtime = path == "/rt";
    // A page from an origin not listed may join a Tabula party's room, and that room only, with
    // the ticket `GET /tabula/parties/{pid}/room` gave its seated user (LIL_TABULA_ANY_ORIGIN).
    let foreign = origin.as_deref().is_some_and(|o| !allowed(o, &origins));
    let only = match (&tab, foreign && is_realtime) {
        (Some(t), true) if t.settings.any_origin => {
            tabula::param(&query, "ticket").and_then(|k| t.room_of_ticket(k, realtime::now_ms()))
        }
        _ => None,
    };
    let check = |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
        match req.headers().get("origin").and_then(|o| o.to_str().ok()) {
            Some(o) if !allowed(o, &origins) && only.is_none() => {
                stats::REFUSED.add(1);
                let mut e = ErrorResponse::new(Some("this page may not connect".into()));
                *e.status_mut() = StatusCode::FORBIDDEN;
                Err(e)
            }
            _ => Ok(resp),
        }
    };
    let config = if is_realtime {
        realtime::config()
    } else {
        WebSocketConfig {
            max_message_size: Some(MAX_MESSAGE),
            max_frame_size: Some(MAX_MESSAGE),
            ..Default::default()
        }
    };
    let Ok(ws) = tokio_tungstenite::accept_hdr_async_with_config(stream, check, Some(config)).await
    else {
        return;
    };
    if is_realtime {
        return realtime::serve_only(ws, rt, id, only).await;
    }
    stats::CONNECTIONS.add(1);
    let (mut sink, mut source) = ws.split();
    let (tx, mut rx) = unbounded_channel::<Message>();
    hub.lock().unwrap().conns.insert(
        id,
        Conn {
            tx,
            room: None,
            token: String::new(),
            created: 0,
        },
    );
    // Writes what the rooms send, and pings now and then so that proxies keep the line open.
    let writer = tokio::spawn(async move {
        let mut ping = tokio::time::interval(Duration::from_secs(25));
        loop {
            tokio::select! {
                m = rx.recv() => match m {
                    Some(m) => if sink.send(m).await.is_err() { break },
                    None => break,
                },
                _ = ping.tick() => if sink.send(Message::Ping(Vec::new())).await.is_err() { break },
            }
        }
        let _ = sink.close().await;
    });
    let (mut allowance, mut last) = (BURST, Instant::now());
    while let Some(Ok(m)) = source.next().await {
        let text = match m {
            Message::Text(t) => t,
            Message::Close(_) => break,
            _ => continue,
        };
        let now = Instant::now();
        allowance = (allowance + now.duration_since(last).as_secs_f64() * RATE).min(BURST);
        last = now;
        if allowance < 1.0 {
            stats::FLOODS.add(1);
            break; // flooding: goodbye
        }
        stats::MESSAGES_IN.add(1);
        stats::BYTES_IN.add(text.len() as u64);
        allowance -= 1.0;
        let mut h = hub.lock().unwrap();
        let result = match serde_json::from_str::<Value>(&text) {
            Ok(msg) => h.handle(id, &msg, now),
            Err(_) => Err("not JSON".into()),
        };
        if let Err(e) = result {
            stats::ERRORS.add(1);
            h.deliver(vec![(id, json!({ "t": "err", "msg": e }))]);
        }
    }
    let mut h = hub.lock().unwrap();
    h.leave(id, Instant::now());
    h.conns.remove(&id);
    drop(h);
    writer.abort();
}

#[tokio::main]
async fn main() {
    let addr = std::env::var("LIL_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".into());
    let data = std::env::var("LIL_DATA").unwrap_or_else(|_| "data".into());
    let data = (!data.is_empty()).then(|| PathBuf::from(data));
    if let Some(d) = &data {
        std::fs::create_dir_all(d).expect("cannot create the data directory");
        store::prune(d);
    }
    let origins: Arc<Vec<String>> = Arc::new(
        std::env::var("LIL_ORIGINS")
            .unwrap_or_else(|_| "https://ingmmo.com,http://localhost,http://127.0.0.1".into())
            .split(',')
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
            .collect(),
    );
    let hub = Arc::new(Mutex::new(Hub {
        rooms: HashMap::new(),
        conns: HashMap::new(),
        data: data.clone(),
        random: RandomState::new(),
        counter: 0,
        monitor: stats::Monitor::new(),
    }));
    let rt = Arc::new(Mutex::new(realtime::Hub::new()));
    let scores = Arc::new(Mutex::new(scores::Scores::new(data.as_deref())));
    let board = scores.clone();
    let tab: Option<Arc<tabula::Service>> = {
        let settings = tabula::Settings::from_env();
        settings.on.then(|| {
            let r = &settings.rules;
            eprintln!(
                "tabula: on; party logs in {}; tokens from {} (audiences: {})",
                data.as_ref().map_or("memory only".into(), |d| d.join("tabula").display().to_string()),
                r.issuer,
                if r.audiences.is_empty() { "not checked".into() } else { r.audiences.join(", ") }
            );
            if settings.world_rooms {
                eprintln!("tabula: rooms for shared OpenFantasyMap worlds, for signed-in users (LIL_WORLD_ROOMS)");
            }
            if settings.any_origin {
                eprintln!("tabula: pages from any origin may call /tabula/ with a token and join party rooms with a ticket (LIL_TABULA_ANY_ORIGIN)");
            }
            if r.unsigned {
                eprintln!("tabula: WARNING: LIL_TABULA_DEV_UNSIGNED=1 takes unsigned tokens at their word. Test stacks only, never in production.");
            }
            Arc::new(tabula::Service::new(settings, data.clone()))
        })
    };
    let tab_sweep = tab.clone();
    tokio::spawn(realtime::tick_forever(rt.clone()));
    let listener = TcpListener::bind(&addr).await.expect("cannot listen");
    eprintln!(
        "lilienstern-server on {addr}; rooms in {}; pages from {}",
        data.as_ref()
            .map_or("memory only".into(), |d| d.display().to_string()),
        origins.join(", ")
    );
    let disk = data.clone();
    let clock = hub.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(Duration::from_millis(250));
        let mut n: u64 = 0;
        loop {
            every.tick().await;
            n += 1;
            let sweep = n % 2400 == 0; // every 10 minutes
            clock.lock().unwrap().tick(Instant::now(), sweep);
            if sweep {
                if let Some(t) = &tab_sweep {
                    t.tabula.lock().unwrap().sweep(realtime::now_ms());
                }
            }
            if n % 14_400 == 0 {
                if let Some(d) = &data {
                    store::prune(d);
                }
                board.lock().unwrap().prune(Instant::now());
            }
        }
    });
    // Every ten seconds a sample of the process; every minute the rooms on disk are counted.
    let watch = hub.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(Duration::from_secs(stats::EVERY));
        let mut n: u64 = 0;
        loop {
            every.tick().await;
            if n % 6 == 0 {
                if let Some(d) = disk.clone() {
                    if let Ok(found) = tokio::task::spawn_blocking(move || stats::scan(&d)).await {
                        watch.lock().unwrap().monitor.disk = found;
                    }
                }
            }
            n += 1;
            let mut h = watch.lock().unwrap();
            let (conns, rooms, games) = (h.conns.len(), h.rooms.len(), h.games_under_way());
            h.monitor.sample(conns, rooms, games);
        }
    });
    let next = AtomicU64::new(1);
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("cannot watch for signals");
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                if let Ok((stream, _)) = accepted {
                    let _ = stream.set_nodelay(true);
                    let id = next.fetch_add(1, Ordering::Relaxed);
                    tokio::spawn(connection(stream, hub.clone(), rt.clone(), id, origins.clone(), scores.clone(), tab.clone()));
                }
            }
            _ = term.recv() => break,
            _ = tokio::signal::ctrl_c() => break,
        }
    }
    // Everything is saved as it happens; nothing more to do.
    eprintln!("lilienstern-server: stopping");
}

/// The request's head: its length, method, path, whether it is a WebSocket upgrade, its query
/// string and its Origin.
async fn peek_head(
    stream: &TcpStream,
) -> Option<(usize, String, String, bool, String, Option<String>)> {
    let mut buf = vec![0u8; 8192];
    for _ in 0..250 {
        let n = stream.peek(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        if let Some(end) = buf[..n].windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..end]);
            let mut lines = head.lines();
            let mut first = lines.next()?.split(' ');
            let method = first.next()?.to_string();
            let target = first.next()?;
            let (path, query) = target.split_once('?').unwrap_or((target, ""));
            let ws = lines.clone().any(|l| {
                l.split_once(':').is_some_and(|(k, v)| {
                    k.trim().eq_ignore_ascii_case("upgrade")
                        && v.to_ascii_lowercase().contains("websocket")
                })
            });
            let origin = header(&head, "origin").map(str::to_string);
            return Some((
                end + 4,
                method,
                path.to_string(),
                ws,
                query.to_string(),
                origin,
            ));
        }
        if n == buf.len() {
            return None; // a head this long is not for us
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    None
}

#[cfg(test)]
mod origin_tests;

#[cfg(test)]
mod tests {
    use super::allowed;

    #[test]
    fn origins_exact_with_ports_and_wildcard_subdomains() {
        let list: Vec<String> = [
            "https://ingmmo.com",
            "http://localhost",
            "https://*.itch.zone",
            "https://*.builds.wavedashcdn.com",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        for ok in [
            "https://ingmmo.com",
            "http://localhost:8080",
            "https://html-classic.itch.zone",
            "https://abc.def.itch.zone",
            "https://g1234.builds.wavedashcdn.com",
        ] {
            assert!(allowed(ok, &list), "{ok}");
        }
        for no in [
            "https://ingmmo.com.evil.example",
            "http://html-classic.itch.zone",
            "https://itch.zone",
            "https://evilitch.zone",
            "https://itch.zone.evil.example",
            "https://builds.wavedashcdn.com.evil.example",
            "null",
        ] {
            assert!(!allowed(no, &list), "{no}");
        }
    }
}
