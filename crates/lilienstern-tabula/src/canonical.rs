//! Canonical JSON and SHA-256, the same bytes as Tabula's `reference/canonical.js` (SPEC §5.2):
//! object members sorted by their names' UTF-16 code units, no whitespace, strings and numbers
//! as ECMAScript's `JSON.stringify` writes them (RFC 8785's serialisation).

use serde_json::Value;
use sha2::{Digest, Sha256};

/// The canonical JSON text of a value.
pub fn canonical(v: &Value) -> String {
    let mut out = String::new();
    write(v, &mut out);
    out
}

fn write(v: &Value, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&number(n)),
        Value::String(s) => string(s, out),
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(x, out);
            }
            out.push(']');
        }
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                string(k, out);
                out.push(':');
                write(&m[*k], out);
            }
            out.push('}');
        }
    }
}

/// A string as `JSON.stringify` writes it.
fn string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// A number as ECMAScript's `Number.prototype.toString` writes it.
pub fn number(n: &serde_json::Number) -> String {
    if let Some(i) = n.as_i64() {
        if i.unsigned_abs() <= 1 << 53 {
            return i.to_string();
        }
    }
    js_double(n.as_f64().unwrap_or(0.0))
}

/// ECMAScript's Number::toString(10) for a finite double: the shortest digits that read back,
/// laid out as the standard says (plain from 1e-6 to below 1e21, exponent otherwise).
pub fn js_double(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    if v < 0.0 {
        return format!("-{}", js_double(-v));
    }
    // Rust's `{:e}` gives the shortest round-trip digits: d.ddddde<exp>.
    let e = format!("{v:e}");
    let (mant, exp) = e.split_once('e').expect("an exponent");
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let n = exp.parse::<i32>().expect("an exponent") + 1;
    if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let d = n - 1;
        let sign = if d < 0 { '-' } else { '+' };
        if k == 1 {
            format!("{digits}e{sign}{}", d.abs())
        } else {
            format!("{}.{}e{sign}{}", &digits[..1], &digits[1..], d.abs())
        }
    }
}

/// SHA-256 as 64 lower-case hex digits.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 of a value's canonical JSON.
pub fn hash_of(v: &Value) -> String {
    sha256_hex(canonical(v).as_bytes())
}

/// An entry's hash: SHA-256 of its canonical JSON without `hash` (SPEC §5.1).
pub fn entry_hash(entry: &Value) -> String {
    match entry {
        Value::Object(m) if m.contains_key("hash") => {
            let mut m = m.clone();
            m.remove("hash");
            hash_of(&Value::Object(m))
        }
        _ => hash_of(entry),
    }
}

/// Deep equality as JavaScript sees JSON values (1 and 1.0 are the same number).
pub fn json_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| json_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| json_eq(v, w)))
        }
        _ => a == b,
    }
}

/// Whether two strings are equal, in time that does not depend on where they differ (secrets'
/// hashes).
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;
    use serde_json::json;

    #[test]
    fn numbers_as_javascript_writes_them() {
        let cases = [
            (1.0, "1"),
            (1.5, "1.5"),
            (0.1, "0.1"),
            (-2.0, "-2"),
            (1e21, "1e+21"),
            (1e20, "100000000000000000000"),
            (123456789012345680000.0, "123456789012345680000"),
            (1e-6, "0.000001"),
            (1e-7, "1e-7"),
            (1.5e-7, "1.5e-7"),
            (0.30000000000000004, "0.30000000000000004"),
            (5e-324, "5e-324"),
            (1.7976931348623157e308, "1.7976931348623157e+308"),
            (12.34, "12.34"),
            (2.5e25, "2.5e+25"),
        ];
        for (v, want) in cases {
            assert_eq!(js_double(v), want, "{v}");
        }
        assert_eq!(
            canonical(&parse("[9007199254740993, 2.0, -0.0, 1E2]").unwrap()),
            "[9007199254740992,2,0,100]"
        );
    }

    #[test]
    fn keys_sorted_by_utf16_units() {
        // U+E000 sorts after U+1F600 by code point, but before it by UTF-16 units.
        let v =
            json!({ "b": 1, "a": [true, null, "x\"\\\n\u{1}é"], "\u{1F600}": 2, "\u{E000}": 3 });
        assert_eq!(
            canonical(&v),
            "{\"a\":[true,null,\"x\\\"\\\\\\n\\u0001é\"],\"b\":1,\"\u{1F600}\":2,\"\u{E000}\":3}"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
