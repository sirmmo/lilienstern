# Tabula: party logs on the game server

[Tabula](https://github.com/openfantasymap/table-protocol) is a shared table protocol for tabletop
groups: one append-only, hash-chained **party log** per group, which every app of the table (a
bastion, a character sheet, a transcriber, a virtual tabletop) reads and appends to, and a live
channel during play. Lilienstern's game server can be both: the **sequencer and home** of party
logs (plain HTTP under `/tabula/`, kept on disk) and their **live channel** (each party's realtime
room, `/rt`, game `tabula`). [OpenBastion](https://github.com/openfantasymap/openbastion) is its
first client.

It is off unless the server is started with `LIL_TABULA=on`; off, `/tabula/` answers 404 and
nothing else in the server changes. The code is `crates/lilienstern-tabula` (the logs, without a
network) and `crates/lilienstern-server/src/tabula.rs` (HTTP, tokens, the rooms). The protocol is
SPEC.md in table-protocol, §5 (the log), §7 (authority), §9 (transports), §10 (secrets) and §21
(adventures). The server takes **Tabula 0.2**: `tabula/0.1` entries exactly as before, and
`tabula/0.2` ones, which may cite adventure nodes (`refs`, `adv:<adventure>/<node>`) or be
`adventure.attach` and `adventure.mark` (below).

## What the server does

* **It sequences.** An appended entry gets its `seq` (1, 2, 3... with no gaps), `prev` (the hash
  of the entry before), `auth` (`by: "lilienstern"`, the caller's user and role, their seat, the
  time) and `hash` (SHA-256 of the entry's canonical JSON, RFC 8785: the same bytes as the
  reference library's `canonical.js`; `crates/lilienstern-tabula/tests/conformance.rs` checks them
  against the protocol's vectors). Appends are idempotent (an entry whose `id` is logged gives the
  logged entry back) and may name the head they expect (`ifHead`: 409 with the current head if the
  log moved on).
* **It checks**, in the protocol's order (SPEC §5.3): no sequencer fields from a sender; the
  envelope and its body against the protocol's JSON Schemas (copied into the crate, a validator
  ported from `reference/schema.js`); idempotency; `ifHead`; the sender's authority (§7.1: the
  master commits; players propose, withdraw their own proposals, commit their keys, notes and the
  self-service fields of their own sheet; only the master accepts, and only open proposals; nobody
  speaks for someone else; players commit their own seat's roll results and receipts and table chat, and propose `event.raise` only for effects on their own character, and `adventure.mark` only for their own seats); and what needs no system model: a resolution names an accepted
  declaration, an order or a report an attached holding, a patch the sheet's current revision
  (409 otherwise), a reveal its handout's commitment.
* **Adventures (SPEC §21, Tabula 0.2).** The master sends `adventure.attach` (players do not)
  and commits `adventure.mark`; a player proposes a mark whose `seats` name only their own seats.
  Whoever sends a mark, every seat in its `seats` must read it (`to` has `table` or `*`, or that
  `seat:<id>`): 403 `invalid` otherwise. References are folded by the clients, never by the
  server, which treats the two types as no-ops in its own slice of the table; a reader who may not
  see an entry gets its stub, without its `refs`.
* **It runs no system model and no holding engine.** The fold is the clients' (SPEC §11). The
  server keeps only what its checks need: the roster, published keys, open proposals, declared
  downtime, holdings and their owners, handouts and their senders, each seated character's
  revision.
* **It holds no sheets and keeps no plaintext secrets.** A player's patch on their own sheet is
  committed only on the paths the model's format lists as self-service (copied into the crate from
  the models); on a Roll20 sheet, whose attributes only a holder of the sheet can name, it is
  proposed. A handout addressed to some readers only (not `*` or `table`) must be sealed: the
  server stores ciphertext.
* **It announces.** Every appended entry goes into the party's realtime room as a `tabula` event
  from the server (`from` 0): `{seq, id, hash, entry}` when the entry is addressed to `*` or
  `table` and is at most 1,800 bytes, otherwise `{seq, id, hash}`, a pointer the reader fetches
  (and gets as it may see it). The room is one the server holds: no peer is its host (nobody sends
  others away or changes its meta) and only the server writes `tabula` events in it; everything
  else of the realtime rooms works as in docs/REALTIME.md (presence, `tabula-prov` events for
  offline entries, first-come claims: `seat:<id>`, `scribe`). A room ends as rooms do (after a
  day, or 15 minutes empty); the next `GET .../room` opens another.
* **It takes offline entries.** `POST .../log/batch` (the master's) takes entries made while the
  server could not be reached, each signed (ES256) by a device key its sender published in the
  log, each checked as a fresh append and logged with `auth.provisional: true`; one that no longer
  holds becomes a `reject` (`conflict`) in the server's own voice (SPEC §9.4).

## Identity

Callers send the OIDC bearer tokens of AOTM's identity provider (Zitadel), as they do to AOTM:
the server verifies the signature (RS256 or ES256) with the issuer's keys (its JWKS, fetched and
kept for an hour, and fetched again, at most once a minute, for a key it does not know), the
issuer, the audience (when audiences are set) and the expiry (30 seconds of leeway). The user is
the token's `preferred_username` (else `email`, else `sub`): AOTM's `Agent.owner`.

`LIL_TABULA_DEV_UNSIGNED=1` takes unsigned tokens (`alg: none`) at their word, for test stacks
and the tests; it is off unless set to exactly `1`, the server warns when it starts with it, and
`/health?json` shows `"auth": "dev-unsigned"`. Never in production.

## The roster

Who is master and who sits in which seat is the master's to say, and the server states it in the
log, so that clients take seats from the log alone (SPEC §6, `party.sync`):

1. **A party is created** by a signed-in user, who is its master (first come: a party id, given or
   made up, cannot be taken twice). The first entry is a `party.sync` stating the party (name,
   system model, ruleset, world) and its master.
2. **The master invites**: each invitation is for one seat (`s1`, `s2`... or a name), one-time,
   with an expiry (a week by default, at most 30 days); its code `<party>~<secret>` is shown once,
   and the server keeps only its hash.
3. **A player takes the seat** with the code and their character (`{id, format, rev, name}`); a
   player may change the character in their seat, or leave it; the master may free any seat.
4. Every change appends a `party.sync` in the server's voice (`from.role: "aotm"`,
   `auth.by: "lilienstern"`), with each character's current revision.

When AOTM has its Tabula endpoints, a party can be mirrored into AOTM or moved there
(table-protocol, integrations/aotm.md); a server could also read a roster from AOTM's
`/parties/{id}` with the user's token. Neither is built yet.

## Requests

All JSON, under `/tabula`, with `Authorization: Bearer <token>`. Errors are `{code, why}`.

| | |
|---|---|
| `GET /tabula/me` | `{user}` |
| `POST /tabula/parties` | `{name, model, ruleset, world?, id?}` → 201 `{party, entry}` |
| `GET /tabula/parties[?mine=1][&role=master\|player]` | the caller's parties → `{user, parties: [{id, name, model, ruleset, world, role: master \| player, seats, master, players, created, rev, last}]}`, newest first (below) |
| `GET /tabula/parties/{pid}` | members: `{id, name, model, ruleset, world, master, seats, rev, head, room, sequencer, you: {user, role, seats}, invites}` |
| `GET /tabula/parties/{pid}/log?after=N&limit=L` | `{head, rev, entries}` (at most 1,000 a page; stubs `{redacted, seq, id, prev, hash}` for what the caller may not read, SPEC §8) |
| `GET /tabula/parties/{pid}/entries/{seq}` | one entry (a room event's pointer) |
| `POST /tabula/parties/{pid}/log` | `{entry, ifHead?}` → 201 `{entry}`; 200 `{entry, duplicate}`; 400, 403, 409 `{code, why, head?, rev?}`, 413, 422 |
| `POST /tabula/parties/{pid}/log/batch` | (master) `{entries}` → `{results: [{id, status: appended \| duplicate \| conflict \| refused, seq?, reject?}], head, rev}` |
| `POST /tabula/parties/{pid}/invites` | (master) `{seat?, ttl?}` → 201 `{seat, invite, expires}` |
| `POST /tabula/parties/{pid}/seats` | `{invite, character}` → 201 `{seat, party}` |
| `PUT /tabula/parties/{pid}/seats/{seat}` | `{character}` → `{entry}` (the seat's player or the master) |
| `DELETE /tabula/parties/{pid}/seats/{seat}` | → `{entry}` (the seat's player or the master) |
| `GET /tabula/parties/{pid}/room` | members: `{room, game: "tabula"}`, a room the server holds; with `LIL_TABULA_ANY_ORIGIN=on` also `ticket` (below) |
| `POST /tabula/parties/{pid}/apps` | (master) `{app, scope?, ttl?, label?}` → 201 `{id, app, scope, expires, label?, token}`: an app token (below) |
| `DELETE /tabula/parties/{pid}/apps/{id}` | (master) → `{revoked}`: the token stops working at once |
| `OPTIONS` | a browser's preflight |

`GET /tabula/parties` lists the parties where the caller is the master or holds a seat, for
pickers such as Tabula for Foundry's "Link a party" and the log viewer: `seats` are the caller's
own (empty for the master), `players` how many seats are taken, `world` null when there is none,
`rev` how many entries the log has and `last` when the sequencer logged the last one (`auth.at`,
null for an empty log), newest `created` first (then by id), at most 200. It reads the rosters
(`party.json`, or the live roster of a party in memory) and, for each party it lists, only the last
line of its `log.jsonl` (read from the end of the file), never a whole log, and loads no party.
`rev` and `last` say that the table was active, not what happened: a player learns no more than
the stubs of a log read would tell them. `mine=1` means the same: nobody lists other
people's parties; `role=master` or `role=player` keeps one kind (another value is a 400). It
counts as one read under the limits below; an app token is refused (403).

Pages from `LIL_ORIGINS` get CORS headers; a request whose `Origin` is not among them is refused
(403). Requests without an `Origin` (servers, scripts) are taken on their token alone.

**Pages from anywhere** (`LIL_TABULA_ANY_ORIGIN=on`, on in the stack). A Tabula client may run on
a page whose origin nobody can list in advance: a Foundry VTT server, self-hosted at any address,
with the Tabula for Foundry VTT module. With the switch on:

* `/tabula/...` answers pages from **any origin**, with CORS headers for that origin (never
  `Access-Control-Allow-Credentials`: callers send bearer tokens, not cookies, so a page
  elsewhere can do nothing its user's token could not; there is no ambient authority to
  forge, hence no CSRF). The preflight (`OPTIONS`) answers for any origin. A request from an
  unlisted origin **without a valid token is refused with 401** before any route runs; with
  one, it is any signed-in call, under the same per-user limits (below).
* A **party's room** takes a page from any origin that brings the room's **ticket**: `GET
  .../room` (which only a user at the table gets) adds `ticket`, 32 letters and digits, good
  for a day (a room's longest life), the same one again while it has more than an hour left.
  The page connects to `/rt?ticket=<ticket>` (browsers cannot put a token in a WebSocket's
  headers, and a ticket names one room for one day where a token would be the user's whole
  identity); that connection may join that room only (it opens none and joins no other). When
  the room ends, the next `GET .../room` gives the new room and its ticket.
* **Everything else keeps `LIL_ORIGINS`**: the stats, the scores, every game's lockstep and
  realtime rooms (a connection from an unlisted page without a ticket is refused at the door,
  403, as before). Listed pages need no ticket.

Off (the default in the code), an unlisted origin is refused as described above. The server's
tests (`crates/lilienstern-server/src/origin_tests.rs`) check both ways.

The browser and Node client is `reference/lilienstern.js` in table-protocol (`LiliensternTable`).

## The log viewer

`https://<server>/tabula/log/` is a page, served by the server itself whenever Tabula is on, where
anyone at a table reads its party log (crates/lilienstern-server/viewer/, embedded in the binary;
the routes are in `src/viewer.rs`). It is a client like any other: it signs in, calls the
routes above with the user's token, and shows what they give. **Visibility is the server's**:
the master sees every entry, a player sees what is for everyone, the table, their seat, or sent
by them, and the rest as hidden entries (stubs).

* **Sign-in.** With AOTM's identity provider: authorization code with PKCE, the page itself being
  the redirect URI (`https://<server>/tabula/log/`, which must be registered for the client), or
  a code approved on another device (the device authorization grant). The ID token is the bearer;
  it and the refresh token (scope `offline_access`) are kept in `sessionStorage` (this tab only).
  The client id is `LIL_TABULA_VIEWER_CLIENT`, or the first of `LIL_TABULA_AUDIENCES`, or AOTM's
  frontend's (`336784454796257311`). A server started with `LIL_TABULA_DEV_UNSIGNED=1` also
  offers a dev sign-in (an unsigned token made in the page); `config.json` says `dev: false`
  everywhere else, and such a server refuses unsigned tokens anyway.
* **Your parties**: `GET /tabula/parties` (name, system model, role, seats, entries, last activity).
* **A party's log** as a timeline, newest or oldest first, in pages of 500 entries (`after` and
  `limit`; the newest first, older ones on request) drawn 80 at a time as the reader scrolls. Each
  entry in plain words by type (party.sync as roster changes, rolls with their results, proposals
  with their accept or refusal, transfers, sheet changes, sealed handouts as "sealed for …" (the
  page never decrypts; a later reveal is checked against the commitment), time with the
  calendar, holding reports, the scribe's transcript as dialogue, sessions, receipts and keys
  collapsed, chat), with who sent it, when, its `seq`, its recipients and its raw JSON. Filters by
  kind, by who (the sender, or the seat and character it is about) and by session; a search.
  English and Italian (the browser's, or chosen); light and dark.
* **Verify the chain** loads the whole log and recomputes every hash in the browser with the
  protocol's canonical hashing (`viewer/tabula-hash.js`, vendored from table-protocol's
  `reference/canonical.js` and `envelope.js`), through the stubs by their links, and checks that
  it ends at the server's head.
* **Export** the visible entries (after the filters) as JSON lines, or as a Markdown chronicle
  grouped by session, with the transcript as dialogue.

| Route | |
|---|---|
| `GET /tabula/log` | 301 to `/tabula/log/` (with the query: a sign-in's code) |
| `GET /tabula/log/` | the page, also the OIDC redirect URI |
| `GET /tabula/log/{viewer.js, render.js, auth.js, i18n.js, tabula-hash.js, viewer.css}` | its files |
| `GET /tabula/log/config.json` | `{issuer, clientId, dev}` |

Every answer carries `Content-Security-Policy: default-src 'none'; script-src 'self'; style-src
'self'; img-src 'self' data:; connect-src 'self' <issuer>; form-action 'none'; base-uri 'none';
frame-ancestors 'none'`, `Referrer-Policy: no-referrer` (the redirect brings a code in the
address), `X-Frame-Options: DENY`, `Cross-Origin-Opener-Policy: same-origin` and `nosniff`; files
are `Cache-Control: no-cache` with an ETag (a 304 when unchanged), `config.json` `no-store`. A page
on the server's own origin is always let call `/tabula/` (its `Origin` is the scheme and `Host` of
the request), also with `LIL_TABULA_ANY_ORIGIN=off`.

**Not built: a server-wide history for administrators.** A later option: an admin list of every
party on the server (and reading any log in full), for users named in a separate allow-list
(`LIL_TABULA_ADMINS`), never derived from table roles.

## World rooms: tables meeting in a shared world

`ofm-shared-world` (the Foundry module) lets tables in different Foundry worlds share one
OpenFantasyMap world: each table's tokens show to the others as ghosts, and changes to the world
(a door opened, walls blown up) reach every table. With `LIL_WORLD_ROOMS=on`:

| Route | Who | |
|---|---|---|
| `GET /tabula/worlds/{world}/room[?area=…]` | any signed-in user (not an app token) | `{room, game: "ofm-world", world, area}`, and `ticket` with `LIL_TABULA_ANY_ORIGIN=on` |

* `{world}` is a slug of the OpenFantasyMap catalogue (letters, digits, `-`, `_`, at most 64);
  `area` (optional, at most 32, also `/`) splits a big world into rooms: a tile `z/x/y`, a region.
* Every caller asking for the same world and area gets the same room: a realtime room
  (docs/REALTIME.md) **the server holds** (no host, cap 64). The ticket, one per user and room for
  a day, lets a page from any origin join that room only, as for a party's room.
* What goes on in it is the tables' business (the shapes are in the table protocol's
  `integrations/shared-world.md`): token positions on the state channel (`x`/`y` in the world's
  metres, so interest circles work), world changes and turns as ordered events, turns opened and
  closed with claims. The server writes nothing in it.
* At most 256 world rooms at once. Like every realtime room, it lives in memory: an empty room
  ends after 15 minutes, any room after a day, and the next `GET` opens a new one.

## App tokens: a scribe writes transcripts for one party

A service that works for the table without anyone's own session (the scribe, which transcribes
the table's talk: openfantasymap/scribe, table-protocol's integrations/ttt.md) gets an **app
token** from the master. It is the master's grant to one app, for one party:

* **Made by the master**: `POST /tabula/parties/{pid}/apps {"app": "scribe", "scope":
  ["transcript:write", "context:read"], "ttl": 43200, "label": "Thursday table"}`. `app` is the
  app's name (lower-case letters, digits, `.` and `-`), which its entries must carry as
  `from.app`; `scope` defaults to both scopes; `ttl` is in seconds (default 12 hours, from a
  minute to 30 days). The answer holds the **token**, `lilapp.<party>.<id>.<secret>` (a 32-letter
  secret), shown once: the server keeps only the secret's SHA-256 in `party.json`. A party has at
  most 16 live tokens. The master's `GET /tabula/parties/{pid}` lists them (`apps`: id, app,
  scope, expiry, label; never the secret); `DELETE .../apps/{id}` revokes one at once.
* **Used as a bearer token**: `Authorization: Bearer lilapp.…`. The server tells it from an OIDC
  token by its prefix and checks it against the party it names (never the identity provider).
  It works on that party's routes only (`/tabula/parties/<its party>/…`); from any origin when
  `LIL_TABULA_ANY_ORIGIN` is on, like a user's token; it joins no realtime room. It has its own
  rate limits (as a user's).
* **What it may do**, by scope (SPEC §7.1, §8):
  * `context:read`: `GET` the party (the roster: seats, characters' names, for the speakers'
    labels; `you.role` is `app`), its log and single entries. It reads in full what everyone
    reads (`*`), the table's `party.sync`, `session.*` and `key.publish`, and its own entries;
    everything else is a stub.
  * `transcript:write`: `POST .../log` of `transcript.segment` and `transcript.suggest` only,
    `mode: commit`, `from: {role: "app", app: <its app>}` (no user, seat or holding: it speaks
    for nobody), addressed to `master`, `table` or seats that exist at the table (never `*`:
    observers do not read the table's talk), and a segment's `speaker.seat` must be a seat of
    the table. The sequencer writes `auth: {role: "app", user: "app:<id>"}`. Appends are
    idempotent as always, so a scribe may retry.
* **Not**: invitations, seats, accepts, any other type, other parties, offline uploads, the room.
  No signed-in user can pass for an app: usernames that begin with `app:` have no role at any
  table.

Players' listening devices (the scribe's `/listen`, integrations/ttt.md) need nothing new here:
a device proves its seat with its user's own token, which the scribe checks with `GET
/tabula/parties/{pid}` (`you.role`, `you.seats`), or with a link the scribe signed itself.

## Limits

| | |
|---|---|
| a request body | 256 KB |
| an entry (canonical JSON) | 64 KB |
| a party's log | 50,000 entries and 64 MB |
| an offline upload | 200 entries |
| seats; open invitations; app tokens | 64; 64; 16 |
| each user | 20 reads a second (120 in a burst), 10 writes a second (60 in a burst), 10 new parties a day |
| parties | 50,000 on a server; 2,000 in memory (the least recently used go back to disk; a party nobody used for an hour leaves memory) |
| a room event | 2 KB (entries over 1,800 bytes go as pointers) |

## On disk

With `LIL_DATA` set, under `<LIL_DATA>/tabula/<party>/`: `party.json` (the roster; invitations
by hash), `log.jsonl` (the sequenced entries, one canonical JSON line each, appended as they come).
A party's log is checked when it is read back: the lines must parse and chain; a line cut short by
a crash of the machine (the last) is cut off. Party logs are never pruned (the rooms' two-week
pruning does not reach into `tabula/`). Without `LIL_DATA`, parties live in memory only.

## Health

`/health` answers `ok` (and `tabula: on` when it is served); `/health?json` (or an `Accept` of
JSON) gives `{ok, tabula: {enabled, auth, issuer, jwks: {keys, age, error}, parties,
parties_in_memory, persistent, parties_created, appends, reads, refused, limited}}`. The stats
page's `/stats.json` has the same `tabula` field.

## Settings

| | |
|---|---|
| `LIL_TABULA` | `on` to serve Tabula (default off) |
| `LIL_TABULA_ISSUER` | the tokens' issuer (default `https://auth.fantasymaps.org`) |
| `LIL_TABULA_AUDIENCES` | accepted audiences, comma-separated: the OIDC client ids of the apps (empty: not checked, as AOTM does) |
| `LIL_TABULA_JWKS` | the issuer's keys (default `<issuer>/oauth/v2/keys`, Zitadel's) |
| `LIL_TABULA_DEV_UNSIGNED` | `1`: unsigned tokens taken at their word. Test stacks only |
| `LIL_TABULA_ANY_ORIGIN` | `on`: `/tabula/` and Tabula's party rooms take pages from any origin, with a token or a room ticket (default off; on in the stack) |
| `LIL_TABULA_VIEWER_CLIENT` | the OIDC client id the log viewer signs in with (default the first of `LIL_TABULA_AUDIENCES`, else `336784454796257311`) |
| `LIL_WORLD_ROOMS` | `on`: `GET /tabula/worlds/{world}/room` gives signed-in users a shared OpenFantasyMap world's room (default off; off in the stack until ofm-shared-world uses it) |

## Tests

```sh
cargo test -p lilienstern-tabula -p lilienstern-realtime -p lilienstern-server
TABULA_DIR=/path/to/table-protocol cargo test -p lilienstern-tabula --test conformance   # against a checkout
```

`crates/lilienstern-tabula/src/tests.rs` plays a downtime through the routes (seats, appends,
authority, proposals and accepts, visibility and stubs, idempotency, `ifHead`, offline uploads
with a conflict, logs that survive a restart and a line cut short, rate limits, app tokens:
what they write and read, their party only, expiry, revocation, a restart);
`tests/conformance.rs` checks the envelope vectors, that every example log of the protocol chains
with this crate's hashes and ends at its replay vector's head, that the server's authority
admits every entry the example tables' masters and players sent, and the same for the 0.2
adventure evening (`vectors/adventure/`, 0.1 and 0.2 entries in one chain). table-protocol's
`test/lilienstern.test.mjs` runs its client against a real server (started and stopped by its
PID), restart included.
