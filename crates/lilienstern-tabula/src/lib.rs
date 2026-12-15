//! Tabula on a Lilienstern server: persistent, sequenced party logs for the shared table protocol
//! (openfantasymap/table-protocol, SPEC.md). The server is the **sequencer** of the parties it
//! keeps: it gives entries their `seq`, `prev`, `auth` and `hash`, checks the envelope against the
//! protocol's schemas and the sender's authority at append, and keeps the log append-only and
//! hash-chained on disk. It folds no system model and runs no holding engine: that is the
//! clients' (SPEC §11). See docs/TABULA.md.
//!
//! * [`json`]: an exact JSON reader (numbers as JavaScript reads them);
//! * [`canonical`]: canonical JSON (RFC 8785) and SHA-256, the reference library's bytes;
//! * [`schema`]: the protocol's JSON Schemas and a validator for them;
//! * [`core`]: the slice of a table the sequencer keeps, who may append and read what;
//! * [`party`]: a party's roster, log and storage;
//! * [`sig`]: ES256 entry signatures and OIDC bearer tokens (JWKS);
//! * [`service`]: the HTTP routes, limits and the parties in memory.

pub mod canonical;
pub mod core;
pub mod json;
pub mod party;
pub mod schema;
pub mod service;
pub mod sig;

pub use service::{Reply, Tabula};

/// The wire version.
pub const PROTOCOL: &str = "tabula/0.1";

/// A time in ms since 1970 as RFC 3339, the way JavaScript's `toISOString` writes it.
pub fn iso(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60,
        ms % 1000
    )
}

/// An id of the protocol (`common.schema.json#/$defs/id`).
pub fn id_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
}

/// A seat id (`common.schema.json#/$defs/seat`).
pub fn seat_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

#[cfg(test)]
mod tests;
