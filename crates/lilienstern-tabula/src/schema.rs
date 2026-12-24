//! Tabula's JSON Schemas (schemas/ of openfantasymap/table-protocol, copied into this crate) and
//! a validator for the draft 2020-12 keywords they use: a port of `reference/schema.js`, so the
//! server refuses exactly what the reference library refuses.

use std::collections::HashMap;
use std::sync::Mutex;

use regex::Regex;
use serde_json::Value;

use crate::canonical::json_eq;

/// The base URI of the schemas.
pub const BASE: &str = "https://openfantasymap.github.io/table-protocol/schemas/";

/// The schema files this crate carries (schemas/, as in table-protocol).
pub const FILES: &[(&str, &str)] = &[
    (
        "common.schema.json",
        include_str!("../schemas/common.schema.json"),
    ),
    (
        "envelope.schema.json",
        include_str!("../schemas/envelope.schema.json"),
    ),
    (
        "context.schema.json",
        include_str!("../schemas/context.schema.json"),
    ),
    (
        "projection.schema.json",
        include_str!("../schemas/projection.schema.json"),
    ),
    (
        "model.schema.json",
        include_str!("../schemas/model.schema.json"),
    ),
    (
        "bodies/accept.schema.json",
        include_str!("../schemas/bodies/accept.schema.json"),
    ),
    (
        "bodies/character.patch.schema.json",
        include_str!("../schemas/bodies/character.patch.schema.json"),
    ),
    (
        "bodies/downtime.declare.schema.json",
        include_str!("../schemas/bodies/downtime.declare.schema.json"),
    ),
    (
        "bodies/downtime.resolve.schema.json",
        include_str!("../schemas/bodies/downtime.resolve.schema.json"),
    ),
    (
        "bodies/event.raise.schema.json",
        include_str!("../schemas/bodies/event.raise.schema.json"),
    ),
    (
        "bodies/handout.reveal.schema.json",
        include_str!("../schemas/bodies/handout.reveal.schema.json"),
    ),
    (
        "bodies/handout.send.schema.json",
        include_str!("../schemas/bodies/handout.send.schema.json"),
    ),
    (
        "bodies/holding.attach.schema.json",
        include_str!("../schemas/bodies/holding.attach.schema.json"),
    ),
    (
        "bodies/holding.order.schema.json",
        include_str!("../schemas/bodies/holding.order.schema.json"),
    ),
    (
        "bodies/holding.report.schema.json",
        include_str!("../schemas/bodies/holding.report.schema.json"),
    ),
    (
        "bodies/key.publish.schema.json",
        include_str!("../schemas/bodies/key.publish.schema.json"),
    ),
    (
        "bodies/party.sync.schema.json",
        include_str!("../schemas/bodies/party.sync.schema.json"),
    ),
    (
        "bodies/reject.schema.json",
        include_str!("../schemas/bodies/reject.schema.json"),
    ),
    (
        "bodies/resource.transfer.schema.json",
        include_str!("../schemas/bodies/resource.transfer.schema.json"),
    ),
    (
        "bodies/session.end.schema.json",
        include_str!("../schemas/bodies/session.end.schema.json"),
    ),
    (
        "bodies/session.start.schema.json",
        include_str!("../schemas/bodies/session.start.schema.json"),
    ),
    (
        "bodies/time.advance.schema.json",
        include_str!("../schemas/bodies/time.advance.schema.json"),
    ),
    (
        "bodies/transcript.segment.schema.json",
        include_str!("../schemas/bodies/transcript.segment.schema.json"),
    ),
    (
        "bodies/transcript.suggest.schema.json",
        include_str!("../schemas/bodies/transcript.suggest.schema.json"),
    ),
    (
        "bodies/roll.request.schema.json",
        include_str!("../schemas/bodies/roll.request.schema.json"),
    ),
    (
        "bodies/roll.result.schema.json",
        include_str!("../schemas/bodies/roll.result.schema.json"),
    ),
    (
        "bodies/chat.message.schema.json",
        include_str!("../schemas/bodies/chat.message.schema.json"),
    ),
    (
        "bodies/receipt.schema.json",
        include_str!("../schemas/bodies/receipt.schema.json"),
    ),
    (
        "bodies/adventure.attach.schema.json",
        include_str!("../schemas/bodies/adventure.attach.schema.json"),
    ),
    (
        "bodies/adventure.mark.schema.json",
        include_str!("../schemas/bodies/adventure.mark.schema.json"),
    ),
];

/// A problem: where (a JSON Pointer) and what.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub path: String,
    pub message: String,
}

pub struct Validator {
    docs: HashMap<String, Value>,
    regexes: Mutex<HashMap<String, Option<Regex>>>,
}

impl Default for Validator {
    fn default() -> Self {
        Self::tabula()
    }
}

impl Validator {
    /// A validator holding every Tabula schema.
    pub fn tabula() -> Validator {
        let mut v = Validator {
            docs: HashMap::new(),
            regexes: Mutex::new(HashMap::new()),
        };
        for (name, text) in FILES {
            let s: Value =
                serde_json::from_str(text).unwrap_or_else(|e| panic!("schema {name}: {e}"));
            v.add(s);
        }
        v
    }

    pub fn add(&mut self, schema: Value) {
        let id = schema["$id"].as_str().expect("a schema with $id");
        let id = id.split('#').next().unwrap_or(id).to_string();
        self.docs.insert(id, schema);
    }

    /// Validates `value` against the schema at `id` (an absolute URI, optionally with #/pointer).
    pub fn validate(&self, id: &str, value: &Value) -> Vec<Problem> {
        let mut errors = Vec::new();
        match self.lookup(id) {
            Some((s, base)) => self.check(s, value, "", &base, &mut errors),
            None => errors.push(Problem {
                path: String::new(),
                message: format!("no schema {id}"),
            }),
        }
        errors
    }

    /// Validates a log entry against the envelope schema.
    pub fn entry(&self, value: &Value) -> Vec<Problem> {
        self.validate(&format!("{BASE}envelope.schema.json"), value)
    }

    fn lookup(&self, reference: &str) -> Option<(&Value, String)> {
        let (uri, frag) = reference.split_once('#').unwrap_or((reference, ""));
        let doc = self.docs.get(uri)?;
        Some((pointer(doc, frag)?, uri.to_string()))
    }

    fn regex_ok(&self, pattern: &str, s: &str) -> bool {
        let mut cache = self.regexes.lock().unwrap();
        let re = cache
            .entry(pattern.to_string())
            .or_insert_with(|| Regex::new(pattern).ok());
        re.as_ref().map_or(true, |re| re.is_match(s))
    }

    fn ok(&self, s: &Value, v: &Value, base: &str) -> bool {
        let mut e = Vec::new();
        self.check(s, v, "", base, &mut e);
        e.is_empty()
    }

    fn check(&self, s: &Value, v: &Value, path: &str, base: &str, errors: &mut Vec<Problem>) {
        let s = match s {
            Value::Bool(true) => return,
            Value::Bool(false) => {
                errors.push(Problem {
                    path: path.into(),
                    message: "is not allowed".into(),
                });
                return;
            }
            Value::Object(m) => m,
            _ => return,
        };
        let mut base = base.to_string();
        if let Some(id) = s.get("$id").and_then(Value::as_str) {
            if id.contains(':') {
                base = id.split('#').next().unwrap_or(id).to_string();
            }
        }
        let err = |errors: &mut Vec<Problem>, m: String| {
            errors.push(Problem {
                path: path.into(),
                message: m,
            })
        };
        if let Some(r) = s.get("$ref").and_then(Value::as_str) {
            let target = resolve(&base, r);
            match self.lookup(&target) {
                Some((sch, b)) => self.check(sch, v, path, &b, errors),
                None => err(errors, format!("no schema {target}")),
            }
        }
        if let Some(t) = s.get("type") {
            let types: Vec<&str> = match t {
                Value::String(x) => vec![x.as_str()],
                Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
                _ => vec![],
            };
            if !types.iter().any(|t| is_type(t, v)) {
                err(errors, format!("must be {}", types.join(" or ")));
                return;
            }
        }
        if let Some(c) = s.get("const") {
            if !json_eq(c, v) {
                err(errors, format!("must be {c}"));
            }
        }
        if let Some(Value::Array(e)) = s.get("enum") {
            if !e.iter().any(|x| json_eq(x, v)) {
                err(errors, "must be one of the listed values".into());
            }
        }
        let num = |k: &str| s.get(k).and_then(Value::as_f64);
        if let Value::String(text) = v {
            let n = text.chars().count() as f64;
            if num("minLength").is_some_and(|m| n < m) {
                err(errors, "is too short".into());
            }
            if num("maxLength").is_some_and(|m| n > m) {
                err(errors, "is too long".into());
            }
            if let Some(p) = s.get("pattern").and_then(Value::as_str) {
                if !self.regex_ok(p, text) {
                    err(errors, format!("must match {p}"));
                }
            }
            if let Some(f) = s.get("format").and_then(Value::as_str) {
                if !format_ok(f, text) {
                    err(errors, format!("must be a {f}"));
                }
            }
        }
        if let Some(x) = v.as_f64().filter(|_| v.is_number()) {
            if num("minimum").is_some_and(|m| x < m) {
                err(errors, "is too small".into());
            }
            if num("maximum").is_some_and(|m| x > m) {
                err(errors, "is too large".into());
            }
            if num("exclusiveMinimum").is_some_and(|m| x <= m) {
                err(errors, "is too small".into());
            }
            if num("exclusiveMaximum").is_some_and(|m| x >= m) {
                err(errors, "is too large".into());
            }
        }
        if let Value::Array(a) = v {
            let n = a.len() as f64;
            if num("minItems").is_some_and(|m| n < m) {
                err(errors, "has too few items".into());
            }
            if num("maxItems").is_some_and(|m| n > m) {
                err(errors, "has too many items".into());
            }
            if s.get("uniqueItems") == Some(&Value::Bool(true))
                && a.iter()
                    .enumerate()
                    .any(|(i, x)| a[..i].iter().any(|y| json_eq(x, y)))
            {
                err(errors, "must have unique items".into());
            }
            let pre = s
                .get("prefixItems")
                .and_then(Value::as_array)
                .map_or(&[][..], |p| p.as_slice());
            for (i, ps) in pre.iter().enumerate() {
                if let Some(x) = a.get(i) {
                    self.check(ps, x, &format!("{path}/{i}"), &base, errors);
                }
            }
            if let Some(items) = s.get("items") {
                for (i, x) in a.iter().enumerate().skip(pre.len()) {
                    self.check(items, x, &format!("{path}/{i}"), &base, errors);
                }
            }
            if let Some(c) = s.get("contains") {
                if !a.iter().any(|x| self.ok(c, x, &base)) {
                    err(errors, "must contain a matching item".into());
                }
            }
        }
        if let Value::Object(o) = v {
            let n = o.len() as f64;
            if num("minProperties").is_some_and(|m| n < m) {
                err(errors, "has too few members".into());
            }
            if num("maxProperties").is_some_and(|m| n > m) {
                err(errors, "has too many members".into());
            }
            for r in s
                .get("required")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(r) = r.as_str() {
                    if !o.contains_key(r) {
                        err(errors, format!("must have {r}"));
                    }
                }
            }
            if let Some(Value::Object(dr)) = s.get("dependentRequired") {
                for (k, deps) in dr {
                    if o.contains_key(k) {
                        for d in deps
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                        {
                            if !o.contains_key(d) {
                                err(errors, format!("must have {d} with {k}"));
                            }
                        }
                    }
                }
            }
            let props = s.get("properties").and_then(Value::as_object);
            let pats = s.get("patternProperties").and_then(Value::as_object);
            for (k, x) in o {
                let sub = format!("{path}/{}", k.replace('~', "~0").replace('/', "~1"));
                let mut known = false;
                if let Some(ps) = props.and_then(|p| p.get(k)) {
                    known = true;
                    self.check(ps, x, &sub, &base, errors);
                }
                for (p, ps) in pats.into_iter().flatten() {
                    if self.regex_ok(p, k) {
                        known = true;
                        self.check(ps, x, &sub, &base, errors);
                    }
                }
                if !known {
                    match s.get("additionalProperties") {
                        Some(Value::Bool(false)) => errors.push(Problem {
                            path: sub.clone(),
                            message: "is not allowed here".into(),
                        }),
                        Some(ap) => self.check(ap, x, &sub, &base, errors),
                        None => {}
                    }
                }
                if let Some(pn) = s.get("propertyNames") {
                    self.check(pn, &Value::String(k.clone()), &sub, &base, errors);
                }
            }
        }
        if let Some(Value::Array(all)) = s.get("allOf") {
            for x in all {
                self.check(x, v, path, &base, errors);
            }
        }
        if let Some(Value::Array(any)) = s.get("anyOf") {
            if !any.iter().any(|x| self.ok(x, v, &base)) {
                err(errors, "must match one of the alternatives".into());
            }
        }
        if let Some(Value::Array(one)) = s.get("oneOf") {
            let n = one.iter().filter(|x| self.ok(x, v, &base)).count();
            if n == 0 {
                let mut best: Option<Vec<Problem>> = None;
                for x in one {
                    let mut e = Vec::new();
                    self.check(x, v, path, &base, &mut e);
                    if best.as_ref().map_or(true, |b| e.len() < b.len()) {
                        best = Some(e);
                    }
                }
                let best = best.unwrap_or_default();
                if best.is_empty() {
                    err(errors, "must match exactly one alternative".into());
                }
                errors.extend(best);
            } else if n > 1 {
                err(
                    errors,
                    format!("matches {n} alternatives, must match exactly one"),
                );
            }
        }
        if let Some(not) = s.get("not") {
            if self.ok(not, v, &base) {
                err(errors, "must not match".into());
            }
        }
        if let Some(cond) = s.get("if") {
            if self.ok(cond, v, &base) {
                if let Some(t) = s.get("then") {
                    self.check(t, v, path, &base, errors);
                }
            } else if let Some(e) = s.get("else") {
                self.check(e, v, path, &base, errors);
            }
        }
    }
}

fn is_type(t: &str, v: &Value) -> bool {
    match t {
        "null" => v.is_null(),
        "boolean" => v.is_boolean(),
        "object" => v.is_object(),
        "array" => v.is_array(),
        "number" => v.is_number(),
        "integer" => v
            .as_f64()
            .is_some_and(|x| v.is_number() && x.fract() == 0.0),
        "string" => v.is_string(),
        _ => false,
    }
}

fn format_ok(f: &str, s: &str) -> bool {
    match f {
        "date-time" => date_time_ok(s),
        "uri" => {
            let mut it = s.splitn(2, ':');
            let scheme = it.next().unwrap_or("");
            it.next()
                .is_some_and(|rest| !rest.chars().any(char::is_whitespace))
                && scheme
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
        }
        "uri-reference" => !s.chars().any(char::is_whitespace),
        _ => true,
    }
}

/// RFC 3339 date-time, as the reference checks it (a pattern, and a real date).
fn date_time_ok(s: &str) -> bool {
    static PAT: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let re = PAT.get_or_init(|| {
        Regex::new(r"^([0-9]{4})-([0-9]{2})-([0-9]{2})T([0-9]{2}):([0-9]{2}):([0-9]{2})(\.[0-9]+)?(Z|[+-]([0-9]{2}):([0-9]{2}))$").unwrap()
    });
    let Some(c) = re.captures(s) else {
        return false;
    };
    let n = |i: usize| {
        c.get(i)
            .map_or(0, |m| m.as_str().parse::<u32>().unwrap_or(99))
    };
    let (y, mo, d, h, mi, se) = (n(1), n(2), n(3), n(4), n(5), n(6));
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let dim = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    (1..=12).contains(&mo)
        && d >= 1
        && d <= dim[(mo - 1) as usize]
        && h <= 23
        && mi <= 59
        && se <= 59
        && (c.get(9).is_none() || (n(9) <= 23 && n(10) <= 59))
}

fn resolve(base: &str, r: &str) -> String {
    let is_abs = r.split_once(':').is_some_and(|(s, _)| {
        !s.is_empty()
            && s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && !s.contains('/')
    });
    if is_abs {
        return r.to_string();
    }
    let b = base.split('#').next().unwrap_or(base);
    if r.starts_with('#') {
        return format!("{b}{r}");
    }
    let dir = &b[..b.rfind('/').map_or(0, |i| i + 1)];
    let mut out: Vec<&str> = Vec::new();
    let joined = format!("{dir}{r}");
    for p in joined.split('/') {
        match p {
            ".." => {
                out.pop();
            }
            "." => {}
            _ => out.push(p),
        }
    }
    out.join("/")
}

fn pointer<'a>(doc: &'a Value, frag: &str) -> Option<&'a Value> {
    if frag.is_empty() || frag == "/" {
        return Some(doc);
    }
    let mut cur = doc;
    for raw in frag.trim_start_matches('/').split('/') {
        let k = raw.replace("~1", "/").replace("~0", "~");
        cur = match cur {
            Value::Object(m) => m.get(&k)?,
            Value::Array(a) => a.get(k.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn checks_entries() {
        let v = Validator::tabula();
        let good = json!({
            "v": "tabula/0.1", "id": "e1", "party": "p1", "type": "time.advance", "mode": "commit",
            "from": { "role": "master", "user": "mira" }, "to": ["*"],
            "at": { "real": "2026-12-12T20:29:00.000Z" }, "body": { "by": [{ "unit": "day", "n": 7 }] }
        });
        assert_eq!(v.entry(&good), vec![]);
        let mut bad = good.clone();
        bad["at"]["real"] = json!("2026-02-30T20:29:00Z");
        assert!(!v.entry(&bad).is_empty());
        let mut bad = good.clone();
        bad["to"] = json!(["everyone"]);
        assert!(!v.entry(&bad).is_empty());
        let mut bad = good;
        bad["body"]["by"][0]["n"] = json!(1.5);
        assert!(!v.entry(&bad).is_empty());
        assert_eq!(
            resolve(
                "https://x/schemas/bodies/a.json",
                "../common.schema.json#/$defs/id"
            ),
            "https://x/schemas/common.schema.json#/$defs/id"
        );
    }
}
