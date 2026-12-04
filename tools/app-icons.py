#!/usr/bin/env python3
"""Draws the browser games' app icons (installing a game as an app) as SVG:

    python3 tools/app-icons.py

writes web/<game>/app/icon.svg (the icon, on a rounded square) and web/<game>/app/maskable.svg
(the same emblem inside the central 80% of a full square, for icons the phone crops into a circle
or a squircle). The PNGs next to them (icon-192, icon-512, maskable-512, apple-touch-icon at 180,
favicon-32) are these SVGs rendered by a browser at 512 pixels and scaled down.

Le Mude: a galley under a lateen sail over the waves, with St Mark's red pennant. Marches: a castle tower with a pennant. Italia: the outline of the game's Italy (the provinces
of 1871, from games/italia/maps). Gangland: a hat and the city's letters, in each city's colour.
Standard library only.
"""
import json
import math
import os

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
CREAM = "#efe3c4"
INK = "#17161a"

# game: (background, emblem drawer)
GANGLAND = {
    # city: (background, hat band, letters, letters' colour)
    "bologna": ("#a3392b", "#e0a33a", "BO", CREAM),
    "milano": ("#28466f", "#c8463a", "MI", CREAM),
    "roma": ("#7a2348", "#e0a33a", "RM", CREAM),
    "newyork": ("#e7b416", "#c8463a", "NY", INK),
}


def tower(fg, accent, dark):
    """A castle tower with battlements, a gate and a pennant, in a 512 box around (256, 270)."""
    merlons = "".join(f'<rect x="{x}" y="176" width="30" height="40"/>' for x in (168, 218, 264, 314))
    return f"""<g fill="{fg}">
  <path d="M256 70 v110" stroke="{fg}" stroke-width="10" stroke-linecap="round"/>
  <path d="M262 76 L352 100 L262 128 Z" fill="{accent}"/>
  {merlons}
  <rect x="168" y="210" width="176" height="36"/>
  <path d="M186 240 H326 L334 418 H178 Z"/>
  <rect x="150" y="410" width="212" height="26" rx="4"/>
</g>
<path d="M226 418 V350 a30 30 0 0 1 60 0 V418 Z" fill="{dark}"/>
<rect x="244" y="274" width="24" height="44" rx="12" fill="{dark}"/>"""


def italy(fg):
    """The game's Italy: every province of 1871, simplified, filled; scaled into the 512 box."""
    with open(os.path.join(ROOT, "games", "italia", "maps", "italia-1871-province.geojson")) as f:
        features = json.load(f)["features"]
    rings = []
    for feat in features:
        geom = feat["geometry"]
        polys = [geom["coordinates"]] if geom["type"] == "Polygon" else geom["coordinates"]
        rings += [p[0] for p in polys]
    lat0 = 42.0
    k = math.cos(math.radians(lat0))
    pts = [[(lon * k, -lat) for lon, lat in r] for r in rings]
    xs = [x for r in pts for x, _ in r]
    ys = [y for r in pts for _, y in r]
    w, h = max(xs) - min(xs), max(ys) - min(ys)
    s = 410 / max(w, h)
    ox = 256 - w * s / 2 - min(xs) * s
    oy = 256 - h * s / 2 - min(ys) * s
    paths = []
    for r in pts:
        r = [(x * s + ox, y * s + oy) for x, y in r]
        r = simplify(r, 0.8)
        if len(r) < 3 or area(r) < 12:
            continue
        paths.append("M" + " L".join(f"{x:.1f} {y:.1f}" for x, y in r) + " Z")
    # A thin stroke of the same colour closes the seams between provinces.
    return f'<path d="{" ".join(paths)}" fill="{fg}" stroke="{fg}" stroke-width="2.5" stroke-linejoin="round"/>'


def simplify(pts, tol):
    """Douglas-Peucker."""
    if len(pts) < 3:
        return pts
    (x1, y1), (x2, y2) = pts[0], pts[-1]
    dx, dy = x2 - x1, y2 - y1
    norm = math.hypot(dx, dy) or 1e-9
    far, at = -1.0, 0
    for i in range(1, len(pts) - 1):
        x, y = pts[i]
        d = abs(dy * (x - x1) - dx * (y - y1)) / norm if norm > 1e-9 else math.hypot(x - x1, y - y1)
        if d > far:
            far, at = d, i
    if far <= tol:
        return [pts[0], pts[-1]]
    return simplify(pts[: at + 1], tol)[:-1] + simplify(pts[at:], tol)


def area(pts):
    return abs(sum(x1 * y2 - x2 * y1 for (x1, y1), (x2, y2) in zip(pts, pts[1:] + pts[:1]))) / 2


def gang(band, letters, color):
    """A fedora over the city's letters."""
    return f"""<g fill="{INK}">
  <ellipse cx="256" cy="246" rx="168" ry="34"/>
  <path d="M146 250 C150 182 168 116 214 106 C236 102 244 124 256 124 C268 124 276 102 298 106 C344 116 362 182 366 250 Z"/>
</g>
<path d="M156 202 H356 L361 238 H151 Z" fill="{band}"/>
<text x="256" y="420" text-anchor="middle" font-family="DejaVu Sans, Verdana, Arial, sans-serif" font-weight="bold"
  font-size="138" letter-spacing="6" fill="{color}">{letters}</text>"""


def galley(fg, sail, accent):
    """A Venetian galley: a long low hull, a bank of oars, a lateen sail and a pennant."""
    oars = "".join(f'<line x1="{x}" y1="318" x2="{x - 26}" y2="384" stroke="{fg}" stroke-width="9" stroke-linecap="round"/>' for x in range(150, 390, 30))
    return f"""<path d="M70 300 Q84 340 150 342 L380 342 Q440 334 456 286 Z" fill="{fg}"/>
{oars}
<path d="M262 300 V96" stroke="{fg}" stroke-width="12" stroke-linecap="round"/>
<path d="M150 286 L404 70 Q330 200 300 300 Z" fill="{sail}" stroke="{fg}" stroke-width="8" stroke-linejoin="round"/>
<path d="M262 100 L340 118 L262 138 Z" fill="{accent}"/>
<path d="M60 420 Q110 398 160 420 T260 420 T360 420 T460 420" fill="none" stroke="{sail}" stroke-width="12" stroke-linecap="round"/>"""


def svg(bg, emblem, maskable):
    # The icon fills a rounded square; the maskable one a full square, with the emblem at 75%
    # (inside the central 80% that every mask keeps).
    back = f'<rect width="512" height="512" fill="{bg}"/>' if maskable else f'<rect width="512" height="512" rx="96" fill="{bg}"/>'
    body = f'<g transform="translate(256 256) scale(0.75) translate(-256 -256)">{emblem}</g>' if maskable else f'<g transform="translate(256 256) scale(0.92) translate(-256 -256)">{emblem}</g>'
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 512 512">\n{back}\n{body}\n</svg>\n'


def main():
    games = {
        "marches": ("#8c2f1b", tower(CREAM, "#e0a33a", "#5a1d10")),
        "italia": ("#2f5d7c", italy(CREAM)),
        "mude": ("#1f3a57", galley(INK, CREAM, "#c0392b")),
    }
    for city, (bg, band, letters, color) in GANGLAND.items():
        games[f"gangland-{city}"] = (bg, gang(band, letters, color))
    for game, (bg, emblem) in games.items():
        out = os.path.join(ROOT, "web", game, "app")
        os.makedirs(out, exist_ok=True)
        for name, maskable in (("icon.svg", False), ("maskable.svg", True)):
            with open(os.path.join(out, name), "w") as f:
                f.write(svg(bg, emblem, maskable))
        print(f"web/{game}/app: icon.svg, maskable.svg")


if __name__ == "__main__":
    main()
