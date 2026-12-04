//! Convoys at sea, a day at a time: leaving home with the goods loaded (space shared out, freight
//! paid to the patroni, insurance bought), sailing the lanes, meeting storms and corsairs,
//! selling at the markets on the way out and buying on the way back, and landing at home.

use crate::data::Kind;
use crate::game::{Cargo, Entry, Game, Incident, Status};

/// Shares out `space` tons: first each priority request (a patrono's own goods, up to his
/// galleys' room), then the rest in proportion. Returns the tons each request gets.
pub fn allot(requests: &[f64], priority: &[f64], space: f64) -> Vec<f64> {
    let mut got = vec![0.0; requests.len()];
    let mut left = space.max(0.0);
    for i in 0..requests.len() {
        let x = requests[i].min(priority[i]).min(left).max(0.0);
        got[i] = x;
        left -= x;
    }
    let want: f64 = requests.iter().zip(&got).map(|(r, g)| r - g).sum();
    if want > 0.0 {
        let share = (left / want).min(1.0);
        for i in 0..requests.len() {
            got[i] += (requests[i] - got[i]) * share;
        }
    }
    got
}

fn tons(g: &Game, good: usize, qty: f64) -> f64 {
    qty * g.data.goods[good].kg / 1000.0
}

/// Expected share of a convoy's cargo lost on the way out (or back), and the premium
/// underwriters ask for it, as a share of the value insured.
pub fn premium(g: &Game, c: usize, back: bool) -> f64 {
    let cv = &g.convoys[c];
    let route = &g.data.routes[cv.route];
    let pr = &g.data.params;
    let n = cv.sailing().max(1) as f64;
    let season = if g.season == 3 { pr.winter } else { 1.0 };
    let mut expected = 0.0;
    for &l in &route.legs {
        let leg = &g.data.legs[l];
        let corsairs = g.data.regions[leg.region].corsairs;
        let storm = pr.storm_share / (pr.storm_share + (1.0 - pr.storm_share) * corsairs);
        let per = match cv.kind {
            Kind::Muda => {
                (storm * pr.storm_sinks + (1.0 - storm) * pr.corsairs_take_galley) / n
                    + storm * (1.0 - pr.storm_sinks) * 0.05
            }
            Kind::Private => {
                storm * pr.storm_sinks
                    + (1.0 - storm) * pr.corsairs_take_ship
                    + storm * (1.0 - pr.storm_sinks) * 0.05
            }
        };
        let guard = if cv.kind == Kind::Muda {
            pr.convoy_guard
        } else {
            1.0
        };
        let days = leg.km / route.def.speed;
        expected += days * pr.hazard * g.leg_danger(cv.route, l) * season * guard * per;
    }
    let _ = back;
    (expected.min(0.9) * pr.premium_margin + pr.premium_fee).min(0.95)
}

fn pay_patroni(g: &mut Game, c: usize, pool: f64) {
    if pool <= 0.0 {
        return;
    }
    let patroni: Vec<usize> = match g.convoys[c].owner {
        // A chartered ship: the house that chartered it lets its spare room to other merchants.
        Some(h) => vec![h],
        None => g.convoys[c]
            .galleys
            .iter()
            .filter(|x| !x.lost)
            .filter_map(|x| x.patrono)
            .collect(),
    };
    if patroni.is_empty() {
        return;
    }
    let each = pool / patroni.len() as f64;
    for h in patroni {
        g.houses[h].cash += each;
        g.houses[h].tally.freight_earned += each;
        g.book(
            h,
            Entry {
                kind: "freight-in".into(),
                amount: each,
                convoy: Some(c),
                ..Default::default()
            },
        );
    }
    g.convoys[c].freight_earned += pool;
}

/// Room each house has first: its galleys' share of the convoy (for a patrono), the whole ship
/// (for the house that chartered it).
fn priority(g: &Game, c: usize, h: usize) -> f64 {
    let cv = &g.convoys[c];
    match cv.kind {
        Kind::Private => f64::MAX,
        Kind::Muda => {
            cv.galleys
                .iter()
                .filter(|x| !x.lost && x.patrono == Some(h))
                .count() as f64
                * cv.capacity
        }
    }
}

fn charge_premium(g: &mut Game, c: usize, h: usize, value: f64, back: bool) {
    let cover = g.convoys[c].cover[h];
    if cover <= 0.0 || value <= 0.0 {
        return;
    }
    let p = premium(g, c, back) * cover * value;
    g.houses[h].cash -= p;
    g.houses[h].tally.premiums += p;
    g.book(
        h,
        Entry {
            kind: "premium".into(),
            amount: -p,
            convoy: Some(c),
            ..Default::default()
        },
    );
}

/// The convoy leaves home.
pub fn depart(g: &mut Game, c: usize) {
    let r = g.convoys[c].route;
    if !g.route_open(r) {
        g.convoys[c].status = Status::Cancelled;
        g.convoys[c].orders.clear();
        g.say("cancelled", None, Some(c), None, 0.0);
        return;
    }
    let home = g.convoys[c].path[0];
    let kind = g.convoys[c].kind;
    let wages = g.data.routes[r].def.wages;
    if kind == Kind::Muda {
        for i in 0..g.convoys[c].galleys.len() {
            if let Some(h) = g.convoys[c].galleys[i].patrono {
                g.houses[h].cash -= wages;
                g.book(
                    h,
                    Entry {
                        kind: "wages".into(),
                        amount: -wages,
                        convoy: Some(c),
                        ..Default::default()
                    },
                );
            }
        }
    }
    let n = g.convoys[c].sailing() as f64;
    let space = n * g.convoys[c].capacity;
    // The goods: what each house asked for and still has in its warehouse.
    let orders: Vec<usize> = (0..g.convoys[c].orders.len())
        .filter(|&i| !g.convoys[c].orders[i].back && !g.convoys[c].orders[i].done)
        .collect();
    let mut req = Vec::new();
    let mut pri = Vec::new();
    let mut used: Vec<Vec<f64>> = vec![vec![0.0; g.data.goods.len()]; g.houses.len()];
    for &i in &orders {
        let o = g.convoys[c].orders[i].clone();
        let have = (g.houses[o.house].stock[home][o.good] - used[o.house][o.good]).max(0.0);
        let q = o.qty.min(have);
        used[o.house][o.good] += q;
        req.push(tons(g, o.good, q));
        pri.push(priority(g, c, o.house));
    }
    let others = g.convoys[c].trade[0] * n;
    req.push(others);
    pri.push(0.0);
    let got = allot(&req, &pri, space);
    let freight = g.convoys[c].freight[0];
    let toll = g.toll(r);
    let mut pool = got[orders.len()] * freight;
    g.convoys[c].others = got[orders.len()];
    let mut value_of = vec![0.0; g.houses.len()];
    for (k, &i) in orders.iter().enumerate() {
        let o = g.convoys[c].orders[i].clone();
        let kg = g.data.goods[o.good].kg;
        let q = (got[k] * 1000.0 / kg).floor();
        g.convoys[c].orders[i].done = true;
        if q <= 0.0 {
            continue;
        }
        let price = g
            .mid(home, o.good)
            .or(g.standing(home, o.good))
            .unwrap_or(0.0);
        let value = q * price;
        g.houses[o.house].stock[home][o.good] -= q;
        let t = tons(g, o.good, q);
        let pay = t * (freight + toll);
        if pay > 0.0 {
            g.houses[o.house].cash -= pay;
            g.book(
                o.house,
                Entry {
                    kind: "freight".into(),
                    amount: -pay,
                    good: Some(o.good),
                    qty: q,
                    convoy: Some(c),
                    ..Default::default()
                },
            );
        }
        if kind == Kind::Muda {
            pool += t * freight;
        }
        value_of[o.house] += value;
        g.convoys[c].hold.push(Cargo {
            house: Some(o.house),
            good: o.good,
            qty: q,
            value,
            to: o.port,
            back: false,
        });
    }
    for (h, v) in value_of.into_iter().enumerate() {
        charge_premium(g, c, h, v, false);
    }
    pay_patroni(g, c, pool);
    g.convoys[c].orders.retain(|o| !o.done || o.back);
    g.convoys[c].status = Status::Sea;
    g.convoys[c].at = 0;
    g.convoys[c].km = 0.0;
    for h in 0..g.houses.len() {
        if g.convoys[c].hold.iter().any(|x| x.house == Some(h))
            || g.convoys[c].galleys.iter().any(|x| x.patrono == Some(h))
            || g.convoys[c].owner == Some(h)
        {
            g.houses[h].tally.voyages += 1;
        }
    }
    g.say("sailed", None, Some(c), Some(home), 0.0);
}

/// Goods lost at sea: a share of every house's cargo (and of other merchants'), paid back by
/// the underwriters as far as each house insured it.
fn lose(g: &mut Game, c: usize, share: f64, kind: &str) {
    let mut lost = vec![0.0; g.houses.len()];
    for x in g.convoys[c].hold.iter_mut() {
        let v = x.value * share;
        x.qty -= x.qty * share;
        x.value -= v;
        if let Some(h) = x.house {
            lost[h] += v;
        }
    }
    g.convoys[c].hold.retain(|x| x.qty > 1e-9);
    g.convoys[c].others *= 1.0 - share;
    for (h, v) in lost.into_iter().enumerate() {
        if v <= 0.0 {
            continue;
        }
        g.houses[h].tally.goods_lost += v;
        let claim = v * g.convoys[c].cover[h];
        let at = g.convoys[c].path[g.convoys[c].at];
        g.say(kind, Some(h), Some(c), Some(at), v);
        if claim > 0.0 {
            g.houses[h].cash += claim;
            g.houses[h].tally.claims += claim;
            g.book(
                h,
                Entry {
                    kind: "claim".into(),
                    amount: claim,
                    convoy: Some(c),
                    ..Default::default()
                },
            );
        }
    }
}

fn incident(g: &mut Game, c: usize, leg: usize) {
    let pr = g.data.params.clone();
    let reg = g.data.legs[leg].region;
    let corsairs = g.data.regions[reg].corsairs;
    let mut s = pr.storm_share;
    if g.season == 3 {
        s = s.max(0.85);
    }
    let storm = s / (s + (1.0 - s) * corsairs);
    let at = g.convoys[c].path[g.convoys[c].at];
    let kind = g.convoys[c].kind;
    let n = g.convoys[c].sailing();
    let turn = g.turn;
    let speed = g.data.routes[g.convoys[c].route].def.speed;
    let sink = |g: &mut Game, what: &str| {
        let live: Vec<usize> = (0..g.convoys[c].galleys.len())
            .filter(|&i| !g.convoys[c].galleys[i].lost)
            .collect();
        let i = live[g.rng.below(live.len())];
        g.convoys[c].galleys[i].lost = true;
        g.convoys[c].incidents.push(Incident {
            turn,
            kind: what.into(),
            at,
            galley: Some(i),
        });
        if let Some(h) = g.convoys[c].galleys[i].patrono.or(g.convoys[c].owner) {
            g.houses[h].tally.ships_lost += 1;
        }
        lose(g, c, 1.0 / live.len() as f64, what);
        if g.convoys[c].galleys.iter().all(|x| x.lost) {
            g.convoys[c].status = Status::Lost;
            g.say("lost", None, Some(c), Some(at), 0.0);
        }
    };
    if g.rng.f64() < storm {
        if g.rng.f64() < pr.storm_sinks {
            sink(g, "wreck");
        } else {
            let days = 3.0 + g.rng.below(6) as f64;
            g.convoys[c].km -= days * speed;
            g.convoys[c].incidents.push(Incident {
                turn,
                kind: "storm".into(),
                at,
                galley: None,
            });
            lose(g, c, 0.05, "spoiled");
        }
    } else {
        let take = match kind {
            Kind::Muda => pr.corsairs_take_galley,
            Kind::Private => pr.corsairs_take_ship,
        };
        if g.rng.f64() < take {
            sink(g, "taken");
        } else {
            g.convoys[c].incidents.push(Incident {
                turn,
                kind: "corsairs".into(),
                at,
                galley: None,
            });
            if kind == Kind::Muda && n > 0 {
                for i in 0..g.convoys[c].galleys.len() {
                    if let Some(h) = g.convoys[c].galleys[i].patrono {
                        g.houses[h].honour += 0.5;
                    }
                }
                g.say("repulsed", None, Some(c), Some(at), 0.0);
            } else {
                g.convoys[c].km -= 2.0 * speed;
            }
        }
    }
}

/// Arriving at a port of call: outbound goods for this market are sold.
fn arrive(g: &mut Game, c: usize) {
    let p = g.convoys[c].path[g.convoys[c].at];
    let r = g.convoys[c].route;
    let pr = g.data.params.clone();
    let market = g.data.routes[r].markets.contains(&p);
    let back = g.convoys[c].back();
    let far = g.convoys[c].at == g.convoys[c].turn_at();
    let mut wait = if market {
        g.data.routes[r].def.stay
    } else {
        pr.stop_days
    };
    if !far && market && back && !g.convoys[c].orders.iter().any(|o| o.back && o.port == p) {
        wait = pr.stop_days;
    }
    if g.plague[p] > g.turn {
        wait += pr.quarantine_days;
    }
    g.convoys[c].wait = wait;
    g.convoys[c].status = Status::Port;
    if g.convoys[c].kind == Kind::Muda && market {
        g.muda[p] = true;
    }
    if !market || (back && !far) || g.port_closed(p) {
        return;
    }
    let items: Vec<usize> = (0..g.convoys[c].hold.len())
        .filter(|&i| !g.convoys[c].hold[i].back && g.convoys[c].hold[i].to == p)
        .collect();
    let mut sold = Vec::new();
    for i in items {
        let x = g.convoys[c].hold[i].clone();
        let Some(h) = x.house else { continue };
        let Some(price) = g.sell_price(p, x.good, x.qty) else {
            continue;
        };
        let cut = if g.houses[h].fattori[p] {
            pr.fattore_commission
        } else {
            pr.commission
        };
        let got = price * x.qty * (1.0 - cut);
        g.houses[h].cash += got;
        g.houses[h].tally.sales += got;
        g.moved(p, x.good, -x.qty);
        g.book(
            h,
            Entry {
                kind: "sell".into(),
                amount: got,
                good: Some(x.good),
                qty: x.qty,
                port: Some(p),
                convoy: Some(c),
                ..Default::default()
            },
        );
        sold.push(i);
    }
    for i in sold.into_iter().rev() {
        g.convoys[c].hold.remove(i);
    }
    // Other merchants' goods are sold at the far end.
    if far {
        g.convoys[c].others = 0.0;
    }
}

/// Leaving a market on the way home: the goods ordered there are bought and loaded.
fn load_back(g: &mut Game, c: usize) {
    let p = g.convoys[c].path[g.convoys[c].at];
    let r = g.convoys[c].route;
    let far = g.convoys[c].at == g.convoys[c].turn_at();
    let pr = g.data.params.clone();
    let kind = g.convoys[c].kind;
    if !g.data.routes[r].markets.contains(&p) || g.port_closed(p) {
        for o in g.convoys[c].orders.iter_mut() {
            if o.back && o.port == p {
                o.done = true;
            }
        }
        return;
    }
    let n = g.convoys[c].sailing() as f64;
    let on_board = g.convoys[c].tons(true) + g.convoys[c].others;
    let space = (n * g.convoys[c].capacity - on_board).max(0.0);
    let orders: Vec<usize> = (0..g.convoys[c].orders.len())
        .filter(|&i| {
            let o = &g.convoys[c].orders[i];
            o.back && !o.done && o.port == p
        })
        .collect();
    let mut req = Vec::new();
    let mut pri = Vec::new();
    for &i in &orders {
        let o = &g.convoys[c].orders[i];
        req.push(tons(g, o.good, o.qty));
        pri.push(priority(g, c, o.house));
    }
    let others = if far { g.convoys[c].trade[1] * n } else { 0.0 };
    req.push(others);
    pri.push(0.0);
    let got = allot(&req, &pri, space);
    let freight = g.convoys[c].freight[1];
    let toll = g.toll(r);
    let mut pool = got[orders.len()] * freight;
    g.convoys[c].others += got[orders.len()];
    let mut value_of = vec![0.0; g.houses.len()];
    for (k, &i) in orders.iter().enumerate() {
        let o = g.convoys[c].orders[i].clone();
        g.convoys[c].orders[i].done = true;
        let kg = g.data.goods[o.good].kg;
        let mut q = (got[k] * 1000.0 / kg).floor();
        if q <= 0.0 {
            continue;
        }
        let h = o.house;
        // From the fondaco first.
        let from_stock = g.houses[h].stock[p][o.good].min(q);
        let mut value = 0.0;
        if from_stock > 0.0 {
            g.houses[h].stock[p][o.good] -= from_stock;
            value += from_stock * g.mid(p, o.good).unwrap_or(0.0);
        }
        let mut buy = q - from_stock;
        if buy > 0.0 {
            let cut = if g.houses[h].fattori[p] {
                pr.fattore_commission
            } else {
                pr.commission
            };
            let Some(mut price) = g.buy_price(p, o.good, buy) else {
                continue;
            };
            let per_t = (freight + toll) * kg / 1000.0;
            let afford = ((g.houses[h].cash.max(0.0)) / (price * (1.0 + cut) + per_t)).floor();
            if afford < buy {
                buy = afford;
                q = from_stock + buy;
                price = g.buy_price(p, o.good, buy).unwrap_or(price);
            }
            if buy > 0.0 {
                let cost = price * buy * (1.0 + cut);
                g.houses[h].cash -= cost;
                g.houses[h].tally.purchases += cost;
                g.moved(p, o.good, buy);
                value += cost;
                g.book(
                    h,
                    Entry {
                        kind: "buy".into(),
                        amount: -cost,
                        good: Some(o.good),
                        qty: buy,
                        port: Some(p),
                        convoy: Some(c),
                        ..Default::default()
                    },
                );
            }
        }
        if q <= 0.0 {
            continue;
        }
        let t = tons(g, o.good, q);
        let pay = t * (freight + toll);
        if pay > 0.0 {
            g.houses[h].cash -= pay;
            g.book(
                h,
                Entry {
                    kind: "freight".into(),
                    amount: -pay,
                    good: Some(o.good),
                    qty: q,
                    convoy: Some(c),
                    ..Default::default()
                },
            );
        }
        if kind == Kind::Muda {
            pool += t * freight;
        }
        value_of[h] += value;
        let home = g.convoys[c].path[0];
        g.convoys[c].hold.push(Cargo {
            house: Some(h),
            good: o.good,
            qty: q,
            value,
            to: home,
            back: true,
        });
    }
    for (h, v) in value_of.into_iter().enumerate() {
        charge_premium(g, c, h, v, true);
    }
    pay_patroni(g, c, pool);
    g.convoys[c].orders.retain(|o| !o.done);
}

fn land(g: &mut Game, c: usize) {
    let home = g.convoys[c].path[0];
    let hold = std::mem::take(&mut g.convoys[c].hold);
    let mut by_good = vec![0.0; g.data.goods.len()];
    for x in hold {
        if let Some(h) = x.house {
            g.houses[h].stock[home][x.good] += x.qty;
            by_good[x.good] += x.qty;
        }
    }
    g.convoys[c].others = 0.0;
    g.convoys[c].status = Status::Home;
    g.convoys[c].home_turn = Some(g.turn);
    for i in 0..g.convoys[c].galleys.len() {
        if g.convoys[c].galleys[i].lost {
            continue;
        }
        if let Some(h) = g.convoys[c].galleys[i].patrono {
            g.houses[h].honour += 1.0;
        }
    }
    if let Some(h) = g.convoys[c].owner {
        g.houses[h].honour += 1.0;
    }
    if g.data.ports[home].id == "venezia" {
        for (good, qty) in by_good.into_iter().enumerate() {
            if qty > 0.0 {
                let price = g.mid(home, good).unwrap_or(0.0);
                let year = g.year;
                match g
                    .landed
                    .iter_mut()
                    .find(|l| l.year == year && l.good == good)
                {
                    Some(l) => l.qty += qty,
                    None => g.landed.push(crate::game::Landing {
                        year,
                        good,
                        qty,
                        price: (price * 100.0).round() / 100.0,
                    }),
                }
            }
        }
    }
    g.say("home", None, Some(c), Some(home), 0.0);
}

/// One day for every ship at sea or in port.
pub fn day(g: &mut Game) {
    let pr = g.data.params.clone();
    for p in 0..g.muda.len() {
        g.muda[p] = false;
    }
    for c in 0..g.convoys.len() {
        if g.convoys[c].kind == Kind::Muda && g.convoys[c].status == Status::Port {
            let p = g.convoys[c].path[g.convoys[c].at];
            if g.data.routes[g.convoys[c].route].markets.contains(&p) {
                g.muda[p] = true;
            }
        }
    }
    for c in 0..g.convoys.len() {
        match g.convoys[c].status {
            Status::Port => {
                g.convoys[c].wait -= 1.0;
                if g.convoys[c].wait <= 0.0 {
                    if g.convoys[c].back() {
                        load_back(g, c);
                    }
                    g.convoys[c].status = Status::Sea;
                    g.convoys[c].km = 0.0;
                }
            }
            Status::Sea => {
                let cv = &g.convoys[c];
                let (a, b) = (cv.path[cv.at], cv.path[cv.at + 1]);
                let Some(leg) = g.data.leg(a, b) else {
                    g.convoys[c].status = Status::Lost;
                    continue;
                };
                let route = cv.route;
                let guard = if cv.kind == Kind::Muda {
                    pr.convoy_guard
                } else {
                    1.0
                };
                let season = if g.season == 3 { pr.winter } else { 1.0 };
                let h = pr.hazard * g.leg_danger(route, leg) * season * guard;
                if g.rng.f64() < h {
                    incident(g, c, leg);
                    if g.convoys[c].status == Status::Lost {
                        continue;
                    }
                }
                let speed = g.data.routes[route].def.speed;
                g.convoys[c].km += speed;
                if g.convoys[c].km >= g.data.legs[leg].km {
                    g.convoys[c].km = 0.0;
                    g.convoys[c].at += 1;
                    let at = g.convoys[c].at;
                    if at + 1 == g.convoys[c].path.len() {
                        land(g, c);
                    } else if g.convoys[c].stops[at] {
                        arrive(g, c);
                    }
                }
            }
            _ => {}
        }
    }
}
