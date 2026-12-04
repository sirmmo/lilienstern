//! The world of Le Mude, read from the game's files: the houses and the numbers (`game.toml`), the
//! ports (`world/ports.geojson`), the sea lanes between them (`world/lanes.geojson`), the powers
//! that hold the ports (`world/powers.toml`), the voyages (`world/routes.toml`), the goods and
//! their prices (`world/goods.toml`) and the dated history (`world/timeline.toml`).
//!
//! The `world/` files are meant to be shared: another game on the same sea (corsairs, an
//! apothecary buying the spices landed in Venice) reads the same ports, lanes, goods and
//! timeline by the same ids.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::effects::{parse_effects, Effect};

/// The seasons of a year: the turn is a season, and the Venetian year (*more veneto*) began on
/// the first of March, as the game's does.
pub const SEASONS: [&str; 4] = ["spring", "summer", "autumn", "winter"];

pub fn season_index(name: &str) -> Option<u8> {
    SEASONS.iter().position(|s| *s == name).map(|i| i as u8)
}

/// The season a month falls in, and the year it counts for (January and February belong to the
/// winter of the year before, as in Venice's calendar).
pub fn season_of(year: i32, month: u32) -> (i32, u8) {
    match month {
        3..=5 => (year, 0),
        6..=8 => (year, 1),
        9..=11 => (year, 2),
        12 => (year, 3),
        _ => (year - 1, 3),
    }
}

/// The numbers of the game, every one a parameter (`[params]` in `game.toml`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Params {
    /// Ducats each house starts with.
    pub start_ducats: f64,
    /// Ducats an honour point is worth in the final standing.
    pub honour_value: f64,
    /// Between the price one buys at and the price one sells at, as a share of the price.
    pub spread: f64,
    /// How much a purchase or sale of a market's `depth` moves its price.
    pub impact: f64,
    /// Each season prices go back towards their level by this share of the gap...
    pub reversion: f64,
    /// ...and wander by about this much.
    pub volatility: f64,
    /// "Fleets and fairs": while the galleys are in a port, what is sold there costs this much more.
    pub muda_premium: f64,
    /// A commission agent's cut (a house with no fattore in the port).
    pub commission: f64,
    /// A fattore's cut.
    pub fattore_commission: f64,
    /// Sending a fattore to a port, and his pay each season (half in one's own colonies).
    pub fattore_outfit: f64,
    pub fattore_salary: f64,
    /// Interest each season on a negative balance (the bank's overdraft).
    pub overdraft: f64,
    /// Interest each season on forced loans (the Monte), and what a share of it is worth at the end.
    pub monte_interest: f64,
    pub monte_value: f64,
    /// Days a ship spends at a port of call on the way.
    pub stop_days: f64,
    /// The chance of trouble on a day at sea, before the sea's own danger and the season's.
    pub hazard: f64,
    /// Winter multiplies it (and makes storms likelier than corsairs).
    pub winter: f64,
    /// A convoy of armed galleys meets less trouble than a lone ship.
    pub convoy_guard: f64,
    /// Out of trouble: the share that is a storm (the rest corsairs), and what follows.
    pub storm_share: f64,
    pub storm_sinks: f64,
    pub corsairs_take_galley: f64,
    pub corsairs_take_ship: f64,
    /// Underwriters ask the expected loss times this, plus a fee.
    pub premium_margin: f64,
    pub premium_fee: f64,
    /// In an ascending incanto the winner pays the next bid and this much.
    pub bid_step: f64,
    /// What goods are worth at the end, as a share of their price at home.
    pub end_goods: f64,
    /// Sealed bids are first-price: a sealed bid below the reserve withdraws the bid.
    pub plague_kills_fattore: f64,
    /// Chartering a private ship: the advance to its master, a share of its hire for a full
    /// ship (the goods then pay the hire, ducats a ton, as freight).
    pub charter_fee: f64,
    pub quarantine_days: f64,
}

impl Default for Params {
    fn default() -> Params {
        Params {
            start_ducats: 8000.0,
            honour_value: 100.0,
            spread: 0.06,
            impact: 0.3,
            reversion: 0.3,
            volatility: 0.05,
            muda_premium: 0.15,
            commission: 0.08,
            fattore_commission: 0.02,
            fattore_outfit: 150.0,
            fattore_salary: 60.0,
            overdraft: 0.03,
            monte_interest: 0.0125,
            monte_value: 0.6,
            stop_days: 2.0,
            hazard: 0.004,
            winter: 2.5,
            convoy_guard: 0.45,
            storm_share: 0.6,
            storm_sinks: 0.25,
            corsairs_take_galley: 0.12,
            corsairs_take_ship: 0.45,
            premium_margin: 1.35,
            premium_fee: 0.01,
            bid_step: 25.0,
            end_goods: 0.9,
            plague_kills_fattore: 0.2,
            charter_fee: 0.1,
            quarantine_days: 20.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HouseDef {
    pub id: String,
    pub name: String,
    /// "venezia" or "genova": where the house trades from.
    pub city: String,
    pub color: String,
    /// A simplified shield: "partition:tincture:tincture" (e.g. "bendy:or:azure").
    #[serde(default)]
    pub arms: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartDef {
    pub year: i32,
    #[serde(default)]
    pub title_en: String,
    #[serde(default)]
    pub title_it: String,
    #[serde(default)]
    pub text_en: String,
    #[serde(default)]
    pub text_it: String,
}

#[derive(Clone, Debug, Deserialize)]
struct GameFile {
    #[serde(default)]
    params: Params,
    house: Vec<HouseDef>,
    #[serde(default)]
    start: Vec<StartDef>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Port {
    pub id: String,
    pub name_en: String,
    pub name_it: String,
    pub name_period: String,
    pub lat: f64,
    pub lon: f64,
    pub wikidata: String,
    pub pleiades: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Leg {
    pub a: usize,
    pub b: usize,
    pub km: f64,
    pub region: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Region {
    pub id: String,
    pub name_en: String,
    pub name_it: String,
    /// How dangerous its waters are, before any war.
    pub danger: f64,
    /// Of its trouble, how much more is corsairs (1 = as usual).
    #[serde(default = "one")]
    pub corsairs: f64,
}

fn one() -> f64 {
    1.0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Power {
    pub id: String,
    pub name_en: String,
    pub name_it: String,
    pub color: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The state's galleys, auctioned at the incanto.
    Muda,
    /// A private ship, chartered by one house.
    Private,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RouteDef {
    pub id: String,
    pub kind: Kind,
    /// The city whose houses sail it.
    pub city: String,
    pub name_en: String,
    pub name_it: String,
    /// From home to the far end; the way back is the same, reversed.
    pub ports: Vec<String>,
    /// Ports sailed past without stopping.
    #[serde(default)]
    pub pass: Vec<String>,
    /// Where the goods are sold and bought (default: the last port).
    #[serde(default)]
    pub markets: Vec<String>,
    /// The years it ran (the timeline can open and close it too).
    pub from: i32,
    #[serde(default = "far")]
    pub to: i32,
    /// Galleys a year, at least and at most (state galleys).
    #[serde(default)]
    pub galleys: [u32; 2],
    /// The season of the auction (galleys) and the season the ships load and sail at its end.
    #[serde(default)]
    pub incanto: String,
    pub sail: String,
    /// Days at each market.
    pub stay: f64,
    /// Tons a galley (or the ship) carries.
    pub capacity: f64,
    /// Kilometres a day at sea.
    pub speed: f64,
    /// Freight, ducats a ton, out and back (state galleys).
    #[serde(default)]
    pub freight_out: f64,
    #[serde(default)]
    pub freight_back: f64,
    /// The Senate's lowest bid for a galley, in 1400 and in 1500 (negative: a subsidy, the *dono*).
    #[serde(default)]
    pub reserve: [f64; 2],
    /// The crew's wages and the galley's fitting, a voyage, paid by the patrono.
    #[serde(default)]
    pub wages: f64,
    /// Tons of other merchants' goods in an ordinary year, out and back, per galley.
    #[serde(default)]
    pub trade: [f64; 2],
    /// A private ship's hire, ducats a ton of its capacity, for the voyage.
    #[serde(default)]
    pub hire: f64,
    /// More (or less) danger than its seas.
    #[serde(default = "one")]
    pub risk: f64,
    #[serde(default)]
    pub note: String,
}

fn far() -> i32 {
    9999
}

#[derive(Clone, Debug, Serialize)]
pub struct Route {
    pub def: RouteDef,
    pub kind: Kind,
    /// Every port of the voyage out, by index.
    pub path: Vec<usize>,
    /// For each port of `path`: does the ship stop there?
    pub stops: Vec<bool>,
    pub markets: Vec<usize>,
    pub legs: Vec<usize>,
    pub km: f64,
    pub incanto: Option<u8>,
    pub sail: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GoodDef {
    pub id: String,
    pub name_en: String,
    pub name_it: String,
    /// The unit it is traded in, its weight, and what that unit was.
    pub unit_en: String,
    pub unit_it: String,
    pub kg: f64,
    /// Fine goods (*merci sottili*), which Venetians might ship only on the state galleys.
    #[serde(default)]
    pub fine: bool,
    /// spice, dye, raw, cloth, food, metal, luxury...
    pub group: String,
    /// Units a market takes in a season before its price moves by `impact`.
    pub depth: f64,
    /// The price at each port where it is traded, ducats a unit (about 1450).
    pub price: BTreeMap<String, f64>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub sources: Vec<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OptionDef {
    pub id: String,
    pub label_en: String,
    pub label_it: String,
    #[serde(default)]
    pub r#do: Vec<String>,
    /// How much the computer houses like it.
    #[serde(default = "one")]
    pub ai: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EventDef {
    pub id: String,
    /// "YYYY", "YYYY-MM" or "YYYY-MM-DD".
    pub date: String,
    /// When it ended, if it lasted.
    #[serde(default)]
    pub end: String,
    #[serde(default)]
    pub category: String,
    /// Events that must come first when the timeline is shuffled.
    #[serde(default)]
    pub after: Vec<String>,
    pub title_en: String,
    pub title_it: String,
    pub text_en: String,
    pub text_it: String,
    #[serde(default)]
    pub fiction_title_en: String,
    #[serde(default)]
    pub fiction_title_it: String,
    #[serde(default)]
    pub fiction_en: String,
    #[serde(default)]
    pub fiction_it: String,
    #[serde(default)]
    pub places: Vec<String>,
    #[serde(default)]
    pub r#do: Vec<String>,
    /// Who must decide: "all", "venetian", "genoese", or "present PORT" (houses with a fattore
    /// or goods there).
    #[serde(default)]
    pub who: String,
    #[serde(default)]
    pub option: Vec<OptionDef>,
    #[serde(default)]
    pub sources: Vec<Value>,
    #[serde(default)]
    pub date_note: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Event {
    pub def: EventDef,
    pub year: i32,
    pub season: u8,
    pub effects: Vec<Effect>,
    pub options: Vec<Vec<Effect>>,
}

#[derive(Clone, Debug, Deserialize)]
struct RoutesFile {
    region: Vec<Region>,
    /// "a-b" = region id.
    legs: BTreeMap<String, String>,
    route: Vec<RouteDef>,
}

#[derive(Clone, Debug, Deserialize)]
struct PowersFile {
    power: Vec<Power>,
    /// Port = power, in 1400.
    owner: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize)]
struct GoodsFile {
    good: Vec<GoodDef>,
}

#[derive(Clone, Debug, Deserialize)]
struct TimelineFile {
    event: Vec<EventDef>,
}

/// Everything the game reads, checked and indexed.
#[derive(Clone, Debug, Serialize)]
pub struct Data {
    pub params: Params,
    pub houses: Vec<HouseDef>,
    pub starts: Vec<StartDef>,
    pub ports: Vec<Port>,
    pub regions: Vec<Region>,
    pub legs: Vec<Leg>,
    pub powers: Vec<Power>,
    /// Each port's holder in 1400 (an index into `powers`).
    pub owner: Vec<usize>,
    pub routes: Vec<Route>,
    pub goods: Vec<GoodDef>,
    /// [port][good]: the price about 1450, if the good is traded there.
    pub prices: Vec<Vec<Option<f64>>>,
    pub events: Vec<Event>,
    /// The cities houses trade from, as ports.
    pub homes: Vec<usize>,
}

/// The files a game is made of, by their path inside the game's folder.
pub const FILES: [&str; 7] = [
    "game.toml",
    "world/ports.geojson",
    "world/lanes.geojson",
    "world/powers.toml",
    "world/routes.toml",
    "world/goods.toml",
    "world/timeline.toml",
];

impl Data {
    /// Reads the game's files from a folder.
    pub fn load(dir: &std::path::Path) -> Result<Data, String> {
        let mut files = BTreeMap::new();
        for f in FILES {
            let text = std::fs::read_to_string(dir.join(f)).map_err(|e| format!("{f}: {e}"))?;
            files.insert(f.to_string(), text);
        }
        Data::from_files(&files)
    }

    /// Reads the game from files in memory (the browser fetches them).
    pub fn from_files(files: &BTreeMap<String, String>) -> Result<Data, String> {
        let get = |f: &str| files.get(f).ok_or(format!("{f} is missing"));
        let game: GameFile =
            toml::from_str(get("game.toml")?).map_err(|e| format!("game.toml: {e}"))?;
        let ports_gj: Value = serde_json::from_str(get("world/ports.geojson")?)
            .map_err(|e| format!("ports.geojson: {e}"))?;
        let lanes_gj: Value = serde_json::from_str(get("world/lanes.geojson")?)
            .map_err(|e| format!("lanes.geojson: {e}"))?;
        let powers: PowersFile =
            toml::from_str(get("world/powers.toml")?).map_err(|e| format!("powers.toml: {e}"))?;
        let routes: RoutesFile =
            toml::from_str(get("world/routes.toml")?).map_err(|e| format!("routes.toml: {e}"))?;
        let goods: GoodsFile =
            toml::from_str(get("world/goods.toml")?).map_err(|e| format!("goods.toml: {e}"))?;
        let timeline: TimelineFile = toml::from_str(get("world/timeline.toml")?)
            .map_err(|e| format!("timeline.toml: {e}"))?;

        let s = |v: &Value| v.as_str().unwrap_or("").to_string();
        let mut ports = Vec::new();
        for f in ports_gj["features"]
            .as_array()
            .ok_or("ports: no features")?
        {
            let p = &f["properties"];
            let c = &f["geometry"]["coordinates"];
            ports.push(Port {
                id: s(&p["id"]),
                name_en: s(&p["name_en"]),
                name_it: s(&p["name_it"]),
                name_period: s(&p["name_period"]),
                lon: c[0].as_f64().ok_or("ports: coordinates")?,
                lat: c[1].as_f64().ok_or("ports: coordinates")?,
                wikidata: s(&p["wikidata"]),
                pleiades: s(&p["pleiades"]),
            });
        }
        let port_ix: BTreeMap<String, usize> = ports
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id.clone(), i))
            .collect();
        let port = |id: &str| -> Result<usize, String> {
            port_ix.get(id).copied().ok_or(format!("no port {id:?}"))
        };

        let region_ix: BTreeMap<String, usize> = routes
            .region
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id.clone(), i))
            .collect();
        let mut km: BTreeMap<(usize, usize), f64> = BTreeMap::new();
        for f in lanes_gj["features"]
            .as_array()
            .ok_or("lanes: no features")?
        {
            let p = &f["properties"];
            let a = port(&s(&p["from"]))?;
            let b = port(&s(&p["to"]))?;
            let k = p["km"].as_f64().ok_or("lanes: km")?;
            km.insert((a.min(b), a.max(b)), k);
        }
        let mut legs = Vec::new();
        let mut leg_ix: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        for (name, region) in &routes.legs {
            let (a, b) = name
                .split_once('-')
                .ok_or(format!("leg {name:?}: write it a-b"))?;
            let (a, b) = (port(a)?, port(b)?);
            let key = (a.min(b), a.max(b));
            let k = *km
                .get(&key)
                .ok_or(format!("leg {name:?} has no lane in lanes.geojson"))?;
            let r = *region_ix
                .get(region)
                .ok_or(format!("leg {name:?}: no region {region:?}"))?;
            leg_ix.insert(key, legs.len());
            legs.push(Leg {
                a: key.0,
                b: key.1,
                km: k,
                region: r,
            });
        }

        let power_ix: BTreeMap<String, usize> = powers
            .power
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id.clone(), i))
            .collect();
        let mut owner = vec![usize::MAX; ports.len()];
        for (p, w) in &powers.owner {
            owner[port(p)?] = *power_ix
                .get(w)
                .ok_or(format!("powers.toml: no power {w:?}"))?;
        }
        if let Some(i) = owner.iter().position(|&o| o == usize::MAX) {
            return Err(format!("powers.toml: who holds {}?", ports[i].id));
        }

        let mut route_list = Vec::new();
        for r in routes.route {
            let path = r
                .ports
                .iter()
                .map(|p| port(p))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("route {}: {e}", r.id))?;
            let mut rlegs = Vec::new();
            let mut total = 0.0;
            for w in path.windows(2) {
                let key = (w[0].min(w[1]), w[0].max(w[1]));
                let l = *leg_ix.get(&key).ok_or(format!(
                    "route {}: no leg {}-{}",
                    r.id, ports[w[0]].id, ports[w[1]].id
                ))?;
                total += legs[l].km;
                rlegs.push(l);
            }
            let stops = r
                .ports
                .iter()
                .enumerate()
                .map(|(i, p)| i == 0 || i + 1 == r.ports.len() || !r.pass.contains(p))
                .collect();
            let markets = if r.markets.is_empty() {
                vec![*path.last().ok_or(format!("route {}: no ports", r.id))?]
            } else {
                r.markets
                    .iter()
                    .map(|p| port(p))
                    .collect::<Result<Vec<_>, _>>()?
            };
            for m in &markets {
                if !path.contains(m) {
                    return Err(format!(
                        "route {}: market {} is not on it",
                        r.id, ports[*m].id
                    ));
                }
            }
            let sail = season_index(&r.sail).ok_or(format!("route {}: sail?", r.id))?;
            let incanto = match r.kind {
                Kind::Muda => {
                    Some(season_index(&r.incanto).ok_or(format!("route {}: incanto?", r.id))?)
                }
                Kind::Private => None,
            };
            if !power_ix.contains_key(&r.city) && port(&r.city).is_err() {
                return Err(format!("route {}: city {}?", r.id, r.city));
            }
            route_list.push(Route {
                kind: r.kind,
                path,
                stops,
                markets,
                legs: rlegs,
                km: total,
                incanto,
                sail,
                def: r,
            });
        }

        let mut prices = vec![vec![None; goods.good.len()]; ports.len()];
        for (g, good) in goods.good.iter().enumerate() {
            for (p, v) in &good.price {
                prices[port(p).map_err(|e| format!("good {}: {e}", good.id))?][g] = Some(*v);
            }
        }

        let route_ids: Vec<String> = route_list.iter().map(|r| r.def.id.clone()).collect();
        let good_ids: Vec<String> = goods.good.iter().map(|g| g.id.clone()).collect();
        let groups: Vec<String> = goods.good.iter().map(|g| g.group.clone()).collect();
        let names = crate::effects::Names {
            ports: &port_ix,
            regions: &region_ix,
            routes: &route_ids,
            goods: &good_ids,
            groups: &groups,
            powers: &power_ix,
        };
        let mut events = Vec::new();
        for e in timeline.event {
            let (year, season) = parse_date(&e.date).ok_or(format!("event {}: date?", e.id))?;
            let effects =
                parse_effects(&e.r#do, &names).map_err(|m| format!("event {}: {m}", e.id))?;
            let options = e
                .option
                .iter()
                .map(|o| parse_effects(&o.r#do, &names))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|m| format!("event {}: {m}", e.id))?;
            events.push(Event {
                def: e,
                year,
                season,
                effects,
                options,
            });
        }
        events.sort_by_key(|e| (e.year, e.season));
        for e in &events {
            for a in &e.def.after {
                if !events.iter().any(|x| &x.def.id == a) {
                    return Err(format!("event {}: after {a}?", e.def.id));
                }
            }
        }

        let mut homes = Vec::new();
        for h in &game.house {
            let p = port(&h.city).map_err(|e| format!("house {}: {e}", h.id))?;
            if !homes.contains(&p) {
                homes.push(p);
            }
        }
        Ok(Data {
            params: game.params,
            houses: game.house,
            starts: game.start,
            ports,
            regions: routes.region,
            legs,
            powers: powers.power,
            owner,
            routes: route_list,
            goods: goods.good,
            prices,
            events,
            homes,
        })
    }

    pub fn port(&self, id: &str) -> Option<usize> {
        self.ports.iter().position(|p| p.id == id)
    }

    pub fn good(&self, id: &str) -> Option<usize> {
        self.goods.iter().position(|g| g.id == id)
    }

    pub fn route(&self, id: &str) -> Option<usize> {
        self.routes.iter().position(|r| r.def.id == id)
    }

    pub fn power(&self, id: &str) -> Option<usize> {
        self.powers.iter().position(|p| p.id == id)
    }

    /// The leg between two ports, if there is one.
    pub fn leg(&self, a: usize, b: usize) -> Option<usize> {
        let key = (a.min(b), a.max(b));
        self.legs.iter().position(|l| (l.a, l.b) == key)
    }
}

/// The year and season of a date written "YYYY", "YYYY-MM" or "YYYY-MM-DD" (a year alone is its
/// spring).
pub fn parse_date(date: &str) -> Option<(i32, u8)> {
    let mut it = date.split('-');
    let year: i32 = it.next()?.parse().ok()?;
    match it.next() {
        Some(m) => {
            let m: u32 = m.parse().ok()?;
            if !(1..=12).contains(&m) {
                return None;
            }
            Some(season_of(year, m))
        }
        None => Some((year, 0)),
    }
}
