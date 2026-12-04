//! Le Mude's balance simulator: plays games with computer houses only over many seeds and
//! prints what matters for balance, as Markdown tables (docs/MUDE.md quotes them).
//!
//!     cargo run --release -p mude --bin mude-sim -- [--games 20] [--start 1450] [--years 10]
//!         [--venetian 4] [--genoese 2] [--chance] [--ascending] [--dir games/mude] [--margins]

use std::collections::BTreeMap;
use std::path::PathBuf;

use mude::data::Kind;
use mude::game::Status;
use mude::{Data, Game, Settings};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(arg(&args, "--dir").unwrap_or("games/mude".into()));
    let games: u64 = arg(&args, "--games")
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    let start: i32 = arg(&args, "--start")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1450);
    let years: u32 = arg(&args, "--years")
        .and_then(|s| s.parse().ok())
        .unwrap_or(10);
    let nv: usize = arg(&args, "--venetian")
        .and_then(|s| s.parse().ok())
        .unwrap_or(4);
    let ng: usize = arg(&args, "--genoese")
        .and_then(|s| s.parse().ok())
        .unwrap_or(2);
    let chance = args.iter().any(|a| a == "--chance");
    let ascending = args.iter().any(|a| a == "--ascending");
    let data = Data::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut houses: Vec<String> = data
        .houses
        .iter()
        .filter(|h| h.city == "venezia")
        .take(nv)
        .map(|h| h.id.clone())
        .collect();
    houses.extend(
        data.houses
            .iter()
            .filter(|h| h.city == "genova")
            .take(ng)
            .map(|h| h.id.clone()),
    );
    if args.iter().any(|a| a == "--margins") {
        margins(&data, start);
        return;
    }
    println!(
        "{games} games of {years} years from {start}, {nv} Venetian and {ng} Genoese computer houses, {} incanto, history {}.\n",
        if ascending { "ascending" } else { "sealed" },
        if chance { "by chance" } else { "as it was" }
    );
    let mut wins: BTreeMap<String, u32> = BTreeMap::new();
    let mut honour: BTreeMap<String, f64> = BTreeMap::new();
    let mut fortune: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    // lots, sold, paid, freight earned, galley-voyages, galleys lost
    let mut by_route: BTreeMap<String, [f64; 6]> = BTreeMap::new();
    let mut ships = [[0.0f64; 2]; 2];
    let mut premiums = 0.0;
    let mut claims = 0.0;
    let mut freight = 0.0;
    let mut bids = 0.0;
    let mut pepper: Vec<f64> = Vec::new();
    for seed in 1..=games {
        let s = Settings {
            start,
            years,
            chance,
            ascending,
            houses: houses.clone(),
        };
        let mut g = Game::new(data.clone(), s, seed).unwrap();
        let ven = g.data.port("venezia").unwrap();
        let pep = g.data.good("pepper").unwrap();
        let mut series = Vec::new();
        while !g.over {
            g.step();
            series.push(g.mid(ven, pep).unwrap_or(0.0));
        }
        if pepper.is_empty() {
            pepper = vec![0.0; series.len()];
        }
        for (i, x) in series.iter().enumerate() {
            pepper[i] += x / games as f64;
        }
        if args.iter().any(|a| a == "--ledgers") && seed == 1 {
            for h in 0..g.houses.len() {
                println!(
                    "{} {:?}",
                    g.data.houses[g.houses[h].def].id,
                    ledger_by_kind(&g, h)
                );
            }
        }
        let order = g.standing_order();
        let city = |h: usize| g.data.houses[g.houses[h].def].city.clone();
        *wins.entry(city(order[0])).or_default() += 1;
        for h in 0..g.houses.len() {
            fortune.entry(city(h)).or_default().push(g.score(h));
            *honour.entry(city(h)).or_default() += g.houses[h].honour;
            premiums += g.houses[h].tally.premiums;
            claims += g.houses[h].tally.claims;
            freight += g.houses[h].tally.freight_earned;
        }
        for l in &g.lots {
            let r = g.data.routes[g.convoys[l.convoy].route].def.id.clone();
            let e = by_route.entry(r).or_default();
            e[0] += 1.0;
            if l.winner.is_some() {
                e[1] += 1.0;
                e[2] += l.price;
                bids += l.price;
            }
        }
        for c in &g.convoys {
            if matches!(
                c.status,
                Status::Cancelled | Status::Auction | Status::Loading
            ) {
                continue;
            }
            let k = if c.kind == Kind::Muda { 0 } else { 1 };
            let lost = c.galleys.iter().filter(|x| x.lost).count() as f64;
            ships[k][0] += c.galleys.len() as f64;
            ships[k][1] += lost;
            if c.kind == Kind::Muda {
                let e = by_route
                    .entry(g.data.routes[c.route].def.id.clone())
                    .or_default();
                e[3] += c.freight_earned;
                e[4] += c.galleys.len() as f64;
                e[5] += lost;
            }
        }
    }
    let start_d = data.params.start_ducats;
    println!("| City | Houses | Mean final standing (ducats) | Median | Mean honour | Games won |\n|---|---|---|---|---|---|");
    for (c, v) in &fortune {
        let mut s = v.clone();
        s.sort_by(f64::total_cmp);
        let mean = s.iter().sum::<f64>() / s.len() as f64;
        println!(
            "| {c} | {} | {:.0} ({:.1}x the start) | {:.0} | {:.1} | {} of {games} |",
            s.len() / games as usize,
            mean,
            mean / start_d,
            s[s.len() / 2],
            honour.get(c).copied().unwrap_or(0.0) / s.len() as f64,
            wins.get(c).copied().unwrap_or(0)
        );
    }
    println!("\n| Galleys of | Offered | Sold | Mean price paid | Freight a galley earned | Galleys lost |\n|---|---|---|---|---|---|");
    for (r, e) in &by_route {
        if e[0] == 0.0 {
            continue;
        }
        println!(
            "| {r} | {:.0} | {:.0}% | {:.0} | {:.0} | {:.1}% |",
            e[0],
            100.0 * e[1] / e[0],
            if e[1] > 0.0 { e[2] / e[1] } else { 0.0 },
            if e[4] > 0.0 { e[3] / e[4] } else { 0.0 },
            if e[4] > 0.0 { 100.0 * e[5] / e[4] } else { 0.0 }
        );
    }
    println!(
        "\nShips lost a voyage: galleys {:.1}% ({:.0} galley-voyages), private ships {:.1}% ({:.0} voyages).",
        100.0 * ships[0][1] / ships[0][0].max(1.0),
        ships[0][0],
        100.0 * ships[1][1] / ships[1][0].max(1.0),
        ships[1][0]
    );
    println!(
        "Insurance a game: premiums {:.0}, claims paid {:.0} ({:.0}% of premiums). Freight earned by patroni {:.0}; bids paid to the state {:.0}.",
        premiums / games as f64,
        claims / games as f64,
        100.0 * claims / premiums.max(1.0),
        freight / games as f64,
        bids / games as f64
    );
    let yearly: Vec<String> = pepper
        .chunks(4)
        .map(|c| format!("{:.0}", c.iter().sum::<f64>() / c.len() as f64))
        .collect();
    println!(
        "Pepper at Venice, ducats a carica, each year: {}.",
        yearly.join(", ")
    );
}

/// The margin on each good on each voyage at the standing prices: what a trader starts from.
fn margins(d: &Data, start: i32) {
    let s = Settings {
        start,
        years: 1,
        chance: false,
        ascending: false,
        houses: vec![
            d.houses[0].id.clone(),
            d.houses[d.houses.len() - 1].id.clone(),
        ],
    };
    let g = Game::new(d.clone(), s, 1).unwrap();
    println!("| Voyage | Good | Buy | Sell | Margin |\n|---|---|---|---|---|");
    for r in &d.routes {
        let home = r.path[0];
        let muda = r.kind == Kind::Muda;
        let fb = if muda { r.def.freight_back } else { 0.0 };
        let fo = if muda { r.def.freight_out } else { 0.0 };
        let pr = &d.params;
        for (k, good) in d.goods.iter().enumerate() {
            for &m in &r.markets {
                let t = good.kg / 1000.0;
                if let (Some(a), Some(b)) = (g.standing(m, k), g.standing(home, k)) {
                    let up = 1.0 + pr.spread / 2.0;
                    let down = 1.0 - pr.spread / 2.0;
                    let muda_p = if muda { 1.0 + pr.muda_premium } else { 1.0 };
                    let back =
                        (b * down - fb * t) / (a * up * muda_p * (1.0 + pr.commission)) - 1.0;
                    if back > 0.05 {
                        println!(
                            "| {} | {} | {} {a:.1} | home {b:.1} | {:.0}% |",
                            r.def.id,
                            good.id,
                            d.ports[m].id,
                            back * 100.0
                        );
                    }
                    let out = (a * down * (1.0 - pr.commission) - fo * t) / (b * up) - 1.0;
                    if out > 0.05 {
                        println!(
                            "| {} | {} | home {b:.1} | {} {a:.1} | {:.0}% |",
                            r.def.id,
                            good.id,
                            d.ports[m].id,
                            out * 100.0
                        );
                    }
                }
            }
        }
    }
}

fn ledger_by_kind(g: &Game, h: usize) -> BTreeMap<String, f64> {
    let mut m = BTreeMap::new();
    for e in &g.houses[h].ledger {
        *m.entry(e.kind.clone()).or_insert(0.0) += e.amount;
    }
    m
}
