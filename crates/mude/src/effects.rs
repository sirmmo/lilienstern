//! What an event does, written one line each in the timeline (`do = [...]`), in the manner of
//! Lilienstern's `.lil` and Wunderkammer's `.cur` scripts:
//!
//! | Line | Does |
//! |---|---|
//! | `risk SEA mul X [for N]` | the danger of a sea (or `route R`, or `all`) times X, for N seasons or for good |
//! | `price PORT GOODS mul X [for N]` | prices at a port (or `all`) of a good, a group (`spice`) or `all` |
//! | `close PORT [for N]`, `open PORT` | a port closed to trade (or `route R`) |
//! | `galleys ROUTE add N [for N]` | the Senate decrees more (or fewer) galleys |
//! | `reserve ROUTE add X` | the lowest bid for its galleys moves |
//! | `toll ROUTE X [for N]` | a duty or licence, ducats a ton loaded on it |
//! | `trade ROUTE mul X [for N]` | other merchants' goods on its galleys (the freight the patroni earn) |
//! | `route ROUTE on` / `off` | a voyage begins, or is given up |
//! | `owner PORT POWER` | a port changes hands |
//! | `seize PORT [share X]` | goods in the port's fondachi are seized and the fattori arrested |
//! | `plague PORT for N` | plague in a port: fattori may die, ships calling there wait |
//! | `cash WHO add X` / `mul X` | ducats; WHO is `all`, `venetian`, `genoese` or `me` (an option's chooser) |
//! | `honour WHO add X` | honour |
//! | `loan WHO X` | a forced loan to the Monte, a share X of the house's ducats |

use std::collections::BTreeMap;

use serde::Serialize;

pub struct Names<'a> {
    pub ports: &'a BTreeMap<String, usize>,
    pub regions: &'a BTreeMap<String, usize>,
    pub routes: &'a [String],
    pub goods: &'a [String],
    pub groups: &'a [String],
    pub powers: &'a BTreeMap<String, usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub enum Op {
    Mul,
    Add,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Who {
    All,
    Venetian,
    Genoese,
    Me,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Sea {
    All,
    Region(usize),
    Route(usize),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Goods {
    All,
    Group(String),
    Good(usize),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Target {
    Port(usize),
    Route(usize),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Effect {
    Risk {
        sea: Sea,
        x: f64,
        seasons: Option<u32>,
    },
    Price {
        port: Option<usize>,
        goods: Goods,
        x: f64,
        seasons: Option<u32>,
    },
    Close {
        target: Target,
        seasons: Option<u32>,
    },
    Open {
        target: Target,
    },
    Galleys {
        route: usize,
        n: i32,
        seasons: Option<u32>,
    },
    Reserve {
        route: usize,
        x: f64,
    },
    Toll {
        route: usize,
        x: f64,
        seasons: Option<u32>,
    },
    Trade {
        route: usize,
        x: f64,
        seasons: Option<u32>,
    },
    Route {
        route: usize,
        on: bool,
    },
    Owner {
        port: usize,
        power: usize,
    },
    Seize {
        port: usize,
        share: f64,
    },
    Plague {
        port: usize,
        seasons: u32,
    },
    Cash {
        who: Who,
        op: Op,
        x: f64,
    },
    Honour {
        who: Who,
        x: f64,
    },
    Loan {
        who: Who,
        share: f64,
    },
}

fn num(w: Option<&&str>) -> Result<f64, String> {
    w.and_then(|s| s.parse::<f64>().ok())
        .ok_or_else(|| "a number?".to_string())
}

/// `for N` at the end of a line.
fn seasons(words: &[&str], at: usize) -> Result<Option<u32>, String> {
    match words.get(at) {
        None => Ok(None),
        Some(&"for") => words
            .get(at + 1)
            .and_then(|s| s.parse().ok())
            .map(Some)
            .ok_or_else(|| "for how many seasons?".to_string()),
        Some(w) => Err(format!("{w:?}?")),
    }
}

fn who(w: Option<&&str>) -> Result<Who, String> {
    Ok(match w.copied() {
        Some("all") => Who::All,
        Some("venetian") => Who::Venetian,
        Some("genoese") => Who::Genoese,
        Some("me") => Who::Me,
        other => return Err(format!("who is {other:?}?")),
    })
}

pub fn parse_effects(lines: &[String], n: &Names) -> Result<Vec<Effect>, String> {
    lines
        .iter()
        .map(|l| parse_effect(l, n).map_err(|e| format!("{l:?}: {e}")))
        .collect()
}

pub fn parse_effect(line: &str, n: &Names) -> Result<Effect, String> {
    let w: Vec<&str> = line.split_whitespace().collect();
    let port = |s: Option<&&str>| -> Result<usize, String> {
        s.and_then(|s| n.ports.get(*s).copied())
            .ok_or_else(|| format!("no port {s:?}"))
    };
    let route = |s: Option<&&str>| -> Result<usize, String> {
        s.and_then(|s| n.routes.iter().position(|r| r == s))
            .ok_or_else(|| format!("no route {s:?}"))
    };
    let target = |at: usize| -> Result<(Target, usize), String> {
        if w.get(at) == Some(&"route") {
            Ok((Target::Route(route(w.get(at + 1))?), at + 2))
        } else {
            Ok((Target::Port(port(w.get(at))?), at + 1))
        }
    };
    Ok(match w.first().copied() {
        Some("risk") => {
            let (sea, at) = match w.get(1).copied() {
                Some("all") => (Sea::All, 2),
                Some("route") => (Sea::Route(route(w.get(2))?), 3),
                Some(r) => (
                    Sea::Region(*n.regions.get(r).ok_or(format!("no sea {r:?}"))?),
                    2,
                ),
                None => return Err("which sea?".into()),
            };
            if w.get(at) != Some(&"mul") {
                return Err("risk SEA mul X".into());
            }
            Effect::Risk {
                sea,
                x: num(w.get(at + 1))?,
                seasons: seasons(&w, at + 2)?,
            }
        }
        Some("price") => {
            let p = match w.get(1).copied() {
                Some("all") => None,
                _ => Some(port(w.get(1))?),
            };
            let goods = match w.get(2).copied() {
                Some("all") => Goods::All,
                Some(g) => match n.goods.iter().position(|x| x == g) {
                    Some(i) => Goods::Good(i),
                    None if n.groups.iter().any(|x| x == g) => Goods::Group(g.to_string()),
                    None => return Err(format!("no good {g:?}")),
                },
                None => return Err("which goods?".into()),
            };
            if w.get(3) != Some(&"mul") {
                return Err("price PORT GOODS mul X".into());
            }
            Effect::Price {
                port: p,
                goods,
                x: num(w.get(4))?,
                seasons: seasons(&w, 5)?,
            }
        }
        Some("close") => {
            let (target, at) = target(1)?;
            Effect::Close {
                target,
                seasons: seasons(&w, at)?,
            }
        }
        Some("open") => Effect::Open {
            target: target(1)?.0,
        },
        Some("galleys") => {
            if w.get(2) != Some(&"add") {
                return Err("galleys ROUTE add N".into());
            }
            Effect::Galleys {
                route: route(w.get(1))?,
                n: num(w.get(3))? as i32,
                seasons: seasons(&w, 4)?,
            }
        }
        Some("reserve") => {
            if w.get(2) != Some(&"add") {
                return Err("reserve ROUTE add X".into());
            }
            Effect::Reserve {
                route: route(w.get(1))?,
                x: num(w.get(3))?,
            }
        }
        Some("toll") => Effect::Toll {
            route: route(w.get(1))?,
            x: num(w.get(2))?,
            seasons: seasons(&w, 3)?,
        },
        Some("trade") => {
            if w.get(2) != Some(&"mul") {
                return Err("trade ROUTE mul X".into());
            }
            Effect::Trade {
                route: route(w.get(1))?,
                x: num(w.get(3))?,
                seasons: seasons(&w, 4)?,
            }
        }
        Some("route") => Effect::Route {
            route: route(w.get(1))?,
            on: match w.get(2).copied() {
                Some("on") => true,
                Some("off") => false,
                _ => return Err("route R on|off".into()),
            },
        },
        Some("owner") => Effect::Owner {
            port: port(w.get(1))?,
            power: w
                .get(2)
                .and_then(|p| n.powers.get(*p).copied())
                .ok_or(format!("no power {:?}", w.get(2)))?,
        },
        Some("seize") => Effect::Seize {
            port: port(w.get(1))?,
            share: match w.get(2).copied() {
                Some("share") => num(w.get(3))?,
                None => 1.0,
                Some(x) => return Err(format!("{x:?}?")),
            },
        },
        Some("plague") => Effect::Plague {
            port: port(w.get(1))?,
            seasons: seasons(&w, 2)?.unwrap_or(2),
        },
        Some("cash") => {
            let op = match w.get(2).copied() {
                Some("add") => Op::Add,
                Some("mul") => Op::Mul,
                _ => return Err("cash WHO add|mul X".into()),
            };
            Effect::Cash {
                who: who(w.get(1))?,
                op,
                x: num(w.get(3))?,
            }
        }
        Some("honour") => {
            if w.get(2) != Some(&"add") {
                return Err("honour WHO add X".into());
            }
            Effect::Honour {
                who: who(w.get(1))?,
                x: num(w.get(3))?,
            }
        }
        Some("loan") => Effect::Loan {
            who: who(w.get(1))?,
            share: num(w.get(2))?,
        },
        other => return Err(format!("unknown effect {other:?}")),
    })
}
