//! The HTTP side of Tabula on a Lilienstern server, without the network: a request (method,
//! path under `/tabula`, query, the authenticated user, body) becomes a reply (status, JSON) and
//! the room events that announce what was appended. lilienstern-server authenticates the caller,
//! routes `/tabula/...` here, and relays the announcements into the party's realtime room.
//!
//! | | |
//! |---|---|
//! | `GET /tabula/me` | `{user}`: who the token says the caller is |
//! | `POST /tabula/parties` | `{name, model, ruleset, world?, id?}`: a new party, the caller its master |
//! | `GET /tabula/parties[?mine=1][&role=master\|player]` | `{user, parties}`: the caller's parties (rosters only) |
//! | `GET /tabula/parties/{pid}` | the party: roster, `rev`, `head`, room, the caller's role |
//! | `GET /tabula/parties/{pid}/log?after=N&limit=L` | `{head, rev, entries}`, stubs where the caller may not read |
//! | `GET /tabula/parties/{pid}/entries/{seq}` | one entry (a room event's pointer) |
//! | `POST /tabula/parties/{pid}/log` | `{entry, ifHead?}`: append (SPEC §5.3) |
//! | `POST /tabula/parties/{pid}/log/batch` | `{entries}`: (master) signed offline entries (SPEC §9.4) |
//! | `POST /tabula/parties/{pid}/invites` | `{seat?, ttl?}`: (master) a seat invitation |
//! | `POST /tabula/parties/{pid}/seats` | `{invite, character}`: take a seat |
//! | `PUT /tabula/parties/{pid}/seats/{seat}` | `{character}`: the character in a seat |
//! | `DELETE /tabula/parties/{pid}/seats/{seat}` | leave a seat (or the master frees it) |
//! | `GET /tabula/parties/{pid}/room` | the party's realtime room (lilienstern-server opens it) |
//! | `POST /tabula/parties/{pid}/apps` | `{app, scope?, ttl?, label?}`: (master) an app token |
//! | `DELETE /tabula/parties/{pid}/apps/{id}` | (master) revoke an app token |
//!
//! An **app token** (`lilapp.<party>.<id>.<secret>`, [`Tabula::handle_app`]) is the master's
//! grant to one app, such as the transcription service: it appends `transcript.*` entries to that
//! party only (`transcript:write`) and reads the party, its roster and what an app may read of the
//! log (`context:read`), in its own name (`from.role: app`), never anyone's.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use serde_json::{json, Value};

use crate::core::{refuse, Refusal, SelfService};
use crate::party::{Logged, Party, Roster, APP_PREFIX};
use crate::schema::Validator;

/// Parties in memory at once (more wait on disk until they are used again).
pub const MAX_IN_MEMORY: usize = 2_000;
/// Parties a server keeps at all.
pub const MAX_PARTIES: usize = 50_000;
/// A request body, at most.
pub const MAX_BODY: usize = 256 * 1024;
/// A party nobody used for this long leaves memory (ms); it stays on disk.
pub const IDLE: u64 = 3_600_000;
/// Parties `GET /tabula/parties` lists at most (the newest).
pub const MAX_LISTED: usize = 200;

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

    pub fn take(&mut self, now: u64, n: f64) -> bool {
        let secs = now.saturating_sub(self.last) as f64 / 1000.0;
        self.tokens = (self.tokens + secs * self.rate).min(self.burst);
        self.last = self.last.max(now);
        if self.tokens < n {
            return false;
        }
        self.tokens -= n;
        true
    }
}

/// Each user's allowances.
struct Limits {
    writes: Bucket,
    reads: Bucket,
    creates: Bucket,
    used: u64,
}

impl Limits {
    fn new(now: u64) -> Limits {
        Limits {
            writes: Bucket::new(10.0, 60.0, now),
            reads: Bucket::new(20.0, 120.0, now),
            creates: Bucket::new(10.0 / 86_400.0, 10.0, now),
            used: now,
        }
    }
}

#[derive(Default, Debug, Clone)]
pub struct Counts {
    pub parties_created: u64,
    pub appends: u64,
    pub reads: u64,
    pub refused: u64,
    pub limited: u64,
}

/// A reply: status and JSON, and room events to send (room code, `tabula` event data).
#[derive(Debug, Default)]
pub struct Reply {
    pub status: u16,
    pub body: String,
    pub announce: Vec<(String, Value)>,
}

impl Reply {
    fn json(status: u16, v: Value) -> Reply {
        Reply {
            status,
            body: v.to_string(),
            announce: vec![],
        }
    }

    fn refused(r: Refusal) -> Reply {
        Reply::json(r.status, json!({ "code": r.code, "why": r.why }))
    }
}

pub struct Tabula {
    parties: HashMap<String, Party>,
    dir: Option<PathBuf>,
    validator: Validator,
    self_service: SelfService,
    limits: HashMap<String, Limits>,
    on_disk: usize,
    pub counts: Counts,
}

fn random_word(n: usize) -> String {
    const L: &[u8] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut b = vec![0u8; n];
    getrandom::getrandom(&mut b).expect("the system's randomness");
    b.iter()
        .map(|x| L[(*x as usize) % L.len()] as char)
        .collect()
}

/// A party id this server makes or accepts: it names a folder.
pub fn party_id_ok(s: &str) -> bool {
    (3..=64).contains(&s.len())
        && s.bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn query<'a>(q: &'a str, k: &str) -> Option<&'a str> {
    q.split('&')
        .find_map(|kv| kv.split_once('=').filter(|(a, _)| *a == k).map(|(_, v)| v))
}

impl Tabula {
    /// Parties kept under `<data>/tabula` (none: in memory only).
    pub fn new(data: Option<PathBuf>) -> Tabula {
        let dir = data.map(|d| d.join("tabula"));
        let mut on_disk = 0;
        if let Some(d) = &dir {
            let _ = fs::create_dir_all(d);
            on_disk = fs::read_dir(d)
                .map(|r| r.flatten().filter(|e| e.path().is_dir()).count())
                .unwrap_or(0);
        }
        Tabula {
            parties: HashMap::new(),
            dir,
            validator: Validator::tabula(),
            self_service: SelfService::default(),
            limits: HashMap::new(),
            on_disk,
            counts: Counts::default(),
        }
    }

    fn exists(&self, pid: &str) -> bool {
        self.parties.contains_key(pid)
            || self
                .dir
                .as_ref()
                .is_some_and(|d| d.join(pid).join("party.json").exists())
    }

    /// The party, from memory or from disk.
    pub fn party(&mut self, pid: &str, now: u64) -> Option<&mut Party> {
        if !party_id_ok(pid) {
            return None;
        }
        if !self.parties.contains_key(pid) {
            let p = Party::load(&self.dir.as_ref()?.join(pid), pid, now)?;
            self.make_room_in_memory(now);
            self.parties.insert(pid.to_string(), p);
        }
        let p = self.parties.get_mut(pid)?;
        p.used = now;
        Some(p)
    }

    fn make_room_in_memory(&mut self, now: u64) {
        if self.dir.is_none() {
            return;
        }
        while self.parties.len() >= MAX_IN_MEMORY {
            let Some(old) = self
                .parties
                .iter()
                .min_by_key(|(_, p)| p.used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            self.parties.remove(&old);
        }
        let idle: Vec<String> = self
            .parties
            .iter()
            .filter(|(_, p)| now.saturating_sub(p.used) > IDLE)
            .map(|(k, _)| k.clone())
            .collect();
        for k in idle {
            self.parties.remove(&k);
        }
    }

    /// Now and then: idle parties leave memory, and so do idle users' allowances.
    pub fn sweep(&mut self, now: u64) {
        if self.dir.is_some() {
            self.parties
                .retain(|_, p| now.saturating_sub(p.used) <= IDLE);
        }
        self.limits
            .retain(|_, l| now.saturating_sub(l.used) <= 86_400_000);
    }

    /// The numbers for /health and /stats.json.
    pub fn report(&self) -> Value {
        let c = &self.counts;
        json!({
            "parties_in_memory": self.parties.len(), "parties": self.on_disk.max(self.parties.len()),
            "persistent": self.dir.is_some(),
            "parties_created": c.parties_created, "appends": c.appends, "reads": c.reads,
            "refused": c.refused, "limited": c.limited,
        })
    }

    /// The party's room code, for a member (`Err`: the reply to send instead).
    pub fn room_of(
        &mut self,
        pid: &str,
        user: Option<&str>,
        now: u64,
    ) -> Result<Option<String>, Reply> {
        let user = user.ok_or_else(|| Reply::refused(refuse(401, "auth", "sign in first")))?;
        let p = self
            .party(pid, now)
            .ok_or_else(|| Reply::refused(refuse(404, "missing", "no such party")))?;
        if p.who(user).role == "none" {
            return Err(Reply::refused(refuse(
                403,
                "forbidden",
                "not at this table",
            )));
        }
        Ok(p.room.clone())
    }

    pub fn set_room(&mut self, pid: &str, room: Option<String>, now: u64) {
        if let Some(p) = self.party(pid, now) {
            p.room = room;
        }
    }

    /// The meta of a party's room: `{party, sequencer, rev}`.
    pub fn room_meta(&mut self, pid: &str, now: u64) -> Value {
        let rev = self.party(pid, now).map_or(0, |p| p.rev());
        json!({ "party": pid, "sequencer": "lilienstern", "rev": rev })
    }

    fn limit(&mut self, user: &str, now: u64, what: &str, n: f64) -> bool {
        let l = self
            .limits
            .entry(user.to_string())
            .or_insert_with(|| Limits::new(now));
        l.used = now;
        let ok = match what {
            "read" => l.reads.take(now, n),
            "create" => l.creates.take(now, n),
            _ => l.writes.take(now, n),
        };
        if !ok {
            self.counts.limited += 1;
        }
        ok
    }

    /// Answers one request. `path` is what follows `/tabula`; `user`, the verified caller.
    pub fn handle(
        &mut self,
        method: &str,
        path: &str,
        q: &str,
        user: Option<&str>,
        body: &[u8],
        now: u64,
    ) -> Reply {
        let r = self.route(method, path, q, user, body, now);
        if r.status >= 400 {
            self.counts.refused += 1;
        }
        r
    }

    fn route(
        &mut self,
        method: &str,
        path: &str,
        q: &str,
        user: Option<&str>,
        body: &[u8],
        now: u64,
    ) -> Reply {
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let Some(user) = user else {
            return Reply::refused(refuse(
                401,
                "auth",
                "sign in: a bearer token from the identity provider",
            ));
        };
        if body.len() > MAX_BODY {
            return Reply::refused(refuse(
                413,
                "size",
                format!("a request is at most {MAX_BODY} bytes"),
            ));
        }
        let read = matches!(method, "GET" | "HEAD");
        if !self.limit(user, now, if read { "read" } else { "write" }, 1.0) {
            return Reply::refused(refuse(429, "rate", "too many requests: slow down"));
        }
        let body: Value = if body.is_empty() {
            Value::Null
        } else {
            match crate::json::parse(&String::from_utf8_lossy(body)) {
                Ok(v) => v,
                Err(e) => return Reply::refused(refuse(400, "json", e)),
            }
        };
        match (method, parts.as_slice()) {
            ("GET", ["me"]) => Reply::json(200, json!({ "user": user })),
            ("GET", ["parties"]) => self.mine(user, q),
            ("POST", ["parties"]) => self.create(user, &body, now),
            (_, ["parties", pid, rest @ ..]) => {
                let pid = pid.to_string();
                if self.party(&pid, now).is_none() {
                    return Reply::refused(refuse(404, "missing", "no such party"));
                }
                self.route_party(method, &pid, rest, q, user, &body, now)
            }
            _ => Reply::refused(refuse(404, "missing", "no such route")),
        }
    }

    /// Answers one request made with an app token (`lilapp.<party>.<id>.<secret>`), which the
    /// server takes instead of a user's OIDC token: the party it names only, the routes an app
    /// may use (`GET` the party, its log and entries with `context:read`; `POST log` with
    /// `transcript:write`), in the app's own name.
    pub fn handle_app(
        &mut self,
        method: &str,
        path: &str,
        q: &str,
        token: &str,
        body: &[u8],
        now: u64,
    ) -> Reply {
        let r = self.route_app(method, path, q, token, body, now);
        if r.status >= 400 {
            self.counts.refused += 1;
        }
        r
    }

    fn route_app(
        &mut self,
        method: &str,
        path: &str,
        q: &str,
        token: &str,
        body: &[u8],
        now: u64,
    ) -> Reply {
        let bad = || {
            Reply::refused(refuse(
                401,
                "auth",
                "not a good app token (or it has expired or was revoked)",
            ))
        };
        let Some(rest) = token.strip_prefix(APP_PREFIX) else {
            return bad();
        };
        let mut it = rest.splitn(3, '.');
        let (Some(tpid), Some(gid), Some(secret)) = (it.next(), it.next(), it.next()) else {
            return bad();
        };
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let ["parties", pid, rest @ ..] = parts.as_slice() else {
            return Reply::refused(refuse(
                403,
                "forbidden",
                "an app token speaks to its party only",
            ));
        };
        if *pid != tpid {
            return Reply::refused(refuse(
                403,
                "forbidden",
                "an app token speaks to its party only",
            ));
        }
        let pid = pid.to_string();
        let Some(who) = self
            .party(&pid, now)
            .and_then(|p| p.app_who(gid, secret, now))
        else {
            return bad();
        };
        if body.len() > MAX_BODY {
            return Reply::refused(refuse(
                413,
                "size",
                format!("a request is at most {MAX_BODY} bytes"),
            ));
        }
        let read = matches!(method, "GET" | "HEAD");
        let key = format!("{}@{pid}", who.user);
        if !self.limit(&key, now, if read { "read" } else { "write" }, 1.0) {
            return Reply::refused(refuse(429, "rate", "too many requests: slow down"));
        }
        let b: Value = if body.is_empty() {
            Value::Null
        } else {
            match crate::json::parse(&String::from_utf8_lossy(body)) {
                Ok(v) => v,
                Err(e) => return Reply::refused(refuse(400, "json", e)),
            }
        };
        let may_read = who.scope.iter().any(|x| x == "context:read");
        let v = &self.validator;
        let ss = &self.self_service;
        let counts = &mut self.counts;
        let Some(p) = self.parties.get_mut(&pid) else {
            return Reply::refused(refuse(404, "missing", "no such party"));
        };
        let text = |status: u16, body: String| Reply {
            status,
            body,
            announce: vec![],
        };
        match (method, rest) {
            ("GET", _) if !may_read => Reply::refused(refuse(
                403,
                "scope",
                "this app token cannot read the table (scope context:read)",
            )),
            ("GET", []) => Reply::json(200, p.summary(&who)),
            ("GET", ["log"]) => {
                counts.reads += 1;
                let after = query(q, "after").and_then(|x| x.parse().ok()).unwrap_or(0);
                let limit = query(q, "limit")
                    .and_then(|x| x.parse().ok())
                    .unwrap_or(500)
                    .clamp(1, 1000);
                text(200, p.read(&who, after, limit))
            }
            ("GET", ["entries", seq]) => match seq.parse().ok().and_then(|s| p.entry(&who, s)) {
                Some(t) => text(200, t),
                None => Reply::refused(refuse(404, "missing", "no such entry")),
            },
            ("POST", ["log"]) => {
                match p.append_who(b["entry"].clone(), who, b.get("ifHead"), now, v, ss) {
                    Ok(a) => {
                        counts.appends += a.fresh.len() as u64;
                        let mut out = json!({ "entry": serde_json::from_str::<Value>(&a.text).unwrap_or(Value::Null) });
                        if a.duplicate {
                            out["duplicate"] = json!(true);
                        }
                        let mut r = Reply::json(a.status, out);
                        r.announce = Self::announce(&p.room, &a.fresh);
                        r
                    }
                    Err(r) => Reply::refused(r),
                }
            }
            _ => Reply::refused(refuse(
                403,
                "forbidden",
                "an app token appends transcript entries and reads the table; nothing else",
            )),
        }
    }

    /// `GET /parties`: the parties where `user` is the master or holds a seat, newest first, at
    /// most [`MAX_LISTED`]; `role=master|player` keeps one kind. Only rosters are read (those in
    /// memory, `party.json` for the others) and, for each party listed, the last line of its log
    /// (`rev`, and `last`: when the sequencer logged it), never a whole log, and no party is
    /// loaded. `mine=1` is taken and means the same: nobody lists other people's parties.
    fn mine(&self, user: &str, q: &str) -> Reply {
        let only = match query(q, "role") {
            None | Some("") => None,
            Some(r @ ("master" | "player")) => Some(r),
            Some(_) => {
                return Reply::refused(refuse(400, "invalid", "role is master or player"));
            }
        };
        // As `Core::who`: `app:` names apps' tokens, which no signed-in user takes.
        if user.starts_with("app:") {
            return Reply::json(200, json!({ "user": user, "parties": [] }));
        }
        let mut found: Vec<(u64, String, Value)> = vec![];
        let mut add = |id: &str, r: &Roster, last: Option<(u64, Option<String>)>| {
            let seats: Vec<&str> = r
                .seats
                .iter()
                .filter(|s| s.user == user)
                .map(|s| s.seat.as_str())
                .collect();
            let role = if !r.master.is_empty() && r.master == user {
                "master"
            } else if !seats.is_empty() {
                "player"
            } else {
                return;
            };
            if only.is_some_and(|o| o != role) {
                return;
            }
            let seats = if role == "master" { vec![] } else { seats };
            let (rev, last) = last.unwrap_or((0, None));
            found.push((
                r.created,
                id.to_string(),
                json!({
                    "id": id, "name": r.name, "model": r.model, "ruleset": r.ruleset, "world": r.world,
                    "role": role, "seats": seats, "master": r.master, "players": r.seats.len(),
                    "created": r.created, "rev": rev, "last": last,
                }),
            ));
        };
        for (id, p) in &self.parties {
            add(id, &p.roster, Some(p.last_activity()));
        }
        if let Some(Ok(dirs)) = self.dir.as_ref().map(fs::read_dir) {
            for e in dirs.flatten() {
                let name = e.file_name();
                let Some(id) = name.to_str() else { continue };
                if !party_id_ok(id) || self.parties.contains_key(id) {
                    continue;
                }
                let roster = fs::read_to_string(e.path().join("party.json"))
                    .ok()
                    .and_then(|t| crate::json::parse(&t).ok())
                    .and_then(|v| Roster::from_json(&v));
                if let Some(r) = roster {
                    // Only the parties listed read their log's last line (the end of the file).
                    let mine = r.master == user || r.seats.iter().any(|s| s.user == user);
                    let last = if mine {
                        crate::party::last_on_disk(&e.path())
                    } else {
                        None
                    };
                    add(id, &r, last);
                }
            }
        }
        found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        found.truncate(MAX_LISTED);
        let parties: Vec<Value> = found.into_iter().map(|(_, _, v)| v).collect();
        Reply::json(200, json!({ "user": user, "parties": parties }))
    }

    fn create(&mut self, user: &str, b: &Value, now: u64) -> Reply {
        let text = |k: &str, max: usize| {
            b[k].as_str()
                .map(|s| s.chars().take(max).collect::<String>())
        };
        let name = text("name", 500).unwrap_or_default();
        let model = text("model", 64).unwrap_or_default();
        let ruleset = text("ruleset", 64).unwrap_or_default();
        let world = text("world", 80).filter(|w| !w.is_empty());
        let id = match b["id"].as_str() {
            Some(id) if party_id_ok(id) => id.to_string(),
            Some(_) => {
                return Reply::refused(refuse(
                    400,
                    "invalid",
                    "a party id is 3 to 64 lower-case letters, digits and -",
                ))
            }
            None => format!("p-{}", random_word(10)),
        };
        if self.exists(&id) {
            return Reply::refused(refuse(409, "taken", "a party with that id exists"));
        }
        if self.on_disk.max(self.parties.len()) >= MAX_PARTIES
            || (self.dir.is_none() && self.parties.len() >= MAX_IN_MEMORY)
        {
            return Reply::refused(refuse(507, "full", "this server keeps no more parties"));
        }
        if !self.limit(user, now, "create", 1.0) {
            return Reply::refused(refuse(429, "rate", "too many parties from you today"));
        }
        let dir = self.dir.as_ref().map(|d| d.join(&id));
        match Party::create(
            &id,
            &name,
            &model,
            &ruleset,
            world,
            user,
            now,
            dir,
            &self.validator,
        ) {
            Ok((p, l)) => {
                let who = p.who(user);
                let summary = p.summary(&who);
                self.make_room_in_memory(now);
                self.parties.insert(id.clone(), p);
                self.on_disk += 1;
                self.counts.parties_created += 1;
                eprintln!(
                    "tabula: party {id} created ({} in memory)",
                    self.parties.len()
                );
                let entry: Value = serde_json::from_str(&l.text).unwrap_or(Value::Null);
                Reply::json(201, json!({ "party": summary, "entry": entry }))
            }
            Err(r) => {
                if let Some(d) = self.dir.as_ref().map(|d| d.join(&id)) {
                    let _ = fs::remove_dir_all(d);
                }
                Reply::refused(r)
            }
        }
    }

    fn announce(room: &Option<String>, fresh: &[Logged]) -> Vec<(String, Value)> {
        match room {
            Some(code) => fresh
                .iter()
                .map(|l| (code.clone(), l.announcement()))
                .collect(),
            None => vec![],
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn route_party(
        &mut self,
        method: &str,
        pid: &str,
        rest: &[&str],
        q: &str,
        user: &str,
        b: &Value,
        now: u64,
    ) -> Reply {
        let v = &self.validator;
        let ss = &self.self_service;
        let counts = &mut self.counts;
        let Some(p) = self.parties.get_mut(pid) else {
            return Reply::refused(refuse(404, "missing", "no such party"));
        };
        p.used = now;
        let who = p.who(user);
        let member = who.role != "none";
        let entry_reply = |status: u16, text: &str, extra: Value| {
            let mut out =
                json!({ "entry": serde_json::from_str::<Value>(text).unwrap_or(Value::Null) });
            if let Value::Object(m) = extra {
                for (k, x) in m {
                    out[k] = x;
                }
            }
            Reply::json(status, out)
        };
        let with_room = |p: &Party, mut r: Reply, fresh: &[Logged]| {
            r.announce = Self::announce(&p.room, fresh);
            r
        };
        let conflict = |p: &Party, r: Refusal| {
            let mut out = json!({ "code": r.code, "why": r.why });
            if r.code == "head" {
                out["head"] = json!(p.core.head);
                out["rev"] = json!(p.core.rev);
            }
            Reply::json(r.status, out)
        };
        match (method, rest) {
            // Taking a seat is for those not yet at the table.
            ("POST", ["seats"]) => {
                let invite = b["invite"].as_str().unwrap_or("");
                let secret = invite.rsplit_once('~').map_or(invite, |(_, s)| s);
                match p.take_seat(user, secret, &b["character"], now, v) {
                    Ok((out, l)) => {
                        let mut out = out;
                        out["party"] = p.summary(&p.who(user));
                        with_room(p, Reply::json(201, out), &[l])
                    }
                    Err(r) => Reply::refused(r),
                }
            }
            _ if !member => Reply::refused(refuse(403, "forbidden", "not at this table")),
            ("GET", []) => Reply::json(200, p.summary(&who)),
            ("GET", ["log"]) => {
                counts.reads += 1;
                let after = query(q, "after").and_then(|x| x.parse().ok()).unwrap_or(0);
                let limit = query(q, "limit")
                    .and_then(|x| x.parse().ok())
                    .unwrap_or(500)
                    .clamp(1, 1000);
                Reply {
                    status: 200,
                    body: p.read(&who, after, limit),
                    announce: vec![],
                }
            }
            ("GET", ["entries", seq]) => match seq.parse().ok().and_then(|s| p.entry(&who, s)) {
                Some(text) => Reply {
                    status: 200,
                    body: text,
                    announce: vec![],
                },
                None => Reply::refused(refuse(404, "missing", "no such entry")),
            },
            ("POST", ["log"]) => {
                let if_head = b.get("ifHead");
                match p.append(b["entry"].clone(), user, if_head, now, v, ss) {
                    Ok(a) => {
                        counts.appends += a.fresh.len() as u64;
                        let r = entry_reply(
                            a.status,
                            &a.text,
                            if a.duplicate {
                                json!({ "duplicate": true })
                            } else {
                                json!({})
                            },
                        );
                        with_room(p, r, &a.fresh)
                    }
                    Err(r) => conflict(p, r),
                }
            }
            ("POST", ["log", "batch"]) => {
                let entries = b["entries"].as_array().cloned().unwrap_or_default();
                match p.batch(&entries, user, now, v, ss) {
                    Ok((out, fresh)) => {
                        counts.appends += fresh.len() as u64;
                        with_room(p, Reply::json(200, out), &fresh)
                    }
                    Err(r) => Reply::refused(r),
                }
            }
            ("POST", ["invites"]) => {
                let ttl = b["ttl"].as_u64().unwrap_or(7 * 86_400);
                match p.invite(user, b["seat"].as_str(), ttl, &random_word(16), now) {
                    Ok(out) => Reply::json(201, out),
                    Err(r) => Reply::refused(r),
                }
            }
            ("PUT", ["seats", seat]) => {
                match p.set_character(user, seat, &b["character"], now, v) {
                    Ok(l) => with_room(p, entry_reply(200, &l.text.clone(), json!({})), &[l]),
                    Err(r) => Reply::refused(r),
                }
            }
            ("DELETE", ["seats", seat]) => match p.leave_seat(user, seat, now, v) {
                Ok(l) => with_room(p, entry_reply(200, &l.text.clone(), json!({})), &[l]),
                Err(r) => Reply::refused(r),
            },
            ("POST", ["apps"]) => {
                let (id, secret) = (format!("a{}", random_word(8)), random_word(32));
                match p.grant_app(user, b, &id, &secret, now) {
                    Ok(out) => Reply::json(201, out),
                    Err(r) => Reply::refused(r),
                }
            }
            ("DELETE", ["apps", id]) => match p.revoke_app(user, id) {
                Ok(out) => Reply::json(200, out),
                Err(r) => Reply::refused(r),
            },
            _ => Reply::refused(refuse(404, "missing", "no such route")),
        }
    }
}
