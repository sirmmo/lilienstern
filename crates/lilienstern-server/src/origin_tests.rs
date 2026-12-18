//! Pages from origins the server does not list (LIL_TABULA_ANY_ORIGIN): Tabula's HTTP routes take
//! them with a token, a Tabula party's room with its ticket; every game's room and every other
//! route keeps the allowlist. A whole server on a local port, spoken to over TCP.

use std::collections::HashMap;
use std::hash::RandomState;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

use lilienstern_realtime as realtime;
use lilienstern_tabula::sig::unsigned_token;

use crate::{connection, scores, stats, tabula, Hub};

const LISTED: &str = "http://127.0.0.1:9";
const ELSEWHERE: &str = "https://foundry.example.net";

/// A server with Tabula on (unsigned dev tokens) and `any_origin` as given; its address.
async fn server(any_origin: bool) -> String {
    server_with(any_origin, false).await
}

/// The same, with world rooms (LIL_WORLD_ROOMS) on or off.
async fn server_with(any_origin: bool, world_rooms: bool) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let hub = Arc::new(Mutex::new(Hub {
        rooms: HashMap::new(),
        conns: HashMap::new(),
        data: None,
        random: RandomState::new(),
        counter: 0,
        monitor: stats::Monitor::new(),
    }));
    let rt = Arc::new(Mutex::new(realtime::Hub::new()));
    let scores = Arc::new(Mutex::new(scores::Scores::new(None)));
    let origins = Arc::new(vec![LISTED.to_string()]);
    let settings = tabula::Settings::from(|k| match k {
        "LIL_TABULA" => Some("on".into()),
        "LIL_TABULA_DEV_UNSIGNED" => Some("1".into()),
        "LIL_TABULA_ANY_ORIGIN" => any_origin.then(|| "on".into()),
        "LIL_WORLD_ROOMS" => world_rooms.then(|| "on".into()),
        _ => None,
    });
    assert_eq!(settings.any_origin, any_origin);
    let tab = Some(Arc::new(tabula::Service::new(settings, None)));
    let next = Arc::new(AtomicU64::new(1));
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let id = next.fetch_add(1, Ordering::Relaxed);
            tokio::spawn(connection(
                stream,
                hub.clone(),
                rt.clone(),
                id,
                origins.clone(),
                scores.clone(),
                tab.clone(),
            ));
        }
    });
    addr
}

fn token(user: &str) -> String {
    unsigned_token(user, realtime::now_ms() / 1000 + 3600)
}

/// One HTTP request; (status, the CORS origin header if any, the JSON body).
async fn call(
    addr: &str,
    method: &str,
    path: &str,
    origin: Option<&str>,
    bearer: Option<&str>,
    body: Option<Value>,
) -> (u16, Option<String>, Value) {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let text = body.map(|b| b.to_string()).unwrap_or_default();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\n");
    if let Some(o) = origin {
        req.push_str(&format!("Origin: {o}\r\n"));
    }
    if let Some(t) = bearer {
        req.push_str(&format!("Authorization: Bearer {t}\r\n"));
    }
    if method == "OPTIONS" {
        req.push_str("Access-Control-Request-Method: POST\r\nAccess-Control-Request-Headers: authorization, content-type\r\n");
    }
    req.push_str(&format!(
        "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{text}",
        text.len()
    ));
    s.write_all(req.as_bytes()).await.unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    let (head, body) = out.split_once("\r\n\r\n").unwrap();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    let cors = head
        .lines()
        .find_map(|l| l.strip_prefix("Access-Control-Allow-Origin: "))
        .map(str::to_string);
    assert!(
        !head
            .to_ascii_lowercase()
            .contains("access-control-allow-credentials"),
        "never credentials"
    );
    (
        status,
        cors,
        serde_json::from_str(body).unwrap_or(Value::Null),
    )
}

/// Opens a WebSocket at `path` from `origin`; Ok(the first message after a hello to `room` in
/// `game`), or Err(the refusal).
async fn ws(addr: &str, path: &str, origin: &str, game: &str, room: &str) -> Result<Value, String> {
    let mut req = format!("ws://{addr}{path}").into_client_request().unwrap();
    req.headers_mut().insert("origin", origin.parse().unwrap());
    let (mut w, _) = tokio_tungstenite::connect_async(req)
        .await
        .map_err(|e| e.to_string())?;
    let hello = json!({ "t": "hello", "v": 1, "game": game, "room": room, "token": "peer00001", "name": "gm" });
    w.send(Message::Text(hello.to_string())).await.unwrap();
    loop {
        match w.next().await {
            Some(Ok(Message::Text(t))) => return Ok(serde_json::from_str(&t).unwrap()),
            Some(Ok(_)) => continue,
            other => return Err(format!("{other:?}")),
        }
    }
}

/// A party mira masters, with its room: (party id, room code, ticket).
async fn party(addr: &str, origin: &str) -> (String, String, Option<String>) {
    let mira = token("mira");
    let (st, _, b) = call(
        addr,
        "POST",
        "/tabula/parties",
        Some(origin),
        Some(&mira),
        Some(json!({ "name": "The Crows", "model": "blades", "ruleset": "bitd" })),
    )
    .await;
    assert_eq!(st, 201, "{b}");
    let pid = b["party"]["id"].as_str().unwrap().to_string();
    let (st, _, r) = call(
        addr,
        "GET",
        &format!("/tabula/parties/{pid}/room"),
        Some(origin),
        Some(&mira),
        None,
    )
    .await;
    assert_eq!(st, 200, "{r}");
    (
        pid,
        r["room"].as_str().unwrap().to_string(),
        r["ticket"].as_str().map(str::to_string),
    )
}

#[tokio::test]
async fn tabula_routes_take_any_origin_with_a_token() {
    let addr = server(true).await;
    let mira = token("mira");
    // With a token: it works, and the page gets CORS for its own origin.
    let (st, cors, b) = call(
        &addr,
        "GET",
        "/tabula/me",
        Some(ELSEWHERE),
        Some(&mira),
        None,
    )
    .await;
    assert_eq!(
        (st, cors.as_deref(), b["user"].as_str()),
        (200, Some(ELSEWHERE), Some("mira"))
    );
    // Without one: 401, as for every unauthenticated call.
    let (st, _, b) = call(&addr, "GET", "/tabula/me", Some(ELSEWHERE), None, None).await;
    assert_eq!((st, b["code"].as_str()), (401, Some("auth")));
    let (st, _, _) = call(
        &addr,
        "GET",
        "/tabula/me",
        Some(ELSEWHERE),
        Some("not-a-token"),
        None,
    )
    .await;
    assert_eq!(st, 401);
    // The preflight answers for any origin.
    let (st, cors, _) = call(
        &addr,
        "OPTIONS",
        "/tabula/parties",
        Some(ELSEWHERE),
        None,
        None,
    )
    .await;
    assert_eq!((st, cors.as_deref()), (204, Some(ELSEWHERE)));
    // A party made from elsewhere, and its room with a ticket.
    let (pid, _, ticket) = party(&addr, ELSEWHERE).await;
    assert!(ticket.is_some_and(|t| t.len() == 32));
    // The caller's parties (a party picker), with a token only.
    let (st, cors, b) = call(
        &addr,
        "GET",
        "/tabula/parties?mine=1",
        Some(ELSEWHERE),
        Some(&mira),
        None,
    )
    .await;
    assert_eq!((st, cors.as_deref()), (200, Some(ELSEWHERE)), "{b}");
    assert_eq!(b["parties"][0]["id"], pid.as_str());
    assert_eq!(b["parties"][0]["role"], "master");
    let (st, _, b) = call(&addr, "GET", "/tabula/parties", Some(ELSEWHERE), None, None).await;
    assert_eq!((st, b["code"].as_str()), (401, Some("auth")));
    // Other routes keep the allowlist.
    let (st, cors, _) = call(
        &addr,
        "GET",
        "/scores/rider/best",
        Some(ELSEWHERE),
        None,
        None,
    )
    .await;
    assert_eq!((st, cors), (200, None));
}

#[tokio::test]
async fn without_the_switch_other_origins_are_refused_as_before() {
    let addr = server(false).await;
    let mira = token("mira");
    let (st, cors, b) = call(
        &addr,
        "GET",
        "/tabula/me",
        Some(ELSEWHERE),
        Some(&mira),
        None,
    )
    .await;
    assert_eq!((st, cors, b["code"].as_str()), (403, None, Some("origin")));
    let (st, cors, _) = call(
        &addr,
        "OPTIONS",
        "/tabula/parties",
        Some(ELSEWHERE),
        None,
        None,
    )
    .await;
    assert_eq!((st, cors), (403, None));
    // Listed pages work, and get no ticket (they need none).
    let (st, cors, _) = call(&addr, "GET", "/tabula/me", Some(LISTED), Some(&mira), None).await;
    assert_eq!((st, cors.as_deref()), (200, Some(LISTED)));
    let (_, room, ticket) = party(&addr, LISTED).await;
    assert_eq!(ticket, None);
    assert!(ws(&addr, "/rt", ELSEWHERE, "tabula", &room).await.is_err());
    assert!(ws(&addr, "/rt", LISTED, "tabula", &room).await.unwrap()["t"] == "welcome");
}

#[tokio::test]
async fn a_party_room_takes_any_origin_with_its_ticket_and_games_keep_the_allowlist() {
    let addr = server(true).await;
    let (_, room, ticket) = party(&addr, ELSEWHERE).await;
    let ticket = ticket.unwrap();
    // From elsewhere with the ticket: welcome, in the party's room.
    let w = ws(
        &addr,
        &format!("/rt?ticket={ticket}"),
        ELSEWHERE,
        "tabula",
        &room,
    )
    .await
    .unwrap();
    assert_eq!(
        (w["t"].as_str(), w["room"].as_str()),
        (Some("welcome"), Some(room.as_str()))
    );
    // The ticket names that room only: no other room, no new one.
    let (_, other, _) = party(&addr, ELSEWHERE).await;
    let e = ws(
        &addr,
        &format!("/rt?ticket={ticket}"),
        ELSEWHERE,
        "tabula",
        &other,
    )
    .await
    .unwrap();
    assert_eq!(e["code"], "forbidden");
    let e = ws(
        &addr,
        &format!("/rt?ticket={ticket}"),
        ELSEWHERE,
        "rider",
        "",
    )
    .await
    .unwrap();
    assert_eq!(e["code"], "forbidden");
    // Without a ticket, or with a wrong one: refused at the door.
    assert!(ws(&addr, "/rt", ELSEWHERE, "tabula", &room).await.is_err());
    assert!(ws(
        &addr,
        "/rt?ticket=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        ELSEWHERE,
        "tabula",
        &room
    )
    .await
    .is_err());
    // Games' rooms (realtime and lockstep) keep the allowlist.
    assert!(ws(&addr, "/rt", ELSEWHERE, "rider", "").await.is_err());
    assert!(ws(
        &addr,
        &format!("/play?ticket={ticket}"),
        ELSEWHERE,
        "rider",
        ""
    )
    .await
    .is_err());
    assert_eq!(
        ws(&addr, "/rt", LISTED, "rider", "").await.unwrap()["t"],
        "welcome"
    );
    // A ticket comes only to someone at the table.
    let (pid, _, _) = party(&addr, ELSEWHERE).await;
    let (st, _, _) = call(
        &addr,
        "GET",
        &format!("/tabula/parties/{pid}/room"),
        Some(ELSEWHERE),
        Some(&token("eve")),
        None,
    )
    .await;
    assert_eq!(st, 403);
}

#[tokio::test]
async fn an_app_token_appends_transcripts_over_http_and_joins_no_room() {
    let addr = server(true).await;
    let (pid, _, _) = party(&addr, ELSEWHERE).await;
    let mira = token("mira");
    let (st, _, g) = call(
        &addr,
        "POST",
        &format!("/tabula/parties/{pid}/apps"),
        None,
        Some(&mira),
        Some(json!({ "app": "scribe" })),
    )
    .await;
    assert_eq!(st, 201, "{g}");
    let app = g["token"].as_str().unwrap().to_string();
    // From a server (no Origin) and from a page elsewhere alike: the token is checked by the
    // party, never sent to the identity provider.
    for origin in [None, Some(ELSEWHERE)] {
        let (st, _, p) = call(
            &addr,
            "GET",
            &format!("/tabula/parties/{pid}"),
            origin,
            Some(&app),
            None,
        )
        .await;
        assert_eq!((st, p["you"]["role"].as_str()), (200, Some("app")), "{p}");
    }
    let seg = json!({ "v": "tabula/0.1", "id": "scribe-seg-1", "party": pid, "type": "transcript.segment",
        "mode": "commit", "from": { "role": "app", "app": "scribe" }, "to": ["master"],
        "at": { "real": "2026-12-17T20:00:00.000Z" },
        "body": { "session": 1, "segment": "scribe-seg-1", "text": "We ride at dawn.", "t0": "2026-12-17T20:00:00.000Z",
                  "speaker": { "label": "GM", "index": 0, "role": "master", "attribution": "device", "confidence": 0.9 } } });
    let (st, _, r) = call(
        &addr,
        "POST",
        &format!("/tabula/parties/{pid}/log"),
        None,
        Some(&app),
        Some(json!({ "entry": seg })),
    )
    .await;
    assert_eq!(
        (st, r["entry"]["auth"]["role"].as_str()),
        (201, Some("app")),
        "{r}"
    );
    let (st, _, _) = call(
        &addr,
        "GET",
        &format!("/tabula/parties/{pid}/room"),
        None,
        Some(&app),
        None,
    )
    .await;
    assert_eq!(st, 403);
    // Nor does it list parties.
    let (st, _, e) = call(&addr, "GET", "/tabula/parties", None, Some(&app), None).await;
    assert_eq!((st, e["code"].as_str()), (403, Some("forbidden")));
    // A made-up app token is no token, from anywhere.
    let fake = format!("lilapp.{pid}.aaaaaaaaa.nope");
    let (st, _, _) = call(
        &addr,
        "GET",
        &format!("/tabula/parties/{pid}"),
        Some(ELSEWHERE),
        Some(&fake),
        None,
    )
    .await;
    assert_eq!(st, 401);
}

#[tokio::test]
async fn a_shared_world_room_takes_signed_in_tables_from_anywhere_with_its_ticket() {
    let addr = server_with(true, true).await;
    let get = |who: Option<String>, path: &'static str| {
        let addr = addr.clone();
        async move { call(&addr, "GET", path, Some(ELSEWHERE), who.as_deref(), None).await }
    };
    // Two GMs (two Foundry worlds) asking for the same shared world get the same room.
    let (st, cors, a) = get(Some(token("mira")), "/tabula/worlds/toril/room").await;
    assert_eq!((st, cors.as_deref()), (200, Some(ELSEWHERE)), "{a}");
    assert_eq!(a["game"], "ofm-world");
    let (_, _, b) = get(Some(token("bo")), "/tabula/worlds/toril/room").await;
    assert_eq!(a["room"], b["room"]);
    assert_ne!(a["ticket"], b["ticket"], "a ticket per user");
    // Another world, or an area of it, is another room.
    let (_, _, c) = get(Some(token("mira")), "/tabula/worlds/barovia2/room").await;
    let (_, _, d) = get(
        Some(token("mira")),
        "/tabula/worlds/toril/room?area=12/1179/1503",
    )
    .await;
    assert_ne!(a["room"], c["room"]);
    assert_ne!(a["room"], d["room"]);
    assert_eq!(d["area"], "12/1179/1503");
    // Both tables join it from their own pages with their tickets.
    let room = a["room"].as_str().unwrap();
    for t in [&a["ticket"], &b["ticket"]] {
        let w = ws(
            &addr,
            &format!("/rt?ticket={}", t.as_str().unwrap()),
            ELSEWHERE,
            "ofm-world",
            room,
        )
        .await
        .unwrap();
        assert_eq!(
            (w["t"].as_str(), w["room"].as_str()),
            (Some("welcome"), Some(room)),
            "{w}"
        );
        assert_eq!(w["host"], 0, "the server holds it");
        assert_eq!(w["meta"]["world"], "toril");
    }
    // The ticket opens that room only.
    let e = ws(
        &addr,
        &format!("/rt?ticket={}", a["ticket"].as_str().unwrap()),
        ELSEWHERE,
        "ofm-world",
        c["room"].as_str().unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(e["code"], "forbidden");
    // Nobody signed in: no room. Bad names: refused.
    let (st, _, _) = get(None, "/tabula/worlds/toril/room").await;
    assert_eq!(st, 401);
    for bad in [
        "/tabula/worlds/to%20ril/room",
        "/tabula/worlds/toril/room?area=a%3Cb",
    ] {
        let (st, _, e) = get(Some(token("mira")), bad).await;
        assert_eq!((st, e["code"].as_str()), (400, Some("bad")), "{bad}");
    }
}

#[tokio::test]
async fn world_rooms_are_off_unless_switched_on() {
    let addr = server_with(true, false).await;
    let (st, _, e) = call(
        &addr,
        "GET",
        "/tabula/worlds/toril/room",
        Some(ELSEWHERE),
        Some(&token("mira")),
        None,
    )
    .await;
    assert_eq!((st, e["code"].as_str()), (404, Some("off")));
}

#[tokio::test]
async fn the_log_viewer_is_served_and_its_own_origin_may_call_tabula() {
    // Without LIL_TABULA_ANY_ORIGIN, a page elsewhere is refused, but the server's own origin
    // (the log viewer at /tabula/log/) is not.
    let addr = server(false).await;
    let own = format!("http://{addr}");
    let (st, cors, b) = call(
        &addr,
        "GET",
        "/tabula/me",
        Some(&own),
        Some(&token("ana")),
        None,
    )
    .await;
    assert_eq!(
        (st, cors.as_deref(), b["user"].as_str()),
        (200, Some(own.as_str()), Some("ana"))
    );
    let (st, _, _) = call(
        &addr,
        "GET",
        "/tabula/me",
        Some("http://127.0.0.1:1"),
        Some(&token("ana")),
        None,
    )
    .await;
    assert_eq!(st, 403);
    // The page, its config (dev: this test server takes unsigned tokens), the redirect.
    let (st, _, _) = call(&addr, "GET", "/tabula/log/", None, None, None).await;
    assert_eq!(st, 200);
    let (st, _, c) = call(&addr, "GET", "/tabula/log/config.json", None, None, None).await;
    assert_eq!((st, &c["dev"]), (200, &json!(true)));
    let (st, _, _) = call(&addr, "GET", "/tabula/log", None, None, None).await;
    assert_eq!(st, 301);
    let (st, _, _) = call(&addr, "GET", "/tabula/log/secret.txt", None, None, None).await;
    assert_eq!(st, 404);
}
