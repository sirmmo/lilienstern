//! The sequencer end to end, without a network: parties, seats, appends, authority, visibility,
//! idempotency, conflicts, offline uploads, and logs that survive a restart.

use std::path::PathBuf;

use p256::ecdsa::signature::Signer;
use p256::ecdsa::SigningKey;
use serde_json::{json, Value};

use crate::canonical::entry_hash;
use crate::service::Tabula;
use crate::sig::signed_part;

const NOW: u64 = 1_797_336_000_000;

fn call(t: &mut Tabula, method: &str, path: &str, user: &str, body: Value) -> (u16, Value) {
    let (path, q) = path.split_once('?').unwrap_or((path, ""));
    let b = if body.is_null() {
        vec![]
    } else {
        body.to_string().into_bytes()
    };
    let r = t.handle(method, path, q, Some(user), &b, NOW);
    (
        r.status,
        serde_json::from_str(&r.body).unwrap_or(Value::Null),
    )
}

fn entry(
    pid: &str,
    id: &str,
    kind: &str,
    mode: &str,
    from: Value,
    to: Value,
    body: Value,
) -> Value {
    json!({ "v": "tabula/0.1", "id": id, "party": pid, "type": kind, "mode": mode, "from": from, "to": to,
            "at": { "real": "2026-12-15T10:00:00.000Z" }, "body": body })
}

/// A party with mira as master and ana in seat s1 (character c1, a Foundry dnd5e sheet).
fn table(t: &mut Tabula) -> String {
    let (s, r) = call(
        t,
        "POST",
        "/parties",
        "mira",
        json!({ "name": "Ashvale", "model": "dnd-5.2", "ruleset": "dnd5e" }),
    );
    assert_eq!(s, 201, "{r}");
    let pid = r["party"]["id"].as_str().unwrap().to_string();
    assert_eq!(r["entry"]["type"], "party.sync");
    assert_eq!(r["entry"]["auth"]["by"], "lilienstern");
    let (s, inv) = call(
        t,
        "POST",
        &format!("/parties/{pid}/invites"),
        "mira",
        json!({}),
    );
    assert_eq!(s, 201, "{inv}");
    assert_eq!(inv["seat"], "s1");
    let (s, r) = call(
        t,
        "POST",
        &format!("/parties/{pid}/seats"),
        "ana",
        json!({ "invite": inv["invite"], "character": { "id": "c1", "format": "foundry:dnd5e", "rev": 0, "name": "Brannoc" } }),
    );
    assert_eq!(s, 201, "{r}");
    assert_eq!(r["seat"], "s1");
    // The invitation is spent.
    let (s, _) = call(
        t,
        "POST",
        &format!("/parties/{pid}/seats"),
        "bo",
        json!({ "invite": inv["invite"], "character": { "id": "c2", "format": "foundry:dnd5e", "rev": 0 } }),
    );
    assert_eq!(s, 403);
    pid
}

fn master() -> Value {
    json!({ "role": "master", "user": "mira" })
}
fn ana() -> Value {
    json!({ "role": "player", "user": "ana", "seat": "s1" })
}

fn post(t: &mut Tabula, pid: &str, user: &str, e: Value) -> (u16, Value) {
    call(
        t,
        "POST",
        &format!("/parties/{pid}/log"),
        user,
        json!({ "entry": e }),
    )
}

fn log(t: &mut Tabula, pid: &str, user: &str) -> Value {
    call(
        t,
        "GET",
        &format!("/parties/{pid}/log?after=0"),
        user,
        Value::Null,
    )
    .1
}

fn chain_ok(entries: &[Value]) {
    let mut prev = Value::Null;
    for (i, e) in entries.iter().enumerate() {
        assert_eq!(e["seq"], json!(i + 1));
        assert_eq!(e["prev"], prev, "prev at {}", i + 1);
        if e.get("redacted").is_none() {
            assert_eq!(
                e["hash"].as_str().unwrap(),
                entry_hash(e),
                "hash at {}",
                i + 1
            );
        }
        prev = e["hash"].clone();
    }
}

#[test]
fn iso_dates() {
    assert_eq!(crate::iso(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(crate::iso(1_797_336_123_456), "2026-12-15T12:02:03.456Z");
    assert_eq!(crate::iso(951_782_400_000), "2000-02-29T00:00:00.000Z");
}

#[test]
fn a_downtime_round() {
    let mut t = Tabula::new(None);
    let pid = table(&mut t);
    // Unknown users are not at the table.
    assert_eq!(
        call(
            &mut t,
            "GET",
            &format!("/parties/{pid}"),
            "eve",
            Value::Null
        )
        .0,
        403
    );
    assert_eq!(
        t.handle("GET", &format!("/parties/{pid}"), "", None, b"", NOW)
            .status,
        401
    );
    let (s, r) = call(
        &mut t,
        "GET",
        &format!("/parties/{pid}"),
        "ana",
        Value::Null,
    );
    assert_eq!(
        (s, r["you"]["role"].clone(), r["seats"][0]["user"].clone()),
        (200, json!("player"), json!("ana"))
    );

    let adv = entry(
        &pid,
        "m-1",
        "time.advance",
        "commit",
        master(),
        json!(["*"]),
        json!({ "by": [{ "unit": "day", "n": 7 }] }),
    );
    let (s, r) = post(&mut t, &pid, "mira", adv.clone());
    assert_eq!(s, 201, "{r}");
    assert_eq!(
        (
            r["entry"]["seq"].clone(),
            r["entry"]["auth"]["role"].clone()
        ),
        (json!(3), json!("master"))
    );
    // Idempotent: the same id gives the logged entry back and changes nothing.
    let (s, again) = post(&mut t, &pid, "mira", adv);
    assert_eq!(
        (
            s,
            again["duplicate"].clone(),
            again["entry"]["hash"].clone()
        ),
        (200, json!(true), r["entry"]["hash"].clone())
    );

    // A player proposes time; may not commit it.
    let e = entry(
        &pid,
        "a-1",
        "time.advance",
        "commit",
        ana(),
        json!(["*"]),
        json!({ "by": [{ "unit": "day", "n": 1 }] }),
    );
    let (s, r) = post(&mut t, &pid, "ana", e);
    assert_eq!((s, r["code"].clone()), (403, json!("propose")));
    // Nor speak as someone else.
    let e = entry(
        &pid,
        "a-2",
        "time.advance",
        "propose",
        master(),
        json!(["*"]),
        json!({ "by": [{ "unit": "day", "n": 1 }] }),
    );
    assert_eq!(post(&mut t, &pid, "ana", e).1["code"], "identity");

    // The holding: attached by the master; ana proposes an order; the master accepts it.
    let attach = json!({ "holding": { "id": "h1", "type": "bastion", "name": "Ashvale Keep", "engine": "openbastion/1",
        "package": { "id": "openbastion", "version": "0.1.0" }, "owners": ["party"], "init": { "seed": "ashvale" } } });
    assert_eq!(
        post(
            &mut t,
            &pid,
            "mira",
            entry(
                &pid,
                "m-2",
                "holding.attach",
                "commit",
                master(),
                json!(["table"]),
                attach
            )
        )
        .0,
        201
    );
    let order = entry(
        &pid,
        "a-3",
        "holding.order",
        "propose",
        ana(),
        json!(["table"]),
        json!({ "holding": "h1", "order": { "op": "order", "fid": "f2", "order": "craft" } }),
    );
    assert_eq!(post(&mut t, &pid, "ana", order).0, 201);
    let acc = |id: &str, r: &str| {
        entry(
            &pid,
            id,
            "accept",
            "commit",
            master(),
            json!(["table"]),
            json!({ "ref": r }),
        )
    };
    assert_eq!(
        post(&mut t, &pid, "ana", acc("a-4", "a-3")).1["code"],
        "identity"
    );
    assert_eq!(post(&mut t, &pid, "mira", acc("m-3", "nope")).0, 403);
    assert_eq!(post(&mut t, &pid, "mira", acc("m-4", "a-3")).0, 201);
    // A second accept of the same proposal: it is no longer open.
    assert_eq!(post(&mut t, &pid, "mira", acc("m-5", "a-3")).0, 403);
    // Orders to a holding nobody attached are refused by the fold.
    let bad = entry(
        &pid,
        "m-6",
        "holding.order",
        "commit",
        master(),
        json!(["table"]),
        json!({ "holding": "h9", "order": { "op": "x" } }),
    );
    assert_eq!(post(&mut t, &pid, "mira", bad).0, 422);

    // A transfer to ana's character, and the patch that writes it to her sheet: she proposes it
    // (adding items is not a self-service path), the master accepts, the revision moves.
    let tr = entry(
        &pid,
        "m-7",
        "resource.transfer",
        "commit",
        master(),
        json!(["table"]),
        json!({ "from": { "holding": "h1" }, "to": { "character": "c1" }, "items": [{ "kind": "item", "id": "potion-of-healing", "name": "Potion of Healing", "qty": 1 }] }),
    );
    assert_eq!(post(&mut t, &pid, "mira", tr).0, 201);
    let patch = |id: &str, mode: &str, rev: u64, path: &str| {
        let mut e = entry(
            &pid,
            id,
            "character.patch",
            mode,
            ana(),
            json!(["master", "seat:s1"]),
            json!({ "character": "c1", "format": "foundry:dnd5e", "base": { "rev": rev }, "ops": [{ "op": "add", "path": path, "value": 1 }] }),
        );
        e["causes"] = json!(["m-7"]);
        e
    };
    assert_eq!(
        post(&mut t, &pid, "ana", patch("a-5", "commit", 0, "/items/-")).1["code"],
        "not-writable"
    );
    assert_eq!(
        post(&mut t, &pid, "ana", patch("a-6", "propose", 0, "/items/-")).0,
        201
    );
    assert_eq!(post(&mut t, &pid, "mira", acc("m-8", "a-6")).0, 201);
    // Her hit points are hers to change (self-service), against the current revision only.
    let (s, r) = post(
        &mut t,
        &pid,
        "ana",
        patch("a-7", "commit", 0, "/system/attributes/hp/value"),
    );
    assert_eq!((s, r["code"].clone()), (409, json!("conflict")));
    assert_eq!(
        post(
            &mut t,
            &pid,
            "ana",
            patch("a-8", "commit", 1, "/system/attributes/hp/value")
        )
        .0,
        201
    );

    // ifHead: a stale head is a 409 with the current one.
    let (_, l) = call(
        &mut t,
        "GET",
        &format!("/parties/{pid}/log?after=0"),
        "mira",
        Value::Null,
    );
    let head = l["head"].clone();
    let e = entry(
        &pid,
        "m-9",
        "session.end",
        "commit",
        master(),
        json!(["*"]),
        json!({ "number": 1 }),
    );
    let (s, r) = call(
        &mut t,
        "POST",
        &format!("/parties/{pid}/log"),
        "mira",
        json!({ "entry": e, "ifHead": "0".repeat(64) }),
    );
    assert_eq!((s, r["head"].clone()), (409, head.clone()));
    let (s, _) = call(
        &mut t,
        "POST",
        &format!("/parties/{pid}/log"),
        "mira",
        json!({ "entry": e, "ifHead": head }),
    );
    assert_eq!(s, 201);

    // Handouts: one for some readers only must be sealed; the server keeps no plaintext secrets.
    let note = entry(
        &pid,
        "m-10",
        "handout.send",
        "commit",
        master(),
        json!(["master", "seat:s1"]),
        json!({ "title": "A note", "public": { "text": "the vault code is 4-2-7" } }),
    );
    assert_eq!(post(&mut t, &pid, "mira", note).1["code"], "sealed");

    // Visibility: bo is not at the table; ana sees stubs of what is not hers.
    let theirs = entry(
        &pid,
        "m-11",
        "event.raise",
        "commit",
        master(),
        json!(["master"]),
        json!({ "event": "omen", "text": "for the master only" }),
    );
    assert_eq!(post(&mut t, &pid, "mira", theirs).0, 201);
    let mine = log(&mut t, &pid, "ana");
    let all = log(&mut t, &pid, "mira");
    let entries = all["entries"].as_array().unwrap();
    chain_ok(entries);
    chain_ok(mine["entries"].as_array().unwrap());
    let last = mine["entries"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["redacted"], true);
    assert!(last.get("body").is_none());
    assert_eq!(all["rev"], json!(entries.len()));
    // Bad envelopes and sequencer fields from a sender are refused.
    let mut e = entry(
        &pid,
        "m-12",
        "time.advance",
        "commit",
        master(),
        json!(["*"]),
        json!({ "by": [] }),
    );
    assert_eq!(post(&mut t, &pid, "mira", e.clone()).1["code"], "schema");
    e["body"] = json!({ "by": [{ "unit": "day", "n": 1 }] });
    e["seq"] = json!(99);
    assert_eq!(post(&mut t, &pid, "mira", e).0, 400);
    // One entry, by its seq.
    let (s, one) = call(
        &mut t,
        "GET",
        &format!("/parties/{pid}/entries/3"),
        "ana",
        Value::Null,
    );
    assert_eq!((s, one["id"].clone()), (200, json!("m-1")));
}

#[test]
fn party_sync_follows_the_roster() {
    let mut t = Tabula::new(None);
    let pid = table(&mut t);
    let (s, r) = call(
        &mut t,
        "PUT",
        &format!("/parties/{pid}/seats/s1"),
        "ana",
        json!({ "character": { "id": "c9", "format": "roll20:5th Edition Legacy", "rev": 4, "name": "Wenna" } }),
    );
    assert_eq!(s, 200, "{r}");
    assert_eq!(r["entry"]["body"]["seats"][0]["character"]["id"], "c9");
    assert_eq!(
        call(
            &mut t,
            "PUT",
            &format!("/parties/{pid}/seats/s1"),
            "bo",
            json!({ "character": { "id": "c3", "format": "x", "rev": 0 } })
        )
        .0,
        403
    );
    // Nobody but the sequencer states the party.
    let e = entry(
        &pid,
        "m-1",
        "party.sync",
        "commit",
        master(),
        json!(["*"]),
        json!({ "party": { "name": "x", "ruleset": "dnd5e", "model": "dnd-5.2" }, "master": { "user": "ana" }, "seats": [] }),
    );
    assert_eq!(post(&mut t, &pid, "mira", e).0, 403);
    let (s, r) = call(
        &mut t,
        "DELETE",
        &format!("/parties/{pid}/seats/s1"),
        "ana",
        Value::Null,
    );
    assert_eq!((s, r["entry"]["body"]["seats"].clone()), (200, json!([])));
    assert_eq!(
        call(
            &mut t,
            "GET",
            &format!("/parties/{pid}"),
            "ana",
            Value::Null
        )
        .0,
        403
    );
    // A party id is first come.
    assert_eq!(
        call(
            &mut t,
            "POST",
            "/parties",
            "bo",
            json!({ "id": "ashvale", "name": "A", "model": "blades", "ruleset": "bitd" })
        )
        .0,
        201
    );
    assert_eq!(
        call(
            &mut t,
            "POST",
            "/parties",
            "mira",
            json!({ "id": "ashvale", "name": "B", "model": "blades", "ruleset": "bitd" })
        )
        .0,
        409
    );
    assert_eq!(
        call(
            &mut t,
            "POST",
            "/parties",
            "mira",
            json!({ "id": "../etc", "name": "B", "model": "blades", "ruleset": "bitd" })
        )
        .0,
        400
    );
}

fn signer() -> (SigningKey, Value) {
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine;
    let sk = SigningKey::from_slice(&[5u8; 32]).unwrap();
    let raw = STANDARD.encode(sk.verifying_key().to_encoded_point(false).as_bytes());
    (sk, json!({ "kid": "mira-k1", "ecdh": raw, "ecdsa": raw }))
}

fn sign(sk: &SigningKey, mut e: Value) -> Value {
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine;
    let s: p256::ecdsa::Signature = sk.sign(signed_part(&e).as_bytes());
    e["sig"] = json!({ "alg": "ES256", "kid": "mira-k1", "value": STANDARD.encode(s.to_bytes()) });
    e
}

#[test]
fn offline_entries_and_conflicts() {
    let mut t = Tabula::new(None);
    let pid = table(&mut t);
    let (sk, key) = signer();
    let kp = entry(
        &pid,
        "m-k",
        "key.publish",
        "commit",
        master(),
        json!(["*"]),
        json!({ "keys": [key] }),
    );
    assert_eq!(post(&mut t, &pid, "mira", kp).0, 201);
    // Meanwhile, online, ana changes her hit points (rev 0 -> 1).
    let mut hp = entry(
        &pid,
        "a-1",
        "character.patch",
        "commit",
        ana(),
        json!(["master", "seat:s1"]),
        json!({ "character": "c1", "format": "foundry:dnd5e", "base": { "rev": 0 }, "ops": [{ "op": "replace", "path": "/system/attributes/hp/value", "value": 9 }] }),
    );
    assert_eq!(post(&mut t, &pid, "ana", hp.clone()).0, 201);
    // The master, offline, advanced time and patched the sheet at rev 0.
    let adv = sign(
        &sk,
        entry(
            &pid,
            "m-o1",
            "time.advance",
            "commit",
            master(),
            json!(["*"]),
            json!({ "by": [{ "unit": "day", "n": 1 }] }),
        ),
    );
    hp["id"] = json!("m-o2");
    hp["from"] = master();
    let stale = sign(&sk, hp);
    let mut forged = sign(
        &sk,
        entry(
            &pid,
            "m-o3",
            "time.advance",
            "commit",
            master(),
            json!(["*"]),
            json!({ "by": [{ "unit": "day", "n": 2 }] }),
        ),
    );
    forged["body"]["by"][0]["n"] = json!(30);
    let (s, r) = call(
        &mut t,
        "POST",
        &format!("/parties/{pid}/log/batch"),
        "mira",
        json!({ "entries": [adv, stale, forged] }),
    );
    assert_eq!(s, 200, "{r}");
    let st: Vec<&str> = r["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["status"].as_str().unwrap())
        .collect();
    assert_eq!(st, ["appended", "conflict", "refused"]);
    let l = log(&mut t, &pid, "mira");
    let es = l["entries"].as_array().unwrap();
    chain_ok(es);
    let prov = es.iter().find(|e| e["id"] == "m-o1").unwrap();
    assert_eq!(prov["auth"]["provisional"], true);
    assert!(prov.get("sig").is_some());
    let rej = es.last().unwrap();
    assert_eq!(
        (
            rej["type"].clone(),
            rej["body"]["ref"].clone(),
            rej["body"]["code"].clone()
        ),
        (json!("reject"), json!("m-o2"), json!("conflict"))
    );
    // Only the master uploads.
    assert_eq!(
        call(
            &mut t,
            "POST",
            &format!("/parties/{pid}/log/batch"),
            "ana",
            json!({ "entries": [] })
        )
        .0,
        403
    );
}

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("lil-tabula-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn logs_survive_a_restart() {
    let dir = temp_dir("restart");
    let (pid, before) = {
        let mut t = Tabula::new(Some(dir.clone()));
        let pid = table(&mut t);
        for i in 0..5 {
            let e = entry(
                &pid,
                &format!("m-{i}"),
                "time.advance",
                "commit",
                master(),
                json!(["*"]),
                json!({ "by": [{ "unit": "day", "n": 1.0 + i as f64 }] }),
            );
            assert_eq!(post(&mut t, &pid, "mira", e).0, 201);
        }
        let order = entry(
            &pid,
            "a-1",
            "time.advance",
            "propose",
            ana(),
            json!(["*"]),
            json!({ "by": [{ "unit": "day", "n": 3 }] }),
        );
        assert_eq!(post(&mut t, &pid, "ana", order).0, 201);
        (pid.clone(), log(&mut t, &pid, "mira"))
    };
    // A crash cut the last line short.
    let path = dir.join("tabula").join(&pid).join("log.jsonl");
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    std::io::Write::write_all(&mut f, b"{\"v\":\"tabula/0.1\",\"id\":\"half").unwrap();
    let mut t = Tabula::new(Some(dir.clone()));
    let after = log(&mut t, &pid, "mira");
    assert_eq!(after, before);
    assert!(
        std::fs::read_to_string(&path).unwrap().ends_with("}\n"),
        "the cut line is gone"
    );
    // The roster and the open proposal came back too: the master can accept it.
    let acc = entry(
        &pid,
        "m-9",
        "accept",
        "commit",
        master(),
        json!(["table"]),
        json!({ "ref": "a-1" }),
    );
    assert_eq!(post(&mut t, &pid, "mira", acc).0, 201);
    assert_eq!(
        call(
            &mut t,
            "GET",
            &format!("/parties/{pid}"),
            "ana",
            Value::Null
        )
        .1["you"]["seats"],
        json!(["s1"])
    );
    chain_ok(log(&mut t, &pid, "mira")["entries"].as_array().unwrap());
    // Stored lines are canonical: 1.0 is written 1.
    assert!(std::fs::read_to_string(&path)
        .unwrap()
        .contains("{\"n\":1,\"unit\":\"day\"}"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn announcements_inline_only_what_the_table_may_read() {
    let mut t = Tabula::new(None);
    let pid = table(&mut t);
    t.set_room(&pid, Some("ROOMA".into()), NOW);
    let e = entry(
        &pid,
        "m-1",
        "time.advance",
        "commit",
        master(),
        json!(["*"]),
        json!({ "by": [{ "unit": "day", "n": 1 }] }),
    );
    let r = t.handle(
        "POST",
        &format!("/parties/{pid}/log"),
        "",
        Some("mira"),
        json!({ "entry": e }).to_string().as_bytes(),
        NOW,
    );
    assert_eq!(r.announce.len(), 1);
    assert_eq!(r.announce[0].0, "ROOMA");
    assert_eq!(r.announce[0].1["entry"]["id"], "m-1");
    let e = entry(
        &pid,
        "m-2",
        "event.raise",
        "commit",
        master(),
        json!(["master", "seat:s1"]),
        json!({ "event": "omen" }),
    );
    let r = t.handle(
        "POST",
        &format!("/parties/{pid}/log"),
        "",
        Some("mira"),
        json!({ "entry": e }).to_string().as_bytes(),
        NOW,
    );
    assert!(
        r.announce[0].1.get("entry").is_none(),
        "a pointer, not the entry"
    );
    assert_eq!(r.announce[0].1["seq"], 4);
}

#[test]
fn rate_limits() {
    let mut t = Tabula::new(None);
    let pid = table(&mut t);
    let mut limited = 0;
    for _ in 0..200 {
        if call(
            &mut t,
            "GET",
            &format!("/parties/{pid}"),
            "ana",
            Value::Null,
        )
        .0 == 429
        {
            limited += 1;
        }
    }
    assert!(limited > 50, "{limited}");
    // Others are not slowed down by ana.
    assert_eq!(
        call(
            &mut t,
            "GET",
            &format!("/parties/{pid}"),
            "mira",
            Value::Null
        )
        .0,
        200
    );
}

fn rc_template(pid: &str, to: &Value, id: &str, character: &str) -> Value {
    entry(
        pid,
        id,
        "receipt",
        "commit",
        ana(),
        to.clone(),
        json!({ "refs": ["m-rq"], "state": "applied", "character": character }),
    )
}

#[test]
fn rolls_chat_receipts_and_a_players_proposal() {
    let mut t = Tabula::new(None);
    let pid = table(&mut t);
    let to_ana = json!(["master", "seat:s1"]);
    // The master asks for a save; ana answers it, says it is wrong, and marks it seen.
    let rq = entry(
        &pid,
        "m-rq",
        "roll.request",
        "commit",
        master(),
        json!(["table"]),
        json!({ "check": { "slot": "roll.save-wis", "label": "Wisdom save" }, "dc": 13 }),
    );
    assert_eq!(post(&mut t, &pid, "mira", rq).0, 201);
    let mut rr = entry(
        &pid,
        "a-rr",
        "roll.result",
        "commit",
        ana(),
        json!(["table"]),
        json!({ "request": "m-rq", "seat": "s1", "check": { "slot": "roll.save-wis" },
                "roll": { "mode": "declared", "dice": "1d20", "results": [15], "value": 15 }, "total": 18 }),
    );
    rr["causes"] = json!(["m-rq"]);
    assert_eq!(post(&mut t, &pid, "ana", rr.clone()).0, 201);
    // Not for another seat, and players do not ask for rolls.
    let mut other = rr.clone();
    other["id"] = json!("a-rr2");
    other["body"]["seat"] = json!("s2");
    assert_eq!(post(&mut t, &pid, "ana", other).0, 403);
    let ask = entry(
        &pid,
        "a-rq",
        "roll.request",
        "commit",
        ana(),
        json!(["table"]),
        json!({ "check": { "slot": "roll.hunt" } }),
    );
    assert_eq!(post(&mut t, &pid, "ana", ask).0, 403);
    let chat = entry(
        &pid,
        "a-chat",
        "chat.message",
        "commit",
        ana(),
        json!(["master"]),
        json!({ "text": "That's wrong", "re": "m-rq" }),
    );
    assert_eq!(post(&mut t, &pid, "ana", chat).0, 201);
    let rc = entry(
        &pid,
        "a-rc",
        "receipt",
        "commit",
        ana(),
        to_ana.clone(),
        json!({ "refs": ["m-rq"], "state": "seen" }),
    );
    assert_eq!(post(&mut t, &pid, "ana", rc).0, 201);
    let bad = entry(
        &pid,
        "a-rc2",
        "receipt",
        "commit",
        ana(),
        to_ana.clone(),
        json!({ "refs": ["m-rq"], "state": "read" }),
    );
    assert_eq!(post(&mut t, &pid, "ana", bad).0, 422);
    // A receipt about her own character is hers to send; one about another player's is not.
    let own = rc_template(&pid, &to_ana, "a-rc3", "c1");
    assert_eq!(post(&mut t, &pid, "ana", own).0, 201);
    let forged = rc_template(&pid, &to_ana, "a-rc4", "c2");
    assert_eq!(post(&mut t, &pid, "ana", forged).0, 403);
    // ana proposes a change to her own character; she may not commit it, nor touch the table.
    let fx = json!([{ "op": "adjust", "target": { "character": "c1" }, "field": "tracks.hp", "delta": -2 }]);
    let p = entry(
        &pid,
        "a-ev",
        "event.raise",
        "propose",
        ana(),
        to_ana.clone(),
        json!({ "event": "slot", "target": { "character": "c1" }, "effects": fx }),
    );
    assert_eq!(post(&mut t, &pid, "ana", p.clone()).0, 201);
    let mut c = p.clone();
    c["id"] = json!("a-ev2");
    c["mode"] = json!("commit");
    assert_eq!(post(&mut t, &pid, "ana", c).0, 403);
    let mut heat = p.clone();
    heat["id"] = json!("a-ev3");
    heat["body"]["tracks"] = json!({ "heat": -2 });
    assert_eq!(post(&mut t, &pid, "ana", heat).0, 403);
    let mut theirs = p.clone();
    theirs["id"] = json!("a-ev4");
    theirs["body"]["effects"][0]["target"]["character"] = json!("c2");
    assert_eq!(post(&mut t, &pid, "ana", theirs).0, 403);
    let acc = entry(
        &pid,
        "m-acc",
        "accept",
        "commit",
        master(),
        json!(["table"]),
        json!({ "ref": "a-ev" }),
    );
    assert_eq!(post(&mut t, &pid, "mira", acc).0, 201);
    let l = log(&mut t, &pid, "ana");
    chain_ok(l["entries"].as_array().unwrap());
}

fn call_app(
    t: &mut Tabula,
    method: &str,
    path: &str,
    token: &str,
    body: Value,
    now: u64,
) -> (u16, Value) {
    let (path, q) = path.split_once('?').unwrap_or((path, ""));
    let b = if body.is_null() {
        vec![]
    } else {
        body.to_string().into_bytes()
    };
    let r = t.handle_app(method, path, q, token, &b, now);
    (
        r.status,
        serde_json::from_str(&r.body).unwrap_or(Value::Null),
    )
}

fn segment(pid: &str, id: &str, from: Value, to: Value) -> Value {
    entry(
        pid,
        id,
        "transcript.segment",
        "commit",
        from,
        to,
        json!({ "session": 1, "segment": id, "text": "I pick the lock.", "t0": "2026-12-15T10:00:00.000Z",
                "speaker": { "label": "Brannoc", "index": 1, "seat": "s1", "role": "player",
                             "attribution": "device", "confidence": 0.8 } }),
    )
}

#[test]
fn app_tokens_write_transcripts_for_one_party() {
    let dir = temp_dir("apps");
    let mut t = Tabula::new(Some(dir.clone()));
    let pid = table(&mut t);
    let other = {
        let (s, r) = call(
            &mut t,
            "POST",
            "/parties",
            "zed",
            json!({ "name": "Elsewhere", "model": "blades", "ruleset": "blades" }),
        );
        assert_eq!(s, 201);
        r["party"]["id"].as_str().unwrap().to_string()
    };
    let apps = format!("/parties/{pid}/apps");
    // Only the master makes app tokens, with known scopes.
    assert_eq!(
        call(&mut t, "POST", &apps, "ana", json!({ "app": "scribe" })).0,
        403
    );
    assert_eq!(
        call(&mut t, "POST", &apps, "mira", json!({ "app": "Scribe!" })).0,
        400
    );
    assert_eq!(
        call(
            &mut t,
            "POST",
            &apps,
            "mira",
            json!({ "app": "scribe", "scope": ["log:everything"] })
        )
        .0,
        400
    );
    let (s, g) = call(
        &mut t,
        "POST",
        &apps,
        "mira",
        json!({ "app": "scribe", "ttl": 3600, "label": "Thursday table" }),
    );
    assert_eq!(s, 201, "{g}");
    assert_eq!(g["scope"], json!(["transcript:write", "context:read"]));
    let token = g["token"].as_str().unwrap().to_string();
    assert!(token.starts_with(&format!("lilapp.{pid}.")), "{token}");
    let gid = g["id"].as_str().unwrap().to_string();
    // The master sees the grant (never the secret or its hash); players do not.
    let (_, summary) = call(
        &mut t,
        "GET",
        &format!("/parties/{pid}"),
        "mira",
        Value::Null,
    );
    assert_eq!(summary["apps"][0]["id"], json!(gid));
    assert!(summary["apps"][0].get("hash").is_none() && summary["apps"][0].get("token").is_none());
    assert!(call(
        &mut t,
        "GET",
        &format!("/parties/{pid}"),
        "ana",
        Value::Null
    )
    .1["apps"]
        .is_null());

    // The app reads the party (the roster, for its speakers) and the log as an app may.
    let (s, p) = call_app(
        &mut t,
        "GET",
        &format!("/parties/{pid}"),
        &token,
        Value::Null,
        NOW,
    );
    assert_eq!((s, p["you"]["role"].clone()), (200, json!("app")), "{p}");
    assert_eq!(p["seats"][0]["character"]["name"], "Brannoc");

    // It appends transcript segments in its own name, to the master and the speaker's seat.
    let seg = segment(
        &pid,
        "scribe-1",
        json!({ "role": "app", "app": "scribe" }),
        json!(["master", "seat:s1"]),
    );
    let (s, r) = call_app(
        &mut t,
        "POST",
        &format!("/parties/{pid}/log"),
        &token,
        json!({ "entry": seg }),
        NOW,
    );
    assert_eq!(s, 201, "{r}");
    assert_eq!(r["entry"]["auth"]["role"], "app");
    assert_eq!(r["entry"]["auth"]["user"], json!(format!("app:{gid}")));
    // Idempotent, as every append.
    let (s, r) = call_app(
        &mut t,
        "POST",
        &format!("/parties/{pid}/log"),
        &token,
        json!({ "entry": seg }),
        NOW,
    );
    assert_eq!((s, r["duplicate"].clone()), (200, json!(true)));

    // ... and nothing else, and never as someone else.
    let log_path = format!("/parties/{pid}/log");
    let refused = |t: &mut Tabula, e: Value| {
        call_app(t, "POST", &log_path, &token, json!({ "entry": e }), NOW)
    };
    let chat = entry(
        &pid,
        "scribe-c",
        "chat.message",
        "commit",
        json!({ "role": "app", "app": "scribe" }),
        json!(["table"]),
        json!({ "text": "hello" }),
    );
    assert_eq!(refused(&mut t, chat).0, 403);
    let as_other_app = segment(
        &pid,
        "scribe-2",
        json!({ "role": "app", "app": "notes" }),
        json!(["master"]),
    );
    assert_eq!(refused(&mut t, as_other_app).0, 403);
    let as_mira = segment(
        &pid,
        "scribe-3",
        json!({ "role": "app", "app": "scribe", "user": "mira" }),
        json!(["master"]),
    );
    assert_eq!(refused(&mut t, as_mira).0, 403);
    let as_master = segment(
        &pid,
        "scribe-4",
        json!({ "role": "master", "user": "mira" }),
        json!(["master"]),
    );
    assert_eq!(refused(&mut t, as_master).0, 403);
    let to_everyone = segment(
        &pid,
        "scribe-5",
        json!({ "role": "app", "app": "scribe" }),
        json!(["*"]),
    );
    assert_eq!(refused(&mut t, to_everyone).0, 403);
    let to_nobody_here = segment(
        &pid,
        "scribe-6",
        json!({ "role": "app", "app": "scribe" }),
        json!(["seat:s9"]),
    );
    assert_eq!(refused(&mut t, to_nobody_here).0, 403);
    let mut proposed = segment(
        &pid,
        "scribe-7",
        json!({ "role": "app", "app": "scribe" }),
        json!(["master"]),
    );
    proposed["mode"] = json!("propose");
    assert_eq!(refused(&mut t, proposed).0, 403);
    // Other routes are closed to it.
    assert_eq!(
        call_app(
            &mut t,
            "POST",
            &format!("/parties/{pid}/invites"),
            &token,
            json!({}),
            NOW
        )
        .0,
        403
    );
    assert_eq!(
        call_app(
            &mut t,
            "POST",
            &apps,
            &token,
            json!({ "app": "scribe" }),
            NOW
        )
        .0,
        403
    );
    // A token speaks to its own party only, and a wrong secret is no token.
    assert_eq!(
        call_app(
            &mut t,
            "GET",
            &format!("/parties/{other}"),
            &token,
            Value::Null,
            NOW
        )
        .0,
        403
    );
    let forged = format!("{}x", &token[..token.len() - 1]);
    assert_eq!(
        call_app(
            &mut t,
            "GET",
            &format!("/parties/{pid}"),
            &forged,
            Value::Null,
            NOW
        )
        .0,
        401
    );
    // A signed-in user cannot pass for the app by its name.
    assert_eq!(
        call(
            &mut t,
            "GET",
            &format!("/parties/{pid}"),
            &format!("app:{gid}"),
            Value::Null
        )
        .0,
        403
    );

    // Visibility: the seat reads the segment; the master reads everything; the app reads its own
    // entries and the table's roster, not the master's private chat.
    let note = entry(
        &pid,
        "m-note",
        "chat.message",
        "commit",
        master(),
        json!(["master"]),
        json!({ "text": "secret plan" }),
    );
    assert_eq!(post(&mut t, &pid, "mira", note).0, 201);
    let seen = |l: &Value, id: &str| {
        l["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .map(|e| e.get("redacted").is_none())
    };
    let ana_log = log(&mut t, &pid, "ana");
    assert_eq!(seen(&ana_log, "scribe-1"), Some(true));
    let (_, app_log) = call_app(
        &mut t,
        "GET",
        &format!("/parties/{pid}/log?after=0"),
        &token,
        Value::Null,
        NOW,
    );
    chain_ok(app_log["entries"].as_array().unwrap());
    assert_eq!(seen(&app_log, "scribe-1"), Some(true));
    assert_eq!(seen(&app_log, "m-note"), Some(false));
    assert_eq!(app_log["entries"][0]["type"], "party.sync");

    // A write-only token reads nothing.
    let (_, w) = call(
        &mut t,
        "POST",
        &apps,
        "mira",
        json!({ "app": "scribe", "scope": ["transcript:write"] }),
    );
    let wtok = w["token"].as_str().unwrap().to_string();
    assert_eq!(
        call_app(
            &mut t,
            "GET",
            &format!("/parties/{pid}/log"),
            &wtok,
            Value::Null,
            NOW
        )
        .0,
        403
    );
    let seg = segment(
        &pid,
        "scribe-w",
        json!({ "role": "app", "app": "scribe" }),
        json!(["master"]),
    );
    assert_eq!(
        call_app(
            &mut t,
            "POST",
            &log_path,
            &wtok,
            json!({ "entry": seg }),
            NOW
        )
        .0,
        201
    );

    // Tokens survive a restart, expire, and the master revokes them.
    drop(t);
    let mut t = Tabula::new(Some(dir.clone()));
    assert_eq!(
        call_app(
            &mut t,
            "GET",
            &format!("/parties/{pid}"),
            &token,
            Value::Null,
            NOW
        )
        .0,
        200
    );
    assert_eq!(
        call_app(
            &mut t,
            "GET",
            &format!("/parties/{pid}"),
            &token,
            Value::Null,
            NOW + 3_601_000
        )
        .0,
        401
    );
    assert_eq!(
        call(
            &mut t,
            "DELETE",
            &format!("{apps}/{gid}"),
            "ana",
            Value::Null
        )
        .0,
        403
    );
    assert_eq!(
        call(
            &mut t,
            "DELETE",
            &format!("{apps}/{gid}"),
            "mira",
            Value::Null
        )
        .0,
        200
    );
    assert_eq!(
        call_app(
            &mut t,
            "GET",
            &format!("/parties/{pid}"),
            &token,
            Value::Null,
            NOW
        )
        .0,
        401
    );
    assert_eq!(
        call(
            &mut t,
            "DELETE",
            &format!("{apps}/{gid}"),
            "mira",
            Value::Null
        )
        .0,
        404
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// `GET /parties[?q]` as `user`: its parties.
fn parties(t: &mut Tabula, user: &str, q: &str) -> Vec<Value> {
    let (s, r) = call(t, "GET", &format!("/parties{q}"), user, Value::Null);
    assert_eq!(s, 200, "{r}");
    assert_eq!(r["user"], user);
    r["parties"].as_array().unwrap().clone()
}

fn ids(ps: &[Value]) -> Vec<&str> {
    ps.iter().map(|p| p["id"].as_str().unwrap()).collect()
}

/// A party `master` makes at `now` (with `body`); its id.
fn party_at(t: &mut Tabula, master: &str, body: Value, now: u64) -> String {
    let r = t.handle(
        "POST",
        "/parties",
        "",
        Some(master),
        body.to_string().as_bytes(),
        now,
    );
    assert_eq!(r.status, 201, "{}", r.body);
    let v: Value = serde_json::from_str(&r.body).unwrap();
    v["party"]["id"].as_str().unwrap().to_string()
}

/// `user` takes the next free seat of `pid` (the master invites); the seat.
fn seat(t: &mut Tabula, pid: &str, master: &str, user: &str) -> String {
    let (s, inv) = call(
        t,
        "POST",
        &format!("/parties/{pid}/invites"),
        master,
        json!({}),
    );
    assert_eq!(s, 201, "{inv}");
    let (s, r) = call(
        t,
        "POST",
        &format!("/parties/{pid}/seats"),
        user,
        json!({ "invite": inv["invite"], "character": { "id": format!("c-{user}"), "format": "foundry:dnd5e", "rev": 0 } }),
    );
    assert_eq!(s, 201, "{r}");
    r["seat"].as_str().unwrap().to_string()
}

/// mira masters `a` (at NOW, ana in s1) and sits in zed's `c`; ana masters `b`; zed has two
/// more with the same time, `zz-one` and `zz-two`.
fn tables(t: &mut Tabula) -> (String, String, String) {
    let a = table(t);
    let b = party_at(
        t,
        "ana",
        json!({ "name": "Ana's", "model": "blades", "ruleset": "bitd", "world": "toril" }),
        NOW + 1_000,
    );
    let c = party_at(
        t,
        "zed",
        json!({ "name": "Zed's", "model": "dnd-5.2", "ruleset": "dnd5e" }),
        NOW + 2_000,
    );
    assert_eq!(seat(t, &c, "zed", "mira"), "s1");
    for id in ["zz-two", "zz-one"] {
        party_at(
            t,
            "zed",
            json!({ "name": id, "model": "blades", "ruleset": "bitd", "id": id }),
            NOW + 3_000,
        );
    }
    (a, b, c)
}

#[test]
fn a_user_lists_the_parties_at_their_tables() {
    let mut t = Tabula::new(None);
    let (a, b, c) = tables(&mut t);
    // ana: master of b, player in a (s1), newest first.
    let ps = parties(&mut t, "ana", "");
    assert_eq!(ids(&ps), [b.as_str(), a.as_str()]);
    assert_eq!(
        ps[0],
        json!({ "id": b, "name": "Ana's", "model": "blades", "ruleset": "bitd", "world": "toril",
                "role": "master", "seats": [], "master": "ana", "players": 0, "created": NOW + 1_000,
                "rev": 1, "last": crate::iso(NOW + 1_000) })
    );
    assert_eq!(
        ps[1],
        json!({ "id": a, "name": "Ashvale", "model": "dnd-5.2", "ruleset": "dnd5e", "world": null,
                "role": "player", "seats": ["s1"], "master": "mira", "players": 1, "created": NOW,
                "rev": 2, "last": crate::iso(NOW) })
    );
    // mira: a player in c, the master of a.
    let ps = parties(&mut t, "mira", "?mine=1");
    assert_eq!(ids(&ps), [c.as_str(), a.as_str()]);
    assert_eq!(
        (&ps[0]["role"], &ps[0]["seats"], &ps[0]["master"]),
        (&json!("player"), &json!(["s1"]), &json!("zed"))
    );
    assert_eq!(
        (&ps[1]["role"], &ps[1]["seats"]),
        (&json!("master"), &json!([]))
    );
    // Same time: by id.
    assert_eq!(
        ids(&parties(&mut t, "zed", "")),
        ["zz-one", "zz-two", c.as_str()]
    );
    // The filter.
    assert_eq!(ids(&parties(&mut t, "ana", "?role=master")), [b.as_str()]);
    assert_eq!(
        ids(&parties(&mut t, "ana", "?mine=1&role=player")),
        [a.as_str()]
    );
    assert_eq!(ids(&parties(&mut t, "mira", "?role=player")), [c.as_str()]);
    assert_eq!(
        call(&mut t, "GET", "/parties?role=boss", "ana", Value::Null).0,
        400
    );
    // A stranger sees none, and nobody lists anyone else's.
    assert!(parties(&mut t, "eve", "").is_empty());
    assert!(parties(&mut t, "eve", "?mine=0").is_empty());
    // A player who leaves is no longer listed there.
    let (s, _) = call(
        &mut t,
        "DELETE",
        &format!("/parties/{a}/seats/s1"),
        "ana",
        Value::Null,
    );
    assert_eq!(s, 200);
    assert_eq!(ids(&parties(&mut t, "ana", "")), [b.as_str()]);
    assert_eq!(parties(&mut t, "mira", "?role=master")[0]["players"], 0);
    // Signed in only.
    assert_eq!(t.handle("GET", "/parties", "", None, &[], NOW).status, 401);
}

#[test]
fn listing_parties_reads_the_rosters_on_disk() {
    let dir = temp_dir("mine");
    let (a, b, c) = {
        let mut t = Tabula::new(Some(dir.clone()));
        tables(&mut t)
    };
    let root = dir.join("tabula");
    // Not parties: a folder with a bad name, a roster that does not parse, a stray file.
    std::fs::create_dir_all(root.join("Bad_Name")).unwrap();
    std::fs::copy(
        root.join(&a).join("party.json"),
        root.join("Bad_Name").join("party.json"),
    )
    .unwrap();
    std::fs::create_dir_all(root.join("broken")).unwrap();
    std::fs::write(root.join("broken").join("party.json"), "{\"name\": ").unwrap();
    std::fs::write(root.join("stray.json"), "{}").unwrap();
    let mut t = Tabula::new(Some(dir.clone()));
    let ps = parties(&mut t, "ana", "");
    assert_eq!(ids(&ps), [b.as_str(), a.as_str()]);
    assert_eq!(
        (&ps[1]["role"], &ps[1]["seats"]),
        (&json!("player"), &json!(["s1"]))
    );
    // The last line of each log, read from its end: the same as from memory.
    assert_eq!(
        (&ps[0]["rev"], &ps[0]["last"], &ps[1]["rev"], &ps[1]["last"]),
        (
            &json!(1),
            &json!(crate::iso(NOW + 1_000)),
            &json!(2),
            &json!(crate::iso(NOW))
        )
    );
    assert_eq!(ids(&parties(&mut t, "mira", "")), [c.as_str(), a.as_str()]);
    assert_eq!(
        ids(&parties(&mut t, "zed", "?role=master")),
        ["zz-one", "zz-two", c.as_str()]
    );
    // Listing loads no party.
    assert_eq!(t.report()["parties_in_memory"], 0);
    // One in memory (and changed there) and the others on disk: each once, the live roster.
    assert_eq!(seat(&mut t, &b, "ana", "mira"), "s1");
    assert_eq!(t.report()["parties_in_memory"], 1);
    let ps = parties(&mut t, "mira", "");
    assert_eq!(ids(&ps), [c.as_str(), b.as_str(), a.as_str()]);
    assert_eq!(
        (&ps[1]["role"], &ps[1]["players"]),
        (&json!("player"), &json!(1))
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_last_line_of_a_log_on_disk() {
    use crate::party::last_on_disk;
    let dir = temp_dir("last");
    let pid = {
        let mut t = Tabula::new(Some(dir.clone()));
        let pid = table(&mut t);
        // A long entry, then a short one: the last whole line counts.
        let long = "x".repeat(1_900);
        for (i, text) in [long.as_str(), "short"].iter().enumerate() {
            let e = entry(
                &pid,
                &format!("chat-{i}"),
                "chat.message",
                "commit",
                master(),
                json!(["table"]),
                json!({ "text": text }),
            );
            assert_eq!(post(&mut t, &pid, "mira", e).0, 201);
        }
        pid
    };
    let p = dir.join("tabula").join(&pid);
    assert_eq!(last_on_disk(&p), Some((4, Some(crate::iso(NOW)))));
    // A line cut short by a crash is not the last entry.
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(p.join("log.jsonl"))
        .unwrap();
    std::io::Write::write_all(&mut f, b"{\"seq\":5,\"auth\":{\"at\":\"20").unwrap();
    assert_eq!(last_on_disk(&p), Some((4, Some(crate::iso(NOW)))));
    // No log yet, or an empty one.
    std::fs::write(p.join("log.jsonl"), "").unwrap();
    assert_eq!(last_on_disk(&p), Some((0, None)));
    std::fs::remove_file(p.join("log.jsonl")).unwrap();
    assert_eq!(last_on_disk(&p), Some((0, None)));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_app_token_lists_no_parties() {
    let mut t = Tabula::new(None);
    let pid = table(&mut t);
    let (s, g) = call(
        &mut t,
        "POST",
        &format!("/parties/{pid}/apps"),
        "mira",
        json!({ "app": "scribe" }),
    );
    assert_eq!(s, 201, "{g}");
    let token = g["token"].as_str().unwrap().to_string();
    for path in ["/parties", "/parties?mine=1", "/parties?role=master"] {
        let (s, r) = call_app(&mut t, "GET", path, &token, Value::Null, NOW);
        assert_eq!(
            (s, r["code"].as_str()),
            (403, Some("forbidden")),
            "{path}: {r}"
        );
        assert!(r["why"].is_string());
    }
    // It still reads its own party.
    assert_eq!(
        call_app(
            &mut t,
            "GET",
            &format!("/parties/{pid}"),
            &token,
            Value::Null,
            NOW
        )
        .0,
        200
    );
}

/// A Tabula 0.2 entry: as `entry`, with `v` tabula/0.2.
fn entry02(
    pid: &str,
    id: &str,
    kind: &str,
    mode: &str,
    from: Value,
    to: Value,
    body: Value,
) -> Value {
    let mut e = entry(pid, id, kind, mode, from, to, body);
    e["v"] = json!("tabula/0.2");
    e
}

#[test]
fn adventures_tabula_0_2() {
    let mut t = Tabula::new(None);
    let pid = table(&mut t);
    let table_to = json!(["table"]);
    let to_ana = json!(["master", "seat:s1"]);
    // The master attaches a commercial adventure, by productId only.
    let attach = entry02(
        &pid,
        "m-att",
        "adventure.attach",
        "commit",
        master(),
        table_to.clone(),
        json!({ "adventure": { "id": "crooked-milestone", "version": "1", "format": "ofm-adventure/1",
                "uri": "https://gm-central.example.org/api/adventures/crooked-milestone",
                "sources": [{ "id": "milestone", "productId": "drivethrurpg:999001" }] } }),
    );
    let (s, r) = post(&mut t, &pid, "mira", attach.clone());
    assert_eq!(s, 201, "{r}");
    assert_eq!(r["entry"]["v"], "tabula/0.2");
    // 0.2 additions on a 0.1 entry, a source by title, players attaching: refused.
    let mut old = attach.clone();
    old["id"] = json!("m-att-01");
    old["v"] = json!("tabula/0.1");
    assert_eq!(post(&mut t, &pid, "mira", old).0, 422);
    let mut titled = attach.clone();
    titled["id"] = json!("m-att-title");
    titled["body"]["adventure"]["sources"][0]["title"] = json!("The Crooked Milestone");
    assert_eq!(post(&mut t, &pid, "mira", titled).0, 422);
    let mut by_ana = attach.clone();
    by_ana["id"] = json!("a-att");
    by_ana["from"] = ana();
    by_ana["mode"] = json!("propose");
    assert_eq!(post(&mut t, &pid, "ana", by_ana).0, 403);
    // Refs on the envelope: on 0.2 only.
    let mut chat = entry02(
        &pid,
        "m-chat",
        "chat.message",
        "commit",
        master(),
        table_to.clone(),
        json!({ "text": "Wenna waves you over." }),
    );
    chat["refs"] = json!(["adv:crooked-milestone/wenna"]);
    assert_eq!(post(&mut t, &pid, "mira", chat.clone()).0, 201);
    let mut chat01 = chat.clone();
    chat01["id"] = json!("m-chat-01");
    chat01["v"] = json!("tabula/0.1");
    assert_eq!(post(&mut t, &pid, "mira", chat01).0, 422);
    // The master marks for the table, for a seat, and for themself.
    let mark = |id: &str, from: Value, mode: &str, to: Value, body: Value| {
        entry02(&pid, id, "adventure.mark", mode, from, to, body)
    };
    let m1 = mark(
        "m-mk1",
        master(),
        "commit",
        table_to.clone(),
        json!({ "refs": ["adv:crooked-milestone/arrival"], "state": "seen", "current": true }),
    );
    assert_eq!(post(&mut t, &pid, "mira", m1).0, 201);
    let m2 = mark(
        "m-mk2",
        master(),
        "commit",
        to_ana.clone(),
        json!({ "refs": ["adv:crooked-milestone/k_lease"], "state": "revealed", "seats": ["s1"] }),
    );
    assert_eq!(post(&mut t, &pid, "mira", m2).0, 201);
    let m3 = mark(
        "m-mk3",
        master(),
        "commit",
        json!(["master"]),
        json!({ "refs": ["adv:crooked-milestone/secret-chiselled"], "state": "seen", "why": "close" }),
    );
    assert_eq!(post(&mut t, &pid, "mira", m3).0, 201);
    // Every seat in `seats` reads the mark, whoever sends it (SPEC §21.2).
    let hidden = mark(
        "m-mk4",
        master(),
        "commit",
        json!(["master"]),
        json!({ "refs": ["adv:crooked-milestone/k_lease"], "state": "seen", "seats": ["s1"] }),
    );
    let (s, r) = post(&mut t, &pid, "mira", hidden);
    assert_eq!((s, r["code"].as_str()), (403, Some("invalid")), "{r}");
    // ana proposes a mark for her own seat; she may not commit it, mark for the table or the
    // master, or for another seat.
    let p = mark(
        "a-mk1",
        ana(),
        "propose",
        to_ana.clone(),
        json!({ "refs": ["adv:crooked-milestone/milestone"], "state": "seen", "seats": ["s1"] }),
    );
    assert_eq!(post(&mut t, &pid, "ana", p.clone()).0, 201);
    let mut c = p.clone();
    c["id"] = json!("a-mk2");
    c["mode"] = json!("commit");
    assert_eq!(post(&mut t, &pid, "ana", c).0, 403);
    let mut for_table = p.clone();
    for_table["id"] = json!("a-mk3");
    for_table["to"] = table_to.clone();
    for_table["body"].as_object_mut().unwrap().remove("seats");
    let (s, r) = post(&mut t, &pid, "ana", for_table);
    assert_eq!((s, r["code"].as_str()), (403, Some("forbidden")), "{r}");
    let mut for_s2 = p.clone();
    for_s2["id"] = json!("a-mk4");
    for_s2["to"] = json!(["master", "seat:s2"]);
    for_s2["body"]["seats"] = json!(["s2"]);
    assert_eq!(post(&mut t, &pid, "ana", for_s2).0, 403);
    let mut unread = p.clone();
    unread["id"] = json!("a-mk5");
    unread["to"] = json!(["master"]);
    let (s, r) = post(&mut t, &pid, "ana", unread);
    assert_eq!((s, r["code"].as_str()), (403, Some("invalid")), "{r}");
    // A mark has no envelope refs.
    let mut refd = p.clone();
    refd["id"] = json!("a-mk6");
    refd["refs"] = json!(["adv:crooked-milestone/milestone"]);
    assert_eq!(post(&mut t, &pid, "ana", refd).0, 422);
    let acc = entry(
        &pid,
        "m-acc",
        "accept",
        "commit",
        master(),
        to_ana.clone(),
        json!({ "ref": "a-mk1" }),
    );
    assert_eq!(post(&mut t, &pid, "mira", acc).0, 201);
    // A 0.1 entry, as before.
    let ta = entry(
        &pid,
        "m-ta",
        "time.advance",
        "commit",
        master(),
        table_to.clone(),
        json!({ "by": [{ "unit": "day", "n": 1 }] }),
    );
    let (s, r) = post(&mut t, &pid, "mira", ta);
    assert_eq!(s, 201, "{r}");
    assert_eq!(r["entry"]["v"], "tabula/0.1");
    // ana reads the master's own mark as a stub: no refs, no body.
    let l = log(&mut t, &pid, "ana");
    let entries = l["entries"].as_array().unwrap();
    chain_ok(entries);
    let stub = entries.iter().find(|e| e["id"] == "m-mk3").unwrap();
    assert_eq!(stub["redacted"], true);
    assert!(stub.get("body").is_none() && stub.get("refs").is_none());
    let seen = entries.iter().find(|e| e["id"] == "m-chat").unwrap();
    assert_eq!(seen["refs"], json!(["adv:crooked-milestone/wenna"]));
    chain_ok(log(&mut t, &pid, "mira")["entries"].as_array().unwrap());
}
