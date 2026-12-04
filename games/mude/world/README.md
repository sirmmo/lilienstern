# The world of Le Mude

Ports, coasts, rivers and sea lanes of the Mediterranean, the Black Sea and the Atlantic route
to Flanders, for *Le Mude* (Venetian and Genoese sea trade, 1400–1509). The files are plain
GeoJSON (WGS84, longitude first) and are meant to be reused by other games of the repo (a
corsair game, an apothecary game...): **the port ids are stable**; add ports and legs, do not
rename them.

Rebuild everything with

    python3 tools/mude-world.py

Standard-library Python only. Downloads are cached in `tools/.cache/mude/` (gitignored), so
later builds run offline and give the same files. The lists of ports (with their Wikidata
items, period names and Pleiades places), legs and the channels opened through narrow straits
are in the script.

## Sources and licences

- **Natural Earth** 1:10m land and 1:10m rivers and lake centerlines
  (<https://www.naturalearthdata.com>, via github.com/nvkelso/natural-earth-vector): public domain.
- **Wikidata** (<https://www.wikidata.org>): identity, labels and coordinates (P625) of the
  ports: CC0.
- **Pleiades** (<https://pleiades.stoa.org>): the ancient places on the sites of the ports:
  CC BY 3.0. Attribution: *Pleiades: A Gazetteer of Past Places*, R. Bagnall, R. Talbert,
  T. Elliott, S. Gillies et al., <https://pleiades.stoa.org>; place records cited by URI in
  `ports.geojson`.
- The 15th-century names and their notes are compiled for this game from the usage of
  Venetian and Genoese sources (Pegolotti's *Pratica della mercatura*, the Venetian galley
  lines, portolan charts); the notes say when a form is uncertain.
- The lanes are computed by the script (see below); they are ours, under the licence of
  the repository.

## ports.geojson

One Point feature per port; the feature `id` is the port id.

| field | |
|---|---|
| `id` | the game id (`venezia`, `candia`, `tana`, `antona`...) |
| `name_en`, `name_it` | modern English and Italian names |
| `name_period` | the name used by Venetian and Genoese merchants in the 15th century (Barutti, La Tana, Foglia Vecchia, La Schiusa...) |
| `name_period_note` | where the name comes from, and doubts |
| `wikidata` | the Wikidata item (QID); `wikidata_label_en`, `wikidata_label_it` its labels at build time |
| `pleiades` | URI of the Pleiades place on the same site, or null when the medieval port is not on an ancient site (Ragusa, Aigues-Mortes, Southampton, Sluis, Porto Pisano) |
| `pleiades_note` | the Pleiades place's name, or why there is none |
| `lat`, `lon` | the harbour, 3 decimals |
| `coord_source` | where `lat`/`lon` come from: the item's P625, another item's (Rhodes: the medieval city; London: the City of London), or an approximate point with the reason (Porto Pisano) |

## coast.geojson

Land polygons (Natural Earth 1:10m land) clipped to lon −11.5…43.5, lat 28.5…56.0
(Sutherland–Hodgman), simplified with Douglas–Peucker (0.006°, 0.002° near the straits so
they stay open), coordinates rounded to 3 decimals, exterior rings counterclockwise. Islands
under 18 km² are dropped; Crete, Cyprus, Rhodes, Chios, Euboea, Corfu, the Balearics, Sicily,
Sardinia, Corsica and the main Aegean and Dalmatian islands are kept. Property `km2`: the
area of the outer ring. Natural Earth does not draw the Golden Horn: Costantinopoli and Pera
sit on one stretch of land.

## rivers.geojson

A few rivers only, as portolan charts drew few: the Nile with the Rosetta and Damietta
branches, the Po, the lower Danube (from the Iron Gates) with its delta branches, the Rhône,
the Thames, the Scheldt and the Don. One MultiLineString per river; properties `id`,
`name_en`, `name_it`.

## lanes.geojson

One LineString per leg, undirected (route it either way). Properties:

| field | |
|---|---|
| `id` | `from-to` |
| `from`, `to` | port ids |
| `km` | length along the lane, in km (great-circle segments) |
| `nm` | the same in nautical miles |

How they are made: the land (full Natural Earth 1:10m and the drawn coast) is rasterised in
cells of 0.025°; narrow waters are opened along hand-drawn lines (the Bosporus, the Golden
Horn, the Dardanelles, the Strait of Messina, the Kerch Strait, the Euripus at Negroponte, the
Venetian lagoon, Southampton Water and the Solent, the Thames to London, the Scheldt to Antwerp, the Zwin to Sluis, the Don to
Azov, the Grau to Aigues-Mortes, La Goulette to Tunis). A* finds the cheapest path between the
sea cells nearest to the two ports, with a cost that grows near land (lanes keep a few km of
sea room where they can); through a channel the lane follows the channel's line; elsewhere the path is straightened (never closer to land than the A*
path) and smoothed (Chaikin), and starts and ends at the ports' points, so the first and last
few km may cross the shore to reach a port that lies inland of the drawn coast.
