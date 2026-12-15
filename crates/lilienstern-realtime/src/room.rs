//! A realtime room: its peers, the last state of each, the ordered events it keeps and the
//! claims on its resources. Nothing here touches a network or a clock: each function takes the
//! time (`now`, milliseconds since 1970) and writes the messages to send into an [`Out`].

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use serde_json::{json, Value};

/// A dropped peer is `on: false` this long, then it has left (ms).
pub const GRACE: u64 = 30_000;
/// A room with nobody connected ends after this (ms).
pub const EMPTY_TTL: u64 = 15 * 60_000;
/// Any room ends after this (ms).
pub const MAX_LIFE: u64 = 24 * 3_600_000;
/// A state, serialized.
pub const MAX_STATE: usize = 512;
/// An event's or a claim's `data`, serialized.
pub const MAX_DATA: usize = 2048;
/// The room's `meta`, serialized.
pub const MAX_META: usize = 4096;
/// A resource's name, in characters.
pub const MAX_RES: usize = 64;
/// Claims held at once in a room.
pub const MAX_CLAIMS: usize = 10_000;
/// Events kept: by default, at most, and in bytes.
pub const KEEP: usize = 2_000;
pub const MAX_KEEP: usize = 20_000;
pub const KEEP_BYTES: usize = 4 << 20;
/// People in a room: by default, at least, at most.
pub const CAP: usize = 16;
pub const MIN_CAP: usize = 2;
pub const MAX_CAP: usize = 64;
/// The event types the server writes; browsers may not send them.
pub const RESERVED: [&str; 6] = ["join", "leave", "host", "claim", "release", "meta"];

/// Something refused, with its code (`full`, `no-room`, `rate`, `size`, `host-only`...).
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    pub code: &'static str,
    pub msg: String,
}

pub fn no(code: &'static str, msg: impl Into<String>) -> Refusal {
    Refusal {
        code,
        msg: msg.into(),
    }
}

/// A message for a connection; states may be dropped when the connection is behind.
pub struct Msg {
    pub conn: u64,
    pub text: String,
    pub state: bool,
}

/// What a step of a room sends, and what it counted.
#[derive(Default)]
pub struct Out {
    pub msgs: Vec<Msg>,
    /// States relayed, and states not relayed because they fell outside a peer's circle.
    pub states: u64,
    pub filtered: u64,
    /// Events added to the stream, and claims won.
    pub events: u64,
    pub claims: u64,
}

impl Out {
    pub fn send(&mut self, conn: u64, text: String) {
        self.msgs.push(Msg {
            conn,
            text,
            state: false,
        });
    }

    pub fn json(&mut self, conn: u64, v: &Value) {
        self.send(conn, v.to_string());
    }
}

/// Letters, digits and `-`, not empty, at most `max` bytes.
pub fn word(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Who says hello.
pub struct Who<'a> {
    pub token: &'a str,
    pub name: &'a str,
    pub color: &'a str,
}

pub struct Peer {
    pub id: u32,
    pub token: String,
    pub name: String,
    pub color: String,
    /// The connection it is on; none while dropped.
    pub conn: Option<u64>,
    /// When it came in (it keeps this across reconnects).
    pub joined: u64,
    /// When its connection dropped.
    pub dropped: Option<u64>,
    /// Its last state.
    pub s: Option<Value>,
    /// Its circle of interest: (x, y, r).
    pub sub: Option<(f64, f64, f64)>,
}

impl Peer {
    fn presence(&self) -> String {
        json!({
            "t": "presence", "id": self.id, "name": self.name, "color": self.color,
            "on": self.conn.is_some(),
        })
        .to_string()
    }

    fn public(&self) -> Value {
        json!({
            "id": self.id, "name": self.name, "color": self.color,
            "on": self.conn.is_some(), "s": self.s,
        })
    }
}

/// How a hello went: the peer's id, and the connection it was on before, if another.
#[derive(Debug, PartialEq)]
pub struct Joined {
    pub id: u32,
    pub replaced: Option<u64>,
}

pub struct Room {
    pub code: String,
    pub game: String,
    pub created: u64,
    /// Since when nobody is connected.
    pub empty_since: Option<u64>,
    /// The host's peer id (0: nobody).
    pub host: u32,
    pub cap: usize,
    pub keep: usize,
    pub meta: Value,
    pub peers: BTreeMap<u32, Peer>,
    /// Every token ever in the room, with its id, so that one who left comes back as the same.
    ids: HashMap<String, u32>,
    next_id: u32,
    /// Tokens the host sent away.
    barred: HashSet<String>,
    /// Resource -> owner.
    pub claims: BTreeMap<String, u32>,
    /// The events kept: (seq, the `ev` message).
    events: VecDeque<(u64, String)>,
    bytes: usize,
    /// The last event's number.
    pub seq: u64,
    /// A room the server itself holds for one of its services (Tabula's party rooms): no peer
    /// is ever its host, so nobody sends others away or changes its meta but the server.
    pub server_held: bool,
    /// Event types only the server writes in this room (beyond [`RESERVED`]).
    pub server_types: Vec<String>,
}

impl Room {
    pub fn new(
        code: String,
        game: String,
        meta: Value,
        cap: Option<u64>,
        keep: Option<u64>,
        now: u64,
    ) -> Room {
        let clamp = |v: Option<u64>, default: usize, lo: usize, hi: usize| {
            v.map_or(default, |v| v.clamp(lo as u64, hi as u64) as usize)
        };
        Room {
            code,
            game,
            created: now,
            empty_since: Some(now),
            host: 0,
            cap: clamp(cap, CAP, MIN_CAP, MAX_CAP),
            keep: clamp(keep, KEEP, 1, MAX_KEEP),
            meta,
            peers: BTreeMap::new(),
            ids: HashMap::new(),
            next_id: 0,
            barred: HashSet::new(),
            claims: BTreeMap::new(),
            events: VecDeque::new(),
            bytes: 0,
            seq: 0,
            server_held: false,
            server_types: Vec::new(),
        }
    }

    /// An event the server writes itself (`from` 0), to everyone connected.
    pub fn server_event(&mut self, kind: &str, data: Value, now: u64, out: &mut Out) {
        self.push_event(0, kind, data, now, 0, out);
    }

    /// The server changes a room it holds: its meta, as a `meta` event.
    pub fn server_meta(&mut self, meta: Value, now: u64, out: &mut Out) {
        self.meta = meta.clone();
        self.push_event(0, "meta", meta, now, 0, out);
    }

    /// Peers on a connection now.
    pub fn connected(&self) -> usize {
        self.peers.values().filter(|p| p.conn.is_some()).count()
    }

    /// The oldest `seq` kept (the next one when none is).
    pub fn first(&self) -> u64 {
        self.events.front().map_or(self.seq + 1, |e| e.0)
    }

    /// Events kept, and their bytes.
    pub fn kept(&self) -> (usize, usize) {
        (self.events.len(), self.bytes)
    }

    /// The connection of peer `id`, if it is on one.
    pub fn conn_of(&self, id: u32) -> Option<u64> {
        self.peers.get(&id).and_then(|p| p.conn)
    }

    /// Sends `text` to every connected peer but `skip`.
    fn broadcast(&self, text: &str, skip: u32, out: &mut Out) {
        for p in self.peers.values() {
            if let (Some(c), true) = (p.conn, p.id != skip) {
                out.send(c, text.to_string());
            }
        }
    }

    /// Adds an event to the stream and sends it to every connected peer (but `skip`, who gets
    /// it in its welcome).
    fn push_event(
        &mut self,
        from: u32,
        kind: &str,
        data: Value,
        now: u64,
        skip: u32,
        out: &mut Out,
    ) {
        self.seq += 1;
        let text = json!({
            "t": "ev", "seq": self.seq, "ts": now, "from": from, "type": kind, "data": data,
        })
        .to_string();
        self.broadcast(&text, skip, out);
        out.events += 1;
        self.bytes += text.len();
        self.events.push_back((self.seq, text));
        while self.events.len() > self.keep || self.bytes > KEEP_BYTES {
            match self.events.pop_front() {
                Some((_, t)) => self.bytes -= t.len(),
                None => break,
            }
        }
    }

    /// A peer says hello on connection `conn`: it comes in, or comes back (same token, same id).
    /// It gets a welcome with the events after `have`.
    pub fn join(
        &mut self,
        conn: u64,
        who: &Who,
        have: u64,
        now: u64,
        out: &mut Out,
    ) -> Result<Joined, Refusal> {
        if self.barred.contains(who.token) {
            return Err(no("kicked", "You were sent away from this room."));
        }
        let present = self
            .peers
            .values()
            .find(|p| p.token == who.token)
            .map(|p| p.id);
        let (id, replaced) = match present {
            Some(id) => {
                let p = self.peers.get_mut(&id).expect("present");
                let before = p.conn.replace(conn);
                p.dropped = None;
                if !who.name.is_empty() {
                    p.name = who.name.to_string();
                }
                if !who.color.is_empty() {
                    p.color = who.color.to_string();
                }
                let presence = p.presence();
                self.broadcast(&presence, id, out);
                (id, before.filter(|&c| c != conn))
            }
            None => {
                if self.peers.len() >= self.cap {
                    return Err(no("full", "The room is full."));
                }
                let first_ever = self.ids.is_empty();
                let back = self.ids.contains_key(who.token);
                let id = match self.ids.get(who.token) {
                    Some(&id) => id,
                    None => {
                        self.next_id += 1;
                        self.ids.insert(who.token.to_string(), self.next_id);
                        self.next_id
                    }
                };
                let p = Peer {
                    id,
                    token: who.token.to_string(),
                    name: who.name.to_string(),
                    color: who.color.to_string(),
                    conn: Some(conn),
                    joined: now,
                    dropped: None,
                    s: None,
                    sub: None,
                };
                let presence = p.presence();
                self.peers.insert(id, p);
                self.broadcast(&presence, id, out);
                if first_ever && !self.server_held {
                    self.host = id; // the one who opened it
                }
                let data = json!({ "name": who.name, "color": who.color, "back": back });
                self.push_event(id, "join", data, now, id, out);
                (id, None)
            }
        };
        self.empty_since = None;
        if !self.server_held && !self.peers.contains_key(&self.host) {
            self.host = id;
            self.push_event(0, "host", json!({ "id": id }), now, id, out);
        }
        out.send(conn, self.welcome(id, have, now));
        Ok(Joined { id, replaced })
    }

    /// The welcome for peer `you`, with the events after `have` still kept.
    pub fn welcome(&self, you: u32, have: u64, now: u64) -> String {
        let peers: Vec<Value> = self.peers.values().map(Peer::public).collect();
        let head = json!({
            "t": "welcome", "room": self.code, "game": self.game, "you": you, "host": self.host,
            "now": now, "meta": self.meta, "cap": self.cap, "keep": self.keep, "peers": peers,
            "claims": self.claims, "first": self.first(), "seq": self.seq,
        })
        .to_string();
        let events: Vec<&str> = self
            .events
            .iter()
            .filter(|(s, _)| *s > have)
            .map(|(_, t)| t.as_str())
            .collect();
        format!(
            "{},\"events\":[{}]}}",
            &head[..head.len() - 1],
            events.join(",")
        )
    }

    /// Peer `id` publishes its state: relayed at once to the connected peers whose circle it is
    /// in (all of them if it has no numeric `x` and `y`), and kept as its last.
    pub fn state(&mut self, id: u32, s: Value, now: u64, out: &mut Out) -> Result<(), Refusal> {
        if !s.is_object() {
            return Err(no("bad", "A state is an object."));
        }
        let text = s.to_string();
        if text.len() > MAX_STATE {
            return Err(no("size", format!("A state is at most {MAX_STATE} bytes.")));
        }
        let at = s["x"].as_f64().zip(s["y"].as_f64());
        let msg = format!(r#"{{"t":"state","id":{id},"s":{text},"ts":{now}}}"#);
        for p in self.peers.values() {
            let Some(conn) = p.conn.filter(|_| p.id != id) else {
                continue;
            };
            if let (Some((cx, cy, r)), Some((x, y))) = (p.sub, at) {
                if (x - cx) * (x - cx) + (y - cy) * (y - cy) > r * r {
                    out.filtered += 1;
                    continue;
                }
            }
            out.msgs.push(Msg {
                conn,
                text: msg.clone(),
                state: true,
            });
            out.states += 1;
        }
        if let Some(p) = self.peers.get_mut(&id) {
            p.s = Some(s);
        }
        Ok(())
    }

    /// Peer `id` receives only the states within `r` of (`x`, `y`) from now on (or all: none).
    pub fn subscribe(&mut self, id: u32, sub: Option<(f64, f64, f64)>) {
        if let Some(p) = self.peers.get_mut(&id) {
            p.sub = sub;
        }
    }

    /// An ordered event from peer `id`.
    pub fn event(
        &mut self,
        id: u32,
        kind: &str,
        data: Value,
        now: u64,
        out: &mut Out,
    ) -> Result<(), Refusal> {
        if !word(kind, 24) {
            return Err(no(
                "bad",
                "An event's type is a word of at most 24 letters.",
            ));
        }
        if RESERVED.contains(&kind) || self.server_types.iter().any(|t| t == kind) {
            return Err(no(
                "bad",
                format!("Only the server writes {kind:?} events."),
            ));
        }
        if data.to_string().len() > MAX_DATA {
            return Err(no(
                "size",
                format!("An event's data is at most {MAX_DATA} bytes."),
            ));
        }
        self.push_event(id, kind, data, now, 0, out);
        Ok(())
    }

    /// Peer `id` asks for `res`: the first to ask gets it (a `claim` event for everyone), the
    /// others hear who has it (`claimed`, to them only).
    pub fn claim(
        &mut self,
        id: u32,
        res: &str,
        data: Value,
        now: u64,
        out: &mut Out,
    ) -> Result<(), Refusal> {
        if res.is_empty() || res.chars().count() > MAX_RES {
            return Err(no(
                "bad",
                format!("A resource is named in 1 to {MAX_RES} characters."),
            ));
        }
        if data.to_string().len() > MAX_DATA {
            return Err(no(
                "size",
                format!("A claim's data is at most {MAX_DATA} bytes."),
            ));
        }
        if let Some(&owner) = self.claims.get(res) {
            if let Some(conn) = self.conn_of(id) {
                out.json(conn, &json!({ "t": "claimed", "res": res, "owner": owner }));
            }
            return Ok(());
        }
        if self.claims.len() >= MAX_CLAIMS {
            return Err(no("limit", "Too many claims in this room."));
        }
        self.claims.insert(res.to_string(), id);
        out.claims += 1;
        self.push_event(
            id,
            "claim",
            json!({ "res": res, "data": data }),
            now,
            0,
            out,
        );
        Ok(())
    }

    /// Peer `id` gives `res` back (its owner, or the host for anyone).
    pub fn release(&mut self, id: u32, res: &str, now: u64, out: &mut Out) -> Result<(), Refusal> {
        let owner = *self
            .claims
            .get(res)
            .ok_or_else(|| no("no-claim", "Nobody holds that."))?;
        if owner != id && self.host != id {
            return Err(no(
                "host-only",
                "Only its owner or the host may release it.",
            ));
        }
        self.claims.remove(res);
        self.push_event(
            id,
            "release",
            json!({ "res": res, "owner": owner }),
            now,
            0,
            out,
        );
        Ok(())
    }

    /// The host changes the room's meta.
    pub fn set_meta(
        &mut self,
        id: u32,
        meta: Value,
        now: u64,
        out: &mut Out,
    ) -> Result<(), Refusal> {
        if id != self.host {
            return Err(no("host-only", "Only the host changes the room."));
        }
        if !meta.is_object() {
            return Err(no("bad", "meta is an object."));
        }
        if meta.to_string().len() > MAX_META {
            return Err(no("size", format!("meta is at most {MAX_META} bytes.")));
        }
        self.meta = meta.clone();
        self.push_event(id, "meta", meta, now, 0, out);
        Ok(())
    }

    /// Peer `id` changes its name or colour: everyone hears it (`presence`).
    pub fn rename(&mut self, id: u32, name: Option<String>, color: Option<String>, out: &mut Out) {
        let Some(p) = self.peers.get_mut(&id) else {
            return;
        };
        if let Some(n) = name {
            p.name = n;
        }
        if let Some(c) = color {
            p.color = c;
        }
        let presence = p.presence();
        self.broadcast(&presence, 0, out);
    }

    /// The host sends `target` away: it leaves, and its token may not come back. Returns the
    /// connection it was on.
    pub fn kick(
        &mut self,
        id: u32,
        target: u32,
        now: u64,
        out: &mut Out,
    ) -> Result<Option<u64>, Refusal> {
        if id != self.host {
            return Err(no("host-only", "Only the host sends people away."));
        }
        if target == id {
            return Err(no(
                "bad",
                "The host cannot send itself away: leave instead.",
            ));
        }
        let p = self
            .peers
            .get(&target)
            .ok_or_else(|| no("no-peer", "Nobody with that id is here."))?;
        let conn = p.conn;
        self.barred.insert(p.token.clone());
        self.leave(target, "kicked", now, out);
        Ok(conn)
    }

    /// Peer `id`'s connection `conn` dropped: it is `on: false` for [`GRACE`].
    pub fn drop_conn(&mut self, id: u32, conn: u64, now: u64, out: &mut Out) {
        let Some(p) = self.peers.get_mut(&id).filter(|p| p.conn == Some(conn)) else {
            return;
        };
        p.conn = None;
        p.dropped = Some(now);
        let presence = p.presence();
        self.broadcast(&presence, id, out);
        if self.connected() == 0 {
            self.empty_since = Some(now);
        }
    }

    /// Peer `id` leaves for good (`why`: `left`, `gone` after the grace, `kicked`): a `leave`
    /// event, its claims released, and a new host if it was the host.
    pub fn leave(&mut self, id: u32, why: &str, now: u64, out: &mut Out) {
        let Some(p) = self.peers.remove(&id) else {
            return;
        };
        self.push_event(
            id,
            "leave",
            json!({ "why": why, "name": p.name }),
            now,
            0,
            out,
        );
        let held: Vec<String> = self
            .claims
            .iter()
            .filter(|(_, &o)| o == id)
            .map(|(r, _)| r.clone())
            .collect();
        for res in held {
            self.claims.remove(&res);
            self.push_event(
                0,
                "release",
                json!({ "res": res, "owner": id }),
                now,
                0,
                out,
            );
        }
        if self.host == id && !self.server_held {
            let next = self
                .peers
                .values()
                .filter(|p| p.conn.is_some())
                .min_by_key(|p| (p.joined, p.id))
                .or_else(|| self.peers.values().min_by_key(|p| (p.joined, p.id)))
                .map_or(0, |p| p.id);
            self.host = next;
            self.push_event(0, "host", json!({ "id": next }), now, 0, out);
        }
        if self.connected() == 0 && self.empty_since.is_none() {
            self.empty_since = Some(now);
        }
    }

    /// The peers dropped longer than [`GRACE`] have left.
    pub fn tick(&mut self, now: u64, out: &mut Out) {
        let gone: Vec<u32> = self
            .peers
            .values()
            .filter(|p| p.dropped.is_some_and(|d| now >= d + GRACE))
            .map(|p| p.id)
            .collect();
        for id in gone {
            self.leave(id, "gone", now, out);
        }
    }

    /// Has the room ended (nobody connected for [`EMPTY_TTL`], or older than [`MAX_LIFE`])?
    pub fn ended(&self, now: u64) -> bool {
        let empty = self.connected() == 0 && self.empty_since.is_some_and(|e| now >= e + EMPTY_TTL);
        empty || now >= self.created + MAX_LIFE
    }
}
