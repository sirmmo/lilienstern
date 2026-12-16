//! Every realtime room and connection: reads the browsers' messages, applies the limits, sends
//! what the rooms say, ends old rooms, and counts for the stats page (totals only, no codes).

use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasher, Hasher};

use serde_json::{json, Value};
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::mpsc::Sender;

use crate::room::{no, word, Out, Refusal, Room, Who, MAX_META};

/// A message, at most.
pub const MAX_MESSAGE: usize = 16 * 1024;
/// Rooms in memory.
pub const MAX_ROOMS: usize = 2_000;
/// Rooms each connection may open.
pub const MAX_CREATES: u32 = 10;
/// Everything a connection sends: a second, in a burst (more: it is closed).
pub const RATE: f64 = 80.0;
pub const BURST: f64 = 160.0;
/// States a second (more are dropped quietly).
pub const STATE_RATE: f64 = 30.0;
/// Events, claims and the host's commands: a second, in a burst (more: `rate`).
pub const EVENT_RATE: f64 = 20.0;
pub const EVENT_BURST: f64 = 40.0;
/// Messages waiting for a connection: more and its states are dropped, or it is closed.
pub const QUEUE: usize = 1024;
/// The codes' letters: the lockstep rooms' (no I, O, 0, 1).
pub const LETTERS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// Where a connection's messages go (its writer task reads them).
pub type Tx = Sender<String>;

/// A token bucket: `rate` a second, `burst` at most; time in ms.
#[derive(Clone, Debug)]
pub struct Bucket {
    tokens: f64,
    last: u64,
    rate: f64,
    burst: f64,
}

impl Bucket {
    pub fn new(rate: f64, burst: f64, now: u64) -> Bucket {
        Bucket {
            tokens: burst,
            last: now,
            rate,
            burst,
        }
    }

    /// Takes one, if there is one.
    pub fn take(&mut self, now: u64) -> bool {
        let secs = now.saturating_sub(self.last) as f64 / 1000.0;
        self.tokens = (self.tokens + secs * self.rate).min(self.burst);
        self.last = self.last.max(now);
        if self.tokens < 1.0 {
            return false;
        }
        self.tokens -= 1.0;
        true
    }
}

struct Conn {
    /// None once it fell too far behind (its writer then closes it).
    tx: Option<Tx>,
    room: Option<String>,
    /// The one room this connection may join, when it came from a page that is not among the
    /// server's origins and was let in by a ticket for that room (lilienstern-server: Tabula's
    /// party rooms); None: any room.
    only: Option<String>,
    peer: u32,
    created: u32,
    all: Bucket,
    states: Bucket,
    events: Bucket,
}

/// Counters since the server started.
#[derive(Default, Clone, Debug)]
pub struct Counters {
    pub connections: u64,
    pub rooms_opened: u64,
    pub messages_in: u64,
    pub messages_out: u64,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub states_in: u64,
    pub states_out: u64,
    /// States not relayed to a peer because they fell outside its circle.
    pub filtered: u64,
    /// States dropped: over the rate, or for a connection behind.
    pub dropped: u64,
    pub events: u64,
    pub claims: u64,
    /// Requests turned down (an `err`).
    pub refused: u64,
    /// Connections closed for sending too much, or for falling behind.
    pub floods: u64,
    pub lagging: u64,
}

#[derive(Default)]
pub struct Hub {
    rooms: HashMap<String, Room>,
    conns: HashMap<u64, Conn>,
    random: RandomState,
    counter: u64,
    pub counts: Counters,
}

impl Hub {
    pub fn new() -> Hub {
        Hub::default()
    }

    pub fn room(&self, code: &str) -> Option<&Room> {
        self.rooms.get(code)
    }

    pub fn rooms(&self) -> usize {
        self.rooms.len()
    }

    /// A new connection, whose messages go to `tx`.
    pub fn connect(&mut self, conn: u64, tx: Tx, now: u64) {
        self.connect_only(conn, tx, now, None);
    }

    /// A new connection that may join room `only` and no other (None: any room).
    pub fn connect_only(&mut self, conn: u64, tx: Tx, now: u64, only: Option<String>) {
        self.counts.connections += 1;
        self.conns.insert(
            conn,
            Conn {
                tx: Some(tx),
                room: None,
                only,
                peer: 0,
                created: 0,
                all: Bucket::new(RATE, BURST, now),
                states: Bucket::new(STATE_RATE, STATE_RATE, now),
                events: Bucket::new(EVENT_RATE, EVENT_BURST, now),
            },
        );
    }

    /// The connection closed: its peer is dropped (it may come back for a while).
    pub fn disconnect(&mut self, conn: u64, now: u64) {
        let Some(c) = self.conns.remove(&conn) else {
            return;
        };
        let mut out = Out::default();
        if let Some(r) = c.room.and_then(|code| self.rooms.get_mut(&code)) {
            r.drop_conn(c.peer, conn, now, &mut out);
        }
        self.deliver(out);
    }

    /// A message from connection `conn`. False: close it (it sends too much).
    pub fn handle(&mut self, conn: u64, text: &str, now: u64) -> bool {
        let Some(c) = self.conns.get_mut(&conn) else {
            return false;
        };
        if !c.all.take(now) {
            self.counts.floods += 1;
            return false;
        }
        self.counts.messages_in += 1;
        self.counts.bytes_in += text.len() as u64;
        let msg = match serde_json::from_str::<Value>(text) {
            Ok(v) if v.is_object() => v,
            _ => {
                self.refuse(conn, &Value::Null, no("bad", "Not a JSON object."));
                return true;
            }
        };
        let mut out = Out::default();
        let result = self.dispatch(conn, &msg, now, &mut out);
        self.deliver(out);
        if let Err(r) = result {
            self.refuse(conn, &msg, r);
        }
        true
    }

    fn refuse(&mut self, conn: u64, msg: &Value, r: Refusal) {
        self.counts.refused += 1;
        let mut e = json!({ "t": "err", "code": r.code, "msg": r.msg });
        if let Some(t) = msg["t"].as_str() {
            e["re"] = json!(t);
        }
        if let Some(res) = msg["res"].as_str() {
            e["res"] = json!(res);
        }
        let mut out = Out::default();
        out.json(conn, &e);
        self.deliver(out);
    }

    fn dispatch(&mut self, conn: u64, msg: &Value, now: u64, out: &mut Out) -> Result<(), Refusal> {
        let t = msg["t"].as_str().unwrap_or("");
        match t {
            "ping" => {
                out.json(conn, &json!({ "t": "pong", "c": msg["c"], "s": now }));
                return Ok(());
            }
            "hello" => return self.hello(conn, msg, now, out),
            _ => {}
        }
        let c = self
            .conns
            .get_mut(&conn)
            .ok_or_else(|| no("bad", "no connection"))?;
        let Some(code) = c.room.clone() else {
            return match t {
                "state" | "sub" | "leave" => Ok(()),
                _ => Err(no("no-room", "Join a room first.")),
            };
        };
        let peer = c.peer;
        match t {
            "state" => {
                if !c.states.take(now) {
                    self.counts.dropped += 1;
                    return Ok(());
                }
                self.counts.states_in += 1;
            }
            "ev" | "claim" | "release" | "meta" | "peer" | "kick" if !c.events.take(now) => {
                return Err(no("rate", "Too many events: slow down."));
            }
            _ => {}
        }
        let room = self
            .rooms
            .get_mut(&code)
            .ok_or_else(|| no("no-room", "The room has ended."))?;
        match t {
            "state" => room.state(peer, msg["s"].clone(), now, out),
            "sub" => {
                let sub = match (msg["x"].as_f64(), msg["y"].as_f64(), msg["r"].as_f64()) {
                    (Some(x), Some(y), Some(r)) if r >= 0.0 => Some((x, y, r)),
                    (None, None, None) => None,
                    _ => return Err(no("bad", "sub takes x, y and r (r at least 0), or none.")),
                };
                room.subscribe(peer, sub);
                Ok(())
            }
            "ev" => {
                let kind = msg["type"].as_str().unwrap_or("");
                room.event(peer, kind, msg["data"].clone(), now, out)
            }
            "claim" => {
                let res = msg["res"].as_str().unwrap_or("");
                room.claim(peer, res, msg["data"].clone(), now, out)
            }
            "release" => room.release(peer, msg["res"].as_str().unwrap_or(""), now, out),
            "meta" => room.set_meta(peer, msg["meta"].clone(), now, out),
            "peer" => {
                room.rename(peer, short(&msg["name"], 24), short(&msg["color"], 16), out);
                Ok(())
            }
            "kick" => {
                let target = msg["id"].as_u64().ok_or_else(|| no("bad", "kick whom?"))?;
                let target = u32::try_from(target).map_err(|_| no("no-peer", "No such peer."))?;
                if let Some(k) = room.kick(peer, target, now, out)? {
                    if let Some(kc) = self.conns.get_mut(&k) {
                        kc.room = None;
                    }
                    let msg = "The host sent you away from this room.";
                    out.json(k, &json!({ "t": "err", "code": "kicked", "msg": msg }));
                }
                Ok(())
            }
            "leave" => {
                room.leave(peer, "left", now, out);
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.room = None;
                }
                Ok(())
            }
            _ => Err(no("bad", format!("Unknown message {t:?}."))),
        }
    }

    fn hello(&mut self, conn: u64, msg: &Value, now: u64, out: &mut Out) -> Result<(), Refusal> {
        if msg.get("v").is_some_and(|v| v != 1) {
            return Err(no("version", "This server speaks version 1."));
        }
        let game = msg["game"]
            .as_str()
            .filter(|g| word(g, 24))
            .ok_or_else(|| no("bad", "Which game? (letters, digits and -, at most 24)"))?
            .to_string();
        let token = msg["token"]
            .as_str()
            .filter(|t| (8..=64).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric()))
            .ok_or_else(|| {
                no(
                    "bad",
                    "Who are you? (a token of 8 to 64 letters and digits)",
                )
            })?
            .to_string();
        let name = short(&msg["name"], 24).unwrap_or_default();
        let color = short(&msg["color"], 16).unwrap_or_default();
        let code: String = msg["room"]
            .as_str()
            .unwrap_or("")
            .to_ascii_uppercase()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(8)
            .collect();
        let have = msg["have"].as_u64().unwrap_or(0);
        let c = self
            .conns
            .get(&conn)
            .ok_or_else(|| no("bad", "no connection"))?;
        // A connection let in for one room opens none and joins no other.
        if c.only.as_ref().is_some_and(|o| *o != code) {
            return Err(no(
                "forbidden",
                "This connection may join only the room its ticket names.",
            ));
        }
        // Saying hello to another room leaves this one (once in the other).
        let previous = c.room.clone().filter(|r| *r != code).map(|r| (r, c.peer));
        let created = code.is_empty();
        let code = if created {
            let meta = match &msg["meta"] {
                Value::Null => json!({}),
                m if m.is_object() => m.clone(),
                _ => return Err(no("bad", "meta is an object.")),
            };
            if meta.to_string().len() > MAX_META {
                return Err(no("size", format!("meta is at most {MAX_META} bytes.")));
            }
            let c = self
                .conns
                .get_mut(&conn)
                .ok_or_else(|| no("bad", "no connection"))?;
            if c.created >= MAX_CREATES {
                return Err(no("limit", "Too many rooms from here."));
            }
            if self.rooms.len() >= MAX_ROOMS {
                return Err(no("server-full", "The server is full: try again later."));
            }
            c.created += 1;
            self.counts.rooms_opened += 1;
            let code = self.new_code();
            let r = Room::new(
                code.clone(),
                game.clone(),
                meta,
                msg["cap"].as_u64(),
                msg["keep"].as_u64(),
                now,
            );
            self.rooms.insert(code.clone(), r);
            code
        } else {
            code
        };
        let room = self
            .rooms
            .get_mut(&code)
            .filter(|r| r.game == game)
            .ok_or_else(|| no("no-room", "No room with that code is open."))?;
        let who = Who {
            token: &token,
            name: &name,
            color: &color,
        };
        let joined = match room.join(conn, &who, have, now, out) {
            Ok(j) => j,
            Err(e) => {
                if created {
                    self.rooms.remove(&code);
                }
                return Err(e);
            }
        };
        if let Some((before, peer)) = previous {
            if let Some(r) = self.rooms.get_mut(&before) {
                r.leave(peer, "left", now, out);
            }
        }
        if let Some(c) = self.conns.get_mut(&conn) {
            c.room = Some(code);
            c.peer = joined.id;
        }
        if let Some(old) = joined.replaced {
            if let Some(oc) = self.conns.get_mut(&old) {
                oc.room = None;
            }
            let msg = "You came in again from elsewhere.";
            out.json(old, &json!({ "t": "err", "code": "replaced", "msg": msg }));
        }
        Ok(())
    }

    /// Opens a room the server holds for one of its services (no peer becomes its host), in
    /// which events of `server_types` come only from the server. Returns its code.
    pub fn open_server_room(
        &mut self,
        game: &str,
        meta: Value,
        cap: u64,
        server_types: &[&str],
        now: u64,
    ) -> Result<String, Refusal> {
        if !word(game, 24) {
            return Err(no("bad", "Which game?"));
        }
        if self.rooms.len() >= MAX_ROOMS {
            return Err(no("server-full", "The server is full: try again later."));
        }
        self.counts.rooms_opened += 1;
        let code = self.new_code();
        let mut r = Room::new(code.clone(), game.to_string(), meta, Some(cap), None, now);
        r.server_held = true;
        r.server_types = server_types.iter().map(|t| t.to_string()).collect();
        self.rooms.insert(code.clone(), r);
        Ok(code)
    }

    /// The server writes an event into room `code` (false: no such room any more).
    pub fn server_event(&mut self, code: &str, kind: &str, data: Value, now: u64) -> bool {
        let mut out = Out::default();
        let Some(r) = self.rooms.get_mut(code) else {
            return false;
        };
        r.server_event(kind, data, now, &mut out);
        self.deliver(out);
        true
    }

    /// The server changes the meta of a room it holds (false: no such room).
    pub fn server_meta(&mut self, code: &str, meta: Value, now: u64) -> bool {
        let mut out = Out::default();
        match self.rooms.get_mut(code) {
            Some(r) if r.server_held => {
                r.server_meta(meta, now, &mut out);
                self.deliver(out);
                true
            }
            _ => false,
        }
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
            if !self.rooms.contains_key(&code) {
                return code;
            }
        }
    }

    /// Sends what the rooms said. A connection too far behind loses its states; if it cannot take
    /// an event either, it is closed (it comes back and catches up with `have`).
    fn deliver(&mut self, out: Out) {
        self.counts.filtered += out.filtered;
        self.counts.events += out.events;
        self.counts.claims += out.claims;
        for m in out.msgs {
            let Some(c) = self.conns.get_mut(&m.conn) else {
                continue;
            };
            let Some(tx) = &c.tx else {
                continue;
            };
            let len = m.text.len() as u64;
            match tx.try_send(m.text) {
                Ok(()) => {
                    self.counts.messages_out += 1;
                    self.counts.bytes_out += len;
                    self.counts.states_out += u64::from(m.state);
                }
                Err(TrySendError::Full(_)) if m.state => self.counts.dropped += 1,
                Err(TrySendError::Full(_)) => {
                    self.counts.lagging += 1;
                    c.tx = None;
                }
                Err(TrySendError::Closed(_)) => {}
            }
        }
    }

    /// Now and then (every second): dropped peers whose grace is over leave; empty rooms and old
    /// ones end.
    pub fn tick(&mut self, now: u64) {
        let mut out = Out::default();
        let mut ended = Vec::new();
        for (code, r) in self.rooms.iter_mut() {
            r.tick(now, &mut out);
            if r.ended(now) {
                ended.push(code.clone());
            }
        }
        for code in ended {
            self.rooms.remove(&code);
            for (&id, c) in self.conns.iter_mut() {
                if c.room.as_deref() == Some(code.as_str()) {
                    c.room = None;
                    let msg = "This room has ended.";
                    out.json(id, &json!({ "t": "err", "code": "ended", "msg": msg }));
                }
            }
        }
        self.deliver(out);
    }

    /// The numbers for /stats.json: totals only.
    pub fn report(&self) -> Value {
        let mut by_game: BTreeMap<&str, usize> = BTreeMap::new();
        let (mut peers, mut present, mut events, mut bytes, mut claims) = (0, 0, 0, 0, 0);
        for r in self.rooms.values() {
            *by_game.entry(r.game.as_str()).or_default() += 1;
            peers += r.connected();
            present += r.peers.len();
            let (n, b) = r.kept();
            events += n;
            bytes += b;
            claims += r.claims.len();
        }
        let c = &self.counts;
        json!({
            "rooms": self.rooms.len(), "max_rooms": MAX_ROOMS, "peers": peers, "present": present,
            "connections": self.conns.len(), "by_game": by_game,
            "events_kept": events, "events_bytes": bytes, "claims_held": claims,
            "traffic": {
                "connections": c.connections, "rooms_opened": c.rooms_opened,
                "messages_in": c.messages_in, "messages_out": c.messages_out,
                "bytes_in": c.bytes_in, "bytes_out": c.bytes_out,
                "states_in": c.states_in, "states_out": c.states_out, "filtered": c.filtered,
                "dropped": c.dropped, "events": c.events, "claims": c.claims,
                "refused": c.refused, "floods": c.floods, "lagging": c.lagging,
            },
        })
    }
}

fn short(v: &Value, max: usize) -> Option<String> {
    v.as_str().map(|s| s.chars().take(max).collect())
}
