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
//!   stacks only: never in production (the server says so loudly when it starts).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lilienstern_realtime as realtime;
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

#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub on: bool,
    pub rules: TokenRules,
    pub jwks_url: String,
}

impl Settings {
    pub fn from_env() -> Settings {
        Self::from(|k| std::env::var(k).ok())
    }

    /// The settings from a lookup of environment variables (tests pass their own).
    pub fn from(get: impl Fn(&str) -> Option<String>) -> Settings {
        let on = get("LIL_TABULA").is_some_and(|v| matches!(v.trim(), "on" | "1" | "true" | "yes"));
        let issuer = get("LIL_TABULA_ISSUER")
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "https://auth.fantasymaps.org".into());
        let issuer = issuer.trim().trim_end_matches('/').to_string();
        let audiences = get("LIL_TABULA_AUDIENCES")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let unsigned = get("LIL_TABULA_DEV_UNSIGNED").is_some_and(|v| v.trim() == "1");
        let jwks_url = get("LIL_TABULA_JWKS")
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("{issuer}/oauth/v2/keys"));
        Settings {
            on,
            rules: TokenRules {
                issuer,
                audiences,
                unsigned,
            },
            jwks_url,
        }
    }
}

struct Keys {
    jwks: Arc<Jwks>,
    fetched: Option<Instant>,
    tried: Option<Instant>,
    error: Option<String>,
}

pub struct Service {
    pub settings: Settings,
    pub tabula: Mutex<Tabula>,
    keys: Mutex<Keys>,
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
        }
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

/// `/tabula/...`: CORS for the allowed pages (others are refused), the body, the caller, the
/// routes; then the room events.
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
    let allowed = origin.map(|o| crate::allowed(o, origins));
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
        let user = svc.authenticate(head).await;
        let rest = path.strip_prefix("/tabula").unwrap_or(path);
        let now = realtime::now_ms();
        let parts: Vec<&str> = rest.trim_matches('/').split('/').collect();
        if let (true, ["parties", pid, "room"]) = (method == "GET", parts.as_slice()) {
            break 'reply room(svc, rt, pid, user.as_deref(), now);
        }
        let reply = svc.tabula.lock().unwrap().handle(
            method,
            rest,
            query_of(head),
            user.as_deref(),
            &buf,
            now,
        );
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
    let mut hub = rt.lock().unwrap();
    if let Some(c) = code.filter(|c| {
        hub.room(c)
            .is_some_and(|r| r.server_held && r.game == "tabula")
    }) {
        return (200, json!({ "room": c, "game": "tabula" }).to_string());
    }
    let meta = svc.tabula.lock().unwrap().room_meta(pid, now);
    match hub.open_server_room("tabula", meta, 64, &["tabula"], now) {
        Ok(c) => {
            drop(hub);
            svc.tabula
                .lock()
                .unwrap()
                .set_room(pid, Some(c.clone()), now);
            (200, json!({ "room": c, "game": "tabula" }).to_string())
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
    fn queries() {
        assert_eq!(
            query_of("GET /tabula/parties/p/log?after=3&limit=2 HTTP/1.1\r\nHost: x"),
            "after=3&limit=2"
        );
        assert_eq!(query_of("GET /health HTTP/1.1"), "");
    }
}
