//! The party log viewer (docs/TABULA.md, "The log viewer"): a small static page at
//! `/tabula/log/`, kept in the binary, where a signed-in user sees the parties at their tables and
//! reads each one's log as the server lets them (stubs for what they may not read). The page
//! signs in with the identity provider itself (authorization code with PKCE, or a code typed on
//! another device) and calls `/tabula/` with the token it gets, like any other client; it sees
//! nothing the routes would not give that token.
//!
//! * `GET /tabula/log` → 301 to `/tabula/log/`;
//! * `GET /tabula/log/` → the page (the OIDC redirect URI too: `https://<host>/tabula/log/`);
//! * `GET /tabula/log/<file>` → its scripts, styles and the vendored hashing of the reference
//!   library;
//! * `GET /tabula/log/config.json` → `{issuer, clientId, dev}`: whom to sign in with, and whether
//!   this server takes unsigned tokens (LIL_TABULA_DEV_UNSIGNED), the only case in which the page
//!   offers a dev sign-in. A production server says `dev: false`, and would refuse such a token
//!   anyway.
//!
//! Every answer is served with a strict Content-Security-Policy (scripts and styles from this
//! origin only, no inline code; connections to this origin and the issuer), no referrer (the
//! redirect brings a code in the address), no framing, and `Cache-Control: no-cache` with an
//! ETag, so a deploy is seen at once and an unchanged file costs a 304.

use std::sync::OnceLock;

use lilienstern_tabula::canonical::sha256_hex;
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

use crate::tabula::Service;

/// The page's files: (name, content type, content).
const FILES: &[(&str, &str, &str)] = &[
    (
        "index.html",
        "text/html; charset=utf-8",
        include_str!("../viewer/index.html"),
    ),
    (
        "viewer.css",
        "text/css; charset=utf-8",
        include_str!("../viewer/viewer.css"),
    ),
    (
        "viewer.js",
        "text/javascript; charset=utf-8",
        include_str!("../viewer/viewer.js"),
    ),
    (
        "render.js",
        "text/javascript; charset=utf-8",
        include_str!("../viewer/render.js"),
    ),
    (
        "auth.js",
        "text/javascript; charset=utf-8",
        include_str!("../viewer/auth.js"),
    ),
    (
        "i18n.js",
        "text/javascript; charset=utf-8",
        include_str!("../viewer/i18n.js"),
    ),
    (
        "tabula-hash.js",
        "text/javascript; charset=utf-8",
        include_str!("../viewer/tabula-hash.js"),
    ),
];

/// Where the page lives.
pub const BASE: &str = "/tabula/log/";

/// Is `path` the viewer's?
pub fn is_viewer(path: &str) -> bool {
    path == "/tabula/log" || path.starts_with(BASE)
}

/// The issuer's origin (`https://auth.example` of `https://auth.example/some/path`), for the CSP.
fn origin_of(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
    let host = rest.split('/').next().unwrap_or("");
    // Nothing that could end the directive or add another.
    let host: String = host
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
        .collect();
    let scheme = if scheme == "http" { "http" } else { "https" };
    format!("{scheme}://{host}")
}

/// The Content-Security-Policy of every answer: this origin's scripts and styles only, fetches
/// to this origin and the identity provider, nothing framed, no forms, no base.
pub fn csp(issuer: &str) -> String {
    format!(
        "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
         connect-src 'self' {}; form-action 'none'; base-uri 'none'; frame-ancestors 'none'",
        origin_of(issuer)
    )
}

/// The ETag of each file, made once.
fn etags() -> &'static Vec<String> {
    static TAGS: OnceLock<Vec<String>> = OnceLock::new();
    TAGS.get_or_init(|| {
        FILES
            .iter()
            .map(|(_, _, body)| format!("\"{}\"", &sha256_hex(body.as_bytes())[..20]))
            .collect()
    })
}

/// An answer: status line, headers (beyond the common ones), body.
pub struct Answer {
    pub status: &'static str,
    pub headers: Vec<(&'static str, String)>,
    pub body: String,
}

/// What the viewer answers to `method path` (`head`: the request's head, for If-None-Match).
pub fn answer(method: &str, path: &str, query: &str, head: &str, svc: &Service) -> Answer {
    let plain = |status, body: &str| Answer {
        status,
        headers: vec![("Content-Type", "text/plain; charset=utf-8".into())],
        body: body.into(),
    };
    if !matches!(method, "GET" | "HEAD") {
        let mut a = plain("405 Method Not Allowed", "no\n");
        a.headers.push(("Allow", "GET, HEAD".into()));
        return a;
    }
    if path == "/tabula/log" {
        let to = if query.is_empty() {
            BASE.to_string()
        } else {
            format!("{BASE}?{query}")
        };
        let mut a = plain("301 Moved Permanently", "the viewer is at /tabula/log/\n");
        a.headers.push(("Location", to));
        return a;
    }
    let name = match &path[BASE.len()..] {
        "" => "index.html",
        n => n,
    };
    if name == "config.json" {
        let s = &svc.settings;
        let body = json!({
            "issuer": s.rules.issuer,
            "clientId": s.viewer_client,
            "dev": s.rules.unsigned,
        })
        .to_string();
        return Answer {
            status: "200 OK",
            headers: vec![
                ("Content-Type", "application/json".into()),
                ("Cache-Control", "no-store".into()),
            ],
            body,
        };
    }
    let Some(i) = FILES.iter().position(|(n, _, _)| *n == name) else {
        return plain("404 Not Found", "not here\n");
    };
    let (_, kind, body) = FILES[i];
    let tag = &etags()[i];
    let mut headers = vec![
        ("Content-Type", kind.to_string()),
        ("Cache-Control", "no-cache".into()),
        ("ETag", tag.clone()),
    ];
    let fresh = crate::header(head, "if-none-match")
        .is_some_and(|v| v.split(',').any(|t| t.trim() == tag || t.trim() == "*"));
    if fresh {
        headers.retain(|(k, _)| *k != "Content-Type");
        return Answer {
            status: "304 Not Modified",
            headers,
            body: String::new(),
        };
    }
    Answer {
        status: "200 OK",
        headers,
        body: body.to_string(),
    }
}

/// Serves `/tabula/log...` (only when Tabula is: otherwise 404, as for the rest of `/tabula/`).
pub async fn http(
    mut stream: TcpStream,
    head: &str,
    method: &str,
    path: &str,
    svc: Option<&Service>,
) {
    let query = crate::tabula::query_of(head);
    let a = match svc {
        Some(svc) => answer(method, path, query, head, svc),
        None => Answer {
            status: "404 Not Found",
            headers: vec![("Content-Type", "text/plain; charset=utf-8".into())],
            body: "Tabula is not served here\n".into(),
        },
    };
    let issuer = svc.map_or("https://auth.fantasymaps.org", |s| {
        s.settings.rules.issuer.as_str()
    });
    let mut out = format!("HTTP/1.1 {}\r\n", a.status);
    for (k, v) in &a.headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    if !a.headers.iter().any(|(k, _)| *k == "Cache-Control") {
        out.push_str("Cache-Control: no-store\r\n");
    }
    out.push_str(&format!(
        "Content-Length: {}\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n\
         X-Frame-Options: DENY\r\nCross-Origin-Opener-Policy: same-origin\r\n\
         Cross-Origin-Resource-Policy: same-origin\r\n\
         Permissions-Policy: camera=(), microphone=(), geolocation=(), payment=()\r\n\
         Content-Security-Policy: {}\r\nConnection: close\r\n\r\n",
        a.body.len(),
        csp(issuer)
    ));
    if method != "HEAD" {
        out.push_str(&a.body);
    }
    let _ = stream.write_all(out.as_bytes()).await;
    let _ = stream.shutdown().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabula::Settings;

    fn svc(dev: bool) -> Service {
        Service::new(
            Settings::from(|k| match k {
                "LIL_TABULA" => Some("on".into()),
                "LIL_TABULA_DEV_UNSIGNED" => dev.then(|| "1".into()),
                "LIL_TABULA_AUDIENCES" => Some("336784454796257311, other".into()),
                _ => None,
            }),
            None,
        )
    }

    fn get(path: &str, head: &str, s: &Service) -> Answer {
        answer("GET", path, "", head, s)
    }

    #[test]
    fn the_page_its_files_and_its_config() {
        let s = svc(false);
        let a = get("/tabula/log/", "GET /tabula/log/ HTTP/1.1", &s);
        assert_eq!(a.status, "200 OK");
        assert!(a.body.contains("<title>"));
        assert!(a.headers.contains(&("Cache-Control", "no-cache".into())));
        for f in [
            "viewer.js",
            "render.js",
            "auth.js",
            "i18n.js",
            "tabula-hash.js",
            "viewer.css",
        ] {
            let a = get(&format!("/tabula/log/{f}"), "", &s);
            assert_eq!(a.status, "200 OK", "{f}");
            assert!(a.headers.iter().any(|(k, v)| *k == "Content-Type"
                && (v.starts_with("text/javascript") || v.starts_with("text/css"))));
        }
        assert_eq!(get("/tabula/log/nope.js", "", &s).status, "404 Not Found");
        assert_eq!(
            get("/tabula/log/../main.rs", "", &s).status,
            "404 Not Found"
        );
        // The redirect keeps the query (a sign-in's code).
        let a = answer("GET", "/tabula/log", "code=x&state=y", "", &s);
        assert_eq!(a.status, "301 Moved Permanently");
        assert!(a
            .headers
            .contains(&("Location", "/tabula/log/?code=x&state=y".into())));
        assert_eq!(
            answer("POST", "/tabula/log/", "", "", &s).status,
            "405 Method Not Allowed"
        );
        // Config: the first audience is the client the page signs in with; no dev sign-in.
        let c: serde_json::Value =
            serde_json::from_str(&get("/tabula/log/config.json", "", &s).body).unwrap();
        assert_eq!(
            c,
            json!({ "issuer": "https://auth.fantasymaps.org", "clientId": "336784454796257311", "dev": false })
        );
        let c: serde_json::Value =
            serde_json::from_str(&get("/tabula/log/config.json", "", &svc(true)).body).unwrap();
        assert_eq!(c["dev"], true, "only with LIL_TABULA_DEV_UNSIGNED=1");
    }

    #[test]
    fn unchanged_files_are_not_sent_again() {
        let s = svc(false);
        let a = get("/tabula/log/viewer.js", "", &s);
        let tag = a
            .headers
            .iter()
            .find(|(k, _)| *k == "ETag")
            .unwrap()
            .1
            .clone();
        let again = get(
            "/tabula/log/viewer.js",
            &format!("GET /tabula/log/viewer.js HTTP/1.1\r\nIf-None-Match: {tag}"),
            &s,
        );
        assert_eq!(
            (again.status, again.body.as_str()),
            ("304 Not Modified", "")
        );
        let other = get(
            "/tabula/log/viewer.js",
            "GET /tabula/log/viewer.js HTTP/1.1\r\nIf-None-Match: \"old\"",
            &s,
        );
        assert_eq!(other.status, "200 OK");
    }

    #[test]
    fn the_policy_names_this_origin_and_the_issuer_only() {
        assert_eq!(
            csp("https://auth.fantasymaps.org"),
            "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
             connect-src 'self' https://auth.fantasymaps.org; form-action 'none'; base-uri 'none'; \
             frame-ancestors 'none'"
        );
        assert!(csp("https://id.example/realm; script-src *")
            .contains("connect-src 'self' https://id.example;"));
        assert!(!csp("https://a.example;b").contains(";b"));
    }

    #[test]
    fn no_file_has_inline_code_or_ad_like_names() {
        for (name, _, body) in FILES {
            if name.ends_with(".html") {
                assert!(
                    !body.contains("<style"),
                    "{name}: styles from viewer.css only"
                );
                assert!(
                    !body.contains("<script>") && !body.contains(" onclick="),
                    "{name}: no inline scripts (the CSP refuses them)"
                );
            }
            // The user's ad blocker hides elements with such names.
            for bad in [
                "\"ad-", "-ad\"", " ad-", "banner", "sponsor", "\"ads\"", " ads ",
            ] {
                assert!(!body.contains(bad), "{name} names {bad:?}");
            }
        }
    }
}
