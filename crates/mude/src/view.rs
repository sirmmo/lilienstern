//! The game as the page shows it: the world once (`data`), and each season the state as one
//! house sees it (`view`). Sealed bids stay sealed: a house sees only its own (the page is not
//! a safe; the commands reach every browser, as lockstep needs).

use serde_json::{json, Value};

use crate::ai::galley_value;
use crate::data::{Data, SEASONS};
use crate::game::{Game, Status};
use crate::voyage::premium;

fn r2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

pub fn data(d: &Data) -> Value {
    json!({
        "params": d.params,
        "houses": d.houses,
        "starts": d.starts,
        "ports": d.ports,
        "regions": d.regions,
        "legs": d.legs.iter().map(|l| json!({ "a": d.ports[l.a].id, "b": d.ports[l.b].id, "km": l.km, "region": d.regions[l.region].id })).collect::<Vec<_>>(),
        "powers": d.powers,
        "routes": d.routes.iter().map(|r| json!({
            "id": r.def.id, "kind": r.kind, "city": r.def.city, "name_en": r.def.name_en, "name_it": r.def.name_it,
            "path": r.path.iter().map(|&p| d.ports[p].id.clone()).collect::<Vec<_>>(),
            "stops": r.stops, "markets": r.markets.iter().map(|&p| d.ports[p].id.clone()).collect::<Vec<_>>(),
            "km": r.km.round(), "from": r.def.from, "to": r.def.to, "galleys": r.def.galleys,
            "incanto": r.incanto.map(|s| SEASONS[s as usize]), "sail": SEASONS[r.sail as usize],
            "stay": r.def.stay, "capacity": r.def.capacity, "speed": r.def.speed,
            "freight": [r.def.freight_out, r.def.freight_back], "wages": r.def.wages, "hire": r.def.hire,
            "trade": r.def.trade, "note": r.def.note,
        })).collect::<Vec<_>>(),
        "goods": d.goods,
        "events": d.events.iter().map(|e| json!({
            "id": e.def.id, "date": e.def.date, "end": e.def.end, "who": e.def.who, "year": e.year, "season": e.season, "category": e.def.category,
            "title_en": e.def.title_en, "title_it": e.def.title_it, "text_en": e.def.text_en, "text_it": e.def.text_it,
            "fiction_title_en": e.def.fiction_title_en, "fiction_title_it": e.def.fiction_title_it,
            "fiction_en": e.def.fiction_en, "fiction_it": e.def.fiction_it,
            "places": e.def.places, "sources": e.def.sources, "date_note": e.def.date_note, "do": e.def.r#do,
            "options": e.def.option.iter().map(|o| json!({ "id": o.id, "label_en": o.label_en, "label_it": o.label_it, "do": o.r#do })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

pub fn view(g: &Game, me: usize) -> Value {
    let d = &g.data;
    let me = me.min(g.houses.len() - 1);
    let ports: Vec<Value> = (0..d.ports.len())
        .map(|p| {
            let prices: Vec<Value> = (0..d.goods.len())
                .map(|k| match g.mid(p, k) {
                    Some(m) => json!([
                        r2(g.buy_price(p, k, 1.0).unwrap_or(m)),
                        r2(g.sell_price(p, k, 1.0).unwrap_or(m)),
                        r2(g.standing(p, k).unwrap_or(m)),
                    ]),
                    None => Value::Null,
                })
                .collect();
            json!({
                "owner": d.powers[g.owner[p]].id, "closed": g.port_closed(p),
                "plague": g.plague[p] > g.turn, "muda": g.muda[p], "prices": prices,
                "colony": g.colony(me, p),
            })
        })
        .collect();
    let houses: Vec<Value> = g
        .houses
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let def = &d.houses[h.def];
            json!({
                "i": i, "id": def.id, "name": def.name, "city": def.city, "color": def.color, "arms": def.arms,
                "human": g.players.contains(&i), "cash": r2(h.cash), "honour": h.honour, "monte": r2(h.monte),
                "worth": r2(g.worth(i)), "score": r2(g.score(i)), "series": h.worth,
                "fattori": (0..d.ports.len()).filter(|&p| h.fattori[p]).map(|p| d.ports[p].id.clone()).collect::<Vec<_>>(),
                "tally": h.tally,
            })
        })
        .collect();
    let house = &g.houses[me];
    let mut stock = serde_json::Map::new();
    for p in 0..d.ports.len() {
        let mut row = serde_json::Map::new();
        for k in 0..d.goods.len() {
            if house.stock[p][k] > 0.0 {
                row.insert(d.goods[k].id.clone(), json!(house.stock[p][k]));
            }
        }
        if !row.is_empty() {
            stock.insert(d.ports[p].id.clone(), Value::Object(row));
        }
    }
    let ascending = g.settings.ascending;
    let lots: Vec<Value> = g
        .lots
        .iter()
        .enumerate()
        .filter(|(_, l)| l.turn + 2 > g.turn)
        .map(|(i, l)| {
            let mine = l.bids.iter().find(|b| b.house == me).map(|b| b.amount);
            let mut bids: Vec<_> = l.bids.iter().collect();
            bids.sort_by(|a, b| b.amount.total_cmp(&a.amount).then(a.seq.cmp(&b.seq)));
            let public: Vec<Value> = if ascending || !l.open {
                bids.iter().map(|b| json!({ "house": b.house, "amount": b.amount })).collect()
            } else {
                Vec::new()
            };
            let cv = &g.convoys[l.convoy];
            json!({
                "i": i, "convoy": l.convoy, "galley": l.galley, "reserve": l.reserve, "open": l.open && l.turn == g.turn,
                "turn": l.turn, "mine": mine, "bids": public, "count": l.bids.len(), "winner": l.winner, "price": l.price,
                "value": r2(galley_value(g, l.convoy) - 1.5 * d.params.honour_value),
                "trade": [r2(cv.trade[0]), r2(cv.trade[1])], "freight": cv.freight,
            })
        })
        .collect();
    let convoys: Vec<Value> = g
        .convoys
        .iter()
        .filter(|c| c.active() || c.home_turn.is_some_and(|t| t + 3 > g.turn) || (c.status == Status::Lost && c.year + 1 >= g.year))
        .map(|c| {
            let (leg, frac) = if c.status == Status::Sea && c.at + 1 < c.path.len() {
                let l = d.leg(c.path[c.at], c.path[c.at + 1]);
                let km = l.map(|l| d.legs[l].km).unwrap_or(1.0);
                (json!([d.ports[c.path[c.at]].id, d.ports[c.path[c.at + 1]].id]), (c.km / km).clamp(0.0, 1.0))
            } else {
                (Value::Null, 0.0)
            };
            let orders: Vec<Value> = c.orders.iter().filter(|o| o.house == me).map(|o| json!({
                "good": d.goods[o.good].id, "qty": o.qty, "port": d.ports[o.port].id, "back": o.back, "done": o.done,
            })).collect();
            let hold: Vec<Value> = c.hold.iter().filter(|x| x.house == Some(me)).map(|x| json!({
                "good": d.goods[x.good].id, "qty": x.qty, "value": r2(x.value), "to": d.ports[x.to].id, "back": x.back,
            })).collect();
            let booked: f64 = c.orders.iter().filter(|o| !o.done).map(|o| o.qty * d.goods[o.good].kg / 1000.0).sum();
            json!({
                "id": c.id, "route": d.routes[c.route].def.id, "year": c.year, "kind": c.kind,
                "owner": c.owner, "status": c.status, "capacity": c.capacity, "sailing": c.sailing(),
                "galleys": c.galleys.iter().map(|x| json!({ "patrono": x.patrono, "lost": x.lost, "paid": x.paid })).collect::<Vec<_>>(),
                "path": c.path.iter().map(|&p| d.ports[p].id.clone()).collect::<Vec<_>>(), "stops": c.stops,
                "at": c.at, "port": d.ports[c.path[c.at]].id, "leg": leg, "frac": r2(frac), "wait": c.wait.max(0.0).round(),
                "sail_turn": c.sail_turn, "back": c.back(), "others": r2(c.others), "booked": r2(booked),
                "tons_out": r2(c.tons(false)), "tons_back": r2(c.tons(true)),
                "premium": [r2(premium(g, c.id, false)), r2(premium(g, c.id, true))],
                "freight": c.freight, "toll": g.toll(c.route), "trade": [r2(c.trade[0]), r2(c.trade[1])],
                "cover": c.cover[me], "orders": orders, "hold": hold,
                "incidents": c.incidents, "home_turn": c.home_turn, "earned": r2(c.freight_earned),
            })
        })
        .collect();
    let decisions: Vec<Value> = g
        .decisions
        .iter()
        .filter(|x| x.house == me && x.turn == g.turn)
        .map(|x| json!({ "event": x.event, "choice": x.choice }))
        .collect();
    let ledger: Vec<_> = house.ledger.iter().rev().take(300).collect();
    json!({
        "turn": g.turn, "year": g.year, "season": SEASONS[g.season as usize], "end_turn": g.end_turn, "over": g.over,
        "seed": g.seed, "settings": g.settings, "me": me, "players": g.players,
        "houses": houses, "ports": ports, "stock": stock, "lots": lots, "convoys": convoys,
        "decisions": decisions,
        "fired": g.fired.iter().map(|f| json!({ "event": f.event, "turn": f.turn, "past": f.past })).collect::<Vec<_>>(),
        "news": g.news.iter().filter(|n| n.turn + 6 > g.turn).collect::<Vec<_>>(),
        "ledger": ledger, "landed": g.landed,
        "standing": g.standing_order(),
        "danger": g.danger,
        "fingerprint": format!("{:016x}", g.fingerprint()),
    })
}
