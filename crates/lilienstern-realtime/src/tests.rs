//! The rooms and the hub, without a network: each connection's messages are read from its
//! channel, and time is whatever the test says.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::sync::mpsc::{channel, Receiver};

use crate::hub::{Bucket, Hub, LETTERS, MAX_CREATES, QUEUE};
use crate::room::{EMPTY_TTL, GRACE, MAX_LIFE};

const T0: u64 = 1_800_000_000_000;

struct World {
    hub: Hub,
    rx: HashMap<u64, Receiver<String>>,
    now: u64,
}

impl World {
    fn new() -> World {
        World {
            hub: Hub::new(),
            rx: HashMap::new(),
            now: T0,
        }
    }

    fn conn(&mut self, id: u64) {
        let (tx, rx) = channel(QUEUE);
        self.hub.connect(id, tx, self.now);
        self.rx.insert(id, rx);
    }

    fn send(&mut self, id: u64, v: Value) -> bool {
        self.hub.handle(id, &v.to_string(), self.now)
    }

    /// Everything connection `id` received since the last look.
    fn recv(&mut self, id: u64) -> Vec<Value> {
        let rx = self.rx.get_mut(&id).unwrap();
        let mut v = Vec::new();
        while let Ok(t) = rx.try_recv() {
            v.push(serde_json::from_str(&t).unwrap());
        }
        v
    }

    fn of(&mut self, id: u64, t: &str) -> Vec<Value> {
        self.recv(id).into_iter().filter(|m| m["t"] == t).collect()
    }

    /// Connects `id` and says hello (to `room`, or opens one), with `extra` fields; returns
    /// everything it received.
    fn hello(&mut self, id: u64, room: &str, token: &str, extra: Value) -> Vec<Value> {
        if !self.rx.contains_key(&id) {
            self.conn(id);
        }
        let mut m = json!({ "t": "hello", "v": 1, "game": "rider", "room": room, "token": token,
                            "name": format!("n{id}"), "color": "#123" });
        for (k, v) in extra.as_object().unwrap() {
            m[k] = v.clone();
        }
        self.send(id, m);
        self.recv(id)
    }

    fn welcome(&mut self, id: u64, room: &str, token: &str, extra: Value) -> Value {
        let got = self.hello(id, room, token, extra);
        got.into_iter()
            .find(|m| m["t"] == "welcome")
            .unwrap_or_else(|| panic!("no welcome for {id}"))
    }

    /// Opens a room from connection 1 and brings connections 2..=n in; returns the code.
    fn room(&mut self, n: u64, extra: Value) -> String {
        let w = self.welcome(1, "", "token0001", extra);
        let code = w["room"].as_str().unwrap().to_string();
        for i in 2..=n {
            self.welcome(i, &code, &format!("token000{i}"), json!({}));
        }
        for i in 1..=n {
            self.recv(i);
        }
        code
    }

    /// Connection `id` closes.
    fn drop(&mut self, id: u64) {
        self.hub.disconnect(id, self.now);
        self.rx.remove(&id);
    }

    fn later(&mut self, ms: u64) {
        self.now += ms;
    }
}

fn events(msgs: &[Value]) -> Vec<(String, u64)> {
    msgs.iter()
        .filter(|m| m["t"] == "ev")
        .map(|m| {
            (
                m["type"].as_str().unwrap().to_string(),
                m["from"].as_u64().unwrap(),
            )
        })
        .collect()
}

#[test]
fn opens_joins_caps_and_refuses() {
    let mut w = World::new();
    let a = w.welcome(
        1,
        "",
        "tokenAAAA",
        json!({ "cap": 2, "meta": { "city": "bo" } }),
    );
    let code = a["room"].as_str().unwrap().to_string();
    assert_eq!(code.len(), 5);
    assert!(code.bytes().all(|b| LETTERS.contains(&b)));
    assert_eq!(
        (a["you"].clone(), a["host"].clone(), a["cap"].clone()),
        (json!(1), json!(1), json!(2))
    );
    assert_eq!(a["meta"]["city"], "bo");
    // Its own join is the first event, in the welcome; seq starts at 1.
    assert_eq!(a["events"][0]["type"], "join");
    assert_eq!((a["first"].clone(), a["seq"].clone()), (json!(1), json!(1)));

    let b = w.welcome(2, &code.to_lowercase(), "tokenBBBB", json!({}));
    assert_eq!(b["you"], 2);
    assert_eq!(b["peers"].as_array().unwrap().len(), 2);
    let to_a = w.recv(1);
    assert_eq!(to_a[0]["t"], "presence");
    assert_eq!(
        (to_a[0]["id"].clone(), to_a[0]["on"].clone()),
        (json!(2), json!(true))
    );
    assert_eq!(to_a[1]["type"], "join");
    assert_eq!(to_a[1]["seq"], 2);
    assert_eq!(
        to_a[1]["data"],
        json!({ "name": "n2", "color": "#123", "back": false })
    );

    let full = w.hello(3, &code, "tokenCCCC", json!({}));
    assert_eq!(full[0]["code"], "full");
    let wrong_game = w.hello(4, &code, "tokenDDDD", json!({ "game": "kart" }));
    assert_eq!(wrong_game[0]["code"], "no-room");
    let nowhere = w.hello(4, "ZZZZZ", "tokenDDDD", json!({}));
    assert_eq!(nowhere[0]["code"], "no-room");
    let bad = w.hello(4, "", "short", json!({}));
    assert_eq!(bad[0]["code"], "bad");
    // Not in a room: events are refused, states ignored.
    w.send(4, json!({ "t": "ev", "type": "x" }));
    assert_eq!(w.recv(4)[0]["code"], "no-room");
    w.send(4, json!({ "t": "ping", "c": 5 }));
    let pong = w.recv(4);
    assert_eq!(
        (pong[0]["c"].clone(), pong[0]["s"].clone()),
        (json!(5), json!(T0))
    );
    assert_eq!(w.hub.report()["peers"], 2);
}

#[test]
fn relays_states_within_the_circles() {
    let mut w = World::new();
    let code = w.room(3, json!({}));
    w.send(2, json!({ "t": "sub", "x": 0, "y": 0, "r": 100 }));
    w.send(
        1,
        json!({ "t": "state", "s": { "x": 500, "y": 0, "h": 1.5 } }),
    );
    assert!(w.recv(1).is_empty(), "not to its sender");
    assert!(w.recv(2).is_empty(), "outside 2's circle");
    let s = w.recv(3);
    assert_eq!(
        (
            s[0]["t"].clone(),
            s[0]["id"].clone(),
            s[0]["s"]["x"].clone()
        ),
        (json!("state"), json!(1), json!(500))
    );
    assert_eq!(s[0]["ts"], json!(T0));
    w.later(100);
    w.send(1, json!({ "t": "state", "s": { "x": 10, "y": 10 } }));
    assert_eq!(w.recv(2).len(), 1);
    assert_eq!(w.recv(3).len(), 1);
    w.later(100);
    w.send(1, json!({ "t": "state", "s": { "flag": 1 } }));
    assert_eq!(w.recv(2).len(), 1, "no x, y: to everyone");
    w.recv(3);
    // Unsubscribed: everything again.
    w.send(2, json!({ "t": "sub" }));
    w.later(100);
    w.send(1, json!({ "t": "state", "s": { "x": 900, "y": 900 } }));
    assert_eq!(w.recv(2).len(), 1);
    // Too big.
    w.send(1, json!({ "t": "state", "s": { "pad": "x".repeat(600) } }));
    assert_eq!(w.recv(1)[0]["code"], "size");
    w.send(2, json!({ "t": "sub", "x": 0 }));
    assert_eq!(w.recv(2)[0]["code"], "bad");
    // The last state is in a welcome.
    let late = w.welcome(9, &code, "tokenLATE", json!({}));
    let p1 = late["peers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == 1)
        .unwrap()
        .clone();
    assert_eq!(p1["s"], json!({ "x": 900, "y": 900 }));
    let c = &w.hub.counts;
    assert_eq!(
        (c.states_in, c.filtered),
        (5, 1),
        "the one too big counted in"
    );
}

#[test]
fn claims_first_wins_and_release() {
    let mut w = World::new();
    let code = w.room(3, json!({}));
    w.send(
        2,
        json!({ "t": "claim", "res": "order:1", "data": { "eta": 30 } }),
    );
    for i in 1..=3 {
        let m = w.recv(i);
        assert_eq!(events(&m), vec![("claim".into(), 2)]);
        assert_eq!(
            m[0]["data"],
            json!({ "res": "order:1", "data": { "eta": 30 } })
        );
    }
    w.send(3, json!({ "t": "claim", "res": "order:1" }));
    assert_eq!(
        w.recv(3),
        vec![json!({ "t": "claimed", "res": "order:1", "owner": 2 })]
    );
    assert!(
        w.recv(1).is_empty() && w.recv(2).is_empty(),
        "the loser only hears"
    );
    // Only the owner or the host releases.
    w.send(3, json!({ "t": "release", "res": "order:1" }));
    assert_eq!(w.recv(3)[0]["code"], "host-only");
    w.send(2, json!({ "t": "release", "res": "order:1" }));
    let m = w.recv(1);
    w.recv(2);
    assert_eq!(events(&m), vec![("release".into(), 2)]);
    assert_eq!(m[0]["data"], json!({ "res": "order:1", "owner": 2 }));
    w.send(3, json!({ "t": "claim", "res": "order:1" }));
    w.send(1, json!({ "t": "release", "res": "order:1" })); // the host
    assert_eq!(
        events(&w.recv(2)),
        vec![("claim".into(), 3), ("release".into(), 1)]
    );
    w.recv(1);
    w.send(1, json!({ "t": "release", "res": "nothing" }));
    assert_eq!(w.recv(1)[0]["code"], "no-claim");
    // Leaving for good releases what one holds.
    w.send(3, json!({ "t": "claim", "res": "gate" }));
    w.send(3, json!({ "t": "claim", "res": "pickup" }));
    w.recv(1);
    w.send(3, json!({ "t": "leave" }));
    let m = w.recv(1);
    assert_eq!(
        events(&m),
        vec![
            ("leave".into(), 3),
            ("release".into(), 0),
            ("release".into(), 0)
        ]
    );
    assert_eq!(m[1]["data"], json!({ "res": "gate", "owner": 3 }));
    assert!(w.hub.room(&code).unwrap().claims.is_empty());
}

#[test]
fn concurrent_claims_have_exactly_one_winner() {
    let mut w = World::new();
    let n = 16;
    let code = w.room(n, json!({ "cap": 64 }));
    let hub = Arc::new(Mutex::new(w.hub));
    let now = w.now;
    let threads: Vec<_> = (1..=n)
        .map(|i| {
            let hub = hub.clone();
            std::thread::spawn(move || {
                let m = json!({ "t": "claim", "res": "order:7" }).to_string();
                hub.lock().unwrap().handle(i, &m, now)
            })
        })
        .collect();
    for t in threads {
        assert!(t.join().unwrap());
    }
    let hub = hub.lock().unwrap();
    let winner = hub.room(&code).unwrap().claims["order:7"];
    let (mut claim_events, mut lost) = (0, 0);
    for i in 1..=n {
        let rx = w.rx.get_mut(&i).unwrap();
        while let Ok(t) = rx.try_recv() {
            let m: Value = serde_json::from_str(&t).unwrap();
            match m["t"].as_str().unwrap() {
                "ev" if m["type"] == "claim" => {
                    assert_eq!(m["from"], winner);
                    claim_events += 1;
                }
                "claimed" => {
                    assert_eq!(m["owner"], winner);
                    lost += 1;
                }
                _ => {}
            }
        }
    }
    assert_eq!(claim_events, n, "one claim event, heard by everyone");
    assert_eq!(lost, n - 1, "every other one told who has it");
    assert_eq!(hub.counts.claims, 1);
}

#[test]
fn limits() {
    let mut w = World::new();
    let code = w.room(2, json!({}));
    // Sizes.
    w.send(
        1,
        json!({ "t": "ev", "type": "chat", "data": "x".repeat(2100) }),
    );
    assert_eq!(w.recv(1)[0]["code"], "size");
    w.send(
        1,
        json!({ "t": "claim", "res": "r", "data": "x".repeat(2100) }),
    );
    let e = w.recv(1);
    assert_eq!(
        (
            e[0]["code"].clone(),
            e[0]["re"].clone(),
            e[0]["res"].clone()
        ),
        (json!("size"), json!("claim"), json!("r"))
    );
    w.send(1, json!({ "t": "claim", "res": "r".repeat(65) }));
    assert_eq!(w.recv(1)[0]["code"], "bad");
    w.send(
        1,
        json!({ "t": "meta", "meta": { "pad": "x".repeat(4100) } }),
    );
    assert_eq!(w.recv(1)[0]["code"], "size");
    w.send(2, json!({ "t": "meta", "meta": {} }));
    assert_eq!(w.recv(2)[0]["code"], "host-only");
    w.send(1, json!({ "t": "ev", "type": "claim", "data": {} }));
    assert_eq!(w.recv(1)[0]["code"], "bad", "reserved");
    w.hub.handle(1, "not json", w.now);
    assert_eq!(w.recv(1)[0]["code"], "bad");
    w.later(10_000);
    // Events: 40 in a burst, then 20 a second.
    for i in 0..40 {
        w.send(1, json!({ "t": "ev", "type": "tick", "data": i }));
    }
    let got = w.recv(1);
    assert_eq!(got.iter().filter(|m| m["t"] == "ev").count(), 40);
    w.send(1, json!({ "t": "ev", "type": "tick" }));
    assert_eq!(w.recv(1)[0]["code"], "rate");
    w.later(100);
    w.send(1, json!({ "t": "ev", "type": "tick" }));
    assert_eq!(
        w.recv(1)[0]["t"],
        "ev",
        "two more a tenth of a second later"
    );
    // States: 30 a second, the rest dropped quietly.
    w.later(10_000);
    w.recv(2);
    for i in 0..35 {
        w.send(1, json!({ "t": "state", "s": { "i": i } }));
    }
    assert_eq!(w.recv(2).len(), 30);
    assert!(w.recv(1).is_empty());
    assert_eq!(w.hub.counts.dropped, 5);
    // Everything: 160 in a burst, then the connection is closed.
    w.later(10_000);
    let sent = (0..170)
        .take_while(|_| w.send(2, json!({ "t": "ping", "c": 0 })))
        .count();
    assert_eq!(sent, 160);
    assert_eq!(w.hub.counts.floods, 1);
    // Rooms a connection may open.
    for i in 0..MAX_CREATES {
        w.later(1000);
        let m = w.welcome(7, "", "tokenOPEN", json!({}));
        assert_ne!(m["room"], json!(code), "{i}");
    }
    w.later(1000);
    assert_eq!(w.hello(7, "", "tokenOPEN", json!({}))[0]["code"], "limit");
    // Opening one room after another leaves the previous; a refusal leaves nothing.
    assert_eq!(w.hub.report()["peers"], 3);
    // cap and keep are clamped.
    let m = w.welcome(
        8,
        "",
        "tokenCAPS",
        json!({ "cap": 1000, "keep": 1_000_000 }),
    );
    assert_eq!(
        (m["cap"].clone(), m["keep"].clone()),
        (json!(64), json!(20_000))
    );
}

#[test]
fn coming_back_with_the_token() {
    let mut w = World::new();
    let code = w.room(2, json!({}));
    w.send(2, json!({ "t": "claim", "res": "order:3" }));
    let have = w.recv(2)[0]["seq"].as_u64().unwrap();
    w.recv(1);
    w.drop(2);
    let p = w.recv(1);
    assert_eq!(
        (p[0]["t"].clone(), p[0]["id"].clone(), p[0]["on"].clone()),
        (json!("presence"), json!(2), json!(false))
    );
    for i in 0..3 {
        w.later(1000);
        w.send(1, json!({ "t": "ev", "type": "deliver", "data": i }));
    }
    w.later(1000);
    w.recv(1);
    let back = w.welcome(5, &code, "token0002", json!({ "have": have }));
    assert_eq!(back["you"], 2, "the same peer");
    let seqs: Vec<u64> = back["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["seq"].as_u64().unwrap())
        .collect();
    assert_eq!(
        seqs,
        vec![have + 1, have + 2, have + 3],
        "only what it missed"
    );
    assert_eq!(back["claims"]["order:3"], 2, "its claims kept");
    assert_eq!(back["first"], 1);
    let p = w.recv(1);
    assert_eq!(
        p,
        vec![json!({ "t": "presence", "id": 2, "name": "n5", "color": "#123", "on": true })]
    );
    // Later, not even the grace runs out: it is connected.
    w.later(GRACE * 2);
    w.hub.tick(w.now);
    assert!(w.recv(1).is_empty());

    // The same token from another connection while still connected: the old one is told.
    let again = w.welcome(6, &code, "token0002", json!({ "have": back["seq"] }));
    assert_eq!(again["you"], 2);
    assert!(again["events"].as_array().unwrap().is_empty());
    assert_eq!(w.recv(5)[0]["code"], "replaced");
    w.recv(1);
    w.drop(5); // the old connection closing does not drop the peer
    assert!(w.recv(1).is_empty());

    // Leaving for good and coming back: the same id, a join that says so.
    w.send(6, json!({ "t": "leave" }));
    w.recv(1);
    let b = w.welcome(6, &code, "token0002", json!({ "have": again["seq"] }));
    assert_eq!(b["you"], 2);
    let j = b["events"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (j["type"].clone(), j["data"]["back"].clone()),
        (json!("join"), json!(true))
    );
}

#[test]
fn a_gap_when_events_are_trimmed() {
    let mut w = World::new();
    let code = w.room(2, json!({ "keep": 5 }));
    let have = w.hub.room(&code).unwrap().seq;
    w.drop(2);
    for i in 0..20 {
        w.later(100);
        w.send(1, json!({ "t": "ev", "type": "tick", "data": i }));
    }
    let back = w.welcome(3, &code, "token0002", json!({ "have": have }));
    let first = back["first"].as_u64().unwrap();
    assert!(first > have + 1, "the server no longer has what it missed");
    assert_eq!(back["events"].as_array().unwrap().len(), 5);
    assert_eq!(back["events"][0]["seq"], first);
    assert_eq!(back["seq"].as_u64().unwrap(), first + 4);
}

#[test]
fn the_host_moves_on() {
    let mut w = World::new();
    let code = w.room(3, json!({}));
    // The host drops: still the host during the grace.
    w.drop(1);
    w.recv(2);
    w.later(GRACE - 1000);
    w.hub.tick(w.now);
    assert!(w.recv(2).is_empty());
    assert_eq!(w.hub.room(&code).unwrap().host, 1);
    // 2 is dropped too when the grace ends: 3, connected, becomes the host.
    w.later(500);
    w.drop(2);
    w.later(1000);
    w.hub.tick(w.now);
    let m = w.of(3, "ev");
    assert_eq!(events(&m), vec![("leave".into(), 1), ("host".into(), 0)]);
    assert_eq!(m[1]["data"], json!({ "id": 3 }));
    assert_eq!(m[0]["data"]["why"], "gone");
    // 2 comes back; 3 leaves at once: the host is 2, the longest present.
    w.welcome(2, &code, "token0002", json!({}));
    w.recv(3);
    w.send(3, json!({ "t": "leave" }));
    let m = w.of(2, "ev");
    assert_eq!(events(&m), vec![("leave".into(), 3), ("host".into(), 0)]);
    assert_eq!(m[1]["data"]["id"], 2);
    // The host changes meta: a meta event from the host.
    w.send(2, json!({ "t": "meta", "meta": { "seed": 9 } }));
    let m = w.recv(2);
    assert_eq!(events(&m), vec![("meta".into(), 2)]);
    assert_eq!(m[0]["data"], json!({ "seed": 9 }));
}

#[test]
fn rooms_end_when_empty_or_old() {
    let mut w = World::new();
    let code = w.room(1, json!({}));
    w.drop(1);
    w.later(GRACE + 1000);
    w.hub.tick(w.now);
    let r = w.hub.room(&code).unwrap();
    assert!(r.peers.is_empty(), "the grace is over");
    // Someone can still come in for a while, and is the host.
    w.later(EMPTY_TTL - GRACE - 5000);
    w.hub.tick(w.now);
    let b = w.welcome(2, &code, "tokenBBBB", json!({}));
    assert_eq!((b["you"].clone(), b["host"].clone()), (json!(2), json!(2)));
    let kinds: Vec<_> = b["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["type"].clone())
        .collect();
    assert_eq!(
        kinds,
        vec![
            json!("join"),
            json!("leave"),
            json!("host"),
            json!("join"),
            json!("host")
        ]
    );
    w.drop(2);
    w.later(EMPTY_TTL - 1);
    w.hub.tick(w.now);
    assert!(w.hub.room(&code).is_some());
    w.later(1);
    w.hub.tick(w.now);
    assert!(w.hub.room(&code).is_none(), "empty for 15 minutes");

    // Any room ends after a day, even with people in it.
    let code = w.room(1, json!({}));
    for _ in 0..24 {
        w.later(MAX_LIFE / 24);
        w.send(1, json!({ "t": "ping", "c": 0 }));
        w.hub.tick(w.now);
    }
    assert!(w.hub.room(&code).is_none());
    let m = w.recv(1);
    assert_eq!(m.last().unwrap()["code"], "ended");
    w.send(1, json!({ "t": "ev", "type": "x" }));
    assert_eq!(w.recv(1)[0]["code"], "no-room");
}

#[test]
fn the_host_sends_someone_away() {
    let mut w = World::new();
    let code = w.room(3, json!({}));
    w.send(3, json!({ "t": "claim", "res": "gate" }));
    for i in 1..=3 {
        w.recv(i);
    }
    w.send(2, json!({ "t": "kick", "id": 3 }));
    assert_eq!(w.recv(2)[0]["code"], "host-only");
    w.send(1, json!({ "t": "kick", "id": 3 }));
    assert_eq!(
        w.recv(3),
        vec![
            json!({ "t": "err", "code": "kicked", "msg": "The host sent you away from this room." })
        ]
    );
    let m = w.recv(1);
    assert_eq!(events(&m), vec![("leave".into(), 3), ("release".into(), 0)]);
    assert_eq!(m[0]["data"]["why"], "kicked");
    // Its connection is out of the room, and its token may not come back.
    w.send(3, json!({ "t": "ev", "type": "x" }));
    assert_eq!(w.recv(3)[0]["code"], "no-room");
    assert_eq!(
        w.hello(3, &code, "token0003", json!({}))[0]["code"],
        "kicked"
    );
    assert_eq!(
        w.hello(9, &code, "token0003", json!({}))[0]["code"],
        "kicked"
    );
    w.send(1, json!({ "t": "kick", "id": 1 }));
    assert_eq!(w.recv(1)[0]["code"], "bad");
}

#[test]
fn renames_and_presence() {
    let mut w = World::new();
    w.room(2, json!({}));
    w.send(
        2,
        json!({ "t": "peer", "name": "Anna", "color": "#e05a3a" }),
    );
    let p = json!({ "t": "presence", "id": 2, "name": "Anna", "color": "#e05a3a", "on": true });
    assert_eq!(w.recv(1), vec![p.clone()]);
    assert_eq!(w.recv(2), vec![p]);
}

#[test]
fn buckets() {
    let mut b = Bucket::new(20.0, 40.0, 0);
    assert_eq!((0..50).filter(|_| b.take(0)).count(), 40);
    assert!(!b.take(49));
    assert!(b.take(50));
    assert_eq!((0..50).filter(|_| b.take(1050)).count(), 20);
    // Time going backwards takes nothing away.
    assert!(!b.take(10));
}

#[test]
fn rooms_the_server_holds() {
    let mut w = World::new();
    let code = w
        .hub
        .open_server_room("tabula", json!({ "party": "p1" }), 64, &["tabula"], w.now)
        .unwrap();
    // Peers join with the code; none of them becomes the host.
    let mut m = json!({ "t": "hello", "v": 1, "game": "tabula", "room": code, "token": "token0001", "name": "mira" });
    w.conn(1);
    w.send(1, m.clone());
    let welcome = w.of(1, "welcome").remove(0);
    assert_eq!(
        (welcome["host"].clone(), welcome["meta"]["party"].clone()),
        (json!(0), json!("p1"))
    );
    m["token"] = json!("token0002");
    w.conn(2);
    w.send(2, m);
    w.recv(1);
    w.recv(2);
    // Only the server writes its own event types, sets the meta, and nobody sends anyone away.
    w.send(
        1,
        json!({ "t": "ev", "type": "tabula", "data": { "seq": 9 } }),
    );
    assert_eq!(w.of(1, "err")[0]["code"], "bad");
    w.send(1, json!({ "t": "meta", "meta": { "party": "x" } }));
    assert_eq!(w.of(1, "err")[0]["code"], "host-only");
    w.send(1, json!({ "t": "kick", "id": 2 }));
    assert_eq!(w.of(1, "err")[0]["code"], "host-only");
    assert!(w.hub.server_event(
        &code,
        "tabula",
        json!({ "seq": 1, "id": "e1", "hash": "h" }),
        w.now
    ));
    for id in [1, 2] {
        let ev = w.of(id, "ev");
        assert_eq!(
            (
                ev[0]["type"].clone(),
                ev[0]["from"].clone(),
                ev[0]["data"]["id"].clone()
            ),
            (json!("tabula"), json!(0), json!("e1"))
        );
    }
    assert!(w
        .hub
        .server_meta(&code, json!({ "party": "p1", "rev": 3 }), w.now));
    assert_eq!(w.of(2, "ev")[0]["type"], "meta");
    w.recv(1);
    // Other events still flow; the host stays nobody when people leave.
    w.send(2, json!({ "t": "ev", "type": "tabula-prov", "data": {} }));
    assert_eq!(events(&w.recv(1)), vec![("tabula-prov".to_string(), 2)]);
    w.send(1, json!({ "t": "leave" }));
    assert_eq!(w.hub.room(&code).unwrap().host, 0);
    assert!(!w.hub.server_event("NOPE1", "tabula", json!({}), w.now));
    // Rooms that games open are as before: their opener hosts them.
    let code2 = w.room(2, json!({}));
    assert_eq!(w.hub.room(&code2).unwrap().host, 1);
    assert!(!w.hub.server_meta(&code2, json!({}), w.now));
}

#[test]
fn a_connection_let_in_for_one_room_joins_only_that_one() {
    let mut w = World::new();
    let code = w
        .hub
        .open_server_room("tabula", json!({ "party": "p1" }), 64, &["tabula"], w.now)
        .unwrap();
    let other = w
        .hub
        .open_server_room("tabula", json!({ "party": "p2" }), 64, &["tabula"], w.now)
        .unwrap();
    let (tx, rx) = channel(QUEUE);
    w.hub.connect_only(7, tx, w.now, Some(code.clone()));
    w.rx.insert(7, rx);
    let hello = |room: &str| json!({ "t": "hello", "v": 1, "game": "tabula", "room": room, "token": "token0007" });
    // It opens no room, and joins no other.
    w.send(7, hello(""));
    assert_eq!(w.of(7, "err")[0]["code"], "forbidden");
    w.send(7, hello(&other));
    assert_eq!(w.of(7, "err")[0]["code"], "forbidden");
    // Its own room, yes.
    w.send(7, hello(&code));
    assert_eq!(w.of(7, "welcome")[0]["room"], json!(code));
    // A connection with no limit joins either.
    w.conn(8);
    w.send(
        8,
        json!({ "t": "hello", "v": 1, "game": "tabula", "room": other, "token": "token0008" }),
    );
    assert_eq!(w.of(8, "welcome").len(), 1);
}
