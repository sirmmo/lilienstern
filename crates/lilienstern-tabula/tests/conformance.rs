//! Conformance with the Tabula vectors (openfantasymap/table-protocol: vectors/, examples/).
//! The files are copied into tests/tabula; set TABULA_DIR to a checkout of table-protocol to run
//! against it instead (and to check that this crate's copies of the schemas are current).
//!
//! * every envelope vector validates (or not) as the reference validator says;
//! * every example log chains with this crate's canonical JSON and SHA-256 and ends at the head
//!   and rev its replay vector gives (the same bytes as `reference/canonical.js`);
//! * re-sequencing each entry's sender fields with its `seq`, `prev` and `auth` gives its hash;
//! * Lilienstern's authority admits every entry of the example logs that a master or player sent
//!   (the sequencer's own and AOTM-only entries aside), and its core fold takes them all.

use std::fs;
use std::path::PathBuf;

use lilienstern_tabula::canonical::{canonical, entry_hash, sha256_hex};
use lilienstern_tabula::core::{Core, SelfService};
use lilienstern_tabula::json::parse;
use lilienstern_tabula::schema::{Validator, FILES};
use serde_json::{json, Value};

fn root() -> PathBuf {
    match std::env::var("TABULA_DIR") {
        Ok(d) if !d.is_empty() => PathBuf::from(d),
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/tabula"),
    }
}

fn read(p: &str) -> Value {
    let path = root().join(p);
    parse(&fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))).unwrap()
}

fn files(d: &str) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(root().join(d))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|f| f.ends_with(".json"))
        .collect();
    v.sort();
    v
}

#[test]
fn envelope_vectors() {
    let v = Validator::tabula();
    let valid = files("vectors/envelopes/valid");
    let invalid = files("vectors/envelopes/invalid");
    assert!(valid.len() >= 5 && invalid.len() >= 10);
    for f in valid {
        assert_eq!(
            v.entry(&read(&format!("vectors/envelopes/valid/{f}"))),
            vec![],
            "{f}"
        );
    }
    for f in invalid {
        assert!(
            !v.entry(&read(&format!("vectors/envelopes/invalid/{f}")))
                .is_empty(),
            "{f}"
        );
    }
}

#[test]
fn example_logs_chain_to_their_vectors() {
    let v = Validator::tabula();
    let replays = files("vectors/replay");
    assert_eq!(replays.len(), 5);
    for f in replays {
        let c = read(&format!("vectors/replay/{f}"));
        let ex = read(c["example"].as_str().unwrap());
        let entries = ex["entries"].as_array().unwrap();
        let mut prev = Value::Null;
        for (i, e) in entries.iter().enumerate() {
            assert_eq!(v.entry(e), vec![], "{f} {}", i + 1);
            assert_eq!(e["seq"], json!(i + 1), "{f}");
            assert_eq!(e["prev"], prev, "{f} prev at {}", i + 1);
            assert_eq!(
                e["hash"].as_str().unwrap(),
                entry_hash(e),
                "{f} hash at {}",
                i + 1
            );
            // The sequencer's part, done again from the sender's fields.
            let mut sender = e.as_object().unwrap().clone();
            for k in ["seq", "prev", "auth", "hash"] {
                sender.remove(k);
            }
            let mut seqd = Value::Object(sender);
            seqd["seq"] = e["seq"].clone();
            seqd["prev"] = prev.clone();
            seqd["auth"] = e["auth"].clone();
            assert_eq!(
                sha256_hex(canonical(&seqd).as_bytes()),
                e["hash"].as_str().unwrap(),
                "{f} resequenced {}",
                i + 1
            );
            prev = e["hash"].clone();
        }
        assert_eq!(prev, c["expect"]["head"], "{f} head");
        assert_eq!(json!(entries.len()), c["expect"]["rev"], "{f} rev");
    }
}

#[test]
fn authority_admits_what_the_example_tables_sent() {
    let ss = SelfService::default();
    let mut checked = 0;
    for f in files("vectors/replay") {
        let c = read(&format!("vectors/replay/{f}"));
        let ex = read(c["example"].as_str().unwrap());
        let pid = ex["party"].as_str().unwrap();
        let mut core = Core::new(pid);
        for e in ex["entries"].as_array().unwrap() {
            let role = e["auth"]["role"].as_str().unwrap();
            let external = e["body"]["origin"] == "external";
            if (role == "master" || role == "player") && !external {
                let mut sender = e.as_object().unwrap().clone();
                for k in ["seq", "prev", "auth", "hash"] {
                    sender.remove(k);
                }
                let who = core.who(e["auth"]["user"].as_str().unwrap());
                assert_eq!(who.role, role, "{f} {}", e["seq"]);
                if let Err(r) = core.may_append(&Value::Object(sender), &who, &ss) {
                    panic!(
                        "{f} entry {} ({}): {} {}",
                        e["seq"], e["type"], r.code, r.why
                    );
                }
                checked += 1;
            }
            core.fold(e)
                .unwrap_or_else(|r| panic!("{f} fold {}: {}", e["seq"], r.why));
        }
        assert_eq!(core.rev, c["expect"]["rev"].as_u64().unwrap());
        for (cid, s) in c["expect"]["sheets"].as_object().unwrap() {
            assert_eq!(
                core.characters[cid].rev,
                s["rev"].as_u64().unwrap(),
                "{f} {cid}"
            );
        }
    }
    assert!(checked > 100, "{checked}");
}

#[test]
fn schema_copies_are_current() {
    let Ok(dir) = std::env::var("TABULA_DIR") else {
        eprintln!("TABULA_DIR is not set: the schema copies are not compared");
        return;
    };
    for (name, text) in FILES {
        let theirs = fs::read_to_string(PathBuf::from(&dir).join("schemas").join(name)).unwrap();
        assert_eq!(
            parse(text).unwrap(),
            parse(&theirs).unwrap(),
            "schemas/{name} differs from {dir}"
        );
    }
    // The self-service paths, from the models.
    let ours = parse(include_str!("../schemas/self-service.json")).unwrap();
    for (model, fmts) in ours.as_object().unwrap() {
        let m = parse(
            &fs::read_to_string(
                PathBuf::from(&dir)
                    .join("models")
                    .join(model)
                    .join("model.json"),
            )
            .unwrap(),
        )
        .unwrap();
        for f in m["formats"].as_array().unwrap() {
            assert_eq!(
                fmts[f["id"].as_str().unwrap()],
                f["selfService"].clone(),
                "{model} {}",
                f["id"]
            );
        }
    }
}

/// The adventure evening (vectors/adventure/, Tabula 0.2): 0.1 and 0.2 entries in one log. Every
/// entry validates, chains with this crate's hashes (a stub keeps its place), Lilienstern's
/// authority admits what the master and the players sent, and its core fold takes them all.
#[test]
fn the_adventure_evening() {
    let v = Validator::tabula();
    let ss = SelfService::default();
    let c = read("vectors/adventure/crooked-milestone-evening.json");
    let entries = c["entries"].as_array().unwrap();
    let pid = entries[0]["party"].as_str().unwrap();
    let mut core = Core::new(pid);
    let mut prev = Value::Null;
    let (mut v02, mut checked) = (0, 0);
    for (i, e) in entries.iter().enumerate() {
        assert_eq!(e["seq"], json!(i + 1));
        assert_eq!(e["prev"], prev, "prev at {}", i + 1);
        prev = e["hash"].clone();
        if e.get("redacted").is_some() {
            continue;
        }
        assert_eq!(v.entry(e), vec![], "entry {}", i + 1);
        assert_eq!(
            e["hash"].as_str().unwrap(),
            entry_hash(e),
            "hash at {}",
            i + 1
        );
        v02 += usize::from(e["v"] == "tabula/0.2");
        let role = e["auth"]["role"].as_str().unwrap();
        if role == "master" || role == "player" {
            let mut sender = e.as_object().unwrap().clone();
            for k in ["seq", "prev", "auth", "hash"] {
                sender.remove(k);
            }
            let who = core.who(e["auth"]["user"].as_str().unwrap());
            assert_eq!(who.role, role, "entry {}", i + 1);
            if let Err(r) = core.may_append(&Value::Object(sender), &who, &ss) {
                panic!("entry {} ({}): {} {}", i + 1, e["type"], r.code, r.why);
            }
            checked += 1;
        }
        core.fold(e)
            .unwrap_or_else(|r| panic!("fold {}: {}", i + 1, r.why));
    }
    assert!(v02 >= 8 && checked >= 12, "{v02} {checked}");
}
