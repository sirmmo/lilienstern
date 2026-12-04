// Le Mude's chart: a portolan drawn in SVG. Natural Earth's coasts (games/mude/world/coast.geojson)
// on parchment, the network of rhumb lines from sixteen wind roses round a hidden circle (winds in
// ink, half-winds in green, quarter-winds in red, as the chart makers drew them), compass roses, the
// ports by their period names, the sea lanes and the convoys on them. Pans and zooms with a mouse,
// a finger or two.

window.MudeMap = (() => {
  const LON0 = -11.5, LON1 = 43.5, LAT0 = 56, LAT1 = 28.5;
  const K = 40;
  const C = Math.cos((42 * Math.PI) / 180);
  const W = (LON1 - LON0) * C * K;
  const H = (LAT0 - LAT1) * K;
  const NS = 'http://www.w3.org/2000/svg';
  const INK = '#3a2a1c';
  const RED = '#a3302a';
  const GREEN = '#3c6a3a';

  const px = (lon, lat) => [(lon - LON0) * C * K, (LAT0 - lat) * K];
  const f1 = (x) => Math.round(x * 10) / 10;

  let svg, root, view = { x: 0, y: 0, w: W, h: H }, opts = {}, lanes = {}, ports = {}, labelsG, shipsG, routeG, portsG;
  let world = null;

  function el(name, attrs, parent) {
    const e = document.createElementNS(NS, name);
    for (const k in attrs || {}) e.setAttribute(k, attrs[k]);
    if (parent) parent.appendChild(e);
    return e;
  }

  function ringPath(ring) {
    let d = '';
    for (let i = 0; i < ring.length; i++) {
      const [x, y] = px(ring[i][0], ring[i][1]);
      d += (i ? 'L' : 'M') + f1(x) + ' ' + f1(y);
    }
    return d + 'Z';
  }

  function area(ring) {
    let a = 0;
    for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) a += (ring[j][0] + ring[i][0]) * (ring[j][1] - ring[i][1]);
    return Math.abs(a / 2);
  }

  /** A compass rose: 32 points, a fleur-de-lis at the north and a cross at the east. */
  function rose(g, cx, cy, r) {
    const grp = el('g', { class: 'rose', transform: `translate(${f1(cx)} ${f1(cy)})` }, g);
    el('circle', { r: r * 1.08, fill: 'none', stroke: INK, 'stroke-width': 1.2 }, grp);
    el('circle', { r: r * 1.0, fill: 'none', stroke: INK, 'stroke-width': 0.5 }, grp);
    for (let i = 0; i < 32; i++) {
      const a = (i * Math.PI) / 16 - Math.PI / 2;
      const len = i % 4 === 0 ? r * 0.98 : i % 2 === 0 ? r * 0.72 : r * 0.5;
      const w = i % 4 === 0 ? r * 0.13 : i % 2 === 0 ? r * 0.09 : r * 0.06;
      const tip = [Math.cos(a) * len, Math.sin(a) * len];
      const l = [Math.cos(a - Math.PI / 2) * w, Math.sin(a - Math.PI / 2) * w];
      const colour = i % 4 === 0 ? INK : i % 2 === 0 ? GREEN : RED;
      // Each point in two halves, light and dark, like an engraving.
      el('path', { d: `M0 0L${f1(l[0])} ${f1(l[1])}L${f1(tip[0])} ${f1(tip[1])}Z`, fill: colour, opacity: i % 4 === 0 ? 1 : 0.9 }, grp);
      el('path', { d: `M0 0L${f1(-l[0])} ${f1(-l[1])}L${f1(tip[0])} ${f1(tip[1])}Z`, fill: '#efe2c2', stroke: colour, 'stroke-width': 0.6 }, grp);
    }
    el('circle', { r: r * 0.1, fill: '#efe2c2', stroke: INK, 'stroke-width': 0.8 }, grp);
    // The fleur-de-lis (north) and the cross (east, towards the Holy Land).
    const s = r / 60;
    el('path', {
      d: `M0 ${-r * 1.08 - 2}c${-6 * s} ${-8 * s} ${-14 * s} ${-10 * s} ${-16 * s} ${-22 * s}c${8 * s} ${2 * s} ${12 * s} ${8 * s} ${14 * s} ${12 * s}c${-2 * s} ${-12 * s} 0 ${-22 * s} ${2 * s} ${-30 * s}c${2 * s} ${8 * s} ${4 * s} ${18 * s} ${2 * s} ${30 * s}c${2 * s} ${-4 * s} ${6 * s} ${-10 * s} ${14 * s} ${-12 * s}c${-2 * s} ${12 * s} ${-10 * s} ${14 * s} ${-16 * s} ${22 * s}z`,
      fill: RED, stroke: INK, 'stroke-width': 0.6,
    }, grp);
    const e = r * 1.08 + 4;
    el('path', { d: `M${e} ${-3 * s}h${14 * s}v${-6 * s}h${6 * s}v${6 * s}h${6 * s}v${6 * s}h${-6 * s}v${6 * s}h${-6 * s}v${-6 * s}h${-14 * s}z`, fill: RED, stroke: INK, 'stroke-width': 0.5 }, grp);
    return grp;
  }

  /** The rhumb-line network: sixteen roses round a hidden circle, and one at its centre. */
  function rhumbs(g) {
    const [cx, cy] = px(17, 38.5);
    const R = 560;
    const centres = [[cx, cy]];
    for (let i = 0; i < 16; i++) {
      const a = (i * Math.PI) / 8;
      centres.push([cx + Math.cos(a) * R, cy + Math.sin(a) * R]);
    }
    const groups = { [INK]: '', [GREEN]: '', [RED]: '' };
    for (const [x, y] of centres) {
      for (let i = 0; i < 32; i++) {
        const a = (i * Math.PI) / 16;
        const c = i % 4 === 0 ? INK : i % 2 === 0 ? GREEN : RED;
        const L = 2600;
        groups[c] += `M${f1(x)} ${f1(y)}L${f1(x + Math.cos(a) * L)} ${f1(y + Math.sin(a) * L)}`;
      }
    }
    for (const c of [RED, GREEN, INK]) el('path', { d: groups[c], stroke: c, class: 'rhumb' }, g);
  }

  function seaLabels(g, words) {
    const items = [
      ['adriatic', 13.6, 43.6, -38], ['blacksea', 34, 43.4, 0], ['aegean', 25.2, 38.9, 0],
      ['ocean', -9.5, 46.5, -72], ['levant', 30.5, 33.6, 0], ['med', 9.5, 39.2, 0], ['channel', -3.5, 50.15, 8],
      ['barbary', 7, 35.5, 0],
    ];
    for (const [k, lon, lat, rot] of items) {
      const [x, y] = px(lon, lat);
      const tx = el('text', { x: f1(x), y: f1(y), class: 'sea', transform: rot ? `rotate(${rot} ${f1(x)} ${f1(y)})` : '' }, g);
      tx.textContent = words[k] || '';
    }
  }

  function cartouche(g, words) {
    const [x, y] = px(1.5, 30.6);
    const c = el('g', { class: 'cartouche', transform: `translate(${f1(x)} ${f1(y)})` }, g);
    el('rect', { x: -170, y: -46, width: 340, height: 92, rx: 4, fill: '#f3e8cc', stroke: INK, 'stroke-width': 1.4 }, c);
    el('rect', { x: -164, y: -40, width: 328, height: 80, rx: 3, fill: 'none', stroke: RED, 'stroke-width': 0.8 }, c);
    const t1 = el('text', { x: 0, y: -8, class: 'c-title' }, c);
    t1.textContent = 'LE MUDE';
    const t2 = el('text', { x: 0, y: 16, class: 'c-sub' }, c);
    t2.textContent = words.cartouche || '';
    const t3 = el('text', { x: 0, y: 33, class: 'c-sub small' }, c);
    t3.textContent = words.cartouche2 || '';
    // A scale, in portolan miles (about 1.25 km each, as historians reckon them).
    const [sx, sy] = px(-9.5, 31.2);
    const s = el('g', { class: 'scale', transform: `translate(${f1(sx)} ${f1(sy)})` }, g);
    const km = 250 * 1.25;
    const len = (km / 111.2) * K; // degrees of latitude in px
    for (let i = 0; i < 5; i++) el('rect', { x: (i * len) / 5, y: 0, width: len / 5, height: 6, fill: i % 2 ? '#efe2c2' : INK, stroke: INK, 'stroke-width': 0.6 }, s);
    const lt = el('text', { x: len / 2, y: -6, class: 'c-sub small' }, s);
    lt.textContent = words.scale || '';
    for (const [i, n] of [[0, '0'], [5, '250']]) {
      const tx = el('text', { x: (i * len) / 5, y: 18, class: 'c-sub small' }, s);
      tx.textContent = n;
    }
  }

  function laneKey(a, b) { return a < b ? `${a}|${b}` : `${b}|${a}`; }

  /** The points of the lane from port a to port b, in that order. */
  function lanePoints(a, b) {
    const l = lanes[laneKey(a, b)];
    if (!l) return [ports[a].xy, ports[b].xy];
    return l.from === a ? l.pts : l.rev;
  }

  function along(pts, f) {
    let total = 0;
    const seg = [];
    for (let i = 1; i < pts.length; i++) {
      const d = Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]);
      seg.push(d);
      total += d;
    }
    let want = f * total;
    for (let i = 0; i < seg.length; i++) {
      if (want <= seg[i] || i === seg.length - 1) {
        const r = seg[i] ? Math.min(1, want / seg[i]) : 0;
        const a = pts[i], b = pts[i + 1];
        return { x: a[0] + (b[0] - a[0]) * r, y: a[1] + (b[1] - a[1]) * r, angle: Math.atan2(b[1] - a[1], b[0] - a[0]) };
      }
      want -= seg[i];
    }
    return { x: pts[0][0], y: pts[0][1], angle: 0 };
  }

  /** A galley (long, low, oars and a lateen sail) or a round ship (a carrack: high, square sails). */
  function ship(g, kind, colour, flag) {
    const s = el('g', { class: 'ship' }, g);
    if (kind === 'muda') {
      el('path', { d: 'M-15 1 Q-14 5 -8 5 L12 5 Q16 4 18 0 Z', fill: '#5a3a22', stroke: INK, 'stroke-width': 0.8 }, s);
      for (let i = -10; i <= 12; i += 3.5) el('line', { x1: i, y1: 5, x2: i - 2.5, y2: 10, stroke: INK, 'stroke-width': 0.7 }, s);
      el('line', { x1: 2, y1: 1, x2: 2, y2: -15, stroke: INK, 'stroke-width': 1 }, s);
      el('path', { d: 'M-8 -2 L14 -17 Q6 -6 4 1 Z', fill: '#f4ead2', stroke: INK, 'stroke-width': 0.8 }, s);
      el('path', { d: 'M2 -15 L9 -13 L2 -11 Z', fill: flag || RED }, s);
    } else {
      el('path', { d: 'M-15 -2 Q-13 7 -4 7 L10 7 Q16 5 17 -3 L11 -1 L-9 -1 Z', fill: '#5a3a22', stroke: INK, 'stroke-width': 0.8 }, s);
      el('line', { x1: 0, y1: -1, x2: 0, y2: -22, stroke: INK, 'stroke-width': 1 }, s);
      el('line', { x1: -9, y1: -1, x2: -9, y2: -14, stroke: INK, 'stroke-width': 0.8 }, s);
      el('path', { d: 'M-7 -19 Q0 -16 7 -19 L7 -7 Q0 -4 -7 -7 Z', fill: colour || '#f4ead2', stroke: INK, 'stroke-width': 0.8 }, s);
      el('path', { d: 'M-9 -13 L-15 -3 L-9 -3 Z', fill: '#f4ead2', stroke: INK, 'stroke-width': 0.6 }, s);
      el('path', { d: 'M0 -22 L7 -20 L0 -18 Z', fill: flag || RED }, s);
    }
    return s;
  }

  function setView() {
    svg.setAttribute('viewBox', `${f1(view.x)} ${f1(view.y)} ${f1(view.w)} ${f1(view.h)}`);
    const z = view.w / W;
    root.style.setProperty('--z', z);
    svg.classList.toggle('far', z > 0.62);
    svg.classList.toggle('near', z < 0.3);
  }

  /** Keeps the view on the chart: the coasts end at its frame (the data is clipped there). */
  function clamp() {
    const r = svg.getBoundingClientRect();
    const aspect = r.width / Math.max(1, r.height);
    view.w = Math.min(Math.max(view.w, 160), W);
    view.h = view.w / aspect;
    if (view.h > H) { view.h = H; view.w = H * aspect; }
    view.x = view.w >= W ? (W - view.w) / 2 : Math.min(Math.max(view.x, 0), W - view.w);
    view.y = view.h >= H ? (H - view.h) / 2 : Math.min(Math.max(view.y, 0), H - view.h);
  }

  function toSvg(cx, cy) {
    const r = svg.getBoundingClientRect();
    return [view.x + ((cx - r.left) / r.width) * view.w, view.y + ((cy - r.top) / r.height) * view.h];
  }

  function zoomAt(cx, cy, k) {
    const [x, y] = toSvg(cx, cy);
    view.x = x - (x - view.x) * k;
    view.y = y - (y - view.y) * k;
    view.w *= k;
    clamp();
    setView();
  }

  function interact() {
    const pts = new Map();
    let last = null, moved = 0;
    svg.addEventListener('wheel', (e) => { e.preventDefault(); zoomAt(e.clientX, e.clientY, e.deltaY > 0 ? 1.15 : 1 / 1.15); }, { passive: false });
    svg.addEventListener('pointerdown', (e) => {
      pts.set(e.pointerId, [e.clientX, e.clientY]);
      moved = 0;
      last = null;
    });
    window.addEventListener('pointermove', (e) => {
      if (!pts.has(e.pointerId)) return;
      const prev = pts.get(e.pointerId);
      pts.set(e.pointerId, [e.clientX, e.clientY]);
      if (pts.size === 1) {
        const r = svg.getBoundingClientRect();
        const dx = ((e.clientX - prev[0]) / r.width) * view.w;
        const dy = ((e.clientY - prev[1]) / r.height) * view.h;
        moved += Math.abs(e.clientX - prev[0]) + Math.abs(e.clientY - prev[1]);
        if (moved > 4) svg.classList.add('dragging');
        view.x -= dx;
        view.y -= dy;
        clamp();
        setView();
      } else if (pts.size === 2) {
        const [a, b] = [...pts.values()];
        const d = Math.hypot(a[0] - b[0], a[1] - b[1]);
        moved += 10;
        if (last) zoomAt((a[0] + b[0]) / 2, (a[1] + b[1]) / 2, last / d);
        last = d;
      }
    });
    const up = (e) => {
      pts.delete(e.pointerId);
      last = null;
      setTimeout(() => svg.classList.remove('dragging'), 0);
    };
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', up);
    svg.addEventListener('click', (e) => {
      if (moved > 6) { e.stopPropagation(); return; }
      const p = e.target.closest('[data-port]');
      const c = e.target.closest('[data-convoy]');
      if (c && opts.onConvoy) opts.onConvoy(+c.dataset.convoy);
      else if (p && opts.onPort) opts.onPort(p.dataset.port);
    }, true);
    window.addEventListener('resize', () => { clamp(); setView(); });
  }

  /**
   * Draws the chart into `host`: world = {coast, rivers, lanes, ports (data.ports), words}, and
   * opts = {onPort(id), onConvoy(id)}.
   */
  function init(host, w, o) {
    world = w;
    opts = o || {};
    host.innerHTML = '';
    svg = el('svg', { class: 'chart', xmlns: NS, preserveAspectRatio: 'xMidYMid meet' }, host);
    const defs = el('defs', {}, svg);
    const grad = el('radialGradient', { id: 'age', cx: '50%', cy: '50%', r: '75%' }, defs);
    el('stop', { offset: '60%', 'stop-color': '#efe2c2', 'stop-opacity': 0 }, grad);
    el('stop', { offset: '100%', 'stop-color': '#a57f45', 'stop-opacity': 0.35 }, grad);
    root = el('g', {}, svg);
    // The paper's grain is the page's background (a small tile), not an SVG filter: filters on
    // a chart this size are clipped or slow in some browsers.
    rhumbs(el('g', { class: 'rhumbs' }, root));
    // Land: the big masses in a pale wash, islands tinted as the chart makers did.
    const land = el('g', { class: 'land' }, root);
    const polys = [];
    for (const f of w.coast.features) {
      const g = f.geometry;
      const list = g.type === 'Polygon' ? [g.coordinates] : g.coordinates;
      for (const p of list) polys.push(p);
    }
    polys.sort((a, b) => area(b[0]) - area(a[0]));
    const tints = ['#d9a08a', '#cfb46a', '#b9a77a', '#c98f78'];
    let big = '', small = '';
    polys.forEach((p, i) => {
      const d = p.map(ringPath).join('');
      if (i < 6) big += d;
      else if (area(p[0]) > 0.02) el('path', { d, fill: tints[i % tints.length], class: 'isle' }, land);
      else small += d;
    });
    el('path', { d: big + small, class: 'shore', 'fill-rule': 'evenodd' }, land);
    el('path', { d: big + small, class: 'mass' }, land);
    land.appendChild(land.querySelector('.mass'));
    for (const i of land.querySelectorAll('.isle')) land.appendChild(i);
    el('path', { d: big + small, class: 'coast', 'fill-rule': 'evenodd' }, land);
    let rv = '';
    for (const f of (w.rivers?.features || [])) {
      const g = f.geometry;
      const lines = g.type === 'LineString' ? [g.coordinates] : g.coordinates;
      for (const l of lines) rv += l.map(([lo, la], i) => { const [x, y] = px(lo, la); return (i ? 'L' : 'M') + f1(x) + ' ' + f1(y); }).join('');
    }
    el('path', { d: rv, class: 'river' }, root);
    el('rect', { x: 0, y: 0, width: W, height: H, fill: 'url(#age)', 'pointer-events': 'none' }, root);
    seaLabels(el('g', { class: 'seas' }, root), w.words);
    rose(root, ...px(-8.6, 37.2), 70);
    rose(root, ...px(32.6, 32.4), 42);
    rose(root, ...px(37.5, 45.6), 30);
    cartouche(root, w.words);
    // Lanes.
    for (const p of w.ports) ports[p.id] = { ...p, xy: px(p.lon, p.lat) };
    let ld = '';
    for (const f of w.lanes.features) {
      const pts = f.geometry.coordinates.map(([lo, la]) => px(lo, la));
      const { from, to } = f.properties;
      lanes[laneKey(from, to)] = { from, to, pts, rev: pts.slice().reverse() };
      ld += pts.map(([x, y], i) => (i ? 'L' : 'M') + f1(x) + ' ' + f1(y)).join('');
    }
    el('path', { d: ld, class: 'lane' }, root);
    routeG = el('g', { class: 'routes' }, root);
    portsG = el('g', { class: 'ports' }, root);
    labelsG = el('g', { class: 'labels' }, root);
    shipsG = el('g', { class: 'ships' }, root);
    interact();
    requestAnimationFrame(() => { home(); });
  }

  // Labels that would sit on a neighbour go elsewhere: [dx, dy, anchor].
  const PLACE = {
    pera: [6, 14, 'start'], costantinopoli: [-7, -6, 'end'], corone: [6, 13, 'start'], modone: [-7, 4, 'end'],
    focea: [6, -4, 'start'], scio: [6, 12, 'start'], anversa: [6, 10, 'start'], sluis: [-4, -8, 'end'],
    parenzo: [6, 10, 'start'], venezia: [-7, -4, 'end'], marsiglia: [4, 13, 'start'], aiguesmortes: [-6, -6, 'end'],
    tunisi: [-7, 12, 'end'], genova: [0, -9, 'middle'], pisa: [6, 6, 'start'], valenza: [-7, 4, 'end'],
    maiorca: [6, -5, 'start'], londra: [0, -9, 'middle'], antona: [-6, 12, 'end'], napoli: [6, -4, 'start'],
    messina: [6, -4, 'start'], palermo: [-7, -6, 'end'], siracusa: [6, 10, 'start'], negroponte: [-7, -5, 'end'],
    candia: [0, 15, 'middle'], rodi: [6, 10, 'start'], tana: [6, -4, 'start'], caffa: [0, 15, 'middle'],
  };

  /**
   * Draws the ports (state.ports[i] = {owner, closed, plague, muda}) and the convoys
   * ({id, kind, status, leg, frac, port, colour, flag, path, mine, selected}).
   */
  function draw(st) {
    portsG.innerHTML = '';
    labelsG.innerHTML = '';
    st.ports.forEach((p, i) => {
      const def = world.ports[i];
      const [x, y] = ports[def.id].xy;
      const g = el('g', { 'data-port': def.id, class: 'port' + (p.market ? ' market' : '') + (p.closed ? ' closed' : '') + (p.selected ? ' sel' : '') + (p.mine ? ' mine' : '') }, portsG);
      if (p.muda) el('circle', { cx: f1(x), cy: f1(y), r: 11, class: 'muda' }, g);
      el('circle', { cx: f1(x), cy: f1(y), r: p.home ? 6.5 : 4.5, fill: p.colour, class: 'dot' }, g);
      if (p.mine) el('circle', { cx: f1(x), cy: f1(y), r: 8.5, class: 'fattore' }, g);
      if (p.closed) el('path', { d: `M${f1(x - 6)} ${f1(y - 6)}L${f1(x + 6)} ${f1(y + 6)}M${f1(x + 6)} ${f1(y - 6)}L${f1(x - 6)} ${f1(y + 6)}`, class: 'cross' }, g);
      if (p.plague) el('text', { x: f1(x + 7), y: f1(y + 16), class: 'plague' }, g).textContent = '☠';
      el('circle', { cx: f1(x), cy: f1(y), r: 14, fill: 'transparent' }, g);
      const [dx, dy, anchor] = PLACE[def.id] || [7, 4, 'start'];
      const tx = el('text', { x: f1(x + dx), y: f1(y + dy), 'text-anchor': anchor, 'data-port': def.id, class: 'pname' + (p.market || p.home ? ' red' : '') + (p.minor ? ' minor' : '') }, labelsG);
      tx.textContent = p.label;
    });
    routeG.innerHTML = '';
    shipsG.innerHTML = '';
    const inPort = {};
    for (const c of st.convoys) {
      if (c.selected && c.path) {
        let d = '';
        for (let i = 1; i < c.path.length / 2 + 0.5; i++) {
          const pts = lanePoints(c.path[i - 1], c.path[i]);
          d += pts.map(([x, y], j) => (j ? 'L' : 'M') + f1(x) + ' ' + f1(y)).join('');
        }
        el('path', { d, class: 'route', stroke: c.colour }, routeG);
      }
      let pos;
      if (c.leg) pos = along(lanePoints(c.leg[0], c.leg[1]), c.frac);
      else {
        const n = (inPort[c.port] = (inPort[c.port] || 0) + 1) - 1;
        const [x, y] = ports[c.port].xy;
        pos = { x: x + 14 + (n % 3) * 20, y: y - 10 - Math.floor(n / 3) * 18, angle: 0 };
      }
      const g = el('g', { 'data-convoy': c.id, class: 'convoy' + (c.mine ? ' mine' : '') + (c.selected ? ' sel' : '') + (c.lost ? ' lost' : '') }, shipsG);
      const flip = Math.cos(pos.angle) < 0 ? -1 : 1;
      const sc = c.kind === 'muda' ? 1.15 : 1;
      const s = ship(g, c.kind, c.colour, c.flag);
      s.style.transform = `translate(${f1(pos.x)}px, ${f1(pos.y)}px) scale(calc(${sc * flip} * var(--zs, 1)), calc(${sc} * var(--zs, 1)))`;
      if (c.count > 1) {
        const t = el('text', { class: 'count' }, g);
        t.style.transform = `translate(${f1(pos.x + 16)}px, ${f1(pos.y + 4)}px) scale(var(--zs, 1))`;
        t.textContent = '×' + c.count;
      }
    }
  }

  function home() {
    const [x0, y0] = px(-10, 54.5);
    const [x1, y1] = px(42.5, 30);
    view = { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
    clamp();
    view.x = x0 + (x1 - x0 - view.w) / 2;
    view.y = y0 + (y1 - y0 - view.h) / 2;
    clamp();
    setView();
  }

  function focus(lon, lat, w) {
    const [x, y] = px(lon, lat);
    view.w = w || 600;
    clamp();
    view.x = x - view.w / 2;
    view.y = y - view.h / 2;
    clamp();
    setView();
  }

  function zoom(k) {
    const r = svg.getBoundingClientRect();
    zoomAt(r.left + r.width / 2, r.top + r.height / 2, k);
  }

  return { init, draw, home, focus, zoom, ship, px };
})();
