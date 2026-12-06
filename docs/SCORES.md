# Scores

Small leaderboards for the games' daily challenges, on the game server's own port (plain HTTP,
beside the stats page): the first is [Rider](https://ingmmo.com/rider/)'s day's challenge. The
code is `crates/lilienstern-server/src/scores.rs`.

The server runs no game, so it cannot check a score: it keeps the numbers within bounds, one line
a player a board, and the traffic within limits. A score on a board is a player's claim, as on any
arcade cabinet's high-score table. Scores are opt-in in the games: nothing is sent unless the
player turned it on and chose a name.

## Requests

| | |
|---|---|
| `GET /scores/<game>/<board>` | `{board, top: [{name, score, n}], count}`: the best 20 and how many there are |
| `POST /scores/<game>/<board>` | body `{name, score, n, token}` (JSON, at most 1 KB): answers `{ok, rank, count, best}` |
| `OPTIONS /scores/<game>/<board>` | a browser's preflight |

`game` and `board` are lowercase letters, digits and `-` (at most 24 and 40 characters): Rider's
boards are `daily-YYYYMMDD`. A board appears with its first score.

- `name`: at most 20 characters, control characters removed and spaces collapsed;
- `score`: a whole number from 0 to 10,000,000; `n`: the deliveries (or anything a game counts), at
  most 10,000;
- `token`: 8 to 64 letters and digits, the same for one player (a browser keeps a random one). A
  board keeps one line a token, its best score (a worse one only changes the name); only a hash of
  the token is kept, and it is never shown.

Pages from the origins allowed to connect (`LIL_ORIGINS`) get CORS headers; others get none (their
browsers refuse the answer).

Refusals answer `{error}` with a status: `404 no-board` (a bad name), `400 name|score|n|token|json`,
`413 size` (no body or one over 1 KB), `429 rate`, `405 method`.

## Limits

| | |
|---|---|
| posts from one address | 6 a minute (behind a proxy: the last `X-Forwarded-For`) |
| posts from everyone | 600 a minute |
| scores kept a board | 500, the best |
| boards in memory | 1,000 (the least recently used go back to disk) |
| a board untouched | forgotten after 30 days |

With `LIL_DATA` set, boards are kept in `<data>/scores/<game>--<board>.json` (written on each
change, atomically); with it empty, in memory only. The stats page's numbers (`/stats.json`) have
`scores: {boards, entries}`.

## Try it

```sh
LIL_ADDR=127.0.0.1:8099 LIL_DATA= LIL_ORIGINS='*' cargo run -p lilienstern-server &
curl -X POST -H 'Content-Type: application/json' -d '{"name":"Anna","score":4520,"n":9,"token":"abcd1234efgh"}' http://127.0.0.1:8099/scores/rider/daily-20261206
curl http://127.0.0.1:8099/scores/rider/daily-20261206
```
