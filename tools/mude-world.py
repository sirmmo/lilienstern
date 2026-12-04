#!/usr/bin/env python3
"""Builds the world of Le Mude (games/mude/world): the ports, the coasts and the sea lanes of the
Venetian and Genoese sea trade, 1400-1509, from open data:

* ports: Wikidata (CC0) for the identity, the modern names and the coordinates of each port, and
  Pleiades (CC BY 3.0) for the ancient place on the same site, when there is one;
* coasts: Natural Earth 1:10m land (public domain), clipped to the box of the game, simplified
  (Douglas-Peucker) and stripped of islets;
* rivers: Natural Earth 1:10m rivers and lake centerlines (public domain), a few big rivers only;
* sea lanes: routed here, with A* over a raster of the sea (cells of RES degrees) made from the
  same land polygons, then straightened and smoothed.

    python3 tools/mude-world.py

Standard library only. Downloads are cached in tools/.cache/mude, so later builds work offline
and give the same files. The ids of the ports are stable: other games reuse these files.
"""
import heapq
import json
import math
import os
import sys
import time
import urllib.parse
import urllib.request
from collections import deque

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
OUT = os.path.join(ROOT, "games", "mude", "world")
CACHE = os.path.join(ROOT, "tools", ".cache", "mude")
NE = "https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/"
WIKIDATA = "https://www.wikidata.org/w/api.php"
PLEIADES = "https://pleiades.stoa.org/places/"
AGENT = {"User-Agent": "lilienstern-tools (https://github.com/sirmmo/lilienstern)"}

BOX = (-11.5, 28.5, 43.5, 56.0)  # lon0, lat0, lon1, lat1: Flanders and England to Azov and Egypt
COAST_TOLERANCE = 0.006          # degrees, Douglas-Peucker on the coast
STRAIT_TOLERANCE = 0.002         # degrees, near the straits, so that they stay open
MIN_ISLAND = 18.0                # km2: smaller islands are dropped from coast.geojson
RIVER_TOLERANCE = 0.01
RES = 0.025                      # degrees, the cell of the sea raster for routing
KM_LAT = 111.32
EARTH = 6371.0088
# Cost of a step into a cell by its distance from land (in cells): lanes keep some sea room.
NEAR_LAND = {1: 2.5, 2: 1.6, 3: 1.25, 4: 1.1}

# The ports: id, Wikidata item and its English label (checked), the expected coordinates
# (checked, 5 km), modern English and Italian names, the name used by 15th-century Venetian
# and Genoese merchants with a note, the Pleiades place on the same site (or None) with a note,
# and where the coordinates come from when not from the item itself: another Wikidata item, or
# a point given here.
PORTS = [
    ("venezia", "Q641", "Venice", (45.44, 12.33), "Venice", "Venezia",
     "Venexia", "Venetian vernacular spelling of the city's own documents (Latin Venetiae); the mude, the state galley convoys, sailed from here.",
     818739154, "Pleiades' record of the post-antique city of Venice (there was no ancient city on the site).", None),
    ("parenzo", "Q5323", "Poreč", (45.23, 13.60), "Poreč", "Parenzo",
     "Parenzo", "Venetian name; Venetian from 1267, where outbound galleys took on pilots for the Adriatic.",
     197427, "Parentium.", None),
    ("zara", "Q3370", "Zadar", (44.11, 15.23), "Zadar", "Zara",
     "Zara", "Venetian name (Latin Iadera); bought back by Venice in 1409.",
     197312, "Iader.", None),
    ("ragusa", "Q1722", "Dubrovnik", (42.64, 18.11), "Dubrovnik", "Ragusa",
     "Ragusa", "The republic's own Italian and Latin name (Ragusium); independent of Venice after 1358.",
     None, "Founded in late antiquity; ancient Epidaurum is Cavtat, a different site.", None),
    ("corfu", "Q205832", "Corfu", (39.62, 19.92), "Corfu", "Corfù",
     "Corfù", "Venetian name (from Byzantine Koryphó, 'the peaks', the citadel's two summits); Venetian from 1386.",
     530834, "Corcyra: the ancient city lay about 2 km south (Palaiopolis), inside the modern town.", None),
    ("modone", "Q998805", "Methoni", (36.82, 21.71), "Methoni", "Modone",
     "Modon", "Venetian Modon (Italian Modone): with Coron one of 'the two eyes of the Republic'; the stop of every galley line to the Levant until 1500.",
     570483, "Methone/Mothone.", None),
    ("corone", "Q954866", "Koroni", (36.80, 21.96), "Koroni", "Corone",
     "Coron", "Venetian Coron (Italian Corone); Venetian 1207-1500.",
     570125, "Asine: Koroni stands on ancient Asine; ancient Korone was at Petalidi, across the gulf.", None),
    ("candia", "Q160544", "Heraklion", (35.34, 25.13), "Heraklion", "Candia",
     "Candia", "Venetian name of the city and of the whole of Crete (from Arabic al-Khandaq, 'the moat').",
     589802, "Heraklion, the ancient port of Knossos.", None),
    ("negroponte", "Q200133", "Chalkída", (38.46, 23.60), "Chalcis", "Calcide",
     "Negroponte", "Venetian name of Chalcis and of Euboea (from Egripo, the Euripus, read as 'black bridge'); lost to the Ottomans in 1470.",
     540703, "Chalcis (Euboea).", None),
    ("scio", "Q748832", "Chios", (38.37, 26.14), "Chios", "Chio",
     "Scio", "Genoese name; the island was held by the Genoese Maona from 1346 to 1566.",
     550496, "Chios.", None),
    ("focea", "Q1921294", "Foça district", (38.67, 26.75), "Foça", "Focea",
     "Foglia Vecchia", "Genoese name of Old Phocaea (Foglia Nuova was New Phocaea, Yenifoça), the alum port leased to Genoese families; Pegolotti writes Foglia. Wikidata's item is the district, whose seat is the town.",
     550823, "Phocaea.", None),
    ("rodi", "Q188731", "Rhodes", (36.43, 28.22), "Rhodes", "Rodi",
     "Rodi", "Italian name; the city of the Knights Hospitaller, 1310-1522.",
     590030, "Rhodos (settlement).", "Q876685"),
    ("costantinopoli", "Q406", "Istanbul", (41.01, 28.96), "Istanbul", "Istanbul",
     "Costantinopoli", "Venetian and Genoese name (Venetian also Constantinopoli); Ottoman from 1453, when the Venetian bailo stayed on.",
     520998, "Constantinopolis.", None),
    ("pera", "Q501817", "Galata", (41.02, 28.97), "Galata", "Galata",
     "Pera", "Genoese colony across the Golden Horn, 1267-1453; Pera, 'beyond', in Greek.",
     523982, "Sykai/Ioustinianai, the ancient suburb on the site of Galata.", None),
    ("trebisonda", "Q45301", "Trabzon", (41.00, 39.72), "Trabzon", "Trebisonda",
     "Trabisonda", "Form used by Pegolotti and by Venetian and Genoese merchants (Venetian also Trapesonda); capital of the Empire of Trebizond until 1461.",
     857359, "Trapezus.", None),
    ("caffa", "Q158491", "Feodosiia", (45.05, 35.38), "Feodosia", "Feodosia",
     "Caffa", "Genoese name; the capital of Genoese Gazaria, 1266-1475.",
     854743, "Theodosia.", None),
    ("tana", "Q4451026", "Tana (medieval town)", (47.12, 39.42), "Azov", "Azov",
     "La Tana", "Venetian and Genoese colony at the mouth of the Don, on the site of Azov (Josafa Barbaro lived there 1436-1452).",
     707913355, "Pleiades' record of Azov, the same site; not ancient Tanais, which lay 25 km west at Nedvigovka.", None),
    ("famagosta", "Q193190", "Famagusta", (35.12, 33.95), "Famagusta", "Famagosta",
     "Famagosta", "Italian name (from Greek Ammochostos); Genoese 1373-1464, Venetian from 1489.",
     707485, "Arsinoe?/Ammochostos?, as identified by the Barrington Atlas.", None),
    ("beirut", "Q3820", "Beirut", (33.89, 35.51), "Beirut", "Beirut",
     "Barutti", "Venetian Baruto, Barutti: the 'galie de Baruto', the state galleys sent for Syrian spices and cotton.",
     678060, "Berytus.", None),
    ("alessandria", "Q87", "Alexandria", (31.20, 29.89), "Alexandria", "Alessandria d'Egitto",
     "Alessandria", "Venetian Alexandria, Alessandria: the 'galie de Alessandria', the convoy for the spices of the Red Sea trade.",
     727070, "Alexandria.", None),
    ("messina", "Q13666", "Messina", (38.19, 15.55), "Messina", "Messina",
     "Messina", "Same name then and now.",
     462538, "Zancle/Messana.", None),
    ("palermo", "Q2656", "Palermo", (38.12, 13.36), "Palermo", "Palermo",
     "Palermo", "Same name then and now; a call of the galleys of Barbary.",
     462410, "Panormus.", None),
    ("siracusa", "Q13670", "Syracuse", (37.07, 15.29), "Syracuse", "Siracusa",
     "Saragosa", "Form of the portolan charts and of Venetian and Catalan sailors (also Saragosa di Sicilia, Siragusa); uncertain which form a Venetian merchant would write.",
     462503, "Syracusae/Syrakousai.", None),
    ("napoli", "Q2634", "Naples", (40.84, 14.25), "Naples", "Napoli",
     "Napoli", "Same name then and now.",
     433014, "Parthenope/Neapolis.", None),
    ("tunisi", "Q3572", "Tunis", (36.80, 10.18), "Tunis", "Tunisi",
     "Tunisi", "Italian name; the Hafsid capital, a stop of the Venetian galleys of Barbary (galie de Barbaria, from 1436).",
     315233, "Tunes.", None),
    ("tripoli", "Q3579", "Tripoli", (32.89, 13.19), "Tripoli", "Tripoli",
     "Tripoli di Barberia", "So called to tell it from Tripoli di Soria (Tripoli in Lebanon); a stop of the galleys of Barbary.",
     344456, "Oea.", None),
    ("algeri", "Q3561", "Algiers", (36.78, 3.06), "Algiers", "Algeri",
     "Algeri", "Italian name (portolans also Algezer, from Arabic al-Jaza'ir); a stop of the galleys of Barbary.",
     295276, "Icosium.", None),
    ("orano", "Q131818", "Oran", (35.70, -0.63), "Oran", "Orano",
     "Orano", "Italian name (Venetian also Oran); the port of Tlemcen, a stop of the galleys of Barbary.",
     285502, "Portus Divinus, placed at Oran by the Barrington Atlas (others put it at Mers el-Kebir, 6 km west).", None),
    ("malaga", "Q8851", "Málaga", (36.72, -4.42), "Málaga", "Malaga",
     "Malica", "Form of Italian merchants' letters and of the portolans (also Malicha, Malega); the Nasrid port of Granada until 1487.",
     265963, "Malaca.", None),
    ("cadice", "Q15682", "Cádiz", (36.53, -6.30), "Cádiz", "Cadice",
     "Cades", "Venetian form (Latin Gades); Genoese and portolan charts also Calis, Caliz. Uncertain which form prevailed among Venetians.",
     256177, "Gadeira/Gades.", None),
    ("lisbona", "Q597", "Lisbon", (38.71, -9.14), "Lisbon", "Lisbona",
     "Lisbona", "Italian name (Venetian also Lisbona, Genoese Lisboa); the Flanders galleys called here.",
     256338, "Olisipo.", None),
    ("valenza", "Q8818", "Valencia", (39.47, -0.38), "Valencia", "Valencia",
     "Valenza", "Italian and Venetian name of the time (Valenza di Spagna).",
     266090, "Valentia.", None),
    ("barcellona", "Q1492", "Barcelona", (41.38, 2.18), "Barcelona", "Barcellona",
     "Barzelona", "Venetian spelling (z for the Catalan c); Italian Barzalona, Barcellona.",
     246343, "Barcino.", None),
    ("maiorca", "Q8826", "Palma", (39.57, 2.65), "Palma", "Palma di Maiorca",
     "Maiorca", "The city was called Mallorca, Ciutat de Mallorca, after the island; Italians wrote Maiorca, Maiolica.",
     265998, "Palma.", None),
    ("aiguesmortes", "Q193809", "Aigues-Mortes", (43.57, 4.19), "Aigues-Mortes", "Aigues-Mortes",
     "Aquemorte", "Venetian and Italian form (Acquemorte); the French royal port, the Flanders and Aigues-Mortes galleys called here.",
     None, "Founded by Louis IX in the 1240s; no ancient site.", None),
    ("marsiglia", "Q23482", "Marseille", (43.30, 5.38), "Marseille", "Marsiglia",
     "Marsiglia", "Italian name (Genoese Marseia, Venetian Marsegia).",
     148127, "Massalia/Massilia.", None),
    ("genova", "Q1449", "Genoa", (44.41, 8.93), "Genoa", "Genova",
     "Zenova", "Venetian form; the Genoese themselves said Zena, and wrote Janua in Latin.",
     383664, "Genua.", None),
    ("pisa", "Q3909173", "Porto Pisano", (43.68, 10.35), "Porto Pisano (Pisa)", "Porto Pisano",
     "Porto Pisano", "The port of Pisa, and of Florence after 1406; sold to Genoa and then Florence, it silted up and gave way to Livorno.",
     None, "Pleiades' Portus Pisanus? (403261) is the Roman landing at San Piero a Grado, 13 km north of the medieval port.",
     (43.57, 10.31, "approximate: the medieval port lay on the northern edge of Livorno, near the Fortezza Vecchia (it.wikipedia, Porto Pisano); the point of Q3909173 is the Roman landing at San Piero a Grado")),
    ("antona", "Q79848", "Southampton", (50.91, -1.40), "Southampton", "Southampton",
     "Antona", "Venetian name (from Hampton): the English port of the Venetian galleys of Flanders.",
     None, "Roman Clausentum (Bitterne) lay across the Itchen; medieval Southampton is a different site.", None),
    ("londra", "Q84", "London", (51.51, -0.13), "London", "Londra",
     "Londra", "Italian name; the Venetian galleys of Flanders sent a galley or two up the Thames.",
     79574, "Londinium/Augusta.", "Q23311"),
    ("sluis", "Q2065987", "Sluis", (51.31, 3.39), "Sluis", "Sluis",
     "La Schiusa", "Venetian name (also la Sclusa, Schiuse; French L'Ecluse): the outport of Bruges on the Zwin, where the Flanders galleys moored.",
     None, "A medieval town; no ancient site.", None),
    ("anversa", "Q12892", "Antwerp", (51.22, 4.40), "Antwerp", "Anversa",
     "Anversa", "Italian name; the Flanders galleys called here more and more as the Zwin silted up.",
     108747, "Anvers, the Gallo-Roman vicus on the site.", None),
]

LEGS = """
venezia-parenzo parenzo-zara zara-ragusa parenzo-ragusa ragusa-corfu corfu-modone modone-corone
modone-candia corone-negroponte negroponte-scio scio-focea scio-costantinopoli negroponte-costantinopoli
costantinopoli-pera costantinopoli-caffa caffa-tana costantinopoli-trebisonda caffa-trebisonda
candia-alessandria candia-rodi rodi-famagosta famagosta-beirut beirut-alessandria rodi-scio candia-scio
corfu-siracusa corfu-messina siracusa-messina messina-napoli messina-palermo palermo-tunisi
siracusa-tripoli tripoli-tunisi tripoli-alessandria tunisi-algeri algeri-orano orano-malaga
malaga-cadice cadice-lisbona lisbona-antona antona-sluis sluis-londra antona-londra sluis-anversa
palermo-maiorca maiorca-valenza maiorca-barcellona valenza-malaga barcellona-aiguesmortes
aiguesmortes-marsiglia marsiglia-genova genova-pisa pisa-napoli maiorca-algeri valenza-orano
tunisi-maiorca genova-maiorca napoli-palermo modone-siracusa rodi-alessandria scio-candia
scio-pera pera-caffa
""".split()

# Waters too narrow for the raster, opened along these lines (lon, lat): the straits, the
# Golden Horn, and the channels to the ports that lie up a river, a lagoon or a silted inlet.
CHANNELS = {
    "Bosporus": [(28.995, 41.0), (29.0, 41.02), (29.013, 41.04), (29.043, 41.06), (29.057, 41.08), (29.065, 41.1),
                 (29.073, 41.12), (29.075, 41.14), (29.059, 41.16), (29.084, 41.18), (29.104, 41.2), (29.124, 41.22),
                 (29.14, 41.245), (29.15, 41.27)],
    "Golden Horn": [(28.99, 41.015), (28.975, 41.022), (28.96, 41.03)],
    "Dardanelles": [(26.17, 40.0), (26.25, 40.03), (26.285, 40.06), (26.32, 40.09), (26.365, 40.12), (26.387, 40.15),
                    (26.375, 40.18), (26.43, 40.21), (26.488, 40.24), (26.52, 40.27), (26.57, 40.3), (26.615, 40.33),
                    (26.65, 40.36), (26.67, 40.39), (26.71, 40.42), (26.75, 40.45), (26.8, 40.47)],
    "Strait of Messina": [(15.56, 38.08), (15.575, 38.12), (15.59, 38.16), (15.6, 38.19), (15.6, 38.22),
                          (15.616, 38.24), (15.655, 38.26), (15.67, 38.29)],
    "Kerch Strait": [(36.55, 45.05), (36.52, 45.14), (36.5, 45.18), (36.53, 45.22), (36.53, 45.3), (36.53, 45.34),
                     (36.59, 45.365), (36.66, 45.38), (36.68, 45.42), (36.7, 45.5)],
    "Euripus": [(23.623, 38.42), (23.612, 38.44), (23.595, 38.462), (23.605, 38.48), (23.6, 38.5), (23.6, 38.53)],
    "Venetian lagoon": [(12.335, 45.433), (12.37, 45.428), (12.4, 45.425), (12.425, 45.425), (12.45, 45.42)],
    "Thames": [(-0.09, 51.508), (-0.085, 51.512), (-0.067, 51.508), (-0.049, 51.501), (-0.038, 51.498),
               (-0.007, 51.494), (0.01, 51.501), (0.021, 51.502), (0.048, 51.491), (0.072, 51.492), (0.129, 51.505),
               (0.148, 51.505), (0.168, 51.499), (0.188, 51.484), (0.203, 51.477), (0.275, 51.46), (0.306, 51.467),
               (0.322, 51.467), (0.329, 51.457), (0.338, 51.449), (0.356, 51.446), (0.368, 51.449), (0.385, 51.453),
               (0.42, 51.457), (0.5, 51.49), (0.6, 51.5), (0.75, 51.5), (0.9, 51.5)],
    "Scheldt": [(4.4, 51.225), (4.37, 51.26), (4.33, 51.3), (4.27, 51.35), (4.2, 51.39), (4.1, 51.39), (4.0, 51.43),
                (3.9, 51.38), (3.8, 51.377), (3.7, 51.41), (3.6, 51.42), (3.5, 51.44), (3.45, 51.46)],
    "Southampton Water and the Solent": [(-1.404, 50.9), (-1.39, 50.885), (-1.36, 50.86), (-1.33, 50.83),
                                         (-1.31, 50.81), (-1.3, 50.79), (-1.35, 50.775), (-1.4, 50.757),
                                         (-1.45, 50.747), (-1.5, 50.734), (-1.55, 50.706), (-1.6, 50.69)],
    "Zwin": [(3.388, 51.309), (3.37, 51.34), (3.35, 51.37), (3.34, 51.39)],
    "Don": [(39.415, 47.115), (39.35, 47.117), (39.3, 47.092), (39.2, 47.12)],
    "Grau d'Aigues-Mortes": [(4.192, 43.567), (4.16, 43.545), (4.135, 43.52), (4.13, 43.49), (4.13, 43.47)],
    "La Goulette": [(10.18, 36.8), (10.25, 36.81), (10.3, 36.815), (10.33, 36.82)],
}

RIVERS = [  # id, English and Italian names, Natural Earth names, longitude range kept
    ("nile", "Nile", "Nilo", ["Nile", "Rosetta Branch", "Damietta Branch"], None),
    ("po", "Po", "Po", ["Po"], None),
    ("danube", "Danube", "Danubio", ["Danube", "Bratul Chillia", "Bratul Sulina", "Bratul Sfintu Gheorghe"], (22.4, 99)),
    ("rhone", "Rhône", "Rodano", ["Rhône"], None),
    ("thames", "Thames", "Tamigi", ["Thames"], None),
    ("scheldt", "Scheldt", "Schelda", ["Schelde"], None),
    ("don", "Don", "Don", ["Don"], None),
]


def fetch(url, name):
    os.makedirs(CACHE, exist_ok=True)
    path = os.path.join(CACHE, name)
    if not os.path.exists(path):
        print("downloading", url)
        with urllib.request.urlopen(urllib.request.Request(url, headers=AGENT), timeout=300) as r:
            data = r.read()
        with open(path + ".part", "wb") as f:
            f.write(data)
        os.replace(path + ".part", path)
        time.sleep(0.3)
    return path


def load(url, name):
    with open(fetch(url, name), encoding="utf-8") as f:
        return json.load(f)


def haversine(lon1, lat1, lon2, lat2):
    p1, p2 = math.radians(lat1), math.radians(lat2)
    a = math.sin((p2 - p1) / 2) ** 2 + math.cos(p1) * math.cos(p2) * math.sin(math.radians(lon2 - lon1) / 2) ** 2
    return 2 * EARTH * math.asin(min(1.0, math.sqrt(a)))


def line_km(coords):
    return sum(haversine(*a, *b) for a, b in zip(coords, coords[1:]))


# ---------------------------------------------------------------- ports

def wikidata(qids):
    out = {}
    qids = sorted(set(qids))
    for i in range(0, len(qids), 50):
        batch = qids[i:i + 50]
        url = WIKIDATA + "?" + urllib.parse.urlencode({
            "action": "wbgetentities", "ids": "|".join(batch), "props": "labels|claims",
            "languages": "en|it", "format": "json"})
        data = load(url, "wikidata-%d.json" % (i // 50))
        for q in batch:
            e = data["entities"][q]
            coord = None
            for c in e.get("claims", {}).get("P625", []):
                v = c["mainsnak"].get("datavalue", {}).get("value")
                if v and c.get("rank") != "deprecated":
                    coord = (v["latitude"], v["longitude"])
                    if c.get("rank") == "preferred":
                        break
            out[q] = {"en": e.get("labels", {}).get("en", {}).get("value"),
                      "it": e.get("labels", {}).get("it", {}).get("value"), "coord": coord}
    return out


def ports():
    qids = [p[1] for p in PORTS] + [p[10] for p in PORTS if isinstance(p[10], str)]
    wd = wikidata(qids)
    features = []
    for (pid, qid, label, expect, name_en, name_it, period, note, pleiades, pnote, coord) in PORTS:
        item = wd[qid]
        if item["en"] != label:
            print("  warning: %s %s is labelled %r, expected %r" % (pid, qid, item["en"], label))
        if not item["coord"]:
            sys.exit("%s %s has no coordinates (P625)" % (pid, qid))
        off = haversine(expect[1], expect[0], item["coord"][1], item["coord"][0])
        if off > 5:
            print("  warning: %s %s is %.1f km from the expected point" % (pid, qid, off))
        if coord is None:
            lat, lon = item["coord"]
            source = "Wikidata %s (P625)" % qid
        elif isinstance(coord, str):
            other = wd[coord]
            lat, lon = other["coord"]
            source = "Wikidata %s (%s, P625)" % (coord, other["en"])
        else:
            lat, lon, why = coord
            source = why
        uri = None
        if pleiades:
            place = load(PLEIADES + "%d/json" % pleiades, "pleiades-%d.json" % pleiades)
            px, py = place["reprPoint"]
            d = haversine(px, py, lon, lat)
            print("  %-15s Pleiades %-10d %-40s %5.1f km" % (pid, pleiades, place["title"][:40], d))
            if d > 6:
                print("  warning: %s: Pleiades %d is %.1f km away" % (pid, pleiades, d))
            uri = PLEIADES + str(pleiades)
        features.append({"type": "Feature", "id": pid, "geometry": {"type": "Point", "coordinates": [round(lon, 3), round(lat, 3)]},
                         "properties": {"id": pid, "name_en": name_en, "name_it": name_it, "name_period": period,
                                        "name_period_note": note, "wikidata": qid,
                                        "wikidata_label_en": item["en"], "wikidata_label_it": item["it"],
                                        "pleiades": uri, "pleiades_note": pnote,
                                        "lat": round(lat, 3), "lon": round(lon, 3), "coord_source": source}})
    return features


# ---------------------------------------------------------------- polygons

def polygons(geom):
    if geom["type"] == "Polygon":
        return [geom["coordinates"]]
    if geom["type"] == "MultiPolygon":
        return geom["coordinates"]
    return []


def clip_ring(ring, box):
    """Sutherland-Hodgman against the box; the result is closed, or None."""
    x0, y0, x1, y1 = box
    pts = ring[:-1] if ring[0] == ring[-1] else ring[:]
    edges = [(lambda p: p[0] >= x0, lambda a, b: (x0, a[1] + (x0 - a[0]) * (b[1] - a[1]) / (b[0] - a[0]))),
             (lambda p: p[0] <= x1, lambda a, b: (x1, a[1] + (x1 - a[0]) * (b[1] - a[1]) / (b[0] - a[0]))),
             (lambda p: p[1] >= y0, lambda a, b: (a[0] + (y0 - a[1]) * (b[0] - a[0]) / (b[1] - a[1]), y0)),
             (lambda p: p[1] <= y1, lambda a, b: (a[0] + (y1 - a[1]) * (b[0] - a[0]) / (b[1] - a[1]), y1))]
    for inside, cut in edges:
        if not pts:
            return None
        out = []
        prev = pts[-1]
        for cur in pts:
            if inside(cur):
                if not inside(prev):
                    out.append(cut(prev, cur))
                out.append(cur)
            elif inside(prev):
                out.append(cut(prev, cur))
            prev = cur
        pts = out
    clean = []
    for p in pts:
        p = (float(p[0]), float(p[1]))
        if not clean or clean[-1] != p:
            clean.append(p)
    if len(clean) > 1 and clean[0] == clean[-1]:
        clean.pop()
    if len(clean) < 3:
        return None
    return clean + [clean[0]]


def ring_km2(ring):
    lat = sum(p[1] for p in ring) / len(ring)
    k = math.cos(math.radians(lat))
    a = 0.0
    for (x1, y1), (x2, y2) in zip(ring, ring[1:]):
        a += (x1 * y2 - x2 * y1)
    return abs(a) / 2 * KM_LAT * KM_LAT * k


def signed(ring):
    return sum(x1 * y2 - x2 * y1 for (x1, y1), (x2, y2) in zip(ring, ring[1:]))


def land_polygons():
    """The land of Natural Earth 1:10m clipped to BOX, as a list of polygons (lists of rings)."""
    data = load(NE + "ne_10m_land.geojson", "ne_10m_land.geojson")
    x0, y0, x1, y1 = BOX
    out = []
    for f in data["features"]:
        for poly in polygons(f["geometry"]):
            bx = [p[0] for p in poly[0]]
            by = [p[1] for p in poly[0]]
            if max(bx) < x0 or min(bx) > x1 or max(by) < y0 or min(by) > y1:
                continue
            inside = min(bx) >= x0 and max(bx) <= x1 and min(by) >= y0 and max(by) <= y1
            rings = []
            for k, ring in enumerate(poly):
                r = [(float(x), float(y)) for x, y in ring] if inside else clip_ring(ring, BOX)
                if r is None:
                    if k == 0:
                        break
                    continue
                rings.append(r)
            if rings:
                out.append(rings)
    return out


def near_strait(x, y, r=0.12):
    for line in CHANNELS.values():
        for (ax, ay) in line:
            if abs(x - ax) < r and abs(y - ay) < r:
                return True
    return False


def simplify(points, tol_at):
    """Douglas-Peucker on an open polyline, with a tolerance that depends on the point."""
    n = len(points)
    if n < 3:
        return points[:]
    keep = [False] * n
    keep[0] = keep[-1] = True
    lat = sum(p[1] for p in points) / n
    k = math.cos(math.radians(lat))
    stack = [(0, n - 1)]
    while stack:
        a, b = stack.pop()
        if b - a < 2:
            continue
        ax, ay = points[a][0] * k, points[a][1]
        bx, by = points[b][0] * k, points[b][1]
        dx, dy = bx - ax, by - ay
        ll = dx * dx + dy * dy
        best, at = -1.0, -1
        for i in range(a + 1, b):
            px, py = points[i][0] * k, points[i][1]
            if ll == 0:
                d = math.hypot(px - ax, py - ay)
            else:
                t = max(0.0, min(1.0, ((px - ax) * dx + (py - ay) * dy) / ll))
                d = math.hypot(px - ax - t * dx, py - ay - t * dy)
            r = d / tol_at(points[i])
            if r > best:
                best, at = r, i
        if best > 1.0:
            keep[at] = True
            stack.append((a, at))
            stack.append((at, b))
    return [p for p, kk in zip(points, keep) if kk]


def simplify_ring(ring, tol, strait_tol):
    pts = ring[:-1]
    if len(pts) < 4:
        return None
    # split the ring at its first point and at the point farthest from it
    x, y = pts[0]
    far = max(range(len(pts)), key=lambda i: (pts[i][0] - x) ** 2 + (pts[i][1] - y) ** 2)
    tol_at = lambda p: strait_tol if near_strait(p[0], p[1]) else tol
    a = simplify(pts[:far + 1], tol_at)
    b = simplify(pts[far:] + [pts[0]], tol_at)
    out = []
    for p in a[:-1] + b[:-1]:
        q = [round(p[0], 3), round(p[1], 3)]
        if not out or out[-1] != q:
            out.append(q)
    while len(out) > 1 and out[0] == out[-1]:
        out.pop()
    if len(out) < 3:
        return None
    out.append(out[0])
    if abs(signed(out)) == 0:
        return None
    return out


def coast(land):
    feats = []
    dropped = 0
    for poly in land:
        if ring_km2(poly[0]) < MIN_ISLAND:
            dropped += 1
            continue
        rings = []
        for k, ring in enumerate(poly):
            if k and ring_km2(ring) < MIN_ISLAND:
                continue
            r = simplify_ring(ring, COAST_TOLERANCE, STRAIT_TOLERANCE)
            if r is None:
                if k == 0:
                    break
                continue
            # RFC 7946: exterior rings counterclockwise, holes clockwise
            if (signed(r) < 0) == (k == 0):
                r.reverse()
            rings.append(r)
        if rings:
            feats.append(rings)
    print("  coast: %d polygons kept, %d islets dropped" % (len(feats), dropped))
    return feats


# ---------------------------------------------------------------- rivers

def clip_line(line, box):
    """The parts of a polyline inside the box (cut at the crossings)."""
    x0, y0, x1, y1 = box

    def inside(p):
        return x0 <= p[0] <= x1 and y0 <= p[1] <= y1

    def cross(a, b):
        # the point where the segment a-b (one end in, one out) meets the box
        lo, hi = 0.0, 1.0
        ina = inside(a)
        for _ in range(40):
            m = (lo + hi) / 2
            p = (a[0] + (b[0] - a[0]) * m, a[1] + (b[1] - a[1]) * m)
            if inside(p) == ina:
                lo = m
            else:
                hi = m
        m = lo if ina else hi
        return (a[0] + (b[0] - a[0]) * m, a[1] + (b[1] - a[1]) * m)

    parts, cur = [], []
    for i, p in enumerate(line):
        p = (float(p[0]), float(p[1]))
        if inside(p):
            if not cur and i > 0:
                cur.append(cross(p, tuple(line[i - 1])))
            cur.append(p)
        else:
            if cur:
                cur.append(cross(cur[-1], p))
                parts.append(cur)
                cur = []
    if cur:
        parts.append(cur)
    return [c for c in parts if len(c) >= 2]


def rivers():
    data = load(NE + "ne_10m_rivers_lake_centerlines.geojson", "ne_10m_rivers_lake_centerlines.geojson")
    feats = []
    for rid, en, it, names, lons in RIVERS:
        box = BOX if lons is None else (max(BOX[0], lons[0]), BOX[1], min(BOX[2], lons[1]), BOX[3])
        lines = []
        for f in data["features"]:
            p, g = f["properties"], f["geometry"]
            if not g or p.get("name") not in names:
                continue
            if rid == "rhone" and p.get("featurecla") != "River":
                continue
            parts = [g["coordinates"]] if g["type"] == "LineString" else g["coordinates"]
            for part in parts:
                for piece in clip_line(part, box):
                    s = simplify(piece, lambda q: RIVER_TOLERANCE)
                    s = [[round(x, 3), round(y, 3)] for x, y in s]
                    s = [q for i, q in enumerate(s) if i == 0 or q != s[i - 1]]
                    if len(s) >= 2:
                        lines.append(s)
        feats.append({"type": "Feature", "id": rid,
                      "geometry": {"type": "MultiLineString", "coordinates": lines},
                      "properties": {"id": rid, "name_en": en, "name_it": it}})
    return feats


# ---------------------------------------------------------------- the sea raster

W = int(round((BOX[2] - BOX[0]) / RES))
H = int(round((BOX[3] - BOX[1]) / RES))


def cell_of(lon, lat):
    i = int((lon - BOX[0]) / RES)
    j = int((lat - BOX[1]) / RES)
    return min(max(i, 0), W - 1), min(max(j, 0), H - 1)


def center(idx):
    j, i = divmod(idx, W)
    return BOX[0] + (i + 0.5) * RES, BOX[1] + (j + 0.5) * RES


def rasterize(land):
    """1 for land, 0 for sea: a cell is land when its centre is inside a land polygon."""
    rows = [[] for _ in range(H)]
    for poly in land:
        for ring in poly:
            for (x1, y1), (x2, y2) in zip(ring, ring[1:]):
                if y1 == y2:
                    continue
                lo, hi = (y1, y2) if y1 < y2 else (y2, y1)
                j0 = max(0, int(math.ceil((lo - BOX[1]) / RES - 0.5)))
                j1 = min(H - 1, int(math.floor((hi - BOX[1]) / RES - 0.5)))
                for j in range(j0, j1 + 1):
                    yc = BOX[1] + (j + 0.5) * RES
                    if lo <= yc < hi:
                        rows[j].append(x1 + (yc - y1) * (x2 - x1) / (y2 - y1))
    grid = bytearray(W * H)
    for j, xs in enumerate(rows):
        xs.sort()
        base = j * W
        for a, b in zip(xs[0::2], xs[1::2]):
            i0 = max(0, int(math.ceil((a - BOX[0]) / RES - 0.5)))
            i1 = min(W, int(math.ceil((b - BOX[0]) / RES - 0.5)))
            if i1 > i0:
                grid[base + i0:base + i1] = b"\x01" * (i1 - i0)
    return grid


def carve(grid):
    """Opens the CHANNELS: the cells along each line become sea."""
    carved = {}   # cell: the channel that opened it
    for name, line in CHANNELS.items():
        for (ax, ay), (bx, by) in zip(line, line[1:]):
            n = int(max(abs(bx - ax), abs(by - ay)) / (RES / 4)) + 1
            for s in range(n + 1):
                i, j = cell_of(ax + (bx - ax) * s / n, ay + (by - ay) * s / n)
                carved.setdefault(j * W + i, name)
    for c in carved:
        grid[c] = 0
    return carved


def neighbours(idx):
    j, i = divmod(idx, W)
    for dj in (-1, 0, 1):
        for di in (-1, 0, 1):
            if (di or dj) and 0 <= i + di < W and 0 <= j + dj < H:
                yield (j + dj) * W + i + di, di, dj


def main_sea(grid, seed):
    """The sea cells connected to the seed (the open Mediterranean), as a bytearray."""
    sea = bytearray(W * H)
    i, j = cell_of(*seed)
    start = j * W + i
    sea[start] = 1
    todo = deque([start])
    while todo:
        c = todo.popleft()
        for n, _, _ in neighbours(c):
            if not sea[n] and not grid[n]:
                sea[n] = 1
                todo.append(n)
    return sea


def land_distance(grid, cap=5):
    """Chessboard distance from each sea cell to the nearest land cell, capped."""
    dist = bytearray([cap]) * (W * H)
    todo = deque()
    for c in range(W * H):
        if grid[c]:
            dist[c] = 0
            todo.append(c)
    while todo:
        c = todo.popleft()
        d = dist[c] + 1
        if d >= cap:
            continue
        for n, _, _ in neighbours(c):
            if dist[n] > d:
                dist[n] = d
                todo.append(n)
    return dist


def nearest_sea(sea, lon, lat, radius=60):
    i0, j0 = cell_of(lon, lat)
    best, at = None, None
    for j in range(max(0, j0 - radius), min(H, j0 + radius + 1)):
        for i in range(max(0, i0 - radius), min(W, i0 + radius + 1)):
            c = j * W + i
            if sea[c]:
                x, y = center(c)
                d = haversine(lon, lat, x, y)
                if best is None or d < best:
                    best, at = d, c
    return at, best


def astar(sea, dist, a, b):
    bx, by = center(b)
    cosb = math.cos(math.radians(by))
    dy = RES * KM_LAT

    def h(c):
        x, y = center(c)
        k = min(cosb, math.cos(math.radians(y)))
        return 0.99 * math.hypot((x - bx) * KM_LAT * k, (y - by) * KM_LAT)

    g = {a: 0.0}
    came = {a: None}
    heap = [(h(a), a)]
    done = set()
    while heap:
        _, c = heapq.heappop(heap)
        if c == b:
            break
        if c in done:
            continue
        done.add(c)
        y = center(c)[1]
        dx = RES * KM_LAT * math.cos(math.radians(y))
        for n, di, dj in neighbours(c):
            if not sea[n] or n in done:
                continue
            step = math.hypot(di * dx, dj * dy) * NEAR_LAND.get(dist[n], 1.0)
            ng = g[c] + step
            if ng < g.get(n, 1e18):
                g[n] = ng
                came[n] = c
                heapq.heappush(heap, (ng + h(n), n))
    if b not in came:
        return None
    path = [b]
    while came[path[-1]] is not None:
        path.append(came[path[-1]])
    return path[::-1]


EDGES = {}     # the edges of the drawn coast, by bucket of BUCKET degrees
BUCKET = 0.1


def index_edges(polys):
    """Indexes the edges of the drawn coast, but not in the channels, which the coast may close."""
    EDGES.clear()
    for poly in polys:
        for ring in poly:
            for a, b in zip(ring, ring[1:]):
                if near_strait(a[0], a[1], 0.05) or near_strait(b[0], b[1], 0.05):
                    continue
                for bi in range(int(math.floor(min(a[0], b[0]) / BUCKET)), int(math.floor(max(a[0], b[0]) / BUCKET)) + 1):
                    for bj in range(int(math.floor(min(a[1], b[1]) / BUCKET)), int(math.floor(max(a[1], b[1]) / BUCKET)) + 1):
                        EDGES.setdefault((bi, bj), []).append((a[0], a[1], b[0], b[1]))


def crosses_coast(p, q):
    """True if the segment p-q crosses an edge of the drawn coast."""
    (x1, y1), (x2, y2) = p, q
    n = int(max(abs(x2 - x1), abs(y2 - y1)) / (BUCKET / 5)) + 1
    keys = set()
    for s in range(n + 1):
        x, y = x1 + (x2 - x1) * s / n, y1 + (y2 - y1) * s / n
        keys.add((int(math.floor(x / BUCKET)), int(math.floor(y / BUCKET))))

    def side(ax, ay, bx, by, cx, cy):
        return (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
    for k in keys:
        for ax, ay, bx, by in EDGES.get(k, ()):
            d1 = side(x1, y1, x2, y2, ax, ay)
            d2 = side(x1, y1, x2, y2, bx, by)
            if (d1 > 0) == (d2 > 0) or d1 == 0 or d2 == 0:
                continue
            d3 = side(ax, ay, bx, by, x1, y1)
            d4 = side(ax, ay, bx, by, x2, y2)
            if (d3 > 0) != (d4 > 0) and d3 != 0 and d4 != 0:
                return True
    return False


def clear(sea, dist, p, q, need):
    """True if the segment p-q crosses only sea cells at least `need` cells from land, and does
    not cross the drawn coast."""
    (x1, y1), (x2, y2) = p, q
    n = int(max(abs(x2 - x1), abs(y2 - y1)) / (RES / 3)) + 1
    for s in range(n + 1):
        i, j = cell_of(x1 + (x2 - x1) * s / n, y1 + (y2 - y1) * s / n)
        c = j * W + i
        if not sea[c] or dist[c] < need:
            return False
    return not crosses_coast(p, q)


def straighten(sea, dist, path):
    """String pulling: from each vertex, the farthest vertex in clear sight, never closer to
    land than the A* path itself came (up to 2 cells)."""
    pts = [center(c) for c in path]
    ds = [dist[c] for c in path]
    out = [pts[0]]
    i = 0
    n = len(pts)
    while i < n - 1:
        def ok(j):
            return clear(sea, dist, pts[i], pts[j], min(2, min(ds[i:j + 1])))
        good, step = i + 1, 1
        while good + step < n and ok(good + step):
            good += step
            step *= 2
        lo, hi = good, min(n - 1, good + step)
        while hi - lo > 1:  # the last good vertex between lo and hi
            mid = (lo + hi) // 2
            if ok(mid):
                lo = mid
            else:
                hi = mid
        if hi != lo and ok(hi):
            lo = hi
        out.append(pts[lo])
        i = lo
    return out


def smooth(sea, dist, pts, rounds=3):
    """Chaikin corner cutting, keeping a corner where the cut would touch land."""
    for _ in range(rounds):
        out = [pts[0]]
        for k in range(1, len(pts) - 1):
            a, p, b = pts[k - 1], pts[k], pts[k + 1]
            q = (0.75 * p[0] + 0.25 * a[0], 0.75 * p[1] + 0.25 * a[1])
            r = (0.75 * p[0] + 0.25 * b[0], 0.75 * p[1] + 0.25 * b[1])
            if clear(sea, dist, q, r, 1):
                out += [q, r]
            else:
                out.append(p)
        out.append(pts[-1])
        pts = out
    return pts


def lanes(land, drawn):
    """The sea raster: land where either the full Natural Earth land or the drawn (simplified)
    coast covers the centre of a cell, so that lanes keep off both."""
    t = time.time()
    grid = rasterize(land)
    for c, v in enumerate(rasterize(drawn)):
        if v:
            grid[c] = 1
    carved = carve(grid)
    index_edges(drawn)
    sea = main_sea(grid, (18.0, 35.0))
    dist = land_distance(grid)
    for c in carved:  # the channels are narrow by nature: no penalty beyond the first ring
        dist[c] = max(dist[c], 2)
    print("  raster %dx%d, %d sea cells (%.1fs)" % (W, H, sum(sea), time.time() - t))
    feats = []
    seen = set()
    for leg in LEGS:
        a, b = leg.split("-")
        key = tuple(sorted((a, b)))
        if key in seen:
            continue
        seen.add(key)
        feats.append((a, b))
    return grid, sea, dist, carved, feats


def through_channels(sea, dist, carved, path):
    """The lane along a cell path: where the path runs through a channel, the channel's own line
    (the raster is too coarse for the Bosporus or the Thames); elsewhere the path straightened
    and smoothed."""
    runs = []  # [first, last, channel] of the stretches of the path in a channel
    for k, c in enumerate(path):
        name = carved.get(c)
        if name is None:
            continue
        if runs and runs[-1][2] == name and k - runs[-1][1] <= 6:
            runs[-1][1] = k
        else:
            runs.append([k, k, name])
    pts, start = [], 0
    for first, last, name in runs:
        line = CHANNELS[name]
        near = lambda c: min(range(len(line)), key=lambda v: (line[v][0] - center(c)[0]) ** 2 + (line[v][1] - center(c)[1]) ** 2)
        ia, ib = near(path[first]), near(path[last])
        if ia == ib:
            continue
        piece = line[ia:ib + 1] if ia < ib else line[ib:ia + 1][::-1]
        if first > start:
            pts += straighten(sea, dist, path[start:first])
        pts += [tuple(v) for v in piece]
        start = last + 1
    if start < len(path):
        pts += straighten(sea, dist, path[start:])
    return smooth(sea, dist, pts)


def route(sea, dist, carved, port_points, legs):
    cells = {}
    for pid, (lon, lat) in port_points.items():
        c, d = nearest_sea(sea, lon, lat)
        if c is None:
            sys.exit("no sea near %s" % pid)
        if d > 8:
            print("  warning: %s is %.1f km from the sea of the raster" % (pid, d))
        cells[pid] = c
    out = []
    for a, b in legs:
        t = time.time()
        pa, pb = port_points[a], port_points[b]
        if cells[a] == cells[b]:
            pts = [pa, pb]
        else:
            path = astar(sea, dist, cells[a], cells[b])
            if path is None:
                sys.exit("no sea route %s-%s" % (a, b))
            pts = through_channels(sea, dist, carved, path)
            pts = [pa] + pts + [pb]
        coords = []
        for x, y in pts:
            q = [round(x, 3), round(y, 3)]
            if not coords or coords[-1] != q:
                coords.append(q)
        km = line_km(coords)
        out.append({"type": "Feature", "id": "%s-%s" % (a, b),
                    "geometry": {"type": "LineString", "coordinates": coords},
                    "properties": {"id": "%s-%s" % (a, b), "from": a, "to": b, "km": round(km, 1),
                                   "nm": round(km / 1.852, 1)}})
        print("  %-28s %7.1f km %5d points (%.1fs)" % (a + "-" + b, km, len(coords), time.time() - t))
    return out


# ---------------------------------------------------------------- checks

def in_ring(x, y, ring):
    inside = False
    for (x1, y1), (x2, y2) in zip(ring, ring[1:]):
        if (y1 > y) != (y2 > y) and x < x1 + (y - y1) * (x2 - x1) / (y2 - y1):
            inside = not inside
    return inside


def check(lanes_, coast_polys, port_points):
    """Samples each lane every half kilometre, away from its two ports and from the channels,
    and reports the samples that fall on the simplified coast."""
    boxes = []
    for poly in coast_polys:
        xs = [p[0] for p in poly[0]]
        ys = [p[1] for p in poly[0]]
        boxes.append((min(xs), min(ys), max(xs), max(ys), poly))
    bad = 0
    for f in lanes_:
        c = f["geometry"]["coordinates"]
        ends = [port_points[f["properties"]["from"]], port_points[f["properties"]["to"]]]
        hits = []
        for (x1, y1), (x2, y2) in zip(c, c[1:]):
            n = int(haversine(x1, y1, x2, y2) / 0.5) + 1
            for s in range(n + 1):
                x, y = x1 + (x2 - x1) * s / n, y1 + (y2 - y1) * s / n
                if min(haversine(x, y, ex, ey) for ex, ey in ends) < 6 or near_strait(x, y, 0.05):
                    continue
                for bx0, by0, bx1, by1, poly in boxes:
                    if bx0 <= x <= bx1 and by0 <= y <= by1 and in_ring(x, y, poly[0]) \
                            and not any(in_ring(x, y, h) for h in poly[1:]):
                        hits.append((round(x, 3), round(y, 3)))
                        break
        if hits:
            bad += 1
            print("  warning: lane %s touches the drawn coast at %d samples, e.g. %s" % (f["id"], len(hits), hits[:3]))
    return bad


def write(name, features):
    os.makedirs(OUT, exist_ok=True)
    path = os.path.join(OUT, name)
    with open(path, "w", encoding="utf-8") as f:
        json.dump({"type": "FeatureCollection", "features": features}, f, ensure_ascii=False, separators=(",", ":"))
        f.write("\n")
    print("wrote %s (%d KB)" % (os.path.relpath(path, ROOT), (os.path.getsize(path) + 1023) // 1024))


def main():
    print("ports")
    port_feats = ports()
    port_points = {f["id"]: tuple(f["geometry"]["coordinates"]) for f in port_feats}
    print("land")
    land = land_polygons()
    coast_polys = coast(land)
    coast_feats = [{"type": "Feature", "geometry": {"type": "Polygon", "coordinates": rings},
                    "properties": {"km2": round(ring_km2(rings[0]), 1)}} for rings in coast_polys]
    coast_feats.sort(key=lambda f: -f["properties"]["km2"])
    print("rivers")
    river_feats = rivers()
    print("lanes")
    grid, sea, dist, carved, legs = lanes(land, coast_polys)
    lane_feats = route(sea, dist, carved, port_points, legs)
    print("checks")
    bad = check(lane_feats, coast_polys, port_points)
    print("  %d lanes touch the drawn coast" % bad)
    write("ports.geojson", port_feats)
    write("coast.geojson", coast_feats)
    write("rivers.geojson", river_feats)
    write("lanes.geojson", lane_feats)


if __name__ == "__main__":
    main()
