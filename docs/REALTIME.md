# Realtime rooms

Lilienstern's game server has two kinds of online rooms. The **lockstep rooms** (`/ws`, see
`crates/lilienstern-server/src/room.rs`) put every player's commands in one order and run the
game's days: Marches, Italia, OpenColumns, Wunderkammer, Le Mude play on them. The **realtime
rooms** (`/rt`, `crates/lilienstern-realtime`) are for games where things move continuously: each
browser runs its own player (a rider, a kart, a ship, a walker) and tells the others where it is
many times a second, while whatever must be shared exactly (who took an order, a pickup, money, a
chat line) goes through one ordered stream of events, with first-come-wins claims arbitrated by
the server. The server runs no game: it relays, orders, arbitrates and keeps a room's recent
events, for any game.

Both live in the same process (`lilienstern-server`), on the same port, behind the same address:
`wss://lilienstern.fantasymaps.org/ws` and `wss://lilienstern.fantasymaps.org/rt`. The same pages
may connect (`LIL_ORIGINS`). Realtime rooms are kept in memory only: a restart ends them.

The first game on them is [Rider](https://ingmmo.com/rider/) (the OpenRider engine). The browser
side is `web/realtime/realtime.js`, a plain ES module with no dependencies (below).

## The model

- **A room** has a code (five letters and digits), a game id, a host (the first person in; when the
  host leaves, the longest-present person still connected), a cap on people (2 to 64, 16 by
  default), and `meta`, a small JSON object the host sets (the city, the seed, the rules' version...).
- **Presence:** each person is a peer with a number (`id`, 1, 2, 3... in the order they first came,
  kept if they come back with their token), a name and a colour. Who is connected is sent as it
  changes.
- **The state channel:** a peer publishes its own entity's state, a small JSON object (at most 512
  bytes: position, heading, speed, a few flags), as often as 30 times a second (10 to 20 is the
  usual). The server relays each to the other peers at once, keeps only the last one (for those
  who join), and logs nothing. A state with numeric `x` and `y` is subject to **interest
  management**: a peer that subscribed to a circle (`sub`) receives only the states inside it.
- **The event channel:** reliable and ordered. Every event gets the room's next sequence number
  (`seq`) and the server's time (`ts`, milliseconds since 1970) and goes to everyone, its sender
  too, in that order. The room keeps its events (up to `keep`, 2,000 by default, at most 20,000,
  and 4 MB), so a peer that joins late or comes back gets them and can rebuild the shared state.
  The server adds its own events: `join` and `leave` (presence that matters to the game),
  `host` (the host changed), `claim` and `release` (below), `meta` (the host changed `meta`).
- **Claims:** `claim(resource)` asks for a named resource (an order on a board, a gate, a
  pickup): the first to ask gets it, and everyone hears it as a `claim` event in the stream; the
  others get a private `claimed` answer naming the owner. The owner (or the host) may `release`
  it. A peer that leaves for good releases its claims.
- **Time:** `ping`/`pong` give the server's clock; the library keeps the offset from the pongs
  with the shortest round trips.
- **Rooms the server holds:** a service of the server itself (Tabula's party logs, docs/TABULA.md)
  may open a room no peer hosts (`host` stays 0: nobody sends others away or changes `meta` but the
  server) and name event types only the server writes in it (Tabula's `tabula`). Peers join it
  with its code like any room; the server's own events come `from` 0. Rooms that games open are
  unchanged.

## Messages

JSON objects over the WebSocket, each with `t`.

From a browser:

| `t` | fields | |
|---|---|---|
| `hello` | `v` (1), `game` (letters, digits and `-`, at most 24), `room` (a code, or empty to open a room), `token` (8 to 64 letters and digits, the same for one person across reloads), `name` (at most 24), `color` (at most 16), and when opening: `meta` (an object, at most 4 KB), `cap`, `keep`; when coming back: `have` (the last `seq` it has) | joins or opens a room |
| `state` | `s` (an object, at most 512 bytes) | publishes this peer's state |
| `sub` | `x`, `y`, `r` (numbers); or none of them | receive only the states within `r` of (`x`, `y`); without them, all |
| `ev` | `type` (a word, at most 24), `data` (any JSON, at most 2 KB) | an ordered event |
| `claim` | `res` (at most 64 characters), `data` (optional, at most 2 KB) | asks for a resource |
| `release` | `res` | gives it back (its owner or the host) |
| `meta` | `meta` (an object, at most 4 KB) | the host changes the room's meta |
| `peer` | `name`, `color` | changes this peer's name or colour |
| `kick` | `id` | the host sends a peer away (its token may not come back) |
| `ping` | `c` (the browser's clock) | |
| `leave` | | leaves the room |

From the server:

| `t` | fields | |
|---|---|---|
| `welcome` | `room`, `game`, `you` (this peer's id), `host`, `now` (server ms), `meta`, `cap`, `keep`, `peers` ([{`id`, `name`, `color`, `on`, `s`}]), `claims` ({resource: owner}), `events` (those after `have` still kept, as `ev` messages), `first` (the oldest `seq` kept; `seq` + 1 when none is), `seq` (the last) | after `hello` |
| `state` | `id`, `s`, `ts` | another peer's state |
| `ev` | `seq`, `ts`, `from` (a peer id; 0 is the server), `type`, `data` | an ordered event (`claim` events carry `res` and `data` in `data`) |
| `claimed` | `res`, `owner` | your claim lost (or you already hold it: `owner` is you) |
| `presence` | `id`, `name`, `color`, `on` | someone came in, came back, dropped, or changed name or colour (leaving for good is the `leave` event) |
| `pong` | `c`, `s` | |
| `err` | `msg`, `code`, `re` (the `t` refused), `res` (when a claim was) | something refused (below) |

The events the server writes (`from`, `data`):

| `type` | `from` | `data` |
|---|---|---|
| `join` | the peer | `name`, `color`, `back` (true: this token was in the room before and had left) |
| `leave` | the peer | `why` (`left`, `gone` after the 30 seconds, `kicked`), `name` |
| `claim` | the claimant | `res`, `data` |
| `release` | who released it; 0 when its owner left | `res`, `owner` |
| `host` | 0 | `id` (the new host; 0 when nobody is left) |
| `meta` | the host | the new meta |

A peer's own `join` (and the `host` event when it becomes the host on coming in) reaches it in
its welcome; every other event reaches every peer connected, its sender too. Coming back within
the 30 seconds is not an event, only `presence`. Browsers may not send events of these types.

Refusals (`err.code`): `bad` (a malformed message), `version`, `no-room` (no such room, the wrong
game, or not in a room), `full`, `kicked` (also sent to the peer the host sends away), `limit`
(too many rooms opened from one connection, or claims held in a room), `server-full`, `rate`,
`size`, `host-only`, `no-claim`, `no-peer`, and two that end a connection's place in a room:
`replaced` (the same token said hello from another connection, which takes the peer over) and
`ended` (the room ended). Saying hello to another room leaves the current one.

## Limits

| | |
|---|---|
| a message | 16 KB |
| a state | 512 bytes (more: `size`), 30 a second (more are dropped quietly) |
| events, claims, releases, `meta`, `peer`, `kick` | 20 a second, 40 in a burst; `data` at most 2 KB |
| claims held in a room | 10,000 |
| messages waiting for a slow connection | 1,024: more and its states are dropped; an event that does not fit closes it (it comes back and catches up) |
| everything a connection sends | 80 messages a second, 160 in a burst (more: the connection is closed) |
| rooms a connection may open | 10 (none, and only one room to join, for a connection let in by a Tabula room ticket from a page not in `LIL_ORIGINS`: `forbidden`; docs/TABULA.md) |
| rooms | 2,000 in memory |
| people in a room | `cap`, 2 to 64 |
| events kept | `keep` (default 2,000, at most 20,000) and 4 MB |
| an empty room | ends after 15 minutes; any room after 24 hours |
| coming back | a dropped peer is `on: false` for 30 seconds, then it has left (a `leave` event, its claims released); with its token it comes back as the same peer, before or after |

## The browser library

`web/realtime/realtime.js` (copy it into a game, with a note of where it came from):

```js
import { Realtime } from './realtime.js';
const rt = new Realtime('wss://lilienstern.fantasymaps.org/rt', { game: 'rider', token, name: 'Anna', color: '#e05a3a' });
const w = await rt.join('');                       // open a room ('' or no code), or rt.join('K7Q2M') to join one
rt.on('event', (e) => apply(e));                   // every ordered event, in order, exactly once (also after a reconnect)
rt.on('state', (id, s) => {});                     // raw states (rt.sample() interpolates them)
rt.on('presence', (p) => {}); rt.on('host', (id) => {}); rt.on('lost', () => {}); rt.on('back', () => {});
rt.publish({ x, y, h, v });                        // throttled to opts.rate (default 10 a second)
rt.subscribe({ x, y, r: 500 });                    // or rt.subscribe(null)
const { ok, owner } = await rt.claim('order:42');  // first come wins
rt.release('order:42');
rt.send('deliver', { order: 42, q: 91 });          // an ordered event
rt.now();                                          // the server's clock, in ms
rt.sample(id, rt.now() - 100);                     // a peer's state 100 ms ago, x/y/h interpolated
rt.predict(s, ms);                                 // a state moved ahead along its heading and speed
rt.leave();
```

It reconnects by itself (backing off from half a second to ten), says hello again with its token
and the last `seq` it has, and hands on only the events it missed.

In full:

* `new Realtime(url, { game, token, name, color, rate = 10, meta, cap, keep })`: `token` defaults
  to a random one (`randomToken()` is exported; keep it, in `localStorage` say, to stay the same
  peer across reloads); `meta`, `cap` and `keep` are for opening a room.
* `await rt.join(code)` resolves to the welcome; it rejects with an `Error` whose `code` is the
  refusal's (`no-room`, `full`, `kicked`...) or `net` (the server could not be reached).
* `rt.on(name, fn)` returns a function that stops listening (`rt.off(name, fn)` too):
  `'welcome'` (w), `'event'` (e: `{seq, ts, from, type, data}`), `'state'` (id, s, ts),
  `'presence'` (the peer `{id, name, color, on, s}`; on a `leave` event the library also sends one
  with `on: false, gone: true`), `'host'` (id), `'claimed'` ({res, owner}), `'lost'` (),
  `'back'` (w), `'error'` (an `Error` with `code`, `re`, `res`), `'gap'` ({first, have}).
* `'event'` fires for every event exactly once, in `seq` order, the welcome's included, also
  across reconnects. Events wait until there is a listener, so listening after `await join()` misses
  nothing. `'gap'` fires, in its place among the events, when the server no longer has events this
  side never had (`first` > `have` + 1; a late joiner of a long room gets one too): the game
  rebuilds from the welcome and the events after.
* `rt.publish(s)` keeps the latest and sends at most `rate` a second; `rt.subscribe({x, y, r})` or
  `rt.subscribe(null)` (sent again after a reconnect).
* `await rt.claim(res, data)` resolves to `{ok, owner}`: by its own `claim` event (`ok: true`), by
  `claimed` (`ok: false`, or `true` if this peer already holds it), or by a refusal
  (`{ok: false, owner: 0, error}`). A claim made while disconnected is sent with the next welcome.
  `rt.release(res)`, `rt.send(type, data)`, and the host's `rt.setMeta(meta)` and `rt.kick(id)`,
  and `rt.rename(name, color)`, made while disconnected, are sent after the next welcome.
* `rt.now()`: the server's clock; it pings five times at connecting and every 3 seconds, and
  keeps the offset of the three shortest round trips of the last twenty (`rt.rtt`: the shortest).
* `rt.sample(id, t = rt.now() - 100)`: a peer's state at server time `t`, from the states received
  (stamped with the server's `ts`): `x`, `y` linear, `h` by the shorter way round, the other fields
  from the newer sample; past the last one, moved on by `predict` (or as it was going, without
  `h` and `v`) by at most 250 ms.
* `rt.predict(s, ms)`: `s` moved `ms` ahead along `h` (radians, 0 = +x, east; y grows north) at
  `v` (units a second).
* `rt.peers` (Map id → `{id, name, color, on, s}`), `rt.claims` (Map resource → owner), `rt.you`,
  `rt.host`, `rt.room`, `rt.meta`, `rt.seq`, `rt.connected`, `rt.traffic` (bytes and messages
  each way), `rt.leave()`.

`web/realtime/realtime.test.mjs` runs it against a server, `web/realtime/load.mjs` loads one:

```sh
LIL_ADDR=127.0.0.1:8099 LIL_DATA= LIL_ORIGINS='*' cargo run -p lilienstern-server &
RT_URL=ws://127.0.0.1:8099/rt node --test web/realtime/realtime.test.mjs
RT_URL=ws://127.0.0.1:8099/rt SECS=60 SUB=400 node web/realtime/load.mjs
```

## Measured

Twelve riders in one room, each publishing `{x, y, h, v, f}` ten times a second while riding
about a 2,000 × 2,000 city, with an order posted every 3 seconds that three riders race to claim
(and a delivery and a release later), for 60 seconds against a release build on a Xeon E5-2640
v4: each client received **about 10 kB a second** (112 messages: eleven riders' states, ~90
bytes each) and sent **0.65 kB a second**; the server used **5.6 % of one core** and about
**6 MB** of memory. With interest management (each rider subscribed to a circle of 400 around
itself, moved every second) each received **0.8 kB a second** (9 messages) and sent 0.7 kB, and
the server used **2.1 %** of a core. Bytes are message payloads: WebSocket framing adds 2 to 8
bytes a message, TLS and TCP more.
