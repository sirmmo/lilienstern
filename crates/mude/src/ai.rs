//! The computer's houses. Every browser plays them alike, at the start of each season's end
//! (before the incanto is decided), with the same commands a person gives and the game's own
//! random generator, so online games stay in step.

use serde_json::json;

use crate::data::Kind;
use crate::game::{Game, Status};
use crate::voyage::premium;

fn cmd(g: &mut Game, c: serde_json::Value) -> bool {
    g.command(&c).is_ok()
}

/// What a galley is worth to a patrono: the freight of other merchants' goods out and back,
/// less the crew's wages, plus the honour of the command.
pub fn galley_value(g: &Game, c: usize) -> f64 {
    let cv = &g.convoys[c];
    let route = &g.data.routes[cv.route];
    let freight = cv.trade[0] * cv.freight[0] + cv.trade[1] * cv.freight[1];
    let risk = 1.0 - premium(g, c, false) - premium(g, c, true);
    freight * risk.max(0.5) - route.def.wages + 1.5 * g.data.params.honour_value
}

/// Margin on shipping a unit of `good` from home to market `m` (as a share of its cost).
fn margin_out(g: &Game, c: usize, h: usize, good: usize, m: usize) -> Option<f64> {
    let cv = &g.convoys[c];
    let home = cv.path[0];
    let buy = g.buy_price(home, good, 1.0)?;
    let sell = g.standing(m, good)? * g.factor[m][good];
    let cut = if g.houses[h].fattori[m] {
        g.data.params.fattore_commission
    } else {
        g.data.params.commission
    };
    let kg = g.data.goods[good].kg / 1000.0;
    let freight = cv.freight[0] + g.toll(cv.route);
    let net = sell * (1.0 - g.data.params.spread / 2.0) * (1.0 - cut) - freight * kg;
    Some(net / buy - 1.0 - premium(g, c, false))
}

/// Margin on buying a unit of `good` at market `m` and bringing it home.
fn margin_back(g: &Game, c: usize, h: usize, good: usize, m: usize) -> Option<f64> {
    let cv = &g.convoys[c];
    let home = cv.path[0];
    let sell = g.standing(home, good)? * g.factor[home][good];
    let pr = &g.data.params;
    let cut = if g.houses[h].fattori[m] {
        pr.fattore_commission
    } else {
        pr.commission
    };
    let buy = g.standing(m, good)?
        * g.factor[m][good]
        * (1.0 + pr.spread / 2.0)
        * if cv.kind == Kind::Muda {
            1.0 + pr.muda_premium
        } else {
            1.0
        }
        * (1.0 + cut);
    let kg = g.data.goods[good].kg / 1000.0;
    let freight = cv.freight[1] + g.toll(cv.route);
    let net = sell * (1.0 - pr.spread / 2.0) - freight * kg;
    Some(net / buy - 1.0 - premium(g, c, true))
}

pub fn play(g: &mut Game) {
    for h in 0..g.houses.len() {
        if g.players.contains(&h) {
            continue;
        }
        answer(g, h);
        incanto(g, h);
        charter(g, h);
        if !g.houses[h].venetian && g.houses[h].cash > 16000.0 {
            // The Genoese live by their ships: a second one, on another voyage, once
            // the house is rich enough.
            charter(g, h);
        }
        load(g, h);
        sell(g, h);
    }
}

fn answer(g: &mut Game, h: usize) {
    let pending: Vec<usize> = g
        .decisions
        .iter()
        .filter(|d| d.house == h && d.choice.is_none() && d.turn == g.turn)
        .map(|d| d.event)
        .collect();
    for e in pending {
        let opts = &g.data.events[e].def.option;
        let total: f64 = opts.iter().map(|o| o.ai.max(0.0)).sum();
        let mut x = g.rng.f64() * total;
        let mut pick = 0;
        for (i, o) in opts.iter().enumerate() {
            x -= o.ai.max(0.0);
            if x < 0.0 {
                pick = i;
                break;
            }
        }
        let id = opts[pick].id.clone();
        cmd(
            g,
            json!({ "op": "answer", "faction": h, "event": e, "option": id }),
        );
    }
}

fn incanto(g: &mut Game, h: usize) {
    if !g.houses[h].venetian {
        return;
    }
    let mut lots: Vec<usize> = (0..g.lots.len())
        .filter(|&i| g.lots[i].open && g.lots[i].turn == g.turn)
        .collect();
    // Each house looks at the galleys in its own order.
    for i in (1..lots.len()).rev() {
        let j = g.rng.below(i + 1);
        lots.swap(i, j);
    }
    let mut won_routes: Vec<usize> = Vec::new();
    let bold = g.houses[h].boldness;
    for i in lots {
        let c = g.lots[i].convoy;
        let route = g.convoys[c].route;
        if won_routes.len() >= 3
            || won_routes.contains(&route) && g.houses[h].cash < 15000.0
            || g.lots[i].bids.iter().any(|b| b.house == h)
        {
            continue;
        }
        let cash = g.houses[h].cash;
        let wages = g.data.routes[route].def.wages;
        let value = galley_value(g, c);
        let reserve = g.lots[i].reserve;
        if value <= reserve || cash < wages + 2500.0 {
            continue;
        }
        // Not every house wants every galley.
        if g.rng.f64() > 0.55 + 0.4 * bold {
            continue;
        }
        let u = g.rng.f64();
        let amount = if g.settings.ascending {
            let best = g.lots[i]
                .bids
                .iter()
                .map(|b| b.amount)
                .fold(f64::NEG_INFINITY, f64::max);
            let top = reserve + (value - reserve) * (0.7 + 0.25 * u);
            let next = if best.is_finite() {
                best + g.data.params.bid_step
            } else {
                reserve
            };
            if top < next {
                continue;
            }
            top
        } else {
            reserve + (value - reserve) * (0.45 + 0.4 * u)
        };
        let amount = amount.min(cash - wages - 2000.0).round();
        if amount < reserve {
            continue;
        }
        if cmd(
            g,
            json!({ "op": "bid", "faction": h, "lot": i, "amount": amount }),
        ) {
            won_routes.push(route);
        }
    }
}

/// A private ship, when a voyage promises well (the Genoese' way; Venetians' for bulk goods).
fn charter(g: &mut Game, h: usize) {
    let city = g.data.houses[g.houses[h].def].city.clone();
    let cash = g.houses[h].cash;
    let mut best: Option<(f64, usize)> = None;
    for r in 0..g.data.routes.len() {
        let route = &g.data.routes[r];
        if route.kind != Kind::Private || route.def.city != city || !g.route_open(r) {
            continue;
        }
        if route.sail != g.season && g.season == 3 {
            continue;
        }
        if g.convoys.iter().any(|c| {
            c.route == r
                && c.owner == Some(h)
                && matches!(c.status, Status::Loading | Status::Sea | Status::Port)
        }) {
            continue;
        }
        let hire = route.def.hire * route.def.capacity * g.data.params.charter_fee;
        if cash < hire + 3000.0 {
            continue;
        }
        let home = route.path[0];
        // The best good to bring home from its markets, per ton.
        let mut per_ton: f64 = 0.0;
        for &m in &route.markets {
            for good in 0..g.data.goods.len() {
                if g.data.goods[good].fine && g.houses[h].venetian {
                    continue;
                }
                let (Some(a), Some(b)) = (g.mid(m, good), g.mid(home, good)) else {
                    continue;
                };
                let t = (b * 0.97 - a * 1.06) * 1000.0 / g.data.goods[good].kg - route.def.hire;
                per_ton = per_ton.max(t);
            }
        }
        let budget = (cash - hire) * 0.5;
        let fill = route.def.capacity.min(budget / 300.0).max(0.0);
        let profit = per_ton * fill * 0.8 - hire;
        if profit > 0.0 && best.map_or(true, |(p, _)| profit > p) {
            best = Some((profit, r));
        }
    }
    if let Some((_, r)) = best {
        if g.rng.f64() < 0.4 + 0.4 * g.houses[h].boldness {
            let id = g.data.routes[r].def.id.clone();
            cmd(g, json!({ "op": "charter", "faction": h, "route": id }));
        }
    }
}

fn load(g: &mut Game, h: usize) {
    let bold = g.houses[h].boldness;
    let convoys: Vec<usize> = (0..g.convoys.len())
        .filter(|&c| {
            let cv = &g.convoys[c];
            cv.status == Status::Loading
                && match cv.kind {
                    Kind::Muda => g.houses[h].venetian,
                    Kind::Private => cv.owner == Some(h),
                }
        })
        .collect();
    let share = 1.0 / convoys.len().max(1) as f64;
    for c in convoys {
        let route = g.convoys[c].route;
        let markets = g.data.routes[route].markets.clone();
        let home = g.convoys[c].path[0];
        let venetian_private = g.convoys[c].kind == Kind::Private && g.houses[h].venetian;
        // Outbound: the two best goods to sell out there.
        let mut outs: Vec<(f64, usize, usize)> = Vec::new();
        let mut backs: Vec<(f64, usize, usize)> = Vec::new();
        for good in 0..g.data.goods.len() {
            if venetian_private && g.data.goods[good].fine {
                continue;
            }
            for &m in &markets {
                if let Some(x) = margin_out(g, c, h, good, m) {
                    outs.push((x, good, m));
                }
                if let Some(x) = margin_back(g, c, h, good, m) {
                    backs.push((x, good, m));
                }
            }
        }
        outs.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        backs.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let cash = g.houses[h].cash.max(0.0);
        let budget_out = cash * (0.08 + 0.1 * bold) * share;
        for (picked, &(x, good, m)) in outs.iter().enumerate() {
            if x < 0.12 - 0.06 * bold || picked >= 2 {
                break;
            }
            let have = g.houses[h].stock[home][good];
            let price = g.buy_price(home, good, 1.0).unwrap_or(f64::MAX);
            let want = (budget_out / 2.0 / price).floor();
            let buy = (want - have).max(0.0);
            if buy > 0.0 {
                let gid = g.data.goods[good].id.clone();
                cmd(
                    g,
                    json!({ "op": "trade", "faction": h, "port": g.data.ports[home].id, "good": gid, "qty": buy }),
                );
            }
            let qty = g.houses[h].stock[home][good].min(want.max(have));
            if qty > 0.0 {
                let (gid, pid) = (g.data.goods[good].id.clone(), g.data.ports[m].id.clone());
                cmd(
                    g,
                    json!({ "op": "load", "faction": h, "convoy": c, "good": gid, "qty": qty, "port": pid, "way": "out" }),
                );
            }
        }
        // Back: the two best goods to buy there.
        let cash = g.houses[h].cash.max(0.0);
        let own = if g.convoys[c].kind == Kind::Private {
            1.6
        } else {
            1.0
        };
        let budget_back = cash * (0.25 + 0.25 * bold) * share * own;
        for (picked, &(x, good, m)) in backs.iter().enumerate() {
            if x < 0.1 - 0.05 * bold || picked >= 2 {
                break;
            }
            let price = g.standing(m, good).unwrap_or(f64::MAX) * g.factor[m][good] * 1.25;
            let qty = (budget_back / 2.0 / price).floor();
            if qty > 0.0 {
                let (gid, pid) = (g.data.goods[good].id.clone(), g.data.ports[m].id.clone());
                cmd(
                    g,
                    json!({ "op": "load", "faction": h, "convoy": c, "good": gid, "qty": qty, "port": pid, "way": "back" }),
                );
                // A fattore where the house buys much, if it can afford one.
                if !g.houses[h].fattori[m] && g.houses[h].cash > 5000.0 && qty * price > 1500.0 {
                    let pid = g.data.ports[m].id.clone();
                    cmd(
                        g,
                        json!({ "op": "fattore", "faction": h, "port": pid, "on": 1 }),
                    );
                }
            }
        }
        // Insurance: the cautious cover more, and less when premiums are dear.
        let rate = premium(g, c, false) + premium(g, c, true);
        let cover = if rate > 0.2 {
            30.0
        } else {
            (100.0 - 60.0 * bold).round()
        };
        cmd(
            g,
            json!({ "op": "insure", "faction": h, "convoy": c, "cover": cover }),
        );
    }
}

/// Goods at home that no convoy of the house is taking out are sold, a part a season, the
/// more when prices are good.
fn sell(g: &mut Game, h: usize) {
    let home = g.houses[h].home;
    for good in 0..g.data.goods.len() {
        let have = g.houses[h].stock[home][good];
        if have <= 0.0 {
            continue;
        }
        let loading: f64 = g
            .convoys
            .iter()
            .filter(|c| matches!(c.status, Status::Loading | Status::Auction))
            .flat_map(|c| c.orders.iter())
            .filter(|o| o.house == h && o.good == good && !o.back && !o.done)
            .map(|o| o.qty)
            .sum();
        let free = have - loading;
        if free <= 0.0 {
            continue;
        }
        let (Some(mid), Some(st)) = (g.mid(home, good), g.standing(home, good)) else {
            continue;
        };
        let part = if mid >= st * 0.95 { 0.6 } else { 0.3 };
        let qty = (free * part).ceil().min(free);
        if qty > 0.0 {
            let gid = g.data.goods[good].id.clone();
            let pid = g.data.ports[home].id.clone();
            cmd(
                g,
                json!({ "op": "trade", "faction": h, "port": pid, "good": gid, "qty": -qty }),
            );
        }
    }
}
