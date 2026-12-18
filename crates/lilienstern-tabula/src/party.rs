//! One party: its roster (who is master, who sits in which seat), its log and the core of its
//! table. On disk, under `<data>/tabula/<party>/`: `party.json` holds the roster, `log.jsonl`
//! the sequenced entries, one canonical JSON line each, appended as they come.
//!
//! The roster is the master's: whoever creates the party is its master (first come); the master
//! makes seat invitations, a player takes a seat with one and says which character sits there.
//! Every change of the roster is stated in the log by the sequencer as a `party.sync`, so a
//! client takes the seats from the log alone, as SPEC §6 asks.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::canonical::{canonical, entry_hash, sha256_hex};
use crate::core::{refuse, stub, Core, Refusal, SelfService, Who};
use crate::schema::Validator;
use crate::sig::verify_entry;
use crate::{iso, PROTOCOL};

/// An entry's canonical JSON, at most.
pub const MAX_ENTRY: usize = 64 * 1024;
/// A log's entries and bytes, at most.
pub const MAX_ENTRIES: usize = 50_000;
pub const MAX_LOG_BYTES: usize = 64 << 20;
/// A room event carries the entry itself up to this many bytes (SPEC §9.2).
pub const INLINE: usize = 1800;
/// Seats at a table.
pub const MAX_SEATS: usize = 64;
/// Open invitations at once.
pub const MAX_INVITES: usize = 64;
/// Entries in one offline upload.
pub const MAX_BATCH: usize = 200;

/// A logged entry: its text and what reads and stubs need.
#[derive(Debug, Clone)]
pub struct Logged {
    pub seq: u64,
    pub id: String,
    pub hash: String,
    pub prev: Option<String>,
    pub to: Vec<String>,
    pub from_user: Option<String>,
    pub kind: String,
    pub text: String,
}

impl Logged {
    fn of(e: &Value, text: String) -> Logged {
        Logged {
            seq: e["seq"].as_u64().unwrap_or(0),
            id: e["id"].as_str().unwrap_or("").into(),
            hash: e["hash"].as_str().unwrap_or("").into(),
            prev: e["prev"].as_str().map(str::to_string),
            to: e["to"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect(),
            // An app names no user: its entries are its own by the user the sequencer gave it.
            from_user: e["from"]["user"]
                .as_str()
                .or(e["auth"]["user"].as_str().filter(|u| u.starts_with("app:")))
                .map(str::to_string),
            kind: e["type"].as_str().unwrap_or("").into(),
            text,
        }
    }

    /// The entry as `who` may see it: in full or as a stub.
    pub fn for_reader(&self, core: &Core, who: &Who) -> String {
        if core.may_read_kind(&self.to, self.from_user.as_deref(), &self.kind, who) {
            self.text.clone()
        } else {
            stub(self.seq, &self.id, self.prev.as_deref(), &self.hash).to_string()
        }
    }

    /// The room event announcing it (SPEC §9.2): the entry inline when it is small and addressed
    /// to everyone at the table, otherwise a pointer to fetch.
    pub fn announcement(&self) -> Value {
        let mut d = json!({ "seq": self.seq, "id": self.id, "hash": self.hash });
        let open = self.to.iter().any(|t| t == "*" || t == "table");
        if open && self.text.len() <= INLINE {
            if let Ok(v) = serde_json::from_str::<Value>(&self.text) {
                d["entry"] = v;
            }
        }
        d
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RosterSeat {
    pub seat: String,
    pub user: String,
    /// {id, format, rev, name?}
    pub character: Value,
}

#[derive(Debug, Clone)]
pub struct Invite {
    pub seat: String,
    pub hash: String,
    pub expires: u64,
}

/// An app token the master made: an app (the scribe) that may append transcript entries to this
/// party, and read what an app reads, without anyone's own token. The secret is shown once; the
/// server keeps its hash.
#[derive(Debug, Clone)]
pub struct AppGrant {
    pub id: String,
    pub app: String,
    pub scope: Vec<String>,
    pub hash: String,
    pub expires: u64,
    pub label: Option<String>,
}

impl AppGrant {
    fn to_json(&self, with_hash: bool) -> Value {
        let mut v = json!({ "id": self.id, "app": self.app, "scope": self.scope, "expires": iso(self.expires) });
        if let Some(l) = &self.label {
            v["label"] = json!(l);
        }
        if with_hash {
            v["hash"] = json!(self.hash);
            v["expires"] = json!(self.expires);
        }
        v
    }
}

/// The scopes an app token may have.
pub const APP_SCOPES: [&str; 2] = ["transcript:write", "context:read"];
/// App tokens a party has at once.
pub const MAX_APPS: usize = 16;
/// What an app token starts with: `lilapp.<party>.<id>.<secret>`.
pub const APP_PREFIX: &str = "lilapp.";

#[derive(Debug, Clone)]
pub struct Roster {
    pub name: String,
    pub model: String,
    pub ruleset: String,
    pub world: Option<String>,
    pub master: String,
    pub created: u64,
    pub seats: Vec<RosterSeat>,
    pub invites: Vec<Invite>,
    pub apps: Vec<AppGrant>,
    pub next: u64,
}

impl Roster {
    fn to_json(&self) -> Value {
        json!({
            "name": self.name, "model": self.model, "ruleset": self.ruleset, "world": self.world,
            "master": self.master, "created": self.created, "next": self.next,
            "seats": self.seats.iter().map(|s| json!({ "seat": s.seat, "user": s.user, "character": s.character })).collect::<Vec<_>>(),
            "invites": self.invites.iter().map(|i| json!({ "seat": i.seat, "hash": i.hash, "expires": i.expires })).collect::<Vec<_>>(),
            "apps": self.apps.iter().map(|a| a.to_json(true)).collect::<Vec<_>>(),
        })
    }

    pub(crate) fn from_json(v: &Value) -> Option<Roster> {
        Some(Roster {
            name: v["name"].as_str()?.into(),
            model: v["model"].as_str()?.into(),
            ruleset: v["ruleset"].as_str()?.into(),
            world: v["world"].as_str().map(str::to_string),
            master: v["master"].as_str()?.into(),
            created: v["created"].as_u64().unwrap_or(0),
            next: v["next"].as_u64().unwrap_or(1),
            seats: v["seats"]
                .as_array()?
                .iter()
                .filter_map(|s| {
                    Some(RosterSeat {
                        seat: s["seat"].as_str()?.into(),
                        user: s["user"].as_str()?.into(),
                        character: s["character"].clone(),
                    })
                })
                .collect(),
            invites: v["invites"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|i| {
                    Some(Invite {
                        seat: i["seat"].as_str()?.into(),
                        hash: i["hash"].as_str()?.into(),
                        expires: i["expires"].as_u64()?,
                    })
                })
                .collect(),
            apps: v["apps"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| {
                    Some(AppGrant {
                        id: a["id"].as_str()?.into(),
                        app: a["app"].as_str()?.into(),
                        scope: a["scope"]
                            .as_array()?
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect(),
                        hash: a["hash"].as_str()?.into(),
                        expires: a["expires"].as_u64()?,
                        label: a["label"].as_str().map(str::to_string),
                    })
                })
                .collect(),
        })
    }
}

pub struct Party {
    pub id: String,
    pub roster: Roster,
    pub core: Core,
    pub log: Vec<Logged>,
    pub ids: HashMap<String, usize>,
    pub bytes: usize,
    /// The party's realtime room (game `tabula`), while it is open.
    pub room: Option<String>,
    pub dir: Option<PathBuf>,
    /// When it was last used (ms), to let idle parties leave memory.
    pub used: u64,
}

/// The outcome of an append.
pub struct Appended {
    pub status: u16,
    /// The entry as the caller may see it.
    pub text: String,
    pub duplicate: bool,
    /// Entries added to the log (to announce).
    pub fresh: Vec<Logged>,
}

/// When the sequencer logged an entry (its `auth.at`), from the entry's text.
fn logged_at(text: &str) -> Option<String> {
    crate::json::parse(text).ok()?["auth"]["at"]
        .as_str()
        .map(str::to_string)
}

/// A party's `(rev, last)` from the end of its `log.jsonl` (the last whole line), without reading
/// the rest: what `GET /parties` lists for each party it does not hold in memory. A log that is
/// empty or missing is `(0, None)`.
pub fn last_on_disk(dir: &Path) -> Option<(u64, Option<String>)> {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = fs::File::open(dir.join("log.jsonl")) else {
        return Some((0, None));
    };
    let len = f.metadata().ok()?.len();
    // The last entry is at most MAX_ENTRY bytes, and a line cut short by a crash may follow it.
    let take = len.min(2 * MAX_ENTRY as u64 + 2);
    f.seek(SeekFrom::Start(len - take)).ok()?;
    let mut buf = Vec::with_capacity(take as usize);
    f.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    // Whole lines end with a newline; what follows the last one was cut short.
    let whole = &text[..text.rfind('\n').map_or(0, |i| i + 1)];
    let line = whole.trim_end_matches('\n').rsplit('\n').next()?;
    if line.is_empty() {
        return Some((0, None));
    }
    let e = crate::json::parse(line).ok()?;
    Some((
        e["seq"].as_u64().unwrap_or(0),
        e["auth"]["at"].as_str().map(str::to_string),
    ))
}

fn sender_fields_only(e: &Value) -> bool {
    ["seq", "prev", "auth", "hash"]
        .iter()
        .all(|k| e.get(*k).is_none())
}

impl Party {
    /// A new party with `master` at its head; the first entry states it (`party.sync`).
    #[allow(clippy::too_many_arguments)]
    pub fn create(
        id: &str,
        name: &str,
        model: &str,
        ruleset: &str,
        world: Option<String>,
        master: &str,
        now: u64,
        dir: Option<PathBuf>,
        v: &Validator,
    ) -> Result<(Party, Logged), Refusal> {
        let mut p = Party {
            id: id.into(),
            roster: Roster {
                name: name.into(),
                model: model.into(),
                ruleset: ruleset.into(),
                world,
                master: master.into(),
                created: now,
                seats: vec![],
                invites: vec![],
                apps: vec![],
                next: 1,
            },
            core: Core::new(id),
            log: vec![],
            ids: HashMap::new(),
            bytes: 0,
            room: None,
            dir,
            used: now,
        };
        if let Some(d) = &p.dir {
            fs::create_dir_all(d).map_err(|e| refuse(500, "disk", e.to_string()))?;
        }
        p.save_roster()?;
        let l = p.sync(now, v)?;
        Ok((p, l))
    }

    /// A party from disk. The log is read while its lines parse and chain; a line cut short by
    /// a crash (the last) is cut off the file.
    pub fn load(dir: &Path, id: &str, now: u64) -> Option<Party> {
        let roster: Value =
            crate::json::parse(&fs::read_to_string(dir.join("party.json")).ok()?).ok()?;
        let mut p = Party {
            id: id.into(),
            roster: Roster::from_json(&roster)?,
            core: Core::new(id),
            log: vec![],
            ids: HashMap::new(),
            bytes: 0,
            room: None,
            dir: Some(dir.to_path_buf()),
            used: now,
        };
        let path = dir.join("log.jsonl");
        let mut good = 0u64;
        let mut total = 0u64;
        if let Ok(f) = fs::File::open(&path) {
            total = f.metadata().map_or(0, |m| m.len());
            let mut r = BufReader::new(f);
            let mut line = String::new();
            loop {
                line.clear();
                match r.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                if !line.ends_with('\n') {
                    break;
                }
                let text = line.trim_end_matches('\n');
                let Ok(e) = crate::json::parse(text) else {
                    break;
                };
                let seq = p.core.rev + 1;
                if e["seq"].as_u64() != Some(seq)
                    || e["prev"].as_str().map(str::to_string) != p.core.head
                    || e["hash"].as_str() != Some(entry_hash(&e).as_str())
                {
                    eprintln!("tabula {id}: the log stops chaining at {seq}");
                    break;
                }
                if let Err(r) = p.core.fold(&e) {
                    // Logged entries stand: the check was made when they were appended.
                    eprintln!("tabula {id}: entry {seq} folds with an error: {}", r.why);
                    p.core.rev = seq;
                    p.core.head = e["hash"].as_str().map(str::to_string);
                }
                p.push(Logged::of(&e, text.to_string()));
                good += line.len() as u64;
            }
        }
        if good < total {
            eprintln!("tabula {id}: cutting {} bytes off the log", total - good);
            if let Ok(f) = OpenOptions::new().write(true).open(&path) {
                let _ = f.set_len(good);
            }
        }
        Some(p)
    }

    fn push(&mut self, l: Logged) {
        self.bytes += l.text.len() + 1;
        self.ids.insert(l.id.clone(), self.log.len());
        self.log.push(l);
    }

    fn save_roster(&self) -> Result<(), Refusal> {
        let Some(d) = &self.dir else { return Ok(()) };
        let tmp = d.join("party.json.tmp");
        fs::write(&tmp, self.roster.to_json().to_string())
            .and_then(|_| fs::rename(&tmp, d.join("party.json")))
            .map_err(|e| refuse(500, "disk", format!("could not save the roster: {e}")))
    }

    fn write_line(&self, text: &str) -> Result<(), Refusal> {
        let Some(d) = &self.dir else { return Ok(()) };
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(d.join("log.jsonl"))
            .map_err(|e| refuse(500, "disk", e.to_string()))?;
        // One write per entry, as the rooms' logs are written (store.rs): a crash of the process
        // loses nothing written; a line cut short by a crash of the machine is dropped at load.
        f.write_all(format!("{text}\n").as_bytes())
            .map_err(|e| refuse(500, "disk", format!("could not keep the entry: {e}")))
    }

    pub fn who(&self, user: &str) -> Who {
        self.core.who(user)
    }

    pub fn rev(&self) -> u64 {
        self.core.rev
    }

    /// Sequences `e` (the sender's fields) as `who`, after it passed every check, on `core`
    /// (a trial copy with the entry folded); keeps it and makes `core` the party's.
    fn seal_and_keep(
        &mut self,
        e: Value,
        auth: Value,
        trial: Option<Core>,
    ) -> Result<Logged, Refusal> {
        let mut m: Map<String, Value> = match e {
            Value::Object(m) => m,
            _ => return Err(refuse(400, "invalid", "an entry is an object")),
        };
        let seq = self.core.rev + 1;
        m.insert("seq".into(), json!(seq));
        m.insert("prev".into(), json!(self.core.head));
        m.insert("auth".into(), auth);
        let mut e = Value::Object(m);
        let h = entry_hash(&e);
        e["hash"] = json!(h);
        let mut core = match trial {
            Some(c) => c,
            None => self.core.clone(),
        };
        core.fold(&e)?;
        let text = canonical(&e);
        if self.log.len() >= MAX_ENTRIES || self.bytes + text.len() > MAX_LOG_BYTES {
            return Err(refuse(507, "full", "this party's log is full"));
        }
        self.write_line(&text)?;
        self.core = core;
        let l = Logged::of(&e, text);
        self.push(l.clone());
        Ok(l)
    }

    /// An entry in the sequencer's own voice (`party.sync`, the reject of a conflict).
    fn own(
        &mut self,
        kind: &str,
        body: Value,
        to: &[&str],
        now: u64,
        v: &Validator,
    ) -> Result<Logged, Refusal> {
        let mut id = format!("lil-{}-{}", self.core.rev + 1, kind.replace('.', "-"));
        while self.ids.contains_key(&id) {
            id.push('x');
        }
        let e = json!({
            "v": PROTOCOL, "id": id, "party": self.id, "type": kind, "mode": "commit",
            "from": { "role": "aotm" }, "to": to, "at": { "real": iso(now) }, "body": body,
        });
        let problems = v.entry(&e);
        if let Some(p) = problems.first() {
            return Err(refuse(422, "schema", format!("{} {}", p.path, p.message)));
        }
        let auth =
            json!({ "by": "lilienstern", "user": "lilienstern", "role": "aotm", "at": iso(now) });
        self.seal_and_keep(e, auth, None)
    }

    /// States the roster in the log.
    fn sync(&mut self, now: u64, v: &Validator) -> Result<Logged, Refusal> {
        let r = &self.roster;
        let mut party = json!({ "name": r.name, "ruleset": r.ruleset, "model": r.model });
        if let Some(w) = &r.world {
            party["world"] = json!(w);
        }
        let seats: Vec<Value> = r
            .seats
            .iter()
            .map(|s| {
                let mut c = s.character.clone();
                if let Some(rev) = c["id"]
                    .as_str()
                    .and_then(|id| self.core.characters.get(id))
                    .map(|c| c.rev)
                {
                    c["rev"] = json!(rev.max(c["rev"].as_u64().unwrap_or(0)));
                }
                json!({ "seat": s.seat, "user": s.user, "character": c })
            })
            .collect();
        let body = json!({ "party": party, "master": { "user": r.master }, "seats": seats });
        self.own("party.sync", body, &["*"], now, v)
    }

    /// POST log: one entry from `user` (SPEC §5.3).
    pub fn append(
        &mut self,
        e: Value,
        user: &str,
        if_head: Option<&Value>,
        now: u64,
        v: &Validator,
        ss: &SelfService,
    ) -> Result<Appended, Refusal> {
        let who = self.who(user);
        self.append_as(e, who, if_head, now, v, ss, false)
    }

    /// POST log by a caller already known (an app, by its token).
    #[allow(clippy::too_many_arguments)]
    pub fn append_who(
        &mut self,
        e: Value,
        who: Who,
        if_head: Option<&Value>,
        now: u64,
        v: &Validator,
        ss: &SelfService,
    ) -> Result<Appended, Refusal> {
        self.append_as(e, who, if_head, now, v, ss, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn append_as(
        &mut self,
        e: Value,
        who: Who,
        if_head: Option<&Value>,
        now: u64,
        v: &Validator,
        ss: &SelfService,
        provisional: bool,
    ) -> Result<Appended, Refusal> {
        if !e.is_object() {
            return Err(refuse(400, "invalid", "an entry is an object"));
        }
        if !sender_fields_only(&e) {
            return Err(refuse(
                400,
                "invalid",
                "the sender does not write seq, prev, auth or hash",
            ));
        }
        let problems = v.entry(&e);
        if !problems.is_empty() {
            let why: Vec<String> = problems
                .iter()
                .take(3)
                .map(|p| {
                    format!(
                        "{} {}",
                        if p.path.is_empty() { "/" } else { &p.path },
                        p.message
                    )
                })
                .collect();
            return Err(refuse(422, "schema", why.join("; ")));
        }
        if canonical(&e).len() > MAX_ENTRY {
            return Err(refuse(
                413,
                "size",
                format!("an entry is at most {MAX_ENTRY} bytes"),
            ));
        }
        let id = e["id"].as_str().unwrap_or("");
        if let Some(&i) = self.ids.get(id) {
            let l = &self.log[i];
            return Ok(Appended {
                status: 200,
                text: l.for_reader(&self.core, &who),
                duplicate: true,
                fresh: vec![],
            });
        }
        if let Some(h) = if_head {
            if h.as_str().map(str::to_string) != self.core.head {
                return Err(refuse(409, "head", "the log moved on"));
            }
        }
        self.core.may_append(&e, &who, ss)?;
        let mut auth = json!({ "by": "lilienstern", "user": who.user, "role": who.role });
        if let Some(seat) = e["from"]["seat"].as_str() {
            auth["seat"] = json!(seat);
        }
        auth["at"] = json!(iso(now));
        if provisional {
            auth["provisional"] = json!(true);
        }
        let l = self.seal_and_keep(e, auth, None)?;
        Ok(Appended {
            status: 201,
            text: l.text.clone(),
            duplicate: false,
            fresh: vec![l],
        })
    }

    /// POST log/batch: what the master's client made while it could not reach the sequencer
    /// (SPEC §9.4). Each entry must be signed by a device key its sender published in the log;
    /// each is checked as if just sent; one that no longer holds becomes a `reject` (conflict).
    pub fn batch(
        &mut self,
        entries: &[Value],
        user: &str,
        now: u64,
        v: &Validator,
        ss: &SelfService,
    ) -> Result<(Value, Vec<Logged>), Refusal> {
        if self.who(user).role != "master" {
            return Err(refuse(
                403,
                "forbidden",
                "only the master uploads offline entries",
            ));
        }
        if entries.len() > MAX_BATCH {
            return Err(refuse(
                413,
                "size",
                format!("at most {MAX_BATCH} entries at once"),
            ));
        }
        let mut results = vec![];
        let mut fresh = vec![];
        for raw in entries {
            let id = raw["id"].as_str().unwrap_or("").to_string();
            let from_user = raw["from"]["user"].as_str().unwrap_or("").to_string();
            let kid = raw["sig"]["kid"].as_str().unwrap_or("");
            let key = self
                .core
                .keys
                .get(&from_user)
                .and_then(|ks| ks.iter().find(|k| k["kid"] == kid))
                .cloned();
            let signed = key
                .as_ref()
                .is_some_and(|k| verify_entry(raw, k["ecdsa"].as_str().unwrap_or("")));
            if !signed {
                results.push(
                    json!({ "id": id, "status": "refused", "why": "bad or unknown signature" }),
                );
                continue;
            }
            if let Some(&i) = self.ids.get(&id) {
                results.push(json!({ "id": id, "status": "duplicate", "seq": self.log[i].seq }));
                continue;
            }
            let who = self.who(&from_user);
            match self.append_as(raw.clone(), who, None, now, v, ss, true) {
                Ok(a) => {
                    let seq = a.fresh.first().map_or(0, |l| l.seq);
                    fresh.extend(a.fresh);
                    results.push(json!({ "id": id, "status": "appended", "seq": seq }));
                }
                Err(r) => {
                    let why: String = r.why.chars().take(4000).collect();
                    let body = json!({ "ref": id, "code": "conflict", "why": why });
                    let j = self.own("reject", body, &["table"], now, v)?;
                    results.push(
                        json!({ "id": id, "status": "conflict", "why": r.why, "reject": j.seq }),
                    );
                    fresh.push(j);
                }
            }
        }
        Ok((
            json!({ "results": results, "head": self.core.head, "rev": self.core.rev }),
            fresh,
        ))
    }

    /// GET log?after=N&limit=L: `{head, rev, entries}` as `who` may see them.
    pub fn read(&self, who: &Who, after: u64, limit: usize) -> String {
        let from = (after as usize).min(self.log.len());
        let to = (from + limit).min(self.log.len());
        let entries: Vec<String> = self.log[from..to]
            .iter()
            .map(|l| l.for_reader(&self.core, who))
            .collect();
        format!(
            "{{\"head\":{},\"rev\":{},\"entries\":[{}]}}",
            json!(self.core.head),
            self.core.rev,
            entries.join(",")
        )
    }

    /// One entry by its seq (the pointer of a room event).
    pub fn entry(&self, who: &Who, seq: u64) -> Option<String> {
        let l = self.log.get((seq as usize).checked_sub(1)?)?;
        Some(l.for_reader(&self.core, who))
    }

    /// The log's length and when its last entry was logged (`auth.at`, the sequencer's time).
    pub fn last_activity(&self) -> (u64, Option<String>) {
        let at = self.log.last().and_then(|l| logged_at(&l.text));
        (self.core.rev, at)
    }

    /// What a member sees of the party.
    pub fn summary(&self, who: &Who) -> Value {
        let r = &self.roster;
        json!({
            "id": self.id, "name": r.name, "model": r.model, "ruleset": r.ruleset, "world": r.world,
            "master": r.master, "seats": r.seats.iter().map(|s| json!({ "seat": s.seat, "user": s.user, "character": s.character })).collect::<Vec<_>>(),
            "rev": self.core.rev, "head": self.core.head, "room": self.room, "sequencer": "lilienstern",
            "you": { "user": who.user, "role": who.role, "seats": who.seats },
            "invites": if who.role == "master" { json!(r.invites.iter().map(|i| json!({ "seat": i.seat, "expires": i.expires })).collect::<Vec<_>>()) } else { Value::Null },
            "apps": if who.role == "master" { json!(r.apps.iter().map(|a| a.to_json(false)).collect::<Vec<_>>()) } else { Value::Null },
        })
    }

    // ------------------------------------------------------------------------- app tokens

    /// (Master) An app token for this party: `{app, scope?, ttl?, label?}`. The token
    /// (`lilapp.<party>.<id>.<secret>`) is shown once; the server keeps its hash.
    pub fn grant_app(
        &mut self,
        user: &str,
        b: &Value,
        id: &str,
        secret: &str,
        now: u64,
    ) -> Result<Value, Refusal> {
        if self.roster.master != user {
            return Err(refuse(403, "forbidden", "only the master makes app tokens"));
        }
        let app = b["app"].as_str().unwrap_or("");
        let app_ok = !app.is_empty()
            && app.len() <= 64
            && app
                .bytes()
                .next()
                .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            && app
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'.' || c == b'-');
        if !app_ok {
            return Err(refuse(
                400,
                "invalid",
                "app is the app's name: lower-case letters, digits, . and - (\"scribe\")",
            ));
        }
        let scope: Vec<String> = match b.get("scope") {
            None | Some(Value::Null) => APP_SCOPES.iter().map(|s| s.to_string()).collect(),
            Some(Value::Array(a)) => {
                let mut out: Vec<String> = vec![];
                for x in a {
                    match x.as_str() {
                        Some(s) if APP_SCOPES.contains(&s) => {
                            if !out.iter().any(|o| o == s) {
                                out.push(s.into())
                            }
                        }
                        _ => {
                            return Err(refuse(
                                400,
                                "invalid",
                                format!("a scope is one of {}", APP_SCOPES.join(", ")),
                            ))
                        }
                    }
                }
                out
            }
            _ => return Err(refuse(400, "invalid", "scope is a list")),
        };
        if scope.is_empty() {
            return Err(refuse(400, "invalid", "an app token needs a scope"));
        }
        self.roster.apps.retain(|a| a.expires > now);
        if self.roster.apps.len() >= MAX_APPS {
            return Err(refuse(429, "limit", "too many app tokens: revoke one"));
        }
        let ttl = b["ttl"]
            .as_u64()
            .unwrap_or(12 * 3600)
            .clamp(60, 30 * 86_400);
        let expires = now + ttl * 1000;
        let label = b["label"]
            .as_str()
            .map(|l| l.chars().take(120).collect::<String>());
        let g = AppGrant {
            id: id.into(),
            app: app.into(),
            scope,
            hash: sha256_hex(secret.as_bytes()),
            expires,
            label,
        };
        let mut out = g.to_json(false);
        out["token"] = json!(format!("{APP_PREFIX}{}.{id}.{secret}", self.id));
        self.roster.apps.push(g);
        self.save_roster()?;
        Ok(out)
    }

    /// (Master) Revokes an app token at once.
    pub fn revoke_app(&mut self, user: &str, id: &str) -> Result<Value, Refusal> {
        if self.roster.master != user {
            return Err(refuse(
                403,
                "forbidden",
                "only the master revokes app tokens",
            ));
        }
        let n = self.roster.apps.len();
        self.roster.apps.retain(|a| a.id != id);
        if self.roster.apps.len() == n {
            return Err(refuse(404, "missing", "no such app token"));
        }
        self.save_roster()?;
        Ok(json!({ "revoked": id }))
    }

    /// The app a token's grant id and secret name, while it is good.
    pub fn app_who(&self, id: &str, secret: &str, now: u64) -> Option<Who> {
        let h = sha256_hex(secret.as_bytes());
        self.roster
            .apps
            .iter()
            .find(|a| a.id == id && a.expires > now && crate::canonical::same(&a.hash, &h))
            .map(|a| Who::app(&a.id, &a.app, &a.scope))
    }

    // ------------------------------------------------------------------------- the roster

    /// (Master) An invitation to a seat: the code (`<party>~<secret>`) is shown once.
    pub fn invite(
        &mut self,
        user: &str,
        seat: Option<&str>,
        ttl_secs: u64,
        secret: &str,
        now: u64,
    ) -> Result<Value, Refusal> {
        if self.roster.master != user {
            return Err(refuse(403, "forbidden", "only the master invites"));
        }
        self.roster.invites.retain(|i| i.expires > now);
        if self.roster.invites.len() >= MAX_INVITES {
            return Err(refuse(429, "limit", "too many open invitations"));
        }
        if self.roster.seats.len() >= MAX_SEATS {
            return Err(refuse(409, "full", "the table is full"));
        }
        let seat = match seat {
            Some(s) => {
                if !crate::seat_ok(s) {
                    return Err(refuse(
                        400,
                        "invalid",
                        "a seat is lower-case letters, digits, _ and -",
                    ));
                }
                if self.roster.seats.iter().any(|x| x.seat == s) {
                    return Err(refuse(409, "taken", format!("seat {s} is taken")));
                }
                s.to_string()
            }
            None => loop {
                let s = format!("s{}", self.roster.next);
                self.roster.next += 1;
                if !self.roster.seats.iter().any(|x| x.seat == s)
                    && !self.roster.invites.iter().any(|x| x.seat == s)
                {
                    break s;
                }
            },
        };
        let expires = now + ttl_secs.clamp(60, 30 * 86_400) * 1000;
        self.roster.invites.retain(|i| i.seat != seat);
        self.roster.invites.push(Invite {
            seat: seat.clone(),
            hash: sha256_hex(secret.as_bytes()),
            expires,
        });
        self.save_roster()?;
        Ok(
            json!({ "seat": seat, "invite": format!("{}~{secret}", self.id), "expires": iso(expires) }),
        )
    }

    fn check_character(c: &Value) -> Result<Value, Refusal> {
        let id = c["id"].as_str().unwrap_or("");
        let fmt = c["format"].as_str().unwrap_or("");
        if !crate::id_ok(id) || fmt.is_empty() || fmt.chars().count() > 120 || !c["rev"].is_u64() {
            return Err(refuse(
                422,
                "invalid",
                "a character is {id, format, rev, name?}",
            ));
        }
        let mut out = json!({ "id": id, "format": fmt, "rev": c["rev"] });
        if let Some(n) = c["name"].as_str() {
            out["name"] = json!(n.chars().take(300).collect::<String>());
        }
        Ok(out)
    }

    /// A player takes the seat an invitation names, with a character.
    pub fn take_seat(
        &mut self,
        user: &str,
        secret: &str,
        character: &Value,
        now: u64,
        v: &Validator,
    ) -> Result<(Value, Logged), Refusal> {
        if user == self.roster.master {
            return Err(refuse(409, "master", "the master holds no seat"));
        }
        let c = Self::check_character(character)?;
        let h = sha256_hex(secret.as_bytes());
        let Some(i) = self
            .roster
            .invites
            .iter()
            .position(|x| x.hash == h && x.expires > now)
        else {
            return Err(refuse(
                403,
                "invite",
                "no such invitation (or it has expired)",
            ));
        };
        if self
            .roster
            .seats
            .iter()
            .any(|s| s.character["id"] == c["id"])
        {
            return Err(refuse(
                409,
                "taken",
                "that character already sits at this table",
            ));
        }
        let inv = self.roster.invites.remove(i);
        self.roster.seats.push(RosterSeat {
            seat: inv.seat.clone(),
            user: user.into(),
            character: c,
        });
        self.save_roster()?;
        let l = self.sync(now, v)?;
        Ok((json!({ "seat": inv.seat }), l))
    }

    /// The seat's player (or the master) says which character sits there.
    pub fn set_character(
        &mut self,
        user: &str,
        seat: &str,
        character: &Value,
        now: u64,
        v: &Validator,
    ) -> Result<Logged, Refusal> {
        let c = Self::check_character(character)?;
        let master = self.roster.master == user;
        if self
            .roster
            .seats
            .iter()
            .any(|s| s.seat != seat && s.character["id"] == c["id"])
        {
            return Err(refuse(
                409,
                "taken",
                "that character already sits at this table",
            ));
        }
        let s = self
            .roster
            .seats
            .iter_mut()
            .find(|s| s.seat == seat)
            .ok_or_else(|| refuse(404, "missing", "no such seat"))?;
        if s.user != user && !master {
            return Err(refuse(403, "forbidden", "not your seat"));
        }
        s.character = c;
        self.save_roster()?;
        self.sync(now, v)
    }

    /// The master frees a seat, or its player leaves it.
    pub fn leave_seat(
        &mut self,
        user: &str,
        seat: &str,
        now: u64,
        v: &Validator,
    ) -> Result<Logged, Refusal> {
        let i = self
            .roster
            .seats
            .iter()
            .position(|s| s.seat == seat)
            .ok_or_else(|| refuse(404, "missing", "no such seat"))?;
        if self.roster.seats[i].user != user && self.roster.master != user {
            return Err(refuse(403, "forbidden", "not your seat"));
        }
        self.roster.seats.remove(i);
        self.save_roster()?;
        self.sync(now, v)
    }
}
