# lilienstern-tabula

Tabula party logs on a Lilienstern server: the sequencer of the shared table protocol
([openfantasymap/table-protocol](https://github.com/openfantasymap/table-protocol)). It gives
entries their place (`seq`, `prev`, `auth`, `hash`), checks them against the protocol's schemas
and authority, and keeps each party's log append-only and hash-chained on disk. No network here:
`lilienstern-server` serves it over HTTP and announces entries in the parties' realtime rooms.
See [docs/TABULA.md](../../docs/TABULA.md).

**Copied from table-protocol** (keep them in step; `TABULA_DIR=<checkout> cargo test -p
lilienstern-tabula` compares them): `schemas/` (the protocol's JSON Schemas, CC-BY-4.0),
`schemas/self-service.json` (each model format's `selfService` paths, from `models/*/model.json`),
and `tests/tabula/` (the conformance vectors and example logs, CC-BY-4.0). The code is
GPL-3.0-or-later, as the rest of Lilienstern.
