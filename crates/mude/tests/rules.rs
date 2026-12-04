//! Le Mude's rules, played on the game's own files (games/mude): the incanto, the convoys, the
//! insurance, the risks, the history, the economy, and the determinism online play needs.

use std::path::Path;

use mude::data::Kind;
use mude::game::Status;
use mude::{Data, Game, Settings};
use serde_json::{json, Value};

fn data() -> Data {
    Data::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/mude")).unwrap()
}

fn settings(start: i32, houses: &[&str]) -> Settings {
    Settings {
        start,
        years: 10,
        chance: false,
        ascending: false,
        houses: houses.iter().map(|s| s.to_string()).collect(),
    }
}

/// A game where the listed houses are people (the computer leaves them alone).
fn game(start: i32, houses: &[&str], people: &[usize], seed: u64) -> Game {
    let mut g = Game::new(data(), settings(start, houses), seed).unwrap();
    g.players = people.to_vec();
    g
}

fn cmd(g: &mut Game, c: Value) -> Result<Value, String> {
    g.command(&c)
}

fn lots_of(g: &Game, route: &str) -> Vec<usize> {
    let r = g.data.route(route).unwrap();
    (0..g.lots.len())
        .filter(|&i| g.lots[i].open && g.convoys[g.lots[i].convoy].route == r)
        .collect()
}

#[test]
fn the_world_loads_and_holds_together() {
    let d = data();
    assert!(d.ports.len() >= 40);
    assert!(d.goods.len() >= 15);
    assert!(d.events.len() >= 45);
    // No people among the goods: the slave trade is history, never a commodity.
    for g in &d.goods {
        for word in ["slave", "schiav", "people"] {
            assert!(!g.id.contains(word) && !g.name_en.to_lowercase().contains(word));
        }
    }
    // Every event has sources and, in the history of chance, a fictional twin.
    for e in &d.events {
        assert!(!e.def.sources.is_empty(), "{} has no source", e.def.id);
        assert!(!e.def.fiction_en.is_empty() && !e.def.fiction_it.is_empty());
        assert!(!e.def.title_it.is_empty() && !e.def.text_it.is_empty());
    }
    // Every voyage sails lanes that exist, and sells where its goods are priced.
    for r in &d.routes {
        assert_eq!(r.legs.len() + 1, r.path.len(), "{}", r.def.id);
        assert!(r.km > 100.0);
    }
}

#[test]
fn the_incanto_sealed_the_highest_bid_wins_and_pays_it() {
    let mut g = game(1450, &["contarini", "corner", "doria"], &[0, 1, 2], 3);
    let lots = lots_of(&g, "alessandria");
    assert!(lots.len() >= 3);
    let (a, b) = (lots[0], lots[1]);
    cmd(
        &mut g,
        json!({ "op": "bid", "faction": 0, "lot": a, "amount": 600 }),
    )
    .unwrap();
    cmd(
        &mut g,
        json!({ "op": "bid", "faction": 1, "lot": a, "amount": 650 }),
    )
    .unwrap();
    cmd(
        &mut g,
        json!({ "op": "bid", "faction": 0, "lot": b, "amount": 500 }),
    )
    .unwrap();
    // A Genoese house cannot bid, and a refused command changes nothing.
    let before = g.fingerprint();
    assert!(cmd(
        &mut g,
        json!({ "op": "bid", "faction": 2, "lot": a, "amount": 900 })
    )
    .is_err());
    assert!(cmd(
        &mut g,
        json!({ "op": "bid", "faction": 0, "lot": a, "amount": 999_999 })
    )
    .is_err());
    assert_eq!(g.fingerprint(), before);
    let cash = [g.houses[0].cash, g.houses[1].cash];
    g.step();
    assert_eq!(g.lots[a].winner, Some(1));
    assert_eq!(g.lots[a].price, 650.0);
    assert_eq!(g.lots[b].winner, Some(0));
    assert_eq!(g.houses[1].cash, cash[1] - 650.0);
    assert_eq!(g.houses[0].cash, cash[0] - 500.0);
    let c = g.lots[a].convoy;
    // The galleys nobody bid for stay in the Arsenale; the convoy loads with the rest.
    assert_eq!(g.convoys[c].status, Status::Loading);
    assert_eq!(g.convoys[c].galleys.len(), 2);
    assert!(g.convoys[c].galleys.iter().all(|x| x.patrono.is_some()));
}

#[test]
fn the_incanto_ascending_the_winner_pays_the_runner_up_and_a_step() {
    let mut s = settings(1450, &["contarini", "corner", "doria"]);
    s.ascending = true;
    let mut g = Game::new(data(), s, 3).unwrap();
    g.players = vec![0, 1, 2];
    let a = lots_of(&g, "alessandria")[0];
    let reserve = g.lots[a].reserve;
    cmd(
        &mut g,
        json!({ "op": "bid", "faction": 0, "lot": a, "amount": reserve + 100.0 }),
    )
    .unwrap();
    // Bids are public and must top the best by a step.
    assert!(cmd(
        &mut g,
        json!({ "op": "bid", "faction": 1, "lot": a, "amount": reserve + 110.0 })
    )
    .is_err());
    cmd(
        &mut g,
        json!({ "op": "bid", "faction": 1, "lot": a, "amount": reserve + 900.0 }),
    )
    .unwrap();
    g.step();
    assert_eq!(g.lots[a].winner, Some(1));
    assert_eq!(g.lots[a].price, reserve + 100.0 + g.data.params.bid_step);
}

#[test]
fn a_convoy_sails_to_alexandria_sells_buys_and_comes_home() {
    let mut g = game(1450, &["contarini", "corner", "doria"], &[0, 1, 2], 5);
    for (i, l) in lots_of(&g, "alessandria").into_iter().enumerate() {
        cmd(
            &mut g,
            json!({ "op": "bid", "faction": i % 2, "lot": l, "amount": 400 }),
        )
        .unwrap();
    }
    cmd(
        &mut g,
        json!({ "op": "trade", "faction": 0, "port": "venezia", "good": "cloth", "qty": 100 }),
    )
    .unwrap();
    g.step(); // spring: the incanto
    let c = g
        .convoys
        .iter()
        .position(|c| g.data.routes[c.route].def.id == "alessandria")
        .unwrap();
    assert_eq!(g.convoys[c].status, Status::Loading);
    // Loading only what is in the warehouse.
    assert!(cmd(&mut g, json!({ "op": "load", "faction": 0, "convoy": c, "good": "cloth", "qty": 101, "way": "out" })).is_err());
    cmd(&mut g, json!({ "op": "load", "faction": 0, "convoy": c, "good": "cloth", "qty": 100, "port": "alessandria", "way": "out" })).unwrap();
    cmd(&mut g, json!({ "op": "load", "faction": 0, "convoy": c, "good": "pepper", "qty": 40, "port": "alessandria", "way": "back" })).unwrap();
    cmd(
        &mut g,
        json!({ "op": "insure", "faction": 0, "convoy": c, "cover": 50 }),
    )
    .unwrap();
    // A Genoese house's goods do not go on the Republic's galleys.
    assert!(cmd(&mut g, json!({ "op": "load", "faction": 2, "convoy": c, "good": "pepper", "qty": 5, "way": "back" })).is_err());
    let ven = g.data.port("venezia").unwrap();
    let pepper = g.data.good("pepper").unwrap();
    let cloth = g.data.good("cloth").unwrap();
    g.step(); // summer: it sails late in the season
    assert_eq!(g.convoys[c].status, Status::Sea);
    assert_eq!(g.houses[0].stock[ven][cloth], 0.0);
    assert!(g.houses[0].ledger.iter().any(|e| e.kind == "premium"));
    g.step(); // autumn: at Alexandria and on the way back
    assert!(g.houses[0]
        .ledger
        .iter()
        .any(|e| e.kind == "sell" && e.good == Some(cloth)));
    let mut seasons = 0;
    while g.convoys[c].status != Status::Home && g.convoys[c].status != Status::Lost && seasons < 4
    {
        g.step();
        seasons += 1;
    }
    if g.convoys[c].status == Status::Home {
        // Home for the Christmas fair or soon after.
        assert!(seasons <= 2, "took {seasons} more seasons");
        assert!(g.houses[0].stock[ven][pepper] > 0.0);
        assert!(g.landed.iter().any(|l| l.good == pepper));
        // The patroni earned freight and honour.
        assert!(g.houses[0].tally.freight_earned > 0.0);
        assert!(g.houses[0].honour >= 1.0);
    }
}

#[test]
fn insurance_pays_for_what_the_sea_takes() {
    let mut d = data();
    // A sea that sinks every ship on its first day.
    d.params.hazard = 1.0;
    d.params.storm_share = 1.0;
    d.params.storm_sinks = 1.0;
    let mut g = Game::new(d, settings(1450, &["doria", "contarini"]), 9).unwrap();
    g.players = vec![0, 1];
    let charter = cmd(
        &mut g,
        json!({ "op": "charter", "faction": 0, "route": "scio" }),
    )
    .unwrap();
    let c = charter["convoy"].as_u64().unwrap() as usize;
    cmd(
        &mut g,
        json!({ "op": "trade", "faction": 0, "port": "genova", "good": "cloth", "qty": 50 }),
    )
    .unwrap();
    cmd(&mut g, json!({ "op": "load", "faction": 0, "convoy": c, "good": "cloth", "qty": 50, "way": "out", "port": "scio" })).unwrap();
    cmd(
        &mut g,
        json!({ "op": "insure", "faction": 0, "convoy": c, "cover": 70 }),
    )
    .unwrap();
    let cash = g.houses[0].cash;
    g.step();
    assert_eq!(g.convoys[c].status, Status::Lost);
    let claim: f64 = g.houses[0]
        .ledger
        .iter()
        .filter(|e| e.kind == "claim")
        .map(|e| e.amount)
        .sum();
    let premium: f64 = -g.houses[0]
        .ledger
        .iter()
        .filter(|e| e.kind == "premium")
        .map(|e| e.amount)
        .sum::<f64>();
    let freight: f64 = -g.houses[0]
        .ledger
        .iter()
        .filter(|e| e.kind == "freight")
        .map(|e| e.amount)
        .sum::<f64>();
    assert!(claim > 0.0 && premium > 0.0);
    // The claim is 70% of what was lost; the premium was asked for the voyage's danger.
    let lost = g.houses[0].tally.goods_lost;
    assert!(
        (claim - 0.7 * lost).abs() < 1.0,
        "claim {claim}, lost {lost}"
    );
    let other: f64 = g.houses[0]
        .ledger
        .iter()
        .filter(|e| !["claim", "premium", "freight", "buy", "charter"].contains(&e.kind.as_str()))
        .map(|e| e.amount)
        .sum();
    assert!(
        (g.houses[0].cash - (cash - premium - freight + claim + other)).abs() < 1.0,
        "{:?}",
        g.houses[0].ledger
    );
}

#[test]
fn a_lone_ship_is_riskier_than_a_convoy_and_underwriters_know_it() {
    let mut g = game(1450, &["contarini", "doria"], &[0, 1], 1);
    let c = cmd(
        &mut g,
        json!({ "op": "charter", "faction": 1, "route": "levante" }),
    )
    .unwrap()["convoy"]
        .as_u64()
        .unwrap() as usize;
    let alex = g
        .convoys
        .iter()
        .position(|x| x.kind == Kind::Muda && g.data.routes[x.route].def.id == "alessandria")
        .unwrap();
    let ship = mude::voyage::premium(&g, c, false);
    let galleys = mude::voyage::premium(&g, alex, false);
    assert!(ship > 2.0 * galleys, "ship {ship}, galleys {galleys}");
    // Within the bounds underwriters asked: about 3% for galleys, 10% for unarmed ships.
    assert!(galleys < 0.04 && ship < 0.15);
    // A war makes the seas dearer to insure.
    let before = mude::voyage::premium(&g, alex, false);
    g.danger.iter_mut().for_each(|d| *d *= 3.0);
    assert!(mude::voyage::premium(&g, alex, false) > before * 1.5);
}

#[test]
fn constantinople_falls_in_1453() {
    let mut g = game(1450, &["contarini", "doria"], &[0, 1], 2);
    let cpl = g.data.port("costantinopoli").unwrap();
    let pera = g.data.port("pera").unwrap();
    let ottoman = g.data.power("ottoman").unwrap();
    // A Genoese house with goods and a fattore at Pera.
    g.houses[1].fattori[pera] = true;
    let silk = g.data.good("silk").unwrap();
    g.houses[1].stock[pera][silk] = 10.0;
    assert_ne!(g.owner[cpl], ottoman);
    while g.turn < 12 {
        g.step();
    }
    assert_eq!((g.year, g.season), (1453, 0));
    let fall = g
        .data
        .events
        .iter()
        .position(|e| e.def.id == "fall-of-constantinople")
        .unwrap();
    assert!(g
        .fired
        .iter()
        .any(|f| f.event == fall && !f.past && f.turn == 12));
    assert_eq!(g.owner[cpl], ottoman);
    assert!(g.port_closed(cpl));
    // Venetian houses must decide whether to lend for a relief fleet.
    assert!(g.decisions.iter().any(|d| d.event == fall && d.house == 0));
    assert!(!g.decisions.iter().any(|d| d.event == fall && d.house == 1));
    g.step();
    // Pera capitulates in June: the Genoese lose most of their goods there, and the fattore.
    assert_eq!(g.owner[pera], ottoman);
    assert!(!g.houses[1].fattori[pera]);
    assert!(g.houses[1].stock[pera][silk] < 4.0);
    // After four seasons Constantinople opens again (the treaty of 1454), Ottoman now.
    while g.turn < 17 {
        g.step();
    }
    assert!(!g.port_closed(cpl));
}

#[test]
fn a_later_start_inherits_the_past() {
    let g = game(1470, &["contarini", "doria"], &[0, 1], 2);
    let ottoman = g.data.power("ottoman").unwrap();
    assert_eq!(g.owner[g.data.port("costantinopoli").unwrap()], ottoman);
    assert_eq!(g.owner[g.data.port("focea").unwrap()], ottoman);
    assert!(g.route_on[g.data.route("barberia").unwrap()]);
    assert!(g.route_on[g.data.route("trafego").unwrap()]);
    // The Turkish war of 1463: the Romania galleys do not sail, Constantinople is closed.
    assert!(!g.route_on[g.data.route("romania").unwrap()]);
    // Negroponte has not fallen yet: it does in July 1470.
    let neg = g.data.port("negroponte").unwrap();
    assert_ne!(g.owner[neg], ottoman);
    assert!(g.fired.iter().all(|f| f.past));
}

#[test]
fn a_history_of_chance_shuffles_but_keeps_chains_in_order() {
    let mut s = settings(1400, &["contarini", "doria"]);
    s.chance = true;
    s.years = 110;
    let a = Game::new(data(), s.clone(), 7).unwrap();
    let b = Game::new(data(), s.clone(), 7).unwrap();
    let c = Game::new(data(), s, 8).unwrap();
    assert_eq!(a.schedule, b.schedule);
    assert_ne!(a.schedule, c.schedule);
    let real = game(1400, &["contarini", "doria"], &[], 7);
    assert_ne!(a.schedule, real.schedule);
    for (i, e) in a.data.events.iter().enumerate() {
        for x in &e.def.after {
            let j = a.data.events.iter().position(|y| &y.def.id == x).unwrap();
            assert!(a.schedule[j] < a.schedule[i], "{} before {}", x, e.def.id);
        }
    }
}

#[test]
fn markets_move_with_trade_and_come_back() {
    let mut g = game(1450, &["contarini", "doria"], &[0, 1], 4);
    let ven = g.data.port("venezia").unwrap();
    let pepper = g.data.good("pepper").unwrap();
    let p0 = g.mid(ven, pepper).unwrap();
    cmd(
        &mut g,
        json!({ "op": "trade", "faction": 0, "port": "venezia", "good": "pepper", "qty": 100 }),
    )
    .unwrap();
    let p1 = g.mid(ven, pepper).unwrap();
    assert!(p1 > p0 * 1.02, "{p0} -> {p1}");
    // Selling back costs the spread and the price's fall.
    let cash = g.houses[0].cash;
    cmd(
        &mut g,
        json!({ "op": "trade", "faction": 0, "port": "venezia", "good": "pepper", "qty": -100 }),
    )
    .unwrap();
    assert!(g.houses[0].cash > cash);
    // Without a fattore there is no trading abroad.
    assert!(cmd(
        &mut g,
        json!({ "op": "trade", "faction": 0, "port": "alessandria", "good": "pepper", "qty": 1 })
    )
    .is_err());
    cmd(
        &mut g,
        json!({ "op": "fattore", "faction": 0, "port": "alessandria", "on": 1 }),
    )
    .unwrap();
    cmd(
        &mut g,
        json!({ "op": "trade", "faction": 0, "port": "alessandria", "good": "pepper", "qty": 10 }),
    )
    .unwrap();
    // Prices drift back towards their usual level.
    for _ in 0..12 {
        g.step();
    }
    let st = g.standing(ven, pepper).unwrap();
    let m = g.mid(ven, pepper).unwrap();
    assert!((m / st - 1.0).abs() < 0.5);
}

/// The commands of a short game, as a room would keep them.
fn script(g: &Game) -> Vec<Value> {
    let alex = lots_of(g, "alessandria");
    vec![
        json!({ "op": "bid", "faction": 0, "lot": alex[0], "amount": 650 }),
        json!({ "op": "trade", "faction": 0, "port": "venezia", "good": "cloth", "qty": 60 }),
        json!({ "op": "charter", "faction": 1, "route": "scio" }),
        json!({ "op": "step" }),
        json!({ "op": "load", "faction": 0, "convoy": 0, "good": "cloth", "qty": 60, "way": "out" }),
        json!({ "op": "load", "faction": 0, "convoy": 0, "good": "pepper", "qty": 30, "way": "back" }),
        json!({ "op": "insure", "faction": 0, "convoy": 0, "cover": 60 }),
        json!({ "op": "fattore", "faction": 1, "port": "scio", "on": 1 }),
        json!({ "op": "step" }),
        json!({ "op": "step" }),
        json!({ "op": "step" }),
    ]
}

fn replay(seed: u64, cmds: &[Value]) -> Game {
    let mut g = game(
        1450,
        &["contarini", "doria", "corner", "spinola"],
        &[0, 1],
        seed,
    );
    for c in cmds {
        if c["op"] == "step" {
            g.step();
        } else {
            let _ = g.command(c);
        }
    }
    g
}

#[test]
fn the_same_commands_give_the_same_game() {
    let g0 = game(
        1450,
        &["contarini", "doria", "corner", "spinola"],
        &[0, 1],
        11,
    );
    let cmds = script(&g0);
    let a = replay(11, &cmds);
    let b = replay(11, &cmds);
    assert_eq!(a.fingerprint(), b.fingerprint());
    assert_eq!(
        serde_json::to_string(&a).unwrap(),
        serde_json::to_string(&b).unwrap()
    );
    // Another seed, another game; one command more, another game.
    assert_ne!(replay(12, &cmds).fingerprint(), a.fingerprint());
    let mut more = cmds.clone();
    more.insert(
        3,
        json!({ "op": "trade", "faction": 0, "port": "venezia", "good": "glass", "qty": 5 }),
    );
    assert_ne!(replay(11, &more).fingerprint(), a.fingerprint());
}

#[test]
fn the_browser_interface_plays_a_game() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/mude");
    let files: serde_json::Map<String, Value> = mude::data::FILES
        .iter()
        .map(|f| {
            (
                f.to_string(),
                json!(std::fs::read_to_string(dir.join(f)).unwrap()),
            )
        })
        .collect();
    let settings = json!({ "start": 1450, "years": 2, "houses": ["contarini", "doria", "corner"] });
    let r = mude::handle(
        &json!({ "op": "new", "files": files, "settings": settings, "seed": 5, "players": [0] }),
    )
    .unwrap();
    assert_eq!(r["houses"], 3);
    let d = mude::handle(&json!({ "op": "data" })).unwrap();
    assert!(d["routes"].as_array().unwrap().len() > 8);
    let v = mude::handle(&json!({ "op": "view", "house": 0 })).unwrap();
    assert_eq!(v["year"], 1450);
    assert!(!v["lots"].as_array().unwrap().is_empty());
    let bad = mude::handle(
        &json!({ "op": "cmd", "cmd": { "op": "bid", "faction": 0, "lot": 0, "amount": -99999 } }),
    )
    .unwrap();
    assert!(bad.get("ok").is_none() || bad["result"]["withdrawn"] == true);
    let fp = mude::handle(&json!({ "op": "fingerprint" })).unwrap()["fingerprint"].clone();
    for _ in 0..8 {
        mude::handle(&json!({ "op": "step" })).unwrap();
    }
    let v = mude::handle(&json!({ "op": "view", "house": 0 })).unwrap();
    assert_eq!(v["over"], true);
    assert_ne!(
        mude::handle(&json!({ "op": "fingerprint" })).unwrap()["fingerprint"],
        fp
    );
    assert_eq!(v["standing"].as_array().unwrap().len(), 3);
}

#[test]
fn the_computer_plays_every_start_to_the_end() {
    for (start, years) in [(1400, 6), (1430, 6), (1450, 6), (1470, 6), (1490, 20)] {
        let mut g = game(
            start,
            &["contarini", "corner", "morosini", "doria", "spinola"],
            &[],
            start as u64,
        );
        g.end_turn = years * 4;
        while !g.over {
            g.step();
        }
        let sailed = g
            .convoys
            .iter()
            .filter(|c| matches!(c.status, Status::Home | Status::Lost))
            .count();
        assert!(sailed > 5, "{start}: only {sailed} voyages");
        for h in 0..g.houses.len() {
            assert!(g.worth(h).is_finite());
        }
        if start == 1490 {
            // The Portuguese at Calicut and Lisbon: pepper dear at Venice in 1501.
            assert!(g
                .fired
                .iter()
                .any(|f| g.data.events[f.event].def.id == "first-portuguese-spice-fleet"));
            assert_eq!(g.year, 1510);
        }
    }
}
