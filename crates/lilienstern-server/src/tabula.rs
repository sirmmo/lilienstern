//! Tabula's party logs on this server (crate lilienstern-tabula, docs/TABULA.md): plain HTTP
//! under `/tabula/`, callers authenticated with the OIDC bearer tokens of AOTM's identity
//! provider (Zitadel), and appended entries announced in each party's realtime room (`/rt`,
//! game `tabula`), which this server holds itself.
//!
//! Settings, from the environment (Tabula is off unless `LIL_TABULA=on`):
//!
//! * `LIL_TABULA`: `on` to serve it (default off: `/tabula/` answers 404 and nothing else changes);
//! * `LIL_TABULA_ISSUER`: the tokens' issuer (default `https://auth.fantasymaps.org`);
//! * `LIL_TABULA_AUDIENCES`: accepted audiences, comma-separated (the OIDC client ids); empty:
//!   not checked, as AOTM does;
//! * `LIL_TABULA_JWKS`: the issuer's keys (default `<issuer>/oauth/v2/keys`, Zitadel's);
//! * `LIL_TABULA_DEV_UNSIGNED`: `1` accepts unsigned tokens (`alg: none`) at their word. For test
//!   stacks only: never in production (the server says so loudly when it starts);
//! * `LIL_TABULA_ANY_ORIGIN`: `on` lets pages from any origin call `/tabula/` with a bearer token
//!   (refused without one: 401) and join a Tabula party's room with the ticket that
//!   `GET .../room` gives a seated caller. Tokens are bearer tokens, not cookies, so a page
//!   elsewhere can do nothing its user's token could not. Off by default: then only the
//!   `LIL_ORIGINS` pages may, as for every other route and every game's rooms;
//! * `LIL_WORLD_ROOMS`: `on` serves `GET /tabula/worlds/{world}/room[?area=]`: a realtime room
//!   (game `ofm-world`) this server holds for one shared OpenFantasyMap world (or one area of it),
//!   for any signed-in user, with a ticket when `LIL_TABULA_ANY_ORIGIN` is on. Tables in different
//!   Foundry worlds meet there (ofm-shared-world, docs/TABULA.md "World rooms"). Default off;
//! * `LIL_TABULA_VIEWER_CLIENT`: the OIDC client id the log viewer (`/tabula/log/`, viewer.rs)
//!   signs in with (default the first of `LIL_TABULA_AUDIENCES`, else AOTM's frontend's).
//!
//! A page on this server's own origin (the log viewer) is always let in: its `Origin` is the
//! scheme and the `Host` the request came to.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lilienstern_realtime as realtime;
use lilienstern_tabula::party::APP_PREFIX;
use lilienstern_tabula::service::MAX_BODY;
use lilienstern_tabula::sig::{alg_of, verify_token, Jwks, TokenError, TokenRules};
use lilienstern_tabula::Tabula;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// The keys are fetched again after this, or sooner for a key they do not have (at most once a
/// minute).
const JWKS_TTL: Duration = Duration::from_secs(3600);
const JWKS_RETRY: Duration = Duration::from_secs(60);
/// A room ticket is good for this long (a room lasts a day at most), and the server keeps at
/// most this many (the oldest go first).
const TICKET_TTL_MS: u64 = 24 * 3600 * 1000;
const MAX_TICKETS: usize = 20_000;
/// The game of the rooms shared OpenFantasyMap worlds meet in, and how many of them at once.
pub const WORLD_GAME: &str = "ofm-world";
const MAX_WORLD_ROOMS: usize = 256;
const WORLD_ROOM_CAP: u64 = 64;

#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub on: bool,
    /// `LIL_TABULA_ANY_ORIGIN`: pages from any origin, with a token (or a room ticket).
    pub any_origin: bool,
    /// `LIL_WORLD_ROOMS`: rooms for shared OpenFantasyMap worlds, for any signed-in user.
    pub world_rooms: bool,
    pub rules: TokenRules,
    pub jwks_url: String,
    /// `LIL_TABULA_VIEWER_CLIENT`: the client id the log viewer signs in with.
    pub viewer_client: String,
}

/// AOTM's frontend's client id at the identity provider: the log viewer's when nothing else is
/// set (its redirect URI `https://<host>/tabula/log/` must be registered there).
pub const AOTM_CLIENT: &str = "336784454796257311";

impl Settings {
    pub fn from_env() -> Settings {
        Self::from(|k| std::env::var(k).ok())
    }

    /// The settings from a lookup of environment variables (tests pass their own).
    pub fn from(get: impl Fn(&str) -> Option<String>) -> Settings {
        let yes = |k: &str| get(k).is_some_and(|v| matches!(v.trim(), "on" | "1" | "true" | "yes"));
        let on = yes("LIL_TABULA");
        let any_origin = yes("LIL_TABULA_ANY_ORIGIN");
        let world_rooms = yes("LIL_WORLD_ROOMS");
        let issuer = get("LIL_TABULA_ISSUER")
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "https://auth.fantasymaps.org".into());
        let issuer = issuer.trim().trim_end_matches('/').to_string();
        let audiences: Vec<String> = get("LIL_TABULA_AUDIENCES")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let viewer_client = get("LIL_TABULA_VIEWER_CLIENT")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| audiences.first().cloned())
            .unwrap_or_else(|| AOTM_CLIENT.into());
        let unsigned = get("LIL_TABULA_DEV_UNSIGNED").is_some_and(|v| v.trim() == "1");
        let jwks_url = get("LIL_TABULA_JWKS")
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("{issuer}/oauth/v2/keys"));
        Settings {
            on,
            any_origin,
            world_rooms,
            rules: TokenRules {
                issuer,
                audiences,
                unsigned,
            },
            jwks_url,
            viewer_client,
        }
    }
}

struct Keys {
    jwks: Arc<Jwks>,
    fetched: Option<Instant>,
    tried: Option<Instant>,
    error: Option<String>,
}

/// A ticket to one party's room, for a page from an origin the server does not list.
struct Ticket {
    room: String,
    user: String,
    expires: u64,
}

pub struct Service {
    pub settings: Settings,
    pub tabula: Mutex<Tabula>,
    keys: Mutex<Keys>,
    tickets: Mutex<HashMap<String, Ticket>>,
    /// Shared worlds' rooms: "world" or "world/area" → room code.
    worlds: Mutex<HashMap<String, String>>,
}

impl Service {
    pub fn new(settings: Settings, data: Option<std::path::PathBuf>) -> Service {
        Service {
            settings,
            tabula: Mutex::new(Tabula::new(data)),
            keys: Mutex::new(Keys {
                jwks: Arc::new(Jwks::default()),
                fetched: None,
                tried: None,
                error: None,
            }),
            tickets: Mutex::new(HashMap::new()),
            worlds: Mutex::new(HashMap::new()),
        }
    }

    /// A ticket that lets `user` (seated at the party whose room `room` is) join that room from
    /// any page: the same one again while it is good for more than an hour.
    pub fn ticket(&self, room: &str, user: &str, now: u64) -> String {
        let mut t = self.tickets.lock().unwrap();
        t.retain(|_, x| x.expires > now);
        if let Some((k, _)) = t
            .iter()
            .find(|(_, x)| x.room == room && x.user == user && x.expires > now + 3_600_000)
        {
            return k.clone();
        }
        if t.len() >= MAX_TICKETS {
            if let Some(k) = t
                .iter()
                .min_by_key(|(_, x)| x.expires)
                .map(|(k, _)| k.clone())
            {
                t.remove(&k);
            }
        }
        let key = ticket_word();
        t.insert(
            key.clone(),
            Ticket {
                room: room.to_string(),
                user: user.to_string(),
                expires: now + TICKET_TTL_MS,
            },
        );
        key
    }

    /// The room a ticket lets a connection join, while it is good.
    pub fn room_of_ticket(&self, ticket: &str, now: u64) -> Option<String> {
        let t = self.tickets.lock().unwrap();
        t.get(ticket)
            .filter(|x| x.expires > now)
            .map(|x| x.room.clone())
    }

    /// What /health and the stats page say about Tabula.
    pub fn report(&self) -> Value {
        let k = self.keys.lock().unwrap();
        let mut r = self.tabula.lock().unwrap().report();
        r["enabled"] = json!(true);
        r["auth"] = json!(if self.settings.rules.unsigned {
            "dev-unsigned"
        } else {
            "oidc"
        });
        r["issuer"] = json!(self.settings.rules.issuer);
        r["anyOrigin"] = json!(self.settings.any_origin);
        r["jwks"] = json!({
            "keys": k.jwks.len(),
            "age": k.fetched.map(|t| t.elapsed().as_secs()),
            "error": k.error,
        });
        r
    }

    /// Fetches the issuer's keys (blocking I/O, off the runtime's threads).
    async fn fetch_keys(&self) {
        {
            let mut k = self.keys.lock().unwrap();
            if k.tried.is_some_and(|t| t.elapsed() < JWKS_RETRY) {
                return;
            }
            k.tried = Some(Instant::now());
        }
        let url = self.settings.jwks_url.clone();
        let got = tokio::task::spawn_blocking(move || {
            ureq::get(&url)
                .timeout(Duration::from_secs(5))
                .call()
                .map_err(|e| e.to_string())
                .and_then(|r| r.into_string().map_err(|e| e.to_string()))
                .and_then(|t| Jwks::parse(&t))
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
        let mut k = self.keys.lock().unwrap();
        match got {
            Ok(j) => {
                eprintln!("tabula: {} keys from {}", j.len(), self.settings.jwks_url);
                k.jwks = Arc::new(j);
                k.fetched = Some(Instant::now());
                k.error = None;
            }
            Err(e) => {
                eprintln!(
                    "tabula: cannot fetch the keys from {}: {e}",
                    self.settings.jwks_url
                );
                k.error = Some(e);
            }
        }
    }

    /// The user a bearer token names, if it verifies.
    pub async fn authenticate(&self, head: &str) -> Option<String> {
        let token = crate::header(head, "authorization")?
            .strip_prefix("Bearer ")?
            .trim()
            .to_string();
        let now = realtime::now_ms() / 1000;
        for attempt in 0..2 {
            let (jwks, stale) = {
                let k = self.keys.lock().unwrap();
                (
                    k.jwks.clone(),
                    k.fetched.map_or(true, |t| t.elapsed() > JWKS_TTL),
                )
            };
            if stale && attempt == 0 && alg_of(&token).as_deref() != Some("none") {
                self.fetch_keys().await;
                continue;
            }
            match verify_token(&token, &jwks, &self.settings.rules, now) {
                Ok(u) => return Some(u),
                Err(TokenError::UnknownKey(_)) if attempt == 0 => self.fetch_keys().await,
                Err(_) => return None,
            }
        }
        None
    }
}

/// 32 letters and digits from the system's randomness.
fn ticket_word() -> String {
    const L: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789";
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).expect("the system's randomness");
    b.iter()
        .map(|x| L[(*x as usize) % L.len()] as char)
        .collect()
}

/// A query parameter's value (as sent: tickets need no decoding).
pub fn param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

fn status_line(code: u16) -> &'static str {
    match code {
        200 => "200 OK",
        201 => "201 Created",
        204 => "204 No Content",
        400 => "400 Bad Request",
        401 => "401 Unauthorized",
        403 => "403 Forbidden",
        404 => "404 Not Found",
        405 => "405 Method Not Allowed",
        408 => "408 Request Timeout",
        409 => "409 Conflict",
        413 => "413 Payload Too Large",
        422 => "422 Unprocessable Entity",
        429 => "429 Too Many Requests",
        507 => "507 Insufficient Storage",
        _ => "500 Internal Server Error",
    }
}

/// The query string of the request line.
pub fn query_of(head: &str) -> &str {
    head.lines()
        .next()
        .and_then(|l| l.split(' ').nth(1))
        .and_then(|t| t.split_once('?'))
        .map_or("", |(_, q)| q)
}

/// Is `origin` this server's own (a page it served, such as the log viewer)? The scheme and the
/// `Host` the request was sent to: a browser sets `Origin` itself, so a page elsewhere cannot
/// claim it.
pub fn same_origin(origin: &str, head: &str) -> bool {
    let Some(host) = crate::header(head, "host").filter(|h| !h.is_empty()) else {
        return false;
    };
    origin == format!("https://{host}") || origin == format!("http://{host}")
}

/// `/tabula/...`: CORS for the allowed pages (others are refused, or with `any_origin` let in
/// with a token), the body, the caller, the routes; then the room events.
#[allow(clippy::too_many_arguments)]
pub async fn http(
    mut stream: TcpStream,
    head: &str,
    method: &str,
    path: &str,
    svc: Option<&Service>,
    rt: &Mutex<realtime::Hub>,
    origins: &[String],
) {
    let origin = crate::header(head, "origin");
    let listed = origin.map(|o| crate::allowed(o, origins) || same_origin(o, head));
    // A page elsewhere, let in because Tabula takes any origin: it must bring a token.
    let foreign = listed == Some(false) && svc.is_some_and(|s| s.settings.any_origin);
    let allowed = if foreign { Some(true) } else { listed };
    // No credentials: callers send bearer tokens, never cookies.
    let cors = match (origin, allowed) {
        (Some(o), Some(true)) => format!(
            "Access-Control-Allow-Origin: {o}\r\nVary: Origin\r\nAccess-Control-Allow-Methods: GET, POST, PUT, DELETE, OPTIONS\r\n\
             Access-Control-Allow-Headers: Authorization, Content-Type\r\nAccess-Control-Max-Age: 600\r\n"
        ),
        _ => String::new(),
    };
    let (status, body) = 'reply: {
        let Some(svc) = svc else {
            break 'reply (
                404,
                json!({ "code": "off", "why": "Tabula is not served here" }).to_string(),
            );
        };
        if allowed == Some(false) {
            break 'reply (
                403,
                json!({ "code": "origin", "why": "this page may not call the server" }).to_string(),
            );
        }
        if method == "OPTIONS" {
            break 'reply (204, String::new());
        }
        let len = crate::header(head, "content-length")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        if len > MAX_BODY {
            break 'reply (
                413,
                json!({ "code": "size", "why": format!("a request is at most {MAX_BODY} bytes") })
                    .to_string(),
            );
        }
        let mut buf = vec![0u8; len];
        if len > 0
            && !matches!(
                tokio::time::timeout(Duration::from_secs(10), stream.read_exact(&mut buf)).await,
                Ok(Ok(_))
            )
        {
            break 'reply (
                408,
                json!({ "code": "timeout", "why": "the body did not come" }).to_string(),
            );
        }
        // An app token (the master's grant to one app, for one party) is checked by the party
        // itself, not by the identity provider.
        let app_token = crate::header(head, "authorization")
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::trim)
            .filter(|t| t.starts_with(APP_PREFIX))
            .map(str::to_string);
        let user = match app_token {
            Some(_) => None,
            None => svc.authenticate(head).await,
        };
        if foreign && user.is_none() && app_token.is_none() {
            break 'reply (
                401,
                json!({ "code": "auth", "why": "sign in first: pages from elsewhere need a token" })
                    .to_string(),
            );
        }
        let rest = path.strip_prefix("/tabula").unwrap_or(path);
        let now = realtime::now_ms();
        let parts: Vec<&str> = rest.trim_matches('/').split('/').collect();
        if let (true, ["worlds", world, "room"]) = (method == "GET", parts.as_slice()) {
            if app_token.is_some() {
                break 'reply (
                    403,
                    json!({ "code": "forbidden", "why": "an app token joins no room" }).to_string(),
                );
            }
            let area = param(query_of(head), "area").unwrap_or("");
            break 'reply world_room(svc, rt, world, area, user.as_deref(), now);
        }
        if let (true, ["parties", pid, "room"]) = (method == "GET", parts.as_slice()) {
            if app_token.is_some() {
                break 'reply (
                    403,
                    json!({ "code": "forbidden", "why": "an app token joins no room" }).to_string(),
                );
            }
            break 'reply room(svc, rt, pid, user.as_deref(), now);
        }
        let reply = match &app_token {
            Some(t) => {
                svc.tabula
                    .lock()
                    .unwrap()
                    .handle_app(method, rest, query_of(head), t, &buf, now)
            }
            None => svc.tabula.lock().unwrap().handle(
                method,
                rest,
                query_of(head),
                user.as_deref(),
                &buf,
                now,
            ),
        };
        if !reply.announce.is_empty() {
            let mut hub = rt.lock().unwrap();
            for (code, data) in reply.announce {
                hub.server_event(&code, "tabula", data, now);
            }
        }
        (reply.status, reply.body)
    };
    let mut out = format!(
        "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\n{cors}Connection: close\r\n\r\n",
        status_line(status),
        if method == "HEAD" { 0 } else { body.len() }
    );
    if method != "HEAD" {
        out.push_str(&body);
    }
    let _ = stream.write_all(out.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// A world slug as OpenFantasyMap's catalogue has them, or an area inside one (a tile `z/x/y`,
/// a region's key).
fn world_word(s: &str, max: usize, slash: bool) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || (slash && b == b'/'))
}

/// A shared world's realtime room (game `ofm-world`): the one it has, or a new one this server
/// holds. Any signed-in user may have it (and a ticket for it when pages come from anywhere): what
/// a table shares there is what it chooses to show other tables, as on the MQTT broker before.
fn world_room(
    svc: &Service,
    rt: &Mutex<realtime::Hub>,
    world: &str,
    area: &str,
    user: Option<&str>,
    now: u64,
) -> (u16, String) {
    if !svc.settings.world_rooms {
        return (
            404,
            json!({ "code": "off", "why": "world rooms are not served here" }).to_string(),
        );
    }
    let Some(user) = user else {
        return (
            401,
            json!({ "code": "auth", "why": "sign in first" }).to_string(),
        );
    };
    if !world_word(world, 64, false) || !(area.is_empty() || world_word(area, 32, true)) {
        return (
            400,
            json!({ "code": "bad", "why": "which world (letters, digits, - and _) and area?" })
                .to_string(),
        );
    }
    let key = if area.is_empty() {
        world.to_string()
    } else {
        format!("{world}/{area}")
    };
    let answer = |c: &str| {
        let mut a = json!({ "room": c, "game": WORLD_GAME, "world": world, "area": area });
        if svc.settings.any_origin {
            a["ticket"] = json!(svc.ticket(c, user, now));
        }
        (200, a.to_string())
    };
    let mut hub = rt.lock().unwrap();
    let mut worlds = svc.worlds.lock().unwrap();
    let alive = |hub: &realtime::Hub, c: &str| {
        hub.room(c)
            .is_some_and(|r| r.server_held && r.game == WORLD_GAME)
    };
    if let Some(c) = worlds.get(&key).filter(|c| alive(&hub, c)) {
        return answer(c);
    }
    worlds.retain(|_, c| alive(&hub, c));
    if worlds.len() >= MAX_WORLD_ROOMS {
        return (
            503,
            json!({ "code": "server-full", "why": "too many shared worlds are open: try again later" })
                .to_string(),
        );
    }
    let meta = json!({ "world": world, "area": area, "kind": "shared-world" });
    match hub.open_server_room(WORLD_GAME, meta, WORLD_ROOM_CAP, &[], now) {
        Ok(c) => {
            worlds.insert(key, c.clone());
            drop(worlds);
            drop(hub);
            answer(&c)
        }
        Err(r) => (503, json!({ "code": r.code, "why": r.msg }).to_string()),
    }
}

/// The party's realtime room: the one it has, or a new one this server holds.
fn room(
    svc: &Service,
    rt: &Mutex<realtime::Hub>,
    pid: &str,
    user: Option<&str>,
    now: u64,
) -> (u16, String) {
    let code = match svc.tabula.lock().unwrap().room_of(pid, user, now) {
        Ok(c) => c,
        Err(r) => return (r.status, r.body),
    };
    // With any origin on, a ticket for the room: pages from elsewhere connect with it.
    let answer = |c: &str| {
        let mut a = json!({ "room": c, "game": "tabula" });
        if let (true, Some(u)) = (svc.settings.any_origin, user) {
            a["ticket"] = json!(svc.ticket(c, u, now));
        }
        (200, a.to_string())
    };
    let mut hub = rt.lock().unwrap();
    if let Some(c) = code.filter(|c| {
        hub.room(c)
            .is_some_and(|r| r.server_held && r.game == "tabula")
    }) {
        return answer(&c);
    }
    let meta = svc.tabula.lock().unwrap().room_meta(pid, now);
    match hub.open_server_room("tabula", meta, 64, &["tabula"], now) {
        Ok(c) => {
            drop(hub);
            svc.tabula
                .lock()
                .unwrap()
                .set_room(pid, Some(c.clone()), now);
            answer(&c)
        }
        Err(r) => (503, json!({ "code": r.code, "why": r.msg }).to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsigned_tokens_are_off_unless_asked_for() {
        let none = Settings::from(|_| None);
        assert!(!none.on, "Tabula is off by default");
        assert!(
            !none.rules.unsigned,
            "unsigned tokens are refused by default"
        );
        assert_eq!(none.jwks_url, "https://auth.fantasymaps.org/oauth/v2/keys");
        let on = Settings::from(|k| match k {
            "LIL_TABULA" => Some("on".into()),
            "LIL_TABULA_ISSUER" => Some("https://id.example/".into()),
            "LIL_TABULA_AUDIENCES" => Some("a, b".into()),
            _ => None,
        });
        assert!(on.on && !on.rules.unsigned);
        assert_eq!(
            (on.rules.issuer.as_str(), on.rules.audiences.clone()),
            ("https://id.example", vec!["a".to_string(), "b".to_string()])
        );
        assert_eq!(on.jwks_url, "https://id.example/oauth/v2/keys");
        assert_eq!(on.viewer_client, "a", "the first audience");
        assert_eq!(none.viewer_client, AOTM_CLIENT);
        let set = Settings::from(|k| (k == "LIL_TABULA_VIEWER_CLIENT").then(|| " v1 ".into()));
        assert_eq!(set.viewer_client, "v1");
        // Only exactly "1" turns it on.
        for v in ["", "0", "yes", "true"] {
            assert!(
                !Settings::from(|k| (k == "LIL_TABULA_DEV_UNSIGNED").then(|| v.to_string()))
                    .rules
                    .unsigned,
                "{v}"
            );
        }
        assert!(
            Settings::from(|k| (k == "LIL_TABULA_DEV_UNSIGNED").then(|| "1".to_string()))
                .rules
                .unsigned
        );
    }

    #[test]
    fn same_origin_is_the_host_the_request_came_to() {
        let head = "GET /tabula/me HTTP/1.1\r\nHost: lilienstern.fantasymaps.org\r\nOrigin: x";
        assert!(same_origin("https://lilienstern.fantasymaps.org", head));
        assert!(same_origin("http://lilienstern.fantasymaps.org", head));
        for no in [
            "https://lilienstern.fantasymaps.org.evil.example",
            "https://evil.example",
            "https://lilienstern.fantasymaps.org:444",
            "null",
        ] {
            assert!(!same_origin(no, head), "{no}");
        }
        assert!(!same_origin("https://", "GET / HTTP/1.1\r\nHost: "));
        assert!(!same_origin("https://x", "GET / HTTP/1.1"));
    }

    #[test]
    fn queries() {
        assert_eq!(
            query_of("GET /tabula/parties/p/log?after=3&limit=2 HTTP/1.1\r\nHost: x"),
            "after=3&limit=2"
        );
        assert_eq!(query_of("GET /health HTTP/1.1"), "");
    }
}
