//! lilienstern-realtime: realtime rooms for browser games where things move continuously (a
//! rider, a kart, a ship, a walker), for any game. See docs/REALTIME.md for the protocol.
//!
//! Each browser runs its own player and publishes its state many times a second; the server
//! relays each state to the others (only to those whose circle of interest it falls in), keeps
//! the last one per peer, and logs nothing. Whatever must be shared exactly goes through one
//! ordered stream of events per room (`seq` 1, 2, 3...), kept for those who join late or come
//! back, with first-come-wins claims on named resources. The server runs no game.
//!
//! * [`room`]: one room, plain data and functions that write the messages to send; time is
//!   passed in (milliseconds since 1970), so everything can be tested without a network;
//! * [`hub`]: every room and connection, the limits, the sweep of old rooms, the numbers for the
//!   stats page;
//! * [`serve`]: the WebSocket side, for a connection already upgraded (lilienstern-server routes
//!   `/rt` here).

pub mod hub;
pub mod room;

mod serve;
#[cfg(test)]
mod tests;

pub use hub::{Hub, MAX_MESSAGE};
pub use serve::{config, now_ms, serve, serve_only, tick_forever};
