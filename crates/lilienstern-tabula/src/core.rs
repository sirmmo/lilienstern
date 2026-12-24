//! What the sequencer needs to know of a table to check an entry, and nothing more: the master
//! and the seats, published keys, open proposals, declared downtime, holdings and their owners,
//! handouts and their senders, and each seated character's revision. It is a slice of the
//! reference fold (`reference/table.js`) that runs no system model and no holding engine (SPEC
//! §11: the fold is the clients'); `may_append` and `may_read` are `reference/authority.js`.

use std::collections::{BTreeMap, HashMap};

use serde_json::{json, Value};

use crate::canonical::{canonical, sha256_hex};

/// A refusal: an HTTP status, a code and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    pub status: u16,
    pub code: &'static str,
    pub why: String,
}

pub fn refuse(status: u16, code: &'static str, why: impl Into<String>) -> Refusal {
    Refusal {
        status,
        code,
        why: why.into(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Seat {
    pub seat: String,
    pub user: String,
    pub character: String,
}

#[derive(Debug, Clone)]
pub struct Proposal {
    pub kind: String,
    pub user: String,
    pub entry: Value,
}

#[derive(Debug, Clone)]
pub struct Handout {
    pub sender: String,
    pub commit: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Character {
    pub format: String,
    pub rev: u64,
}

/// The caller's capacity at a table (SPEC §3).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Who {
    /// master, player, app (a scoped app token), aotm (the sequencer's own voice) or none.
    pub role: &'static str,
    pub user: String,
    pub seats: Vec<String>,
    /// For an app: its name (`from.app`) and what its token may do (`transcript:write`,
    /// `context:read`).
    pub app: Option<String>,
    pub scope: Vec<String>,
}

impl Who {
    /// An app acting for the table with a token the master made (`id`: the grant's).
    pub fn app(id: &str, app: &str, scope: &[String]) -> Who {
        Who {
            role: "app",
            user: format!("app:{id}"),
            seats: vec![],
            app: Some(app.into()),
            scope: scope.to_vec(),
        }
    }
}

/// The types an app token may write (SPEC §7.1), and what it may read besides its own entries
/// (§8).
pub const APP_WRITES: [&str; 2] = ["transcript.segment", "transcript.suggest"];
pub const APP_READS: [&str; 4] = ["party.sync", "session.start", "session.end", "key.publish"];

/// What `may_append` allows: `self_service` for a player's commit on their own sheet.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Allowed {
    pub self_service: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Core {
    pub party: String,
    pub model: String,
    pub master: String,
    pub seats: Vec<Seat>,
    pub keys: HashMap<String, Vec<Value>>,
    pub proposals: BTreeMap<String, Proposal>,
    /// Declarations: proposed, accepted, resolved.
    pub downtime: HashMap<String, &'static str>,
    /// Holding id -> owners (`party`, `seat:<id>`).
    pub holdings: HashMap<String, Vec<String>>,
    pub handouts: HashMap<String, Handout>,
    pub characters: HashMap<String, Character>,
    pub rev: u64,
    pub head: Option<String>,
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

impl Core {
    pub fn new(party: &str) -> Core {
        Core {
            party: party.into(),
            ..Default::default()
        }
    }

    pub fn who(&self, user: &str) -> Who {
        // `app:` names the apps' tokens (Who::app): no signed-in user takes it.
        if user.starts_with("app:") {
            return Who {
                role: "none",
                user: user.into(),
                ..Default::default()
            };
        }
        if !self.master.is_empty() && user == self.master {
            return Who {
                role: "master",
                user: user.into(),
                ..Default::default()
            };
        }
        let seats: Vec<String> = self
            .seats
            .iter()
            .filter(|s| s.user == user)
            .map(|s| s.seat.clone())
            .collect();
        Who {
            role: if seats.is_empty() { "none" } else { "player" },
            user: user.into(),
            seats,
            ..Default::default()
        }
    }

    /// Folds one sequenced entry. Errors are what the reference fold would record in `errors`
    /// (or a stale revision): the sequencer refuses an entry that gives one.
    pub fn fold(&mut self, e: &Value) -> Result<(), Refusal> {
        if let Some(seq) = e["seq"].as_u64() {
            self.rev = seq;
            self.head = e["hash"].as_str().map(str::to_string);
        }
        let id = s(e, "id").to_string();
        if e["mode"] == "propose" {
            self.proposals.insert(
                id.clone(),
                Proposal {
                    kind: s(e, "type").into(),
                    user: e["from"]["user"]
                        .as_str()
                        .or(e["auth"]["user"].as_str())
                        .unwrap_or("")
                        .into(),
                    entry: e.clone(),
                },
            );
            if e["type"] == "downtime.declare" {
                self.downtime.insert(id, "proposed");
            }
            return Ok(());
        }
        match s(e, "type") {
            "accept" => {
                let r = s(&e["body"], "ref");
                let p = self.proposals.remove(r).ok_or_else(|| {
                    refuse(422, "invalid", format!("accept of unknown proposal {r}"))
                })?;
                self.effect(&p.entry)
            }
            "reject" => {
                let r = s(&e["body"], "ref");
                self.proposals.remove(r);
                if self.downtime.get(r) == Some(&"proposed") {
                    self.downtime.remove(r);
                }
                Ok(())
            }
            _ => self.effect(e),
        }
    }

    fn effect(&mut self, e: &Value) -> Result<(), Refusal> {
        let b = &e["body"];
        let bad = |why: String| Err(refuse(422, "invalid", why));
        match s(e, "type") {
            "party.sync" => {
                self.model = s(&b["party"], "model").into();
                self.master = s(&b["master"], "user").into();
                self.seats = b["seats"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|x| Seat {
                        seat: s(x, "seat").into(),
                        user: s(x, "user").into(),
                        character: s(&x["character"], "id").into(),
                    })
                    .collect();
                for x in b["seats"].as_array().into_iter().flatten() {
                    let c = &x["character"];
                    self.characters.insert(
                        s(c, "id").into(),
                        Character {
                            format: s(c, "format").into(),
                            rev: c["rev"].as_u64().unwrap_or(0),
                        },
                    );
                }
            }
            "key.publish" => {
                let user = e["auth"]["user"]
                    .as_str()
                    .or(e["from"]["user"].as_str())
                    .unwrap_or("")
                    .to_string();
                let mut list = self.keys.remove(&user).unwrap_or_default();
                let revoke: Vec<&str> = b["revoke"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                list.retain(|k| !revoke.contains(&s(k, "kid")));
                for k in b["keys"].as_array().into_iter().flatten() {
                    list.retain(|x| s(x, "kid") != s(k, "kid"));
                    list.push(k.clone());
                }
                self.keys.insert(user, list);
            }
            "downtime.declare" => {
                self.downtime.insert(s(e, "id").into(), "accepted");
            }
            "downtime.resolve" => {
                let d = s(b, "declare");
                match self.downtime.get(d) {
                    None => return bad(format!("resolve of unknown declaration {d}")),
                    Some(&st) if st != "accepted" => {
                        return bad(format!("declaration {d} is {st}"))
                    }
                    _ => {
                        self.downtime.insert(d.into(), "resolved");
                    }
                }
            }
            "character.patch" => {
                let cid = s(b, "character");
                let Some(c) = self.characters.get_mut(cid) else {
                    return bad(format!("no character {cid} is seated at this table"));
                };
                let base = b["base"]["rev"].as_u64().unwrap_or(u64::MAX);
                if base != c.rev {
                    return Err(refuse(
                        409,
                        "conflict",
                        format!("the sheet is at rev {}, not {base}", c.rev),
                    ));
                }
                if let Some(r) = b["result"]["rev"].as_u64() {
                    if r != c.rev + 1 {
                        return bad(format!("patch of {cid} does not give its stated result"));
                    }
                }
                c.rev += 1;
            }
            "holding.attach" => {
                let h = &b["holding"];
                let id = s(h, "id");
                if self.holdings.contains_key(id) {
                    return bad(format!("holding {id} is already attached"));
                }
                let owners = h["owners"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect();
                self.holdings.insert(id.into(), owners);
            }
            "holding.order" | "holding.report" => {
                let h = s(b, "holding");
                if !self.holdings.contains_key(h) {
                    return bad(format!("{} for unknown holding {h}", s(e, "type")));
                }
            }
            "handout.send" => {
                self.handouts.insert(
                    s(e, "id").into(),
                    Handout {
                        sender: e["auth"]["user"]
                            .as_str()
                            .or(e["from"]["user"].as_str())
                            .unwrap_or("")
                            .into(),
                        commit: b["sealed"]["commit"].as_str().map(str::to_string),
                    },
                );
            }
            "handout.reveal" => {
                let id = s(b, "handout");
                let Some(h) = self.handouts.get(id) else {
                    return bad(format!("reveal of unknown handout {id}"));
                };
                if let Some(c) = &h.commit {
                    let got = sha256_hex(
                        format!("{}|{}", s(b, "salt"), canonical(&b["content"])).as_bytes(),
                    );
                    if &got != c {
                        return bad(format!("reveal of {id} does not match its commitment"));
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// An event.raise a player may propose: every effect a change to their own character.
    fn own_character_event(&self, who: &Who, b: &Value) -> bool {
        let cid = s(&b["target"], "character");
        if cid.is_empty() || !self.owns_character(who, cid) {
            return false;
        }
        if ["tracks", "clocks", "location", "roll"]
            .iter()
            .any(|k| b.get(*k).is_some())
        {
            return false;
        }
        let ops = [
            "adjust",
            "set",
            "item.add",
            "item.remove",
            "condition.add",
            "condition.remove",
        ];
        let fx = b["effects"].as_array().map_or(&[][..], |a| a.as_slice());
        !fx.is_empty()
            && fx
                .iter()
                .all(|x| ops.contains(&s(x, "op")) && s(&x["target"], "character") == cid)
    }

    fn owns_character(&self, who: &Who, cid: &str) -> bool {
        self.seats
            .iter()
            .any(|s| s.character == cid && who.seats.contains(&s.seat))
    }

    /// Whether `who` may append `e` (the sender's fields): SPEC §7.1, as `reference/authority.js`
    /// checks it, and the sequencer's own rules (a handout for some readers only is sealed; a
    /// reveal is the sender's; a player's own-sheet commit stays on the self-service paths).
    pub fn may_append(
        &self,
        e: &Value,
        who: &Who,
        self_service: &SelfService,
    ) -> Result<Allowed, Refusal> {
        let no = |code: &'static str, why: String| Err(refuse(403, code, why));
        let kind = s(e, "type");
        let b = &e["body"];
        if s(e, "party") != self.party {
            return no("party", "wrong party".into());
        }
        if kind == "character.patch" && b.get("origin").is_some_and(|o| o == "external") {
            return no(
                "forbidden",
                "only the keeper of the sheets records edits made outside the log".into(),
            );
        }
        if who.role == "none" {
            return no("forbidden", "not at this table".into());
        }
        let from = &e["from"];
        if from.get("user").is_some() && s(from, "user") != who.user {
            return no("identity", "from.user is not the caller".into());
        }
        if s(from, "role") != who.role {
            return no(
                "identity",
                format!("the caller is {} here, not {}", who.role, s(from, "role")),
            );
        }
        if kind == "party.sync" {
            return if who.role == "aotm" {
                Ok(Allowed::default())
            } else {
                no("forbidden", "only the sequencer states the party".into())
            };
        }
        if who.role == "aotm" {
            return no("forbidden", "the sequencer writes only party.sync".into());
        }
        if kind == "handout.send" && b.get("public").is_some() {
            let to: Vec<&str> = e["to"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            if !to.iter().any(|t| *t == "*" || *t == "table") {
                return no("sealed", "a handout for some readers only is sealed (SPEC §10): this server keeps no plaintext secrets".into());
            }
        }
        if kind == "handout.send" {
            if let Some(keys) = b["sealed"]["keys"].as_array() {
                let to: Vec<&str> = e["to"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                if let Some(k) = keys.iter().find(|k| !to.contains(&s(k, "to"))) {
                    return no(
                        "invalid",
                        format!("a key is wrapped for {}, who is not in to", s(k, "to")),
                    );
                }
            }
        }
        if kind == "handout.reveal" {
            let id = s(b, "handout");
            if let Some(h) = self.handouts.get(id) {
                if h.sender != who.user {
                    return no("forbidden", "only a handout's sender reveals it".into());
                }
            }
        }
        if let Some(why) = mark_problem(e) {
            return no("invalid", why);
        }
        if who.role == "app" {
            return self.app_may_append(e, who);
        }
        if who.role == "master" {
            if from.get("seat").is_some() {
                return no("identity", "the master has no seat".into());
            }
            if kind == "accept" || kind == "reject" {
                let r = s(b, "ref");
                if !self.proposals.contains_key(r) {
                    return Err(refuse(403, "invalid", format!("no open proposal {r}")));
                }
            }
            return Ok(Allowed::default());
        }
        // A player.
        let seat = s(from, "seat");
        if !seat.is_empty() && !who.seats.iter().any(|x| x == seat) {
            return no("identity", "not your seat".into());
        }
        if kind == "accept" {
            return no("forbidden", "only the master accepts".into());
        }
        let own_seat = !seat.is_empty();
        let rule: Option<&str> = match kind {
            "key.publish" | "handout.send" | "handout.reveal" => Some("commit"),
            "time.advance" | "holding.attach" => Some("propose"),
            "downtime.declare" => (own_seat && s(b, "seat") == seat).then_some("propose"),
            "resource.transfer" => {
                let c = s(&b["from"], "character");
                (own_seat && !c.is_empty() && self.owns_character(who, c)).then_some("propose")
            }
            "character.patch" => self
                .owns_character(who, s(b, "character"))
                .then_some("self"),
            "holding.order" => self.holdings.get(s(b, "holding")).and_then(|owners| {
                let mine = owners
                    .iter()
                    .any(|o| o == "party" || who.seats.iter().any(|x| *o == format!("seat:{x}")));
                mine.then_some("propose")
            }),
            "transcript.segment" | "transcript.suggest" => {
                from.get("app").is_some().then_some("commit")
            }
            "reject" => Some("withdraw"),
            // A change to the player's own character, in canonical effects (SPEC §6: a slot the
            // master controls, an item): proposed, every effect on that character only.
            "event.raise" => (own_seat && self.own_character_event(who, b)).then_some("propose"),
            "roll.result" => (own_seat && s(b, "seat") == seat).then_some("commit"),
            "chat.message" => Some("commit"),
            // A receipt speaks for the sender's seat: about their own character, or none.
            "receipt" => (own_seat && {
                let c = s(b, "character");
                c.is_empty() || self.owns_character(who, c)
            })
            .then_some("commit"),
            // A player proposes the state of adventure nodes for their own seats only (SPEC
            // §21.2): never for the table, another seat or the master.
            "adventure.mark" => b["seats"]
                .as_array()
                .is_some_and(|ss| {
                    !ss.is_empty()
                        && ss
                            .iter()
                            .all(|x| who.seats.iter().any(|m| Some(m.as_str()) == x.as_str()))
                })
                .then_some("propose"),
            _ => None,
        };
        let Some(rule) = rule else {
            return no("forbidden", format!("a player may not send {kind}"));
        };
        match rule {
            "withdraw" => {
                let r = s(b, "ref");
                match self.proposals.get(r) {
                    Some(p) if p.user == who.user => {}
                    _ => {
                        return no(
                            "forbidden",
                            "you may withdraw only your own proposals".into(),
                        )
                    }
                }
                if s(b, "code") != "withdrawn" {
                    return no("forbidden", "a player may only withdraw".into());
                }
                Ok(Allowed::default())
            }
            "self" => {
                if e["mode"] != "commit" {
                    return Ok(Allowed::default());
                }
                let cid = s(b, "character");
                let fmt = self
                    .characters
                    .get(cid)
                    .map(|c| c.format.as_str())
                    .unwrap_or("");
                if s(b, "format") != fmt {
                    return Err(refuse(
                        422,
                        "format",
                        format!("{cid} is seated in format {fmt}"),
                    ));
                }
                self_service.check(
                    &self.model,
                    fmt,
                    b["ops"].as_array().map_or(&[][..], |a| a.as_slice()),
                )?;
                Ok(Allowed { self_service: true })
            }
            "propose" if e["mode"] != "propose" => Err(refuse(
                403,
                "propose",
                format!("a player proposes {kind}; the master decides"),
            )),
            _ => {
                if kind == "handout.send" {
                    let to = e["to"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str);
                    if to.clone().any(|t| t == "*" || t.starts_with("holding:")) {
                        return no(
                            "forbidden",
                            "players send notes to the table, seats or the master".into(),
                        );
                    }
                }
                Ok(Allowed::default())
            }
        }
    }

    /// An app token (SPEC §7.1): transcript entries only, committed, with `transcript:write`,
    /// in the app's own name, addressed to the master, the table or this table's seats.
    fn app_may_append(&self, e: &Value, who: &Who) -> Result<Allowed, Refusal> {
        let no = |code: &'static str, why: String| Err(refuse(403, code, why));
        let kind = s(e, "type");
        let from = &e["from"];
        if !APP_WRITES.contains(&kind) {
            return no(
                "forbidden",
                format!("an app token writes only transcript entries, not {kind}"),
            );
        }
        if !who.scope.iter().any(|x| x == "transcript:write") {
            return no(
                "scope",
                "this app token cannot write transcripts (scope transcript:write)".into(),
            );
        }
        if e["mode"] != "commit" {
            return no("invalid", "transcript entries are commits".into());
        }
        if from.get("seat").is_some() || from.get("holding").is_some() {
            return no("identity", "an app speaks for no seat or holding".into());
        }
        if from.get("app").and_then(Value::as_str) != who.app.as_deref() {
            return no(
                "identity",
                format!(
                    "this token is the app {}: from.app must say so",
                    who.app.as_deref().unwrap_or("")
                ),
            );
        }
        let seated = |x: &str| self.seats.iter().any(|st| st.seat == x);
        for t in e["to"].as_array().into_iter().flatten() {
            let t = t.as_str().unwrap_or("");
            let ok = t == "master" || t == "table" || t.strip_prefix("seat:").is_some_and(seated);
            if !ok {
                return no(
                    "recipient",
                    format!("an app addresses the master, the table or a seat here, not {t}"),
                );
            }
        }
        let seat = s(&e["body"]["speaker"], "seat");
        if !seat.is_empty() && !seated(seat) {
            return Err(refuse(
                422,
                "invalid",
                format!("no seat {seat} at this table"),
            ));
        }
        Ok(Allowed::default())
    }

    /// Whether a reader sees an entry in full, or a stub (SPEC §8).
    pub fn may_read(&self, to: &[String], from_user: Option<&str>, who: &Who) -> bool {
        self.may_read_kind(to, from_user, "", who)
    }

    /// As [`Core::may_read`], knowing the entry's type (what an app may read depends on it).
    pub fn may_read_kind(
        &self,
        to: &[String],
        from_user: Option<&str>,
        kind: &str,
        who: &Who,
    ) -> bool {
        if who.role == "master" || who.role == "aotm" {
            return true;
        }
        if from_user.is_some_and(|u| u == who.user) {
            return true;
        }
        if to.iter().any(|t| t == "*") {
            return true;
        }
        if who.role == "app" {
            return to.iter().any(|t| t == "table") && APP_READS.contains(&kind);
        }
        who.role == "player"
            && (to.iter().any(|t| t == "table")
                || who.seats.iter().any(|s| to.contains(&format!("seat:{s}"))))
    }
}

/// The self-service paths of each model's sheet formats (`selfService` in models/*/model.json):
/// where a player may commit on their own sheet without the master (SPEC §12.3).
pub struct SelfService(HashMap<String, HashMap<String, Vec<String>>>);

impl Default for SelfService {
    fn default() -> Self {
        let v: Value = serde_json::from_str(include_str!("../schemas/self-service.json"))
            .expect("self-service.json");
        let mut m = HashMap::new();
        for (model, fmts) in v.as_object().into_iter().flatten() {
            let mut f = HashMap::new();
            for (id, pats) in fmts.as_object().into_iter().flatten() {
                f.insert(
                    id.clone(),
                    pats.as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect(),
                );
            }
            m.insert(model.clone(), f);
        }
        SelfService(m)
    }
}

impl SelfService {
    /// Every operation (but `test`) on a pointer the format lets a player change. Roll20 sheets
    /// name attributes by their place in `attribs`, which only a holder of the sheet can read:
    /// such a patch is proposed instead.
    pub fn check(&self, model: &str, format: &str, ops: &[Value]) -> Result<(), Refusal> {
        let propose = |why: String| Err(refuse(403, "propose", why));
        let Some(pats) = self.0.get(model).and_then(|m| m.get(format)) else {
            return propose(format!(
                "model {model} has no self-service paths for {format}: propose the patch"
            ));
        };
        let ptrs: Vec<&String> = pats.iter().filter(|p| p.starts_with('/')).collect();
        for op in ops {
            if op["op"] == "test" {
                continue;
            }
            let mut places = vec![s(op, "path")];
            if op["op"] == "move" {
                places.push(s(op, "from"));
            }
            for p in places {
                if p.starts_with("/attribs") {
                    return propose("this server keeps no sheets, so it cannot tell a Roll20 attribute by its place: propose the patch".into());
                }
                if !ptrs.iter().any(|pat| match_pointer(pat, p)) {
                    return Err(refuse(
                        403,
                        "not-writable",
                        format!("{} {p} is not a self-service path of {format}", s(op, "op")),
                    ));
                }
            }
        }
        Ok(())
    }
}

fn parse_pointer(p: &str) -> Vec<String> {
    if p.is_empty() {
        return vec![];
    }
    p.split('/')
        .skip(1)
        .map(|x| x.replace("~1", "/").replace("~0", "~"))
        .collect()
}

/// A JSON Pointer against a pattern where `*` is one segment and `**` anything below
/// (`reference/patch.js: matchPointer`).
pub fn match_pointer(pattern: &str, pointer: &str) -> bool {
    let p = parse_pointer(pattern);
    let q = parse_pointer(pointer);
    for (i, seg) in p.iter().enumerate() {
        if seg == "**" {
            return q.len() >= i;
        }
        if i >= q.len() || (seg != "*" && *seg != q[i]) {
            return false;
        }
    }
    p.len() == q.len()
}

/// Why an `adventure.mark` breaks SPEC §21.2's `seats` rule, whoever sends it: every seat in
/// `body.seats` must read the mark (`to` has `table` or `*`, or that `seat:<id>`), so that each
/// seat's own fold agrees with the master's (`markProblem` in `reference/adventure.js`).
pub fn mark_problem(e: &Value) -> Option<String> {
    if s(e, "type") != "adventure.mark" {
        return None;
    }
    let seats = e["body"]["seats"].as_array()?;
    let to: Vec<&str> = e["to"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if to.iter().any(|t| *t == "*" || *t == "table") {
        return None;
    }
    let missing: Vec<&str> = seats
        .iter()
        .filter_map(Value::as_str)
        .filter(|x| !to.iter().any(|t| t.strip_prefix("seat:") == Some(*x)))
        .collect();
    (!missing.is_empty()).then(|| {
        format!(
            "seats {} are not among the mark's readers",
            missing.join(", ")
        )
    })
}

/// A stub of an entry a reader may not see (SPEC §5.2).
pub fn stub(seq: u64, id: &str, prev: Option<&str>, hash: &str) -> Value {
    json!({ "redacted": true, "seq": seq, "id": id, "prev": prev, "hash": hash })
}
