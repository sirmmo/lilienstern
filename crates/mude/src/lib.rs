//! **Le Mude**: Venetian and Genoese sea trade, about 1400 to 1509, a game of Lilienstern's.
//!
//! The players are merchant houses. Venetian houses bid at the *incanto* for the Republic's
//! galleys (the *mude* to Alexandria, Beirut, Romania and the Black Sea, Flanders, Aigues-Mortes,
//! Barbary...), load goods, insure them, keep *fattori* in the ports and wait for the convoys;
//! Genoese houses charter private ships and trade through their colonies (Chios, Pera, Caffa).
//! Storms, corsairs, plague, wars and embargoes are on the way, and a dated history (or a
//! history of chance) moves prices, risks and routes.
//!
//! The rules are deterministic (Lilienstern's seeded random generator, only `+ - * /` on
//! `f64`), so the same commands on the same files and seed give the same game in every
//! browser: online play is lockstep through Lilienstern's room server. The browser runs this
//! crate as WebAssembly through three functions and JSON messages, like `lilienstern-web`
//! (`mude_alloc`, `mude_call`, `mude_out_len`; see [`handle`]).

pub mod ai;
pub mod data;
pub mod effects;
pub mod game;
pub mod view;
pub mod voyage;

use std::cell::RefCell;
use std::collections::BTreeMap;

use serde_json::{json, Value};

pub use data::Data;
pub use game::{Game, Settings};

thread_local! {
    static SESSION: RefCell<Option<Game>> = const { RefCell::new(None) };
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Room for a request of `len` bytes.
#[no_mangle]
pub extern "C" fn mude_alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len.max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// Answers the request at `ptr` (and frees it); the answer is at the returned pointer, for
/// [`mude_out_len`] bytes, until the next call.
///
/// # Safety
/// `ptr` must come from [`mude_alloc`] with `len` bytes written.
#[no_mangle]
pub unsafe extern "C" fn mude_call(ptr: *mut u8, len: usize) -> *const u8 {
    let bytes = Vec::from_raw_parts(ptr, len, len.max(1));
    let answer = match std::str::from_utf8(&bytes)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(t).ok())
    {
        Some(req) => handle(&req).unwrap_or_else(|e| json!({ "error": e })),
        None => json!({ "error": "the request is not JSON" }),
    };
    OUT.with(|o| {
        let mut o = o.borrow_mut();
        *o = answer.to_string().into_bytes();
        o.as_ptr()
    })
}

#[no_mangle]
pub extern "C" fn mude_out_len() -> usize {
    OUT.with(|o| o.borrow().len())
}

/// Answers one request (also natively, for tests). Requests (`op`):
///
/// * `new` `{files, settings, seed, players}`: a game from the files (path -> text), with the
///   houses people play;
/// * `data`: the world (ports, lanes, routes, goods, the timeline, the houses), for the page;
/// * `view` `{house}`: the game as that house sees it;
/// * `cmd` `{cmd}`: a player's command, as the room server keeps it (`{op, faction, ...}`);
///   `{error}` if it is refused (and nothing changed);
/// * `step`: the season ends;
/// * `fingerprint`: of the whole game, to check that browsers agree.
pub fn handle(req: &Value) -> Result<Value, String> {
    let op = req["op"].as_str().ok_or("no op")?;
    if op == "new" {
        let files: BTreeMap<String, String> = req["files"]
            .as_object()
            .ok_or("no files")?
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string()))
            .collect();
        let data = Data::from_files(&files)?;
        let settings: Settings =
            serde_json::from_value(req["settings"].clone()).map_err(|e| e.to_string())?;
        let seed = req["seed"].as_u64().unwrap_or(1);
        let mut g = Game::new(data, settings, seed)?;
        if let Some(ps) = req["players"].as_array() {
            g.players = ps
                .iter()
                .filter_map(|p| p.as_u64().map(|x| x as usize))
                .filter(|&p| p < g.houses.len())
                .collect();
            g.players.sort();
            g.players.dedup();
        }
        let n = g.houses.len();
        SESSION.with(|s| *s.borrow_mut() = Some(g));
        return Ok(json!({ "houses": n }));
    }
    SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let g = s.as_mut().ok_or("no game: send `new` first")?;
        match op {
            "data" => Ok(view::data(&g.data)),
            "view" => Ok(view::view(g, req["house"].as_u64().unwrap_or(0) as usize)),
            "cmd" => match g.command(&req["cmd"]) {
                Ok(v) => Ok(json!({ "ok": true, "result": v })),
                Err(e) => Ok(json!({ "error": e })),
            },
            "step" => {
                g.step();
                Ok(json!({ "turn": g.turn, "over": g.over }))
            }
            "fingerprint" => {
                Ok(json!({ "fingerprint": format!("{:016x}", g.fingerprint()), "turn": g.turn }))
            }
            _ => Err(format!("unknown op {op:?}")),
        }
    })
}
