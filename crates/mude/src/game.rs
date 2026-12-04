//! A game of Le Mude: the houses, the markets, the incanto, the convoys at sea and the history,
//! a season a turn. Every change is a command ([`Game::command`]) or the end of a season
//! ([`Game::step`]); the same commands on the same files and seed give the same game, bit for
//! bit, in every browser (what lockstep online play needs), and [`Game::fingerprint`] shows it.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use lilienstern::rng::Rng;

use crate::data::{Data, Kind};
use crate::effects::{Effect, Goods, Op, Sea, Target, Who};

/// Days in a season (the game counts 91, a quarter of a year).
pub const DAYS: u32 = 91;
/// The day of its sailing season a convoy leaves home (about two thirds through).
pub const DEPART: u32 = 60;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    /// The year the game begins, in spring.
    pub start: i32,
    /// How many years it lasts.
    pub years: u32,
    /// History as it happened, or by chance (the same events shuffled, told as fiction).
    #[serde(default)]
    pub chance: bool,
    /// The incanto: sealed bids (the highest pays its bid) or ascending (bids are public, and the
    /// winner pays the runner-up's bid and a step).
    #[serde(default)]
    pub ascending: bool,
    /// The houses, by id, in seat order.
    pub houses: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Entry {
    pub turn: u32,
    pub kind: String,
    pub amount: f64,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub good: Option<usize>,
    #[serde(skip_serializing_if = "is_zero", default)]
    pub qty: f64,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub port: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub convoy: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub event: Option<usize>,
}

fn is_zero(x: &f64) -> bool {
    *x == 0.0
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Tally {
    pub galleys_won: u32,
    pub voyages: u32,
    pub ships_lost: u32,
    pub goods_lost: f64,
    pub claims: f64,
    pub premiums: f64,
    pub freight_earned: f64,
    pub sales: f64,
    pub purchases: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct House {
    pub def: usize,
    /// Its home port (Venice or Genoa).
    pub home: usize,
    pub venetian: bool,
    pub cash: f64,
    pub honour: f64,
    /// Forced loans to the Monte, at their face value.
    pub monte: f64,
    /// Goods in its warehouse at home and in its fondachi abroad: [port][good].
    pub stock: Vec<Vec<f64>>,
    pub fattori: Vec<bool>,
    pub ledger: Vec<Entry>,
    /// Its fortune at the start of every season.
    pub worth: Vec<f64>,
    pub tally: Tally,
    /// The computer's taste for risk, 0 to 1.
    pub boldness: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// The galleys are being auctioned (orders may be placed already).
    Auction,
    /// Loading at home: it leaves this season.
    Loading,
    Sea,
    Port,
    Home,
    Lost,
    /// No galley found a patrono, or its ports were closed.
    Cancelled,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Galley {
    pub patrono: Option<usize>,
    pub paid: f64,
    pub lost: bool,
}

/// Goods on board. `house` None: other merchants' (the freight the patroni live on).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cargo {
    pub house: Option<usize>,
    pub good: usize,
    pub qty: f64,
    /// What it cost (for insurance and the ledger).
    pub value: f64,
    /// Where it is sold (a market on the way out), or home.
    pub to: usize,
    pub back: bool,
}

/// A house's order on a convoy: goods to ship out (from its warehouse at home) and sell at
/// `port`, or to buy at `port` and bring home.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Order {
    pub house: usize,
    pub good: usize,
    pub qty: f64,
    pub port: usize,
    pub back: bool,
    pub done: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Incident {
    pub turn: u32,
    pub kind: String,
    pub at: usize,
    #[serde(default)]
    pub galley: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Convoy {
    pub id: usize,
    pub route: usize,
    pub year: i32,
    pub kind: Kind,
    /// The house that chartered a private ship.
    pub owner: Option<usize>,
    pub galleys: Vec<Galley>,
    /// Tons a galley (or the ship) carries.
    pub capacity: f64,
    pub status: Status,
    /// The ports of the voyage, out and back.
    pub path: Vec<usize>,
    pub stops: Vec<bool>,
    /// Index in `path` of the port last reached, km sailed beyond it, days left in port.
    pub at: usize,
    pub km: f64,
    pub wait: f64,
    /// The turn it leaves home (at day DEPART).
    pub sail_turn: u32,
    pub freight: [f64; 2],
    /// Other merchants' goods, tons a galley, out and back.
    pub trade: [f64; 2],
    pub orders: Vec<Order>,
    pub hold: Vec<Cargo>,
    /// Tons of other merchants' goods on board now.
    pub others: f64,
    /// Each house's insurance cover, 0 to 1.
    pub cover: Vec<f64>,
    pub freight_earned: f64,
    pub incidents: Vec<Incident>,
    pub home_turn: Option<u32>,
}

impl Convoy {
    pub fn sailing(&self) -> usize {
        self.galleys
            .iter()
            .filter(|g| !g.lost && (self.kind == Kind::Private || g.patrono.is_some()))
            .count()
    }

    /// The index in `path` of the far end, where the convoy turns back.
    pub fn turn_at(&self) -> usize {
        self.path.len() / 2
    }

    pub fn back(&self) -> bool {
        self.at >= self.turn_at()
    }

    pub fn tons(&self, back: bool) -> f64 {
        self.hold
            .iter()
            .filter(|c| c.back == back)
            .map(|c| c.qty)
            .sum::<f64>()
    }

    pub fn active(&self) -> bool {
        matches!(
            self.status,
            Status::Auction | Status::Loading | Status::Sea | Status::Port
        )
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bid {
    pub house: usize,
    pub amount: f64,
    pub seq: u64,
}

/// A galley at the incanto.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Lot {
    pub convoy: usize,
    pub galley: usize,
    pub reserve: f64,
    pub turn: u32,
    pub bids: Vec<Bid>,
    pub winner: Option<usize>,
    pub price: f64,
    pub open: bool,
}

/// A change that lasts some seasons.
#[derive(Clone, Debug, Serialize)]
pub struct Temp {
    pub effect: Effect,
    pub until: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Decision {
    pub event: usize,
    pub house: usize,
    pub choice: Option<usize>,
    pub turn: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Fired {
    pub event: usize,
    pub turn: u32,
    /// Before the game began (its lasting effects only, no card).
    pub past: bool,
}

/// News for the players (the page words it).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct News {
    pub turn: u32,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub house: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub convoy: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub port: Option<usize>,
    #[serde(skip_serializing_if = "is_zero", default)]
    pub amount: f64,
}

/// Spices and other goods landed at Venice: for other games that buy them (an apothecary's
/// market in Bologna), by year and good.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Landing {
    pub year: i32,
    pub good: usize,
    pub qty: f64,
    pub price: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Game {
    #[serde(skip)]
    pub data: Data,
    #[serde(skip)]
    pub rng: Rng,
    pub seed: u64,
    pub settings: Settings,
    pub turn: u32,
    pub year: i32,
    pub season: u8,
    pub end_turn: u32,
    pub over: bool,
    /// The houses people play (the computer plays the rest).
    pub players: Vec<usize>,
    pub houses: Vec<House>,
    /// Each port's holder (index into the powers), closed or not, plague until.
    pub owner: Vec<usize>,
    pub closed: Vec<bool>,
    pub plague: Vec<u32>,
    /// Galleys of a muda in port now (prices up).
    pub muda: Vec<bool>,
    /// Price level of each [port][good] against its standing price.
    pub factor: Vec<Vec<f64>>,
    /// Lasting changes to standing prices.
    pub base: Vec<Vec<f64>>,
    pub danger: Vec<f64>,
    pub route_on: Vec<bool>,
    pub route_closed: Vec<bool>,
    pub galleys_adj: Vec<i32>,
    pub reserve_adj: Vec<f64>,
    pub trade_mul: Vec<f64>,
    pub temps: Vec<Temp>,
    pub lots: Vec<Lot>,
    pub convoys: Vec<Convoy>,
    /// The timeline: each event's turn (None: before the game or never).
    pub schedule: Vec<Option<u32>>,
    pub fired: Vec<Fired>,
    pub decisions: Vec<Decision>,
    pub news: Vec<News>,
    pub landed: Vec<Landing>,
    /// Commands taken so far (orders tie-breaks at the incanto).
    pub seq: u64,
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// A command refused: nothing changed.
pub type Refusal = String;

impl Game {
    pub fn new(data: Data, settings: Settings, seed: u64) -> Result<Game, String> {
        let np = data.ports.len();
        let ng = data.goods.len();
        let mut rng = Rng::new(seed);
        let mut houses = Vec::new();
        for (i, id) in settings.houses.iter().enumerate() {
            let def = data
                .houses
                .iter()
                .position(|h| &h.id == id)
                .ok_or(format!("no house {id:?}"))?;
            if houses.iter().any(|h: &House| h.def == def) {
                return Err(format!("house {id:?} twice"));
            }
            let home = data.port(&data.houses[def].city).ok_or("home?")?;
            houses.push(House {
                def,
                home,
                venetian: data.houses[def].city == "venezia",
                cash: data.params.start_ducats,
                honour: 0.0,
                monte: 0.0,
                stock: vec![vec![0.0; ng]; np],
                fattori: vec![false; np],
                ledger: Vec::new(),
                worth: Vec::new(),
                tally: Tally::default(),
                boldness: 0.3 + 0.5 * ((i * 7 + 3) % 10) as f64 / 10.0,
            });
        }
        if houses.len() < 2 {
            return Err("two houses at least".into());
        }
        let factor = (0..np)
            .map(|_| (0..ng).map(|_| 0.9 + 0.2 * rng.f64()).collect())
            .collect();
        let nr = data.routes.len();
        let route_on = data
            .routes
            .iter()
            .map(|r| r.def.from <= settings.start && settings.start <= r.def.to)
            .collect();
        let years = settings.years.clamp(1, 120);
        let mut g = Game {
            seed,
            turn: 0,
            year: settings.start,
            season: 0,
            end_turn: years * 4,
            over: false,
            players: Vec::new(),
            owner: data.owner.clone(),
            closed: vec![false; np],
            plague: vec![0; np],
            muda: vec![false; np],
            factor,
            base: vec![vec![1.0; ng]; np],
            danger: vec![1.0; data.regions.len()],
            route_on,
            route_closed: vec![false; nr],
            galleys_adj: vec![0; nr],
            reserve_adj: vec![0.0; nr],
            trade_mul: vec![1.0; nr],
            temps: Vec::new(),
            lots: Vec::new(),
            convoys: Vec::new(),
            schedule: Vec::new(),
            fired: Vec::new(),
            decisions: Vec::new(),
            news: Vec::new(),
            landed: Vec::new(),
            seq: 0,
            houses,
            settings,
            rng,
            data,
        };
        g.schedule_events();
        g.past();
        g.fire_events();
        g.senate();
        for h in 0..g.houses.len() {
            let w = g.worth(h);
            g.houses[h].worth.push(w);
        }
        Ok(g)
    }

    // ------------------------------------------------------------------ the calendar

    /// The turn a year and season falls on (negative: before the game).
    pub fn turn_of(&self, year: i32, season: u8) -> i64 {
        (year as i64 - self.settings.start as i64) * 4 + season as i64
    }

    fn schedule_events(&mut self) {
        let n = self.data.events.len();
        let mut at: Vec<i64> = self
            .data
            .events
            .iter()
            .map(|e| self.turn_of(e.year, e.season))
            .collect();
        if self.settings.chance {
            // A history of chance: the events still to come move within their age (a quarter
            // of a century), and a chain keeps its order.
            for (i, slot) in at.iter_mut().enumerate() {
                if *slot < 0 {
                    continue;
                }
                let age = (self.data.events[i].year - 1400).div_euclid(25) * 25 + 1400;
                let year = age + self.rng.below(25) as i32;
                let season = self.rng.below(4) as u8;
                *slot = self.turn_of(year, season).max(0);
            }
            for _ in 0..n {
                for i in 0..n {
                    for a in self.data.events[i].def.after.clone() {
                        if let Some(j) = self.data.events.iter().position(|e| e.def.id == a) {
                            if at[j] >= at[i] {
                                at[i] = at[j] + 1;
                            }
                        }
                    }
                }
            }
        }
        self.schedule = at
            .into_iter()
            .map(|t| (t >= 0).then_some(t as u32))
            .collect();
    }

    /// The world as the years before the start left it: the lasting effects of past events.
    fn past(&mut self) {
        for i in 0..self.data.events.len() {
            if self.schedule[i].is_some() {
                continue;
            }
            let effects = self.data.events[i].effects.clone();
            for e in effects {
                let lasting = match &e {
                    Effect::Owner { .. } | Effect::Route { .. } | Effect::Reserve { .. } => true,
                    Effect::Close { seasons, .. }
                    | Effect::Galleys { seasons, .. }
                    | Effect::Trade { seasons, .. }
                    | Effect::Risk { seasons, .. }
                    | Effect::Price { seasons, .. } => seasons.is_none(),
                    Effect::Open { .. } => true,
                    _ => false,
                };
                if lasting {
                    self.apply(&e, None, None);
                }
            }
            self.fired.push(Fired {
                event: i,
                turn: 0,
                past: true,
            });
        }
    }

    fn fire_events(&mut self) {
        for i in 0..self.data.events.len() {
            if self.schedule[i] != Some(self.turn) {
                continue;
            }
            let ev = self.data.events[i].clone();
            for e in &ev.effects {
                self.apply(e, None, Some(i));
            }
            self.fired.push(Fired {
                event: i,
                turn: self.turn,
                past: false,
            });
            if !ev.options.is_empty() {
                for h in 0..self.houses.len() {
                    if self.concerned(&ev.def.who, h) {
                        self.decisions.push(Decision {
                            event: i,
                            house: h,
                            choice: None,
                            turn: self.turn,
                        });
                    }
                }
            }
        }
    }

    fn concerned(&self, who: &str, h: usize) -> bool {
        let house = &self.houses[h];
        let mut w = who.split_whitespace();
        match w.next() {
            None | Some("all") => true,
            Some("venetian") => house.venetian,
            Some("genoese") => !house.venetian,
            Some("present") => match w.next().and_then(|p| self.data.port(p)) {
                Some(p) => house.fattori[p] || house.stock[p].iter().any(|&q| q > 0.0),
                None => false,
            },
            _ => true,
        }
    }

    // ------------------------------------------------------------------ effects

    fn houses_of(&self, who: &Who, me: Option<usize>) -> Vec<usize> {
        (0..self.houses.len())
            .filter(|&h| match who {
                Who::All => true,
                Who::Venetian => self.houses[h].venetian,
                Who::Genoese => !self.houses[h].venetian,
                Who::Me => Some(h) == me,
            })
            .collect()
    }

    pub fn apply(&mut self, e: &Effect, me: Option<usize>, event: Option<usize>) {
        let temp = |s: &Option<u32>| s.map(|n| n.max(1));
        match e {
            Effect::Risk { sea, x, seasons } => match temp(seasons) {
                Some(n) => self.temps.push(Temp {
                    effect: e.clone(),
                    until: self.turn + n,
                }),
                None => match sea {
                    Sea::All => self.danger.iter_mut().for_each(|d| *d *= x),
                    Sea::Region(r) => self.danger[*r] *= x,
                    Sea::Route(r) => {
                        for &l in &self.data.routes[*r].legs.clone() {
                            let reg = self.data.legs[l].region;
                            self.danger[reg] *= x;
                        }
                    }
                },
            },
            Effect::Price {
                port,
                goods,
                x,
                seasons,
            } => match temp(seasons) {
                Some(n) => self.temps.push(Temp {
                    effect: e.clone(),
                    until: self.turn + n,
                }),
                None => {
                    for p in 0..self.data.ports.len() {
                        if port.is_some_and(|q| q != p) {
                            continue;
                        }
                        for g in 0..self.data.goods.len() {
                            if self.goods_match(goods, g) {
                                self.base[p][g] *= x;
                            }
                        }
                    }
                }
            },
            Effect::Close { target, seasons } => match temp(seasons) {
                Some(n) => self.temps.push(Temp {
                    effect: e.clone(),
                    until: self.turn + n,
                }),
                None => match target {
                    Target::Port(p) => self.closed[*p] = true,
                    Target::Route(r) => self.route_closed[*r] = true,
                },
            },
            Effect::Open { target } => {
                match target {
                    Target::Port(p) => self.closed[*p] = false,
                    Target::Route(r) => self.route_closed[*r] = false,
                }
                self.temps.retain(|t| match &t.effect {
                    Effect::Close { target: x, .. } => x != target,
                    _ => true,
                });
            }
            Effect::Galleys { route, n, seasons } => match temp(seasons) {
                Some(k) => self.temps.push(Temp {
                    effect: e.clone(),
                    until: self.turn + k,
                }),
                None => self.galleys_adj[*route] += n,
            },
            Effect::Trade { route, x, seasons } => match temp(seasons) {
                Some(k) => self.temps.push(Temp {
                    effect: e.clone(),
                    until: self.turn + k,
                }),
                None => self.trade_mul[*route] *= x,
            },
            Effect::Reserve { route, x } => self.reserve_adj[*route] += x,
            Effect::Toll { seasons, .. } => self.temps.push(Temp {
                effect: e.clone(),
                until: self.turn + temp(seasons).unwrap_or(10_000),
            }),
            Effect::Route { route, on } => self.route_on[*route] = *on,
            Effect::Owner { port, power } => self.owner[*port] = *power,
            Effect::Seize { port, share } => {
                for h in 0..self.houses.len() {
                    let mut lost = 0.0;
                    for g in 0..self.data.goods.len() {
                        let q = self.houses[h].stock[*port][g] * share;
                        if q > 0.0 {
                            lost += q * self.mid(*port, g).unwrap_or(0.0);
                            self.houses[h].stock[*port][g] -= q;
                        }
                    }
                    let had = self.houses[h].fattori[*port];
                    self.houses[h].fattori[*port] = false;
                    if lost > 0.0 || had {
                        self.news.push(News {
                            turn: self.turn,
                            kind: "seized".into(),
                            house: Some(h),
                            convoy: None,
                            port: Some(*port),
                            amount: round2(lost),
                        });
                        self.houses[h].tally.goods_lost += lost;
                    }
                }
            }
            Effect::Plague { port, seasons } => {
                self.plague[*port] = self.plague[*port].max(self.turn + seasons);
            }
            Effect::Cash { who, op, x } => {
                for h in self.houses_of(who, me) {
                    let before = self.houses[h].cash;
                    match op {
                        Op::Add => self.houses[h].cash += x,
                        Op::Mul => {
                            if before > 0.0 {
                                self.houses[h].cash *= x
                            }
                        }
                    }
                    let d = self.houses[h].cash - before;
                    if d != 0.0 {
                        self.book(
                            h,
                            Entry {
                                kind: "event".into(),
                                amount: d,
                                event,
                                ..Default::default()
                            },
                        );
                    }
                }
            }
            Effect::Honour { who, x } => {
                for h in self.houses_of(who, me) {
                    self.houses[h].honour += x;
                }
            }
            Effect::Loan { who, share } => {
                for h in self.houses_of(who, me) {
                    let pay = (self.houses[h].cash * share).max(0.0).round();
                    if pay > 0.0 {
                        self.houses[h].cash -= pay;
                        self.houses[h].monte += pay;
                        self.houses[h].honour += 1.0;
                        self.book(
                            h,
                            Entry {
                                kind: "monte".into(),
                                amount: -pay,
                                event,
                                ..Default::default()
                            },
                        );
                    }
                }
            }
        }
    }

    fn goods_match(&self, goods: &Goods, g: usize) -> bool {
        match goods {
            Goods::All => true,
            Goods::Good(x) => *x == g,
            Goods::Group(s) => &self.data.goods[g].group == s,
        }
    }

    fn active_temps(&self) -> impl Iterator<Item = &Effect> {
        self.temps
            .iter()
            .filter(move |t| t.until > self.turn)
            .map(|t| &t.effect)
    }

    pub fn port_closed(&self, p: usize) -> bool {
        self.closed[p]
            || self
                .active_temps()
                .any(|e| matches!(e, Effect::Close { target: Target::Port(x), .. } if *x == p))
    }

    pub fn route_open(&self, r: usize) -> bool {
        self.route_on[r]
            && !self.route_closed[r]
            && !self
                .active_temps()
                .any(|e| matches!(e, Effect::Close { target: Target::Route(x), .. } if *x == r))
            && self.data.routes[r]
                .markets
                .iter()
                .any(|&m| !self.port_closed(m))
    }

    /// How dangerous a leg of a route is now (1 = an ordinary sea in summer).
    pub fn leg_danger(&self, route: usize, leg: usize) -> f64 {
        let reg = self.data.legs[leg].region;
        let mut d =
            self.data.regions[reg].danger * self.danger[reg] * self.data.routes[route].def.risk;
        for e in self.active_temps() {
            if let Effect::Risk { sea, x, .. } = e {
                let hit = match sea {
                    Sea::All => true,
                    Sea::Region(r) => *r == reg,
                    Sea::Route(r) => *r == route,
                };
                if hit {
                    d *= x;
                }
            }
        }
        d
    }

    pub fn toll(&self, route: usize) -> f64 {
        self.active_temps()
            .map(|e| match e {
                Effect::Toll { route: r, x, .. } if *r == route => *x,
                _ => 0.0,
            })
            .sum()
    }

    fn galleys_now(&self, route: usize) -> i32 {
        self.galleys_adj[route]
            + self
                .active_temps()
                .map(|e| match e {
                    Effect::Galleys { route: r, n, .. } if *r == route => *n,
                    _ => 0,
                })
                .sum::<i32>()
    }

    fn trade_now(&self, route: usize) -> f64 {
        let mut m = self.trade_mul[route];
        for e in self.active_temps() {
            if let Effect::Trade { route: r, x, .. } = e {
                if *r == route {
                    m *= x;
                }
            }
        }
        m
    }

    // ------------------------------------------------------------------ markets

    /// The standing price of a good at a port (no price: not traded there, or closed).
    pub fn standing(&self, p: usize, g: usize) -> Option<f64> {
        let base = self.data.prices[p][g]?;
        let mut x = base * self.base[p][g];
        for e in self.active_temps() {
            if let Effect::Price {
                port, goods, x: m, ..
            } = e
            {
                if port.map_or(true, |q| q == p) && self.goods_match(goods, g) {
                    x *= m;
                }
            }
        }
        Some(x)
    }

    /// The middle price now.
    pub fn mid(&self, p: usize, g: usize) -> Option<f64> {
        if self.port_closed(p) {
            return None;
        }
        Some(self.standing(p, g)? * self.factor[p][g])
    }

    fn depth(&self, p: usize, g: usize) -> f64 {
        let big = self.data.homes.contains(&p) || p == self.data.port("alessandria").unwrap_or(0);
        self.data.goods[g].depth * if big { 1.5 } else { 1.0 }
    }

    /// What `qty` units cost to buy at a port, each (the price moves as one buys).
    pub fn buy_price(&self, p: usize, g: usize, qty: f64) -> Option<f64> {
        let m = self.mid(p, g)?;
        let pr = &self.data.params;
        let muda = if self.muda[p] {
            1.0 + pr.muda_premium
        } else {
            1.0
        };
        Some(
            m * (1.0 + pr.spread / 2.0) * muda * (1.0 + pr.impact * qty / (2.0 * self.depth(p, g))),
        )
    }

    pub fn sell_price(&self, p: usize, g: usize, qty: f64) -> Option<f64> {
        let m = self.mid(p, g)?;
        let pr = &self.data.params;
        let fall = (1.0 - pr.impact * qty / (2.0 * self.depth(p, g))).max(0.4);
        Some(m * (1.0 - pr.spread / 2.0) * fall)
    }

    pub fn moved(&mut self, p: usize, g: usize, qty: f64) {
        let d = self.data.params.impact * qty / self.depth(p, g);
        let f = &mut self.factor[p][g];
        *f = (*f * (1.0 + d)).clamp(0.35, 3.0);
    }

    fn markets_season(&mut self) {
        let pr = self.data.params.clone();
        for p in 0..self.data.ports.len() {
            for g in 0..self.data.goods.len() {
                if self.data.prices[p][g].is_none() {
                    continue;
                }
                let noise = (self.rng.f64() + self.rng.f64() + self.rng.f64() - 1.5) * 2.0;
                let f = self.factor[p][g];
                self.factor[p][g] =
                    (f + pr.reversion * (1.0 - f) + pr.volatility * noise).clamp(0.35, 3.0);
            }
        }
    }

    // ------------------------------------------------------------------ the books

    pub fn book(&mut self, h: usize, mut e: Entry) {
        e.turn = self.turn;
        e.amount = round2(e.amount);
        self.houses[h].ledger.push(e);
    }

    pub fn say(
        &mut self,
        kind: &str,
        house: Option<usize>,
        convoy: Option<usize>,
        port: Option<usize>,
        amount: f64,
    ) {
        self.news.push(News {
            turn: self.turn,
            kind: kind.into(),
            house,
            convoy,
            port,
            amount: round2(amount),
        });
    }

    /// A house's fortune: ducats, goods at their price, goods at sea at their cost, the Monte.
    pub fn worth(&self, h: usize) -> f64 {
        let house = &self.houses[h];
        let mut w = house.cash + house.monte * self.data.params.monte_value;
        for p in 0..self.data.ports.len() {
            for g in 0..self.data.goods.len() {
                let q = house.stock[p][g];
                if q > 0.0 {
                    let price = self
                        .standing(p, g)
                        .map(|s| s * self.factor[p][g])
                        .or_else(|| self.standing(house.home, g))
                        .unwrap_or(0.0);
                    w += q * price * self.data.params.end_goods;
                }
            }
        }
        for c in &self.convoys {
            for x in &c.hold {
                if x.house == Some(h) {
                    w += x.value;
                }
            }
        }
        w
    }

    pub fn score(&self, h: usize) -> f64 {
        self.worth(h) + self.houses[h].honour * self.data.params.honour_value
    }

    // ------------------------------------------------------------------ commands

    /// Takes a command, as the room server keeps it: `{op, faction, ...}`. A refused command
    /// changes nothing.
    pub fn command(&mut self, cmd: &Value) -> Result<Value, Refusal> {
        if self.over {
            return Err("The game is over.".into());
        }
        let op = cmd["op"].as_str().ok_or("no op")?;
        let h = cmd["faction"].as_u64().ok_or("which house?")? as usize;
        if h >= self.houses.len() {
            return Err("no such house".into());
        }
        let num = |k: &str| cmd[k].as_f64().filter(|x| x.is_finite());
        let text = |k: &str| match &cmd[k] {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        };
        let r = match op {
            "claim" => {
                if !self.players.contains(&h) {
                    self.players.push(h);
                    self.players.sort();
                }
                Ok(json!({}))
            }
            "release" => {
                self.players.retain(|&p| p != h);
                Ok(json!({}))
            }
            "bid" => self.bid(
                h,
                num("lot").ok_or("which galley?")? as usize,
                num("amount").ok_or("how much?")?,
            ),
            "load" => {
                let c = num("convoy").ok_or("which convoy?")? as usize;
                let g = self
                    .data
                    .good(&text("good").ok_or("which good?")?)
                    .ok_or("no such good")?;
                let port = match text("port").filter(|p| !p.is_empty()) {
                    Some(p) => Some(self.data.port(&p).ok_or("no such port")?),
                    None => None,
                };
                let back = match text("way").as_deref() {
                    Some("back") => true,
                    Some("out") => false,
                    _ => {
                        let cv = self.convoys.get(c).ok_or("no such convoy")?;
                        !(matches!(cv.status, Status::Auction | Status::Loading)
                            && self.houses[h].stock[cv.path[0]][g] > 0.0)
                    }
                };
                self.load(h, c, g, num("qty").ok_or("how much?")?, port, back)
            }
            "trade" => {
                let p = self
                    .data
                    .port(&text("port").ok_or("where?")?)
                    .ok_or("no such port")?;
                let g = self
                    .data
                    .good(&text("good").ok_or("which good?")?)
                    .ok_or("no such good")?;
                self.trade(h, p, g, num("qty").ok_or("how much?")?)
            }
            "insure" => self.insure(
                h,
                num("convoy").ok_or("which convoy?")? as usize,
                num("cover").ok_or("how much?")?,
            ),
            "fattore" => {
                let p = self
                    .data
                    .port(&text("port").ok_or("where?")?)
                    .ok_or("no such port")?;
                self.fattore(h, p, num("on").unwrap_or(1.0) != 0.0)
            }
            "charter" => {
                let r = self
                    .data
                    .route(&text("route").ok_or("which voyage?")?)
                    .ok_or("no such voyage")?;
                self.charter(h, r)
            }
            "answer" => {
                let e = num("event").ok_or("which event?")? as usize;
                let o = text("option").ok_or("which answer?")?;
                self.answer(h, e, &o)
            }
            _ => Err(format!("{op}: not a move of this game")),
        };
        if r.is_ok() {
            self.seq += 1;
        }
        r
    }

    fn bid(&mut self, h: usize, lot: usize, amount: f64) -> Result<Value, Refusal> {
        let ascending = self.settings.ascending;
        let step = self.data.params.bid_step;
        let house = &self.houses[h];
        if !house.venetian {
            return Err("Only Venetian noblemen may bid for the Republic's galleys.".into());
        }
        let l = self.lots.get(lot).ok_or("no such galley")?;
        if !l.open || l.turn != self.turn {
            return Err("That galley is not at the incanto.".into());
        }
        let amount = amount.round();
        let mine = l.bids.iter().position(|b| b.house == h);
        if amount < l.reserve {
            if ascending {
                return Err("Below the Senate's reserve.".into());
            }
            // A sealed bid below the reserve withdraws one's bid.
            let seq = self.seq;
            let l = &mut self.lots[lot];
            l.bids.retain(|b| b.house != h);
            let _ = seq;
            return Ok(json!({ "withdrawn": true }));
        }
        if amount > house.cash.max(0.0) {
            return Err("The house has not the ducats for that bid.".into());
        }
        if ascending {
            let best = l
                .bids
                .iter()
                .filter(|b| b.house != h)
                .map(|b| b.amount)
                .fold(f64::NEG_INFINITY, f64::max);
            if best.is_finite() && amount < best + step {
                return Err(format!(
                    "The bid stands at {best}: offer {} at least.",
                    best + step
                ));
            }
            if let Some(i) = mine {
                if amount <= l.bids[i].amount {
                    return Err("Bid more than before.".into());
                }
            }
        }
        let seq = self.seq;
        let l = &mut self.lots[lot];
        match mine {
            Some(i) => {
                l.bids[i].amount = amount;
                if ascending {
                    l.bids[i].seq = seq;
                }
            }
            None => l.bids.push(Bid {
                house: h,
                amount,
                seq,
            }),
        }
        Ok(json!({ "lot": lot, "amount": amount }))
    }

    /// Can house `h` ship on convoy `c`?
    fn may_ship(&self, h: usize, c: &Convoy) -> Result<(), Refusal> {
        let route = &self.data.routes[c.route];
        let house = &self.houses[h];
        match c.kind {
            Kind::Muda => {
                if !house.venetian {
                    return Err("The Republic's galleys carry Venetians' goods only.".into());
                }
            }
            Kind::Private => {
                if c.owner != Some(h) {
                    return Err("That ship is another house's charter.".into());
                }
            }
        }
        let _ = route;
        Ok(())
    }

    /// The index in a convoy's path of its visit to `p` on the way home (where goods bought
    /// there are loaded).
    pub fn back_visit(c: &Convoy, p: usize) -> Option<usize> {
        (c.turn_at()..c.path.len()).find(|&j| c.path[j] == p)
    }

    /// Goods on a convoy: `back` false ships them from the warehouse at home, to be sold at a
    /// market of the voyage (`port`, or the best price); `back` true buys them at a market of the
    /// voyage (`port`, or the cheapest), by the house's fattore there or a commission agent, to
    /// bring home. A negative `qty` takes some off the order.
    pub fn load(
        &mut self,
        h: usize,
        c: usize,
        g: usize,
        qty: f64,
        port: Option<usize>,
        back: bool,
    ) -> Result<Value, Refusal> {
        let convoy = self.convoys.get(c).ok_or("no such convoy")?;
        self.may_ship(h, convoy)?;
        let qty = qty.round();
        if qty == 0.0 {
            return Err("How much?".into());
        }
        let markets = self.data.routes[convoy.route].markets.clone();
        let home = convoy.path[0];
        if self.data.goods[g].fine && convoy.kind == Kind::Private && self.houses[h].venetian {
            return Err(
                "Venetian law reserves spices, silk and fine goods to the state galleys.".into(),
            );
        }
        if let Some(p) = port {
            if !markets.contains(&p) {
                return Err("The convoy does not trade there.".into());
            }
            if self.data.prices[p][g].is_none() {
                return Err("That good is not traded there.".into());
            }
        }
        let price_at = |m: usize| self.standing(m, g);
        if !back {
            if !matches!(convoy.status, Status::Auction | Status::Loading) {
                return Err("The convoy has sailed.".into());
            }
            let to = match port {
                Some(p) => p,
                None => markets
                    .iter()
                    .copied()
                    .filter(|&m| price_at(m).is_some())
                    .max_by(|&a, &b| {
                        price_at(a)
                            .unwrap_or(0.0)
                            .total_cmp(&price_at(b).unwrap_or(0.0))
                    })
                    .ok_or("Nobody buys that where the convoy goes.")?,
            };
            let have: f64 = convoy
                .orders
                .iter()
                .filter(|o| o.house == h && o.good == g && !o.back && !o.done)
                .map(|o| o.qty)
                .sum();
            if qty > 0.0 && have + qty > self.houses[h].stock[home][g] + 1e-9 {
                return Err(
                    "Only goods in the warehouse at home are loaded: buy them first.".into(),
                );
            }
            let orders = &mut self.convoys[c].orders;
            match orders
                .iter_mut()
                .find(|o| o.house == h && o.good == g && !o.back && !o.done && o.port == to)
            {
                Some(o) => o.qty = (o.qty + qty).max(0.0),
                None if qty > 0.0 => orders.push(Order {
                    house: h,
                    good: g,
                    qty,
                    port: to,
                    back: false,
                    done: false,
                }),
                None => return Err("Nothing loaded to take off.".into()),
            }
            orders.retain(|o| o.qty > 0.0 || o.done);
            Ok(json!({ "port": to }))
        } else {
            if !convoy.active() {
                return Err("That voyage is over.".into());
            }
            let from = match port {
                Some(p) => p,
                None => markets
                    .iter()
                    .copied()
                    .filter(|&m| price_at(m).is_some())
                    .min_by(|&a, &b| {
                        price_at(a)
                            .unwrap_or(f64::MAX)
                            .total_cmp(&price_at(b).unwrap_or(f64::MAX))
                    })
                    .ok_or("That is not sold where the convoy goes.")?,
            };
            let j = Self::back_visit(convoy, from).ok_or("The convoy does not call there.")?;
            let gone = convoy.at > j || (convoy.at == j && convoy.status != Status::Port);
            if gone {
                return Err("The convoy has left that port.".into());
            }
            let orders = &mut self.convoys[c].orders;
            match orders
                .iter_mut()
                .find(|o| o.house == h && o.good == g && o.back && !o.done && o.port == from)
            {
                Some(o) => o.qty = (o.qty + qty).max(0.0),
                None if qty > 0.0 => orders.push(Order {
                    house: h,
                    good: g,
                    qty,
                    port: from,
                    back: true,
                    done: false,
                }),
                None => return Err("Nothing ordered to take off.".into()),
            }
            orders.retain(|o| o.qty > 0.0 || o.done);
            Ok(json!({ "port": from }))
        }
    }

    fn trade(&mut self, h: usize, p: usize, g: usize, qty: f64) -> Result<Value, Refusal> {
        let qty = qty.round();
        if qty == 0.0 {
            return Err("How much?".into());
        }
        let house = &self.houses[h];
        let at_home = p == house.home;
        if !at_home && !house.fattori[p] {
            return Err("The house has no fattore there.".into());
        }
        if self.port_closed(p) {
            return Err("The port is closed to trade.".into());
        }
        let cut = if at_home {
            0.0
        } else {
            self.data.params.fattore_commission
        };
        if qty > 0.0 {
            let price = self.buy_price(p, g, qty).ok_or("Not sold there.")?;
            let cost = price * qty * (1.0 + cut);
            if cost > house.cash {
                return Err("Not enough ducats.".into());
            }
            self.houses[h].cash -= cost;
            self.houses[h].stock[p][g] += qty;
            self.houses[h].tally.purchases += cost;
            self.moved(p, g, qty);
            self.book(
                h,
                Entry {
                    kind: "buy".into(),
                    amount: -cost,
                    good: Some(g),
                    qty,
                    port: Some(p),
                    ..Default::default()
                },
            );
            Ok(json!({ "price": round2(price), "cost": round2(cost) }))
        } else {
            let q = -qty;
            if house.stock[p][g] < q {
                return Err("The house has not that much there.".into());
            }
            let price = self.sell_price(p, g, q).ok_or("Nobody buys that there.")?;
            let got = price * q * (1.0 - cut);
            self.houses[h].cash += got;
            self.houses[h].stock[p][g] -= q;
            self.houses[h].tally.sales += got;
            self.moved(p, g, -q);
            self.book(
                h,
                Entry {
                    kind: "sell".into(),
                    amount: got,
                    good: Some(g),
                    qty: q,
                    port: Some(p),
                    ..Default::default()
                },
            );
            Ok(json!({ "price": round2(price), "got": round2(got) }))
        }
    }

    fn insure(&mut self, h: usize, c: usize, cover: f64) -> Result<Value, Refusal> {
        let convoy = self.convoys.get(c).ok_or("no such convoy")?;
        if !convoy.active() {
            return Err("That voyage is over.".into());
        }
        self.may_ship(h, convoy)?;
        let cover = (cover.round() / 100.0).clamp(0.0, 1.0);
        self.convoys[c].cover[h] = cover;
        Ok(json!({ "cover": cover }))
    }

    /// A colony of the house's own city: fattori there cost half and are safe from arrest.
    pub fn colony(&self, h: usize, p: usize) -> bool {
        let city = &self.data.houses[self.houses[h].def].city;
        self.data.powers[self.owner[p]].id == *city
    }

    fn fattore(&mut self, h: usize, p: usize, on: bool) -> Result<Value, Refusal> {
        if p == self.houses[h].home {
            return Err("The house itself is there.".into());
        }
        if on {
            if self.houses[h].fattori[p] {
                return Err("A fattore is there already.".into());
            }
            if self.port_closed(p) {
                return Err("The port is closed.".into());
            }
            let cost = self.data.params.fattore_outfit * if self.colony(h, p) { 0.5 } else { 1.0 };
            if self.houses[h].cash < cost {
                return Err("Not enough ducats.".into());
            }
            self.houses[h].cash -= cost;
            self.houses[h].fattori[p] = true;
            self.book(
                h,
                Entry {
                    kind: "fattore".into(),
                    amount: -cost,
                    port: Some(p),
                    ..Default::default()
                },
            );
        } else {
            if !self.houses[h].fattori[p] {
                return Err("No fattore there.".into());
            }
            self.houses[h].fattori[p] = false;
        }
        Ok(json!({ "on": on }))
    }

    fn charter(&mut self, h: usize, r: usize) -> Result<Value, Refusal> {
        let route = &self.data.routes[r];
        if route.kind != Kind::Private {
            return Err("The state's galleys are auctioned, not chartered.".into());
        }
        let city = &self.data.houses[self.houses[h].def].city;
        if &route.def.city != city {
            return Err("That voyage sails from another city.".into());
        }
        if !self.route_open(r) {
            return Err("No ship will sail that way now.".into());
        }
        if self
            .convoys
            .iter()
            .any(|c| c.route == r && c.owner == Some(h) && c.status == Status::Loading)
        {
            return Err("The house has chartered a ship for that voyage already.".into());
        }
        let cost = (route.def.hire * route.def.capacity * self.data.params.charter_fee).round();
        if self.houses[h].cash < cost {
            return Err("Not enough ducats for the charter.".into());
        }
        self.houses[h].cash -= cost;
        let id = self.new_convoy(r, Some(h), Status::Loading, self.turn);
        self.book(
            h,
            Entry {
                kind: "charter".into(),
                amount: -cost,
                convoy: Some(id),
                ..Default::default()
            },
        );
        Ok(json!({ "convoy": id }))
    }

    fn answer(&mut self, h: usize, event: usize, option: &str) -> Result<Value, Refusal> {
        let ev = self.data.events.get(event).ok_or("no such event")?;
        let o = ev
            .def
            .option
            .iter()
            .position(|o| o.id == option || o.id == option.trim())
            .or_else(|| {
                option
                    .parse::<usize>()
                    .ok()
                    .filter(|&i| i < ev.options.len())
            })
            .ok_or("no such answer")?;
        let d = self
            .decisions
            .iter_mut()
            .find(|d| d.event == event && d.house == h && d.choice.is_none())
            .ok_or("Nothing to answer.")?;
        d.choice = Some(o);
        let effects = self.data.events[event].options[o].clone();
        for e in &effects {
            self.apply(e, Some(h), Some(event));
        }
        Ok(json!({ "option": o }))
    }

    // ------------------------------------------------------------------ the Senate and the incanto

    fn new_convoy(
        &mut self,
        r: usize,
        owner: Option<usize>,
        status: Status,
        sail_turn: u32,
    ) -> usize {
        let route = &self.data.routes[r];
        let n = match route.kind {
            Kind::Muda => {
                let [lo, hi] = route.def.galleys;
                let k = lo + self.rng.below((hi.saturating_sub(lo) + 1) as usize) as u32;
                (k as i32 + self.galleys_now(r)).clamp(1, 8) as usize
            }
            Kind::Private => 1,
        };
        let mut path = route.path.clone();
        let mut stops = route.stops.clone();
        for i in (0..route.path.len() - 1).rev() {
            path.push(route.path[i]);
            stops.push(route.stops[i]);
        }
        let tm = self.trade_now(r);
        let id = self.convoys.len();
        self.convoys.push(Convoy {
            id,
            route: r,
            year: self.year,
            kind: route.kind,
            owner,
            galleys: (0..n)
                .map(|_| Galley {
                    patrono: None,
                    paid: 0.0,
                    lost: false,
                })
                .collect(),
            capacity: route.def.capacity,
            status,
            path,
            stops,
            at: 0,
            km: 0.0,
            wait: 0.0,
            sail_turn,
            freight: match route.kind {
                Kind::Muda => [route.def.freight_out, route.def.freight_back],
                Kind::Private => [route.def.hire, route.def.hire],
            },
            trade: [route.def.trade[0] * tm, route.def.trade[1] * tm],
            orders: Vec::new(),
            hold: Vec::new(),
            others: 0.0,
            cover: vec![0.0; self.houses.len()],
            freight_earned: 0.0,
            incidents: Vec::new(),
            home_turn: None,
        });
        id
    }

    /// The reserve price of a route's galleys this year: from the 1400 figure to the 1500 one.
    pub fn reserve(&self, r: usize) -> f64 {
        let [a, b] = self.data.routes[r].def.reserve;
        let t = ((self.year - 1400) as f64 / 100.0).clamp(0.0, 1.1);
        ((a + (b - a) * t + self.reserve_adj[r]) / 5.0).round() * 5.0
    }

    /// The Senate's decrees for the season: the voyages whose incanto it is, and their galleys.
    fn senate(&mut self) {
        for r in 0..self.data.routes.len() {
            let route = &self.data.routes[r];
            if route.kind != Kind::Muda || route.incanto != Some(self.season) || !self.route_open(r)
            {
                continue;
            }
            let reserve = self.reserve(r);
            let id = self.new_convoy(r, None, Status::Auction, self.turn + 1);
            for g in 0..self.convoys[id].galleys.len() {
                self.lots.push(Lot {
                    convoy: id,
                    galley: g,
                    reserve,
                    turn: self.turn,
                    bids: Vec::new(),
                    winner: None,
                    price: 0.0,
                    open: true,
                });
            }
            self.say("decree", None, Some(id), None, reserve);
        }
    }

    fn resolve_incanto(&mut self) {
        let ascending = self.settings.ascending;
        let step = self.data.params.bid_step;
        let mut touched = Vec::new();
        for i in 0..self.lots.len() {
            if !self.lots[i].open || self.lots[i].turn != self.turn {
                continue;
            }
            self.lots[i].open = false;
            let lot = self.lots[i].clone();
            // Bids the house can still pay (cash may have gone since).
            let mut bids: Vec<Bid> = lot
                .bids
                .iter()
                .filter(|b| b.amount <= self.houses[b.house].cash.max(0.0) || b.amount <= 0.0)
                .cloned()
                .collect();
            // Highest first; ties to the more honoured house, then the earlier bid.
            bids.sort_by(|a, b| {
                b.amount
                    .total_cmp(&a.amount)
                    .then(
                        self.houses[b.house]
                            .honour
                            .total_cmp(&self.houses[a.house].honour),
                    )
                    .then(a.seq.cmp(&b.seq))
            });
            // A house wins at most one galley... no: as many as it bid on, if it can pay each.
            let Some(win) = bids.first().cloned() else {
                touched.push(lot.convoy);
                continue;
            };
            let price = if ascending {
                match bids.get(1) {
                    Some(second) => (second.amount + step).min(win.amount),
                    None => lot.reserve.max(win.amount.min(lot.reserve)),
                }
            } else {
                win.amount
            };
            let h = win.house;
            self.houses[h].cash -= price;
            self.houses[h].tally.galleys_won += 1;
            self.lots[i].winner = Some(h);
            self.lots[i].price = price;
            let c = lot.convoy;
            self.convoys[c].galleys[lot.galley].patrono = Some(h);
            self.convoys[c].galleys[lot.galley].paid = price;
            self.book(
                h,
                Entry {
                    kind: "incanto".into(),
                    amount: -price,
                    convoy: Some(c),
                    ..Default::default()
                },
            );
            touched.push(c);
        }
        touched.dedup();
        for c in touched {
            if self.convoys[c].status != Status::Auction {
                continue;
            }
            if self.convoys[c].sailing() == 0 {
                self.convoys[c].status = Status::Cancelled;
                self.convoys[c].orders.clear();
                self.say("unsold", None, Some(c), None, 0.0);
            } else {
                // The galleys nobody took stay in the Arsenale.
                self.convoys[c].galleys.retain(|g| g.patrono.is_some());
                self.convoys[c].status = Status::Loading;
                self.say("auctioned", None, Some(c), None, 0.0);
            }
        }
    }

    pub fn decide_defaults(&mut self) {
        for i in 0..self.decisions.len() {
            if self.decisions[i].choice.is_some() || self.decisions[i].turn != self.turn {
                continue;
            }
            let (e, h) = (self.decisions[i].event, self.decisions[i].house);
            let id = self.data.events[e].def.option[0].id.clone();
            let _ = self.answer(h, e, &id);
        }
    }

    // ------------------------------------------------------------------ the season

    /// The season passes: the computer houses act, the incanto is decided, the ships sail, the
    /// markets move, wages are paid; then the next season's history and decrees.
    pub fn step(&mut self) {
        if self.over {
            return;
        }
        crate::ai::play(self);
        self.decide_defaults();
        self.resolve_incanto();
        for day in 0..DAYS {
            if day == DEPART {
                self.departures();
            }
            crate::voyage::day(self);
        }
        self.markets_season();
        self.upkeep();
        self.temps.retain(|t| t.until > self.turn + 1);
        self.turn += 1;
        self.season = (self.season + 1) % 4;
        if self.season == 0 {
            self.year += 1;
        }
        for h in 0..self.houses.len() {
            let w = self.worth(h);
            self.houses[h].worth.push(round2(w));
        }
        if self.turn >= self.end_turn {
            self.over = true;
            self.say("end", None, None, None, 0.0);
            return;
        }
        self.fire_events();
        self.senate();
    }

    fn departures(&mut self) {
        for c in 0..self.convoys.len() {
            if self.convoys[c].status == Status::Loading && self.convoys[c].sail_turn <= self.turn {
                crate::voyage::depart(self, c);
            }
        }
    }

    fn upkeep(&mut self) {
        let pr = self.data.params.clone();
        for h in 0..self.houses.len() {
            let mut pay = 0.0;
            for p in 0..self.data.ports.len() {
                if !self.houses[h].fattori[p] {
                    continue;
                }
                if self.plague[p] > self.turn && self.rng.f64() < pr.plague_kills_fattore {
                    self.houses[h].fattori[p] = false;
                    self.say("fattore-died", Some(h), None, Some(p), 0.0);
                    continue;
                }
                pay += pr.fattore_salary * if self.colony(h, p) { 0.5 } else { 1.0 };
            }
            if pay > 0.0 {
                self.houses[h].cash -= pay;
                self.book(
                    h,
                    Entry {
                        kind: "salaries".into(),
                        amount: -pay,
                        ..Default::default()
                    },
                );
            }
            let monte = self.houses[h].monte * pr.monte_interest;
            if monte > 0.0 {
                self.houses[h].cash += monte;
                self.book(
                    h,
                    Entry {
                        kind: "monte-interest".into(),
                        amount: monte,
                        ..Default::default()
                    },
                );
            }
            if self.houses[h].cash < 0.0 {
                let i = -self.houses[h].cash * pr.overdraft;
                self.houses[h].cash -= i;
                self.book(
                    h,
                    Entry {
                        kind: "interest".into(),
                        amount: -i,
                        ..Default::default()
                    },
                );
            }
        }
    }

    pub fn standing_order(&self) -> Vec<usize> {
        let mut o: Vec<usize> = (0..self.houses.len()).collect();
        o.sort_by(|&a, &b| self.score(b).total_cmp(&self.score(a)).then(a.cmp(&b)));
        o
    }

    /// FNV-1a over the whole state, the random generator's position included.
    pub fn fingerprint(&self) -> u64 {
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in bytes.iter().chain(self.rng.state().to_le_bytes().iter()) {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    }
}
