# Deploying Tabula on lilienstern.fantasymaps.org

What changes when the server with Tabula's party logs (docs/TABULA.md) is deployed, how to
deploy it with as little disruption as possible, how to check it, and how to roll back.

At the time of writing, production runs **`lilienstern-server:dc2122d`** (the Swarm service
`lilienstern_server`, stack `lilienstern`), with `LIL_DATA`, `LIL_ORIGINS` and `LIL_VERSION` set.
Check it again before deploying (step 1).

## What changes

* **New code**, all of it off unless `LIL_TABULA=on`: the crate `lilienstern-tabula`, `/tabula/`
  on the server's port, and a kind of realtime room the server holds itself (for Tabula only;
  the rooms games open behave as before). `/health` still answers `ok` on its first line (it adds a
  line `tabula: on`); `/health?json` and `/stats.json` gain a `tabula` field.
* **New dependencies** (fetched by the image build): `sha2`, `p256`, `rsa`, `base64`, `regex`,
  `getrandom`, and `ureq` with rustls (and `ring`, which compiles C: the build image has a
  compiler) to fetch the issuer's keys.
* **New data**: `/data/tabula/<party>/party.json` and `log.jsonl` in the existing `data` volume.
  They are never pruned (the rooms' two-week pruning does not reach into `tabula/`).
* **Outgoing HTTPS** from the container to `https://auth.fantasymaps.org/oauth/v2/keys` (the
  Zitadel JWKS), at most once an hour, or once a minute for an unknown key.
* **The stack** (`deploy/server/stack.yml`, already committed):

| Variable | Before | After |
|---|---|---|
| `LIL_ORIGINS` | `https://ingmmo.com,http://localhost,http://127.0.0.1,https://*.builds.wavedashcdn.com,https://*.itch.zone` | the same with **`https://www.fantasymaps.org`** (OpenBastion: its online party and Tabula) |
| `LIL_TABULA` | — | `${LIL_TABULA:-on}` (deploy with `LIL_TABULA=off` to keep it off) |
| `LIL_TABULA_ISSUER` | — | `https://auth.fantasymaps.org` |
| `LIL_TABULA_AUDIENCES` | — | `${LIL_TABULA_AUDIENCES:-336784454796257311}` (AOTM frontend's client id, AOTM's own default) |
| `LIL_TABULA_ANY_ORIGIN` | — | `${LIL_TABULA_ANY_ORIGIN:-on}`: Tabula's routes and party rooms take pages from any origin with a token (or a room ticket); every other route and every game's room keeps `LIL_ORIGINS`. For Tabula for Foundry VTT, whose servers live anywhere (docs/TABULA.md, "Pages from anywhere"). Deploy with `LIL_TABULA_ANY_ORIGIN=off` to keep the allowlist for Tabula too |

`LIL_TABULA_DEV_UNSIGNED` is **not** in the stack and must never be: it takes unsigned tokens at
their word. The server prints a warning when it starts with it, and `/health?json` shows
`"auth": "dev-unsigned"`; check that it says `"oidc"` (step 5).

### Since a0e328b: app tokens (the scribe)

The commit after `a0e328b` adds **app tokens** (docs/TABULA.md, "App tokens"): the master makes
one for the scribe (`POST /tabula/parties/{pid}/apps`), which then appends `transcript.segment`
and `transcript.suggest` entries to that party only, in its own name. With it:

* `party.json` gains an `apps` list (each token's id, app, scope, expiry and the secret's
  SHA-256). An older server ignores the field, but **would drop it the next time it saves the
  roster**: after a rollback, app tokens made meanwhile stop working (make new ones).
* The `transcript.segment` schema takes `speaker.attribution`, `speaker.confidence`, `source`
  and `overlap`, and `session.start`'s `transcript` takes `listen` (table-protocol, same day). An
  older server refuses entries that use them (422): deploy this before the scribe writes to it.
* Nothing changes in the stack: no new variable. A bearer token starting with `lilapp.` is
  checked against the party it names and never sent to Zitadel.

Check after deploying, with a master's token (`$TOKEN`) and one of their parties (`$PID`):

```sh
B=https://lilienstern.fantasymaps.org/tabula/parties/$PID
APP=$(curl -s -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"app":"scribe","ttl":600,"label":"deploy check"}' $B/apps | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d["id"], d["token"])')
set -- $APP
curl -s -H "Authorization: Bearer $2" $B | python3 -c 'import json,sys; print(json.load(sys.stdin)["you"])'   # {"role": "app", ...}
curl -s -o /dev/null -w '%{http_code}\n' -H "Authorization: Bearer $2" $B/room    # 403: apps join no room
curl -s -X DELETE -H "Authorization: Bearer $TOKEN" $B/apps/$1                   # {"revoked": ...}
curl -s -o /dev/null -w '%{http_code}\n' -H "Authorization: Bearer $2" $B          # 401
```

### The log viewer at /tabula/log/

The next commit adds a page where anyone at a table reads its party log (docs/TABULA.md, "The log
viewer"), served by the server itself, embedded in the binary:

* **New routes**: `GET /tabula/log/` (the page), its scripts and styles, and `GET
  /tabula/log/config.json`. Nothing else is served from `/tabula/log/`; the API routes are
  unchanged. Answers carry a strict CSP (this origin's scripts and styles only; fetches to this
  origin and `https://auth.fantasymaps.org`), `Referrer-Policy: no-referrer` and `X-Frame-Options:
  DENY`.
* **`GET /tabula/parties`** gains two fields per party, `rev` and `last` (the last entry's
  `auth.at`), read from the end of each listed party's `log.jsonl`. Additive: Tabula for Foundry's
  picker ignores them.
* **A page on the server's own origin** may call `/tabula/` (it would have been let in anyway
  with `LIL_TABULA_ANY_ORIGIN=on`, which the stack has).
* **New, optional setting** `LIL_TABULA_VIEWER_CLIENT`: the client id the page signs in with. Not
  in the stack: the default is the first of `LIL_TABULA_AUDIENCES`, AOTM's `336784454796257311`.
* **Before it can sign anyone in, in Zitadel** (project of AOTM, application client id
  `336784454796257311`, the public user-agent client with PKCE):
  1. add the redirect URI **`https://lilienstern.fantasymaps.org/tabula/log/`** (exactly, with the
     final slash);
  2. keep the grant types **Authorization Code** (for "Sign in"), **Device Code** (for "Sign in
     with a code") and **Refresh Token** (so a sign-in outlives the ID token) ticked.
  No post-logout URI is needed: "Sign out" forgets the tokens in the tab, it does not end the
  Zitadel session.

Check after deploying:

```sh
curl -s https://lilienstern.fantasymaps.org/tabula/log/config.json   # {"clientId":"336784454796257311","dev":false,"issuer":"https://auth.fantasymaps.org"}
curl -s -o /dev/null -w '%{http_code} %{redirect_url}\n' https://lilienstern.fantasymaps.org/tabula/log   # 301 .../tabula/log/
curl -s -D - -o /dev/null https://lilienstern.fantasymaps.org/tabula/log/ | grep -i -E 'content-security|referrer|etag'
curl -s -H "Authorization: Bearer $TOKEN" https://lilienstern.fantasymaps.org/tabula/parties | python3 -c 'import json,sys; [print(p["id"], p["rev"], p["last"]) for p in json.load(sys.stdin)["parties"]]'
```

`"dev": false` is required: `true` means the server takes unsigned tokens (it would also show the
warning of step 4). Then open https://lilienstern.fantasymaps.org/tabula/log/, sign in, open a
party, and press "Verify the chain".

### Tabula 0.2: adventure references

The commit `Tabula 0.2` (branch `tabula-0.2`) makes the server take table-protocol's Tabula 0.2
(SPEC §21, "Adventures"): entries with `v: "tabula/0.2"` that cite adventure nodes on the envelope
(`refs`), and the types `adventure.attach` and `adventure.mark`.

* **Nothing changes for 0.1.** `tabula/0.1` entries validate, sequence and hash exactly as before
  (the conformance vectors and replay logs are unchanged); the server's own `party.sync` stays
  0.1. A 0.1 entry with `refs` or of an `adventure.*` type is refused (422 `schema`), as the spec
  says.
* **New authority**: the master attaches and marks; a player only proposes a mark for their own
  seats; a mark whose `seats` do not all read it is refused for anyone (403 `invalid`).
* **Logs**: 0.2 entries land in the same `log.jsonl`. **After a rollback**, an older server still
  reads and serves a log that holds them (it never re-validates logged entries: it folds unknown
  types as no-ops), but refuses new 0.2 entries again (422), and clients fall back to keeping
  marks locally (SPEC §21.6).
* Nothing changes in the stack: no new variable, no new route.

Check after deploying, with a master's token (`$TOKEN`) and one of their parties (`$PID`):

```sh
curl -s -o /dev/null -w '%{http_code}\n' -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d "{\"entry\":{\"v\":\"tabula/0.2\",\"id\":\"deploy-check-$(date +%s)\",\"party\":\"$PID\",\"type\":\"adventure.mark\",\"mode\":\"commit\",\"from\":{\"role\":\"master\",\"user\":\"$USER_ID\"},\"to\":[\"master\"],\"at\":{\"real\":\"$(date -u +%Y-%m-%dT%H:%M:%S.000Z)\"},\"body\":{\"refs\":[\"adv:deploy-check/n\"],\"state\":\"seen\",\"why\":\"deploy check\"}}}" \
  https://lilienstern.fantasymaps.org/tabula/parties/$PID/log    # 201 (422 on the old server)
```

(`$USER_ID` is the `user` of `GET /tabula/me`. The mark is to `master` only, so the players see a
stub; it stays in the log, as every entry does.)

## Disruption

A redeploy restarts the one replica (a few seconds): lockstep games survive (they are on disk);
browsers reconnect by themselves. **Realtime rooms are in memory only, so a restart ends them**:
Rider races and OpenBastion's online rooms under way at that moment stop (their players open a
new room; an OpenBastion DM's save keeps the bastion). Deploy when `/stats.json` shows no
realtime rooms (or few), at night.

## Steps

Run on the Swarm manager, from the repository at the commit to deploy (`git log -1`).

1. **Note what runs now** (the rollback target):

   ```sh
   docker service inspect lilienstern_server --format '{{.Spec.TaskTemplate.ContainerSpec.Image}}'
   # lilienstern-server:dc2122d
   ```

2. **Look at the traffic** and wait for a quiet moment:

   ```sh
   curl -s https://lilienstern.fantasymaps.org/stats.json | python3 -c 'import json,sys; d=json.load(sys.stdin); print("lockstep", d["rooms"]["under_way"], "realtime", d["realtime"]["rooms"], "connections", d["rooms"]["connections"] + d["realtime"]["connections"])'
   ```

3. **Build and deploy** (the script builds the image, tags it with the commit, and deploys the
   stack; if the build fails, nothing is deployed):

   ```sh
   cd /srv/lilienstern && git status --short crates   # nothing: the tag would say -dirty otherwise
   sh tools/deploy-server.sh                           # or: LIL_TABULA=off sh tools/deploy-server.sh
   ```

4. **Watch it come up**:

   ```sh
   docker service ps lilienstern_server --no-trunc | head -3
   docker service logs --since 5m lilienstern_server 2>&1 | grep -E 'tabula|lilienstern-server on'
   # tabula: on; party logs in /data/tabula; tokens from https://auth.fantasymaps.org (audiences: 336784454796257311)
   # lilienstern-server on 0.0.0.0:8080; rooms in /data; pages from https://ingmmo.com,https://www.fantasymaps.org,...
   ```

   There must be no line with `WARNING: LIL_TABULA_DEV_UNSIGNED`.

5. **Check it**:

   ```sh
   curl -s https://lilienstern.fantasymaps.org/health                 # ok / tabula: on
   curl -s 'https://lilienstern.fantasymaps.org/health?json'          # "auth":"oidc", "enabled":true
   curl -s -o /dev/null -w '%{http_code}\n' https://lilienstern.fantasymaps.org/tabula/me     # 401: a token is needed
   curl -s -o /dev/null -w '%{http_code}\n' -H 'Origin: https://evil.example' https://lilienstern.fantasymaps.org/tabula/me   # 401 (403 with LIL_TABULA_ANY_ORIGIN=off)
   curl -s -i -X OPTIONS -H 'Origin: https://foundry.example' https://lilienstern.fantasymaps.org/tabula/me | grep -i access-control-allow-origin   # the same origin back (none with the switch off)
   curl -s -o /dev/null -w '%{http_code}\n' -H 'Origin: https://evil.example' https://lilienstern.fantasymaps.org/scores/rider/best   # 200 but no CORS header: other routes keep the allowlist
   curl -s -i -X OPTIONS -H 'Origin: https://www.fantasymaps.org' https://lilienstern.fantasymaps.org/tabula/me | grep -i access-control-allow-origin
   # The games still work: open a Marches or Italia room, and Rider (a realtime room).
   ```

   With a real token (from AOTM's frontend, say, in the browser's dev tools):

   ```sh
   curl -s -H "Authorization: Bearer $TOKEN" https://lilienstern.fantasymaps.org/tabula/me   # {"user":"<your username>"}
   curl -s -H 'Origin: https://foundry.example' -H "Authorization: Bearer $TOKEN" https://lilienstern.fantasymaps.org/tabula/me   # the same, from any page
   curl -s 'https://lilienstern.fantasymaps.org/health?json' | grep -o '"jwks":{[^}]*}'       # keys > 0 after the first token
   ```

   Zitadel's JWKS answered `{"keys":[]}` when this was written (keys appear when tokens are
   signed); the server fetches it again, at most once a minute, when a token names a key it does
   not have.

## Rolling back

The previous image stays on the host (tags are commits). Either of:

```sh
docker service rollback lilienstern_server                  # the service's previous spec: image and environment
# or, to a named image, keeping the new stack's environment:
docker service update --image lilienstern-server:dc2122d lilienstern_server
```

To keep the new image but switch Tabula off: `LIL_TABULA=off sh tools/deploy-server.sh` (or
`docker service update --env-add LIL_TABULA=off lilienstern_server`). Party logs stay in
`/data/tabula` either way; an older server ignores the folder (its pruning does not delete
folders), and a newer one picks the logs up again.

## Afterwards

* **Sign-in for OpenBastion**: OpenBastion's "Connect to a Tabula table" takes an OIDC token.
  Either add OpenBastion's callback (`https://www.fantasymaps.org/openbastion/oidc-callback.html`)
  as a redirect URI of AOTM's Zitadel application (client id `336784454796257311`, already among
  the audiences), or create an application for OpenBastion in Zitadel (user agent, PKCE, the same
  redirect URI) and add its client id to `LIL_TABULA_AUDIENCES` (deploy with
  `LIL_TABULA_AUDIENCES=336784454796257311,<openbastion client id> sh tools/deploy-server.sh`).
  Then set the client id in OpenBastion (its README, "Tabula").
* **Backups**: `/data/tabula` is the parties' only copy (until AOTM mirrors them): include the
  `lilienstern_data` volume in the host's backups.
