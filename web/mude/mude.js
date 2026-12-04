// Le Mude in the browser. The rules run in WebAssembly (crates/mude, mude.wasm) through JSON
// messages; this page draws the chart (map.js), the merchant's panels and the title screen, and
// plays alone against the computer or online through Lilienstern's room server (net.js): every
// browser runs the same engine on the same commands, in the order the server gives them.

(() => {
  'use strict';
  const $ = (id) => document.getElementById(id);
  const FILES = ['game.toml', 'world/ports.geojson', 'world/lanes.geojson', 'world/powers.toml', 'world/routes.toml', 'world/goods.toml', 'world/timeline.toml'];
  const SAVE = 'lemude.save.v1';
  const LANDINGS = 'lemude.landings.v1'; // for other games (see docs/MUDE.md)
  const SEASONS = ['spring', 'summer', 'autumn', 'winter'];
  const TINCT = { or: '#d4a92a', argent: '#f4f1e8', azure: '#2f5f9a', gules: '#b0302a', sable: '#222', vert: '#3c6a3a' };
  const ROUTE_COLOUR = { alessandria: '#b8892a', beirut: '#9e2a2b', romania: '#6b3d8c', fiandra: '#2f5f9a', aiguesmortes: '#3c6a3a', barberia: '#a0522d', trafego: '#4f7a8a' };
  const PACES = ['wait', 'limit-60', 'limit-120', 'limit-180', 'limit-300'];
  const ERR_IT = {
    'Only Venetian noblemen may bid for the Republic\'s galleys.': 'Solo i nobili veneziani possono offrire per le galee della Repubblica.',
    'That galley is not at the incanto.': 'Quella galea non è all\'incanto.',
    'Below the Senate\'s reserve.': 'Sotto l\'offerta minima del Senato.',
    'The house has not the ducats for that bid.': 'La casa non ha i ducati per quell\'offerta.',
    'Bid more than before.': 'Offrite più di prima.',
    'The Republic\'s galleys carry Venetians\' goods only.': 'Le galee della Repubblica portano solo merci di Veneziani.',
    'That ship is another house\'s charter.': 'Quella nave è noleggiata da un\'altra casa.',
    'Venetian law reserves spices, silk and fine goods to the state galleys.': 'La legge veneziana riserva spezie, seta e merci fini alle galee di Stato.',
    'The convoy has sailed.': 'La muda è salpata.',
    'Only goods in the warehouse at home are loaded: buy them first.': 'Si caricano solo merci del magazzino: compratele prima.',
    'The convoy has left that port.': 'La muda ha lasciato quel porto.',
    'The house has no fattore there.': 'La casa non ha un fattore là.',
    'The port is closed to trade.': 'Il porto è chiuso ai traffici.',
    'Not enough ducats.': 'Ducati insufficienti.',
    'The house has not that much there.': 'La casa non ne ha tanto là.',
    'No ship will sail that way now.': 'Nessuna nave fa ora quel viaggio.',
    'The house has chartered a ship for that voyage already.': 'La casa ha già noleggiato una nave per quel viaggio.',
    'Not enough ducats for the charter.': 'Ducati insufficienti per il noleggio.',
    'Nothing to answer.': 'Non c\'è nulla da decidere.',
    'The game is over.': 'La partita è finita.',
  };

  // ------------------------------------------------------------------ words

  let lang = (() => {
    try { const l = localStorage.getItem('lemude.lang'); if (l) return l; } catch (e) { /* none */ }
    return (navigator.language || 'en').toLowerCase().startsWith('it') ? 'it' : 'en';
  })();
  function t(k, v) {
    let s = (MudeText[lang] && MudeText[lang][k]) ?? MudeText.en[k] ?? k;
    for (const x in v || {}) s = s.split('{' + x + '}').join(v[x]);
    return s;
  }
  const nf = () => new Intl.NumberFormat(lang === 'it' ? 'it-IT' : 'en-GB', { maximumFractionDigits: 0 });
  const nf1 = () => new Intl.NumberFormat(lang === 'it' ? 'it-IT' : 'en-GB', { maximumFractionDigits: 1 });
  const fmt = (x) => nf().format(Math.round(x || 0));
  const fmt1 = (x) => nf1().format(x || 0);
  const esc = (s) => String(s ?? '').replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
  const L = (o, k) => o?.[k + '_' + lang] || o?.[k + '_en'] || '';
  const seasonName = (s) => t(typeof s === 'number' ? SEASONS[s] : s);
  const errText = (m) => (lang === 'it' && ERR_IT[m]) || m;

  // ------------------------------------------------------------------ the engine

  let wasm = null;
  const enc = new TextEncoder(), dec = new TextDecoder();
  function call(req) {
    const bytes = enc.encode(JSON.stringify(req));
    const ptr = wasm.mude_alloc(bytes.length);
    new Uint8Array(wasm.memory.buffer, ptr, bytes.length).set(bytes);
    const out = wasm.mude_call(ptr, bytes.length);
    return JSON.parse(dec.decode(new Uint8Array(wasm.memory.buffer, out, wasm.mude_out_len())));
  }

  let files = null, world = null, version = '';
  async function loadFiles() {
    const get = async (f) => { const r = await fetch('game/' + f); if (!r.ok) throw new Error(f + ': ' + r.status); return r.text(); };
    const texts = await Promise.all(FILES.map(get));
    files = Object.fromEntries(FILES.map((f, i) => [f, texts[i]]));
    let h = 0x811c9dc5;
    for (const f of FILES) for (let i = 0; i < files[f].length; i++) { h ^= files[f].charCodeAt(i); h = Math.imul(h, 16777619) >>> 0; }
    version = h.toString(16);
    const [coast, rivers] = await Promise.all(['world/coast.geojson', 'world/rivers.geojson'].map(async (f) => (await fetch('game/' + f)).json()));
    world = { coast, rivers, lanes: JSON.parse(files['world/lanes.geojson']) };
  }

  // ------------------------------------------------------------------ the game

  let D = null; // the world: ports, routes, goods, events, houses
  let V = null; // the game as this house sees it
  let me = 0;
  let mode = null; // 'solo' | 'online'
  let game = null; // {settings, seed, players}
  let log = [];
  let started = false;
  const sel = { tab: 'incanto', port: null, convoy: null };
  let seenTurn = -1;

  function newGame(settings, seed, players) {
    const r = call({ op: 'new', files, settings, seed, players });
    if (r.error) throw new Error(r.error);
    D = call({ op: 'data' });
    game = { settings, seed, players };
    log = [];
  }

  function follow(c) {
    if (c.op === 'step') call({ op: 'step' });
    else {
      const r = call({ op: 'cmd', cmd: c });
      log.push(c);
      return r.error ? new Error(r.error) : null;
    }
    log.push(c);
    return null;
  }

  function view() { V = call({ op: 'view', house: me }); return V; }

  function save() {
    if (mode !== 'solo') return;
    try { localStorage.setItem(SAVE, JSON.stringify({ ...game, log, me })); } catch (e) { /* private window */ }
  }

  function act(cmd) {
    cmd = { ...cmd, faction: me };
    if (mode === 'online') {
      if (!send({ t: 'req', cmd })) toast(t('not_connected'), 'bad');
      return;
    }
    const err = follow(cmd);
    if (err) { toast(errText(err.message), 'bad'); return; }
    save();
    refresh();
  }

  // ------------------------------------------------------------------ helpers on the world

  const port = (id) => D.ports.find((p) => p.id === id);
  const portIx = (id) => D.ports.findIndex((p) => p.id === id);
  const good = (id) => D.goods.find((g) => g.id === id);
  const goodIx = (id) => D.goods.findIndex((g) => g.id === id);
  const route = (id) => D.routes.find((r) => r.id === id);
  const house = (i) => V.houses[i];
  const myHouse = () => V.houses[me];
  const venetian = () => myHouse().city === 'venezia';
  const homeId = () => myHouse().city;
  const pname = (id) => { const p = port(id); return p ? (p.name_period || L(p, 'name')) : id; };
  const pfull = (id) => { const p = port(id); if (!p) return id; const m = L(p, 'name'); return p.name_period && p.name_period !== m ? `${p.name_period} <span class="muted">(${esc(m)})</span>` : esc(m); };
  const gname = (id) => L(good(id), 'name');
  const unit = (id) => L(good(id), 'unit');
  const rname = (id) => L(route(id), 'name');
  const price = (p, g) => V.ports[portIx(p)]?.prices[goodIx(g)];
  const powerName = (id) => L(D.powers.find((p) => p.id === id), 'name');
  const powerColour = (id) => D.powers.find((p) => p.id === id)?.color || '#888';
  const markets = new Set();
  const dateOf = (turn) => { const s = V.settings.start * 4 + turn; return `${seasonName(s % 4)} ${Math.floor(s / 4)}`; };

  function shield(arms, size = 22) {
    const [part, a, b, charge] = (arms || 'plain:argent:gules').split(':');
    const A = TINCT[a] || a || '#ddd', B = TINCT[b] || b || '#999';
    const clip = 'M2 2H30V18Q30 32 16 36Q2 32 2 18Z';
    let fill = '';
    if (part === 'perfess') fill = `<rect x="0" y="0" width="32" height="19" fill="${A}"/><rect x="0" y="19" width="32" height="19" fill="${B}"/>`;
    else if (part === 'perpale') fill = `<rect x="0" y="0" width="16" height="38" fill="${A}"/><rect x="16" y="0" width="16" height="38" fill="${B}"/>`;
    else if (part === 'bend') fill = `<rect width="32" height="38" fill="${A}"/><path d="M-4 2L6 -6L38 34L28 42Z" fill="${B}"/>`;
    else if (part === 'bendy') { fill = `<rect width="32" height="38" fill="${A}"/>`; for (let i = -3; i < 4; i += 2) fill += `<path d="M${i * 9 - 4} 0L${i * 9 + 5} 0L${i * 9 + 45} 38L${i * 9 + 36} 38Z" fill="${B}"/>`; }
    else if (part === 'lozengy') { fill = `<rect width="32" height="38" fill="${A}"/>`; for (let y = 0; y < 40; y += 10) for (let x = (y / 10) % 2 ? 4 : -4; x < 34; x += 16) fill += `<path d="M${x} ${y}L${x + 8} ${y + 5}L${x} ${y + 10}L${x - 8} ${y + 5}Z" fill="${B}"/>`; }
    else if (part === 'fesschequy') { fill = `<rect width="32" height="38" fill="${A}"/>`; for (let x = 0; x < 32; x += 5) for (let r = 0; r < 2; r++) fill += `<rect x="${x}" y="${14 + r * 5}" width="5" height="5" fill="${(x / 5 + r) % 2 ? B : TINCT.argent}"/>`; }
    else fill = `<rect width="32" height="38" fill="${A}"/>`;
    if (charge === 'eagle') fill += '<path d="M16 9l2 4 5-3-2 6 4 1-6 3 1 6-4-3-4 3 1-6-6-3 4-1-2-6 5 3z" fill="#1a1a1a"/>';
    const id = 'c' + Math.random().toString(36).slice(2, 8);
    return `<svg class="shield" viewBox="0 0 32 38" width="${size}" height="${size * 1.19}"><clipPath id="${id}"><path d="${clip}"/></clipPath><g clip-path="url(#${id})">${fill}</g><path d="${clip}" fill="none" stroke="#2f2216" stroke-width="1.6"/></svg>`;
  }
  const hshield = (i, s) => shield(house(i)?.arms, s);
  const hname = (i) => house(i)?.name || '?';

  // ------------------------------------------------------------------ the chart

  function chartState() {
    const st = { ports: [], convoys: [] };
    D.ports.forEach((p, i) => {
      const vp = V.ports[i];
      st.ports.push({
        colour: powerColour(vp.owner), closed: vp.closed, plague: vp.plague, muda: vp.muda,
        market: markets.has(p.id), home: p.id === 'venezia' || p.id === 'genova', mine: myHouse().fattori.includes(p.id),
        selected: sel.port === p.id, label: p.name_period || L(p, 'name'), minor: !markets.has(p.id) && p.id !== 'venezia' && p.id !== 'genova',
      });
    });
    const groups = {};
    for (const c of V.convoys) {
      if (!['sea', 'port', 'loading', 'lost'].includes(c.status) && !(c.status === 'home' && c.home_turn === V.turn)) continue;
      if (c.status === 'lost' && !c.leg) continue;
      const r = route(c.route);
      const owner = c.owner != null ? house(c.owner) : null;
      const patrono = c.galleys.find((g) => g.patrono != null)?.patrono;
      st.convoys.push({
        id: c.id, kind: c.kind, status: c.status, leg: c.status === 'sea' ? c.leg : null, frac: c.frac, port: c.port,
        colour: owner ? owner.color : ROUTE_COLOUR[r.id] || '#9e2a2b', flag: patrono != null ? house(patrono).color : owner?.color,
        path: c.path, mine: isMine(c), selected: sel.convoy === c.id, count: c.kind === 'muda' ? c.sailing : 1, lost: c.status === 'lost',
      });
      groups[c.id] = true;
    }
    return st;
  }

  const isMine = (c) => c.owner === me || c.galleys.some((g) => g.patrono === me) || c.hold.length > 0 || c.orders.length > 0;

  // ------------------------------------------------------------------ the bar

  function bar() {
    const h = myHouse();
    $('date').textContent = `${seasonName(V.season)} ${V.year}`;
    $('me').innerHTML = `${shield(h.arms, 24)}<span class="name">${esc(h.name)}</span>`;
    $('cash').innerHTML = `<b class="${h.cash < 0 ? 'neg' : ''}">${fmt(h.cash)}</b> <span class="lbl">${t('ducats')}</span>`;
    $('hon').innerHTML = `<span class="lbl">${t('honour')}</span><span class="sym" title="${t('honour')}">⚜</span> <b>${fmt1(h.honour)}</b>`;
    $('worth').innerHTML = `<span class="lbl">${t('fortune')}</span> <b>${fmt(h.worth)}</b>`;
    $('bLang').textContent = lang === 'it' ? 'EN' : 'IT';
    const left = V.end_turn - V.turn;
    const end = $('bEnd');
    if (V.over) { end.textContent = t('end_title'); end.disabled = false; }
    else if (mode === 'online' && ready.has(me)) { end.textContent = t('you_ready'); end.disabled = true; }
    else {
      const art = lang === 'it' ? { spring: 'la ', summer: "l'", autumn: "l'", winter: "l'" }[V.season] : '';
      end.textContent = t('end_season', { season: art + seasonName(V.season).toLowerCase() }) + (left <= 1 ? ` · ${t('last_season')}` : '');
      end.disabled = false;
    }
    const rl = $('readyline');
    if (mode === 'online') {
      const waiting = V.players.filter((p) => !ready.has(p) && !away.has(p));
      rl.innerHTML = `${t('players')}: ${V.players.map((p) => `<span class="chips">${hshield(p, 14)}</span> ${esc(hname(p))}${ready.has(p) ? ' ✓' : away.has(p) ? ' ' + t('away') : ''}`).join(' · ')}`
        + (waiting.length && ready.has(me) ? `<br>${t('waiting', { n: waiting.map(hname).join(', ') })}` : '');
    } else rl.innerHTML = `${t('seasons_left', { n: left })}`;
  }

  // ------------------------------------------------------------------ the panel

  const TABS = ['incanto', 'convoys', 'market', 'port', 'ledger', 'chronicle'];
  function tabs() {
    const pending = V.decisions.some((d) => d.choice == null);
    const lots = V.lots.some((l) => l.open);
    $('tabs').innerHTML = TABS.map((k) => {
      const label = k === 'market' ? (venetian() ? t('t_market') : t('t_market_gen')) : t('t_' + k);
      const dot = (k === 'incanto' && lots && venetian()) || (k === 'chronicle' && pending);
      return `<button data-tab="${k}" class="${sel.tab === k ? 'on' : ''}">${label}${dot ? '<i class="dotn"></i>' : ''}</button>`;
    }).join('');
  }

  function pane() {
    const p = $('pane');
    const top = p.scrollTop;
    p.innerHTML = { incanto: paneIncanto, convoys: paneConvoys, market: paneMarket, port: panePort, ledger: paneLedger, chronicle: paneChronicle }[sel.tab]();
    p.scrollTop = top;
  }

  // The incanto.
  function paneIncanto() {
    let h = `<h2>${t('t_incanto')}</h2>`;
    const open = V.lots.filter((l) => l.open);
    if (!venetian()) h += `<p class="note">${t('inc_genoese')}</p>`;
    if (!open.length) h += `<p>${t('inc_none')}</p>`;
    else h += `<p class="note">${t('inc_why')}</p><p class="small muted">${V.settings.ascending ? t('asc_hint', { step: D.params.bid_step }) : t('sealed_hint')}</p>`;
    const byConvoy = {};
    for (const l of open) (byConvoy[l.convoy] = byConvoy[l.convoy] || []).push(l);
    for (const cid in byConvoy) {
      const ls = byConvoy[cid];
      const c = V.convoys.find((x) => x.id === +cid);
      const r = route(c.route);
      const l0 = ls[0];
      h += `<div class="box"><h3>${esc(rname(r.id))} <span class="tag">${ls.length} ${t('galleys')}</span></h3>`;
      h += `<div class="kv"><span>${l0.reserve < 0 ? t('subsidy', { x: fmt(-l0.reserve) }) : t('reserve')}</span><span>${fmt(l0.reserve)} ${t('duc')}</span>`
        + `<span>${t('freight_rates')}</span><span>${l0.freight[0]} / ${l0.freight[1]} ${t('duc')}</span>`
        + `<span>${t('others_tons')}</span><span>${fmt(l0.trade[0])} t / ${fmt(l0.trade[1])} t</span>`
        + `<span>${t('est_value')}</span><span>${fmt(l0.value)} ${t('duc')}</span>`
        + `<span>${t('departs', { season: seasonName(r.sail).toLowerCase() })}</span><span>${fmt(r.capacity)} t</span></div>`;
      h += '<table>';
      for (const l of ls) {
        const roman = ['I', 'II', 'III', 'IV', 'V', 'VI', 'VII', 'VIII'][l.galley];
        let status = '';
        if (V.settings.ascending) {
          const top = l.bids[0];
          status = top ? t('high_bid', { x: fmt(top.amount), house: esc(hname(top.house)) }) : t('no_bids');
        } else status = l.count ? t('bids_sealed', { n: l.count }) : t('no_bids');
        const suggest = l.mine ?? (V.settings.ascending && l.bids[0] ? l.bids[0].amount + D.params.bid_step : Math.max(l.reserve, Math.round(l.reserve + (l.value - l.reserve) * 0.5)));
        h += `<tr><td>${t('galley_n', { n: roman })}<div class="small muted">${status}</div></td><td class="n">`
          + (venetian() ? `<input type="number" step="25" id="bid${l.i}" value="${Math.round(suggest)}"> <button class="mini" data-bid="${l.i}">${l.mine != null ? t('raise') : t('bid')}</button>`
            + (l.mine != null && !V.settings.ascending ? ` <button class="mini" data-withdraw="${l.i}" data-reserve="${l.reserve}">${t('withdraw')}</button>` : '') : '')
          + (l.mine != null ? `<div class="small">${t('your_bid')}: <b>${fmt(l.mine)}</b></div>` : '') + '</td></tr>';
      }
      h += '</table></div>';
    }
    const past = V.lots.filter((l) => !l.open && l.turn === V.turn - 1);
    if (past.length) {
      h += `<h3>${t('last_incanto')}</h3><table>`;
      for (const l of past) {
        const c = V.convoys.find((x) => x.id === l.convoy);
        h += `<tr><td>${esc(rname(c?.route))} ${['I', 'II', 'III', 'IV', 'V', 'VI'][l.galley]}</td><td>${l.winner != null ? `${hshield(l.winner, 14)} ${t('won_by', { house: esc(hname(l.winner)), x: fmt(l.price) })}` : `<span class="muted">${t('unsold')}</span>`}</td></tr>`;
      }
      h += '</table>';
    }
    // The calendar.
    h += `<h3>${lang === 'it' ? 'Il calendario delle mude' : 'The calendar of the mude'}</h3><table>`;
    for (const r of D.routes.filter((x) => x.kind === 'muda' && x.from <= V.year && V.year <= x.to)) {
      h += `<tr><td>${esc(rname(r.id))}</td><td class="small">${t('inc_next', { route: '', season: seasonName(r.incanto).toLowerCase() }).replace(/\s+/g, ' ')}</td></tr>`;
    }
    return h + '</table>';
  }

  // The convoys.
  function convoyStatus(c) {
    const s = c.status;
    if (s === 'auction') return t('cv_status_auction');
    if (s === 'loading') return t('cv_status_loading', { port: pname(c.path[0]), season: seasonName(V.season).toLowerCase() });
    if (s === 'sea') return t('cv_status_sea', { from: pname(c.leg?.[0]), to: pname(c.leg?.[1]) });
    if (s === 'port') return t('cv_status_port', { port: pname(c.port), days: c.wait });
    if (s === 'home') return t('cv_status_home', { port: pname(c.path[0]) });
    if (s === 'lost') return t('cv_status_lost');
    return t('cv_status_cancelled');
  }

  function canShip(c) {
    if (c.kind === 'muda') return venetian();
    return c.owner === me;
  }

  function paneConvoys() {
    let h = `<h2>${t('t_convoys')}</h2>`;
    // Charter a private ship.
    const lines = D.routes.filter((r) => r.kind === 'private' && r.city === homeId() && r.from <= V.year && V.year <= r.to);
    h += `<details class="box"><summary><b>${t('charter_title')}</b></summary><p class="note">${t('charter_note')}</p><table>`;
    for (const r of lines) {
      const fee = Math.round(r.hire * r.capacity * D.params.charter_fee);
      h += `<tr><td>${esc(rname(r.id))}<div class="small muted">${t('charter_cost', { fee: fmt(fee), hire: r.hire })} · ${fmt(r.capacity)} t</div></td><td class="n"><button class="mini" data-charter="${r.id}">${t('charter')}</button></td></tr>`;
    }
    h += '</table></details>';
    const list = V.convoys.filter((c) => c.status !== 'cancelled').sort((a, b) => (isMine(b) - isMine(a)) || (a.status === 'home') - (b.status === 'home') || b.id - a.id);
    if (!list.length) h += `<p>${t('cv_none')}</p>`;
    for (const c of list) h += convoyBox(c);
    return h;
  }

  function convoyBox(c) {
    const r = route(c.route);
    const ship = canShip(c);
    let h = `<div class="box${sel.convoy === c.id ? ' sel' : ''}" data-focus-convoy="${c.id}"><h3>${esc(rname(r.id))} <span class="tag">${c.year}</span>${c.kind === 'muda' ? `<span class="tag">${c.galleys.length} ${t('galleys')}</span>` : `<span class="tag">${t('ship')}</span>`}</h3>`;
    h += `<div class="small"><i>${esc(convoyStatus(c))}</i></div>`;
    const pats = c.kind === 'muda' ? c.galleys.filter((g) => g.patrono != null) : [];
    if (pats.length) h += `<div class="row small">${t('patroni')}: ${pats.map((g) => `${hshield(g.patrono, 14)}${g.lost ? '†' : ''}`).join(' ')}</div>`;
    else if (c.owner != null) h += `<div class="row small">${hshield(c.owner, 14)} ${esc(hname(c.owner))}</div>`;
    const cap = c.capacity * Math.max(1, c.sailing);
    const used = c.back ? c.tons_back + c.others : c.status === 'sea' || c.status === 'port' ? c.tons_out + c.others : c.booked + c.trade[0] * Math.max(1, c.sailing);
    h += `<div class="small muted">${t('capacity')}: ${fmt(cap)} t · ${c.status === 'loading' || c.status === 'auction' ? t('booked') : t('on_board')} ${fmt(Math.min(used, cap * 1.5))} t</div><div class="bars"><i style="width:${Math.min(100, (100 * used) / cap)}%;background:${ROUTE_COLOUR[r.id] || house(c.owner ?? 0).color}"></i></div>`;
    if (c.incidents.length) h += `<div class="small">${t('incidents')}: ${c.incidents.slice(-4).map((i) => `${t('i_' + i.kind)} (${pname(D.ports[i.at]?.id)})`).join(', ')}</div>`;
    // My goods.
    const mine = [];
    for (const x of c.hold) mine.push(`<li>${fmt(x.qty)} ${esc(unit(x.good))} ${esc(gname(x.good))} — ${x.back ? t('home_from', { port: '…' }).replace(' …', '') : t('to_sell_at', { port: esc(pname(x.to)) })} <span class="muted small">(${fmt(x.value)} ${t('duc')})</span></li>`);
    for (const o of c.orders) mine.push(`<li>${fmt(o.qty)} ${esc(unit(o.good))} ${esc(gname(o.good))} — ${o.back ? t('home_from', { port: esc(pname(o.port)) }) : t('to_sell_at', { port: esc(pname(o.port)) })} <span class="tag">${t('ordered')}</span>`
      + (ship ? ` <button class="mini" data-unload='${esc(JSON.stringify({ convoy: c.id, good: o.good, qty: -o.qty, port: o.port, way: o.back ? 'back' : 'out' }))}'>${t('remove')}</button>` : '') + '</li>');
    if (mine.length) h += `<div class="small"><b>${t('your_cargo')}</b><ul style="margin:2px 0 4px 18px;padding:0">${mine.join('')}</ul></div>`;
    if (!ship || !['auction', 'loading', 'sea', 'port'].includes(c.status)) {
      if (c.kind === 'muda' && !venetian()) h += `<div class="small muted">${t('cv_genoese')}</div>`;
      return h + '</div>';
    }
    const home = c.path[0];
    const fine = (g) => good(g).fine && c.kind === 'private' && venetian();
    // Out.
    if (c.status === 'auction' || c.status === 'loading') {
      const stock = V.stock[home] || {};
      const opts = D.goods.filter((g) => stock[g.id] > 0 && !fine(g.id) && r.markets.some((m) => price(m, g.id)));
      h += `<div class="row small"><b>${t('load_out')}</b></div>`;
      if (opts.length) {
        h += `<div class="row"><select id="og${c.id}">${opts.map((g) => `<option value="${g.id}">${esc(L(g, 'name'))} (${fmt(stock[g.id])})</option>`).join('')}</select>`
          + `<select id="om${c.id}">${r.markets.map((m) => `<option value="${m}">${esc(pname(m))}</option>`).join('')}</select>`
          + `<input type="number" id="oq${c.id}" min="1" value="${Math.floor(stock[opts[0].id])}"> <button class="mini" data-loadout="${c.id}">${t('add')}</button></div>`;
      } else h += `<div class="small muted">${lang === 'it' ? 'Il magazzino non ha nulla che si venda dove va. Comprate al Rialto prima.' : 'Nothing in the warehouse sells where it goes. Buy at the market first.'}</div>`;
    }
    // Back.
    const backMarkets = r.markets.filter((m) => {
      const j = c.path.indexOf(m, Math.floor(c.path.length / 2));
      return j >= 0 && (c.at < j || (c.at === j && c.status === 'port')) && !V.ports[portIx(m)].closed;
    });
    if (backMarkets.length) {
      const opts = D.goods.filter((g) => !fine(g.id) && backMarkets.some((m) => price(m, g.id)) && price(home, g.id));
      h += `<div class="row small"><b>${t('order_back')}</b></div><div class="row"><select id="bg${c.id}">${opts.map((g) => {
        const best = backMarkets.filter((m) => price(m, g.id)).map((m) => price(m, g.id)[0]);
        const cheap = Math.min(...best), at = price(home, g.id)[1];
        const m = Math.round(100 * (at / cheap - 1));
        return `<option value="${g.id}">${esc(L(g, 'name'))} ${fmt1(cheap)}→${fmt1(at)} (${m > 0 ? '+' : ''}${m}%)</option>`;
      }).join('')}</select><select id="bm${c.id}">${backMarkets.map((m) => `<option value="${m}">${esc(pname(m))}</option>`).join('')}</select>`
        + `<input type="number" id="bq${c.id}" min="1" value="20"> <button class="mini" data-loadback="${c.id}">${t('add')}</button></div>`;
    }
    h += `<div class="row small"><b>${t('insurance')}</b> ${t('premium', { out: fmt1(c.premium[0] * 100), back: fmt1(c.premium[1] * 100) })}</div>`
      + `<div class="row"><input type="range" min="0" max="100" step="10" id="cov${c.id}" value="${Math.round(c.cover * 100)}" class="grow"> <span id="covl${c.id}">${Math.round(c.cover * 100)}%</span> <button class="mini" data-insure="${c.id}">${t('insure')}</button></div>`;
    return h + '</div>';
  }

  // The market at home and the fondachi.
  function marketTable(p, trade) {
    const stock = V.stock[p] || {};
    const home = p === homeId();
    let h = `<table class="mkt"><tr><th>${t('good')}</th><th class="n">${t('mk_price')}</th>${home ? '' : ''}<th class="n">${t('mk_have')}</th><th></th></tr>`;
    for (const g of D.goods) {
      const pr = price(p, g.id);
      if (!pr && !stock[g.id]) continue;
      const trend = pr ? Math.round(100 * ((pr[0] + pr[1]) / 2 / pr[2] - 1)) : 0;
      h += `<tr><td><span class="gn">${esc(L(g, 'name'))}</span>${g.fine ? ` <span title="${lang === 'it' ? 'merce fine' : 'fine good'}">✦</span>` : ''}<div class="small muted">${esc(L(g, 'unit'))}, ${g.kg < 1 ? g.kg * 1000 + ' g' : g.kg + ' kg'}</div></td>`
        + `<td class="n">${pr ? `${fmt1(pr[0])} / ${fmt1(pr[1])}<div class="small ${trend > 3 ? 'neg' : trend < -3 ? 'pos' : 'muted'}">${trend > 0 ? '+' : ''}${trend}%</div>` : '—'}</td>`
        + `<td class="n">${stock[g.id] ? fmt(stock[g.id]) : ''}</td>`
        + `<td class="n">${trade && pr ? `<input type="number" min="1" value="10" id="q_${p}_${g.id}" class="q"> <button class="mini" data-buy="${p}|${g.id}">${t('mk_buy')}</button> <button class="mini" data-sell="${p}|${g.id}" ${stock[g.id] ? '' : 'disabled'}>${t('mk_sell')}</button>` : ''}</td></tr>`;
    }
    return h + '</table>';
  }

  function paneMarket() {
    const home = homeId();
    let h = `<h2>${t('mk_home', { port: esc(pname(home)) })}</h2>`;
    if (V.ports[portIx(home)].muda) h += `<p class="note">${t('muda_here')}</p>`;
    h += `<p class="small muted">${lang === 'it' ? 'Prezzi in ducati per unità; la percentuale dice quanto il prezzo è sopra o sotto il solito.' : 'Prices in ducats a unit; the percentage says how far the price is above or below its usual level.'}</p>`;
    h += marketTable(home, true);
    h += `<h3>${t('mk_fondaci')}</h3>`;
    const f = myHouse().fattori;
    if (!f.length) h += `<p class="note">${t('mk_none_abroad')}</p>`;
    for (const p of f) h += `<div class="box"><h3>${pfull(p)}</h3>${V.ports[portIx(p)].muda ? `<p class="note">${t('muda_here')}</p>` : ''}${marketTable(p, true)}</div>`;
    return h;
  }

  // A port.
  function panePort() {
    if (!sel.port) {
      let h = `<h2>${t('t_port')}</h2><p class="note">${t('pt_pick')}</p><table>`;
      for (const p of D.ports.filter((x) => markets.has(x.id) || x.id === homeId())) {
        const vp = V.ports[portIx(p.id)];
        h += `<tr data-port="${p.id}" style="cursor:pointer"><td><span style="color:${powerColour(vp.owner)}">●</span> ${pfull(p.id)}</td><td class="small">${vp.closed ? `<span class="tag red">${t('pt_closed')}</span>` : ''}${vp.plague ? `<span class="tag red">${t('pt_plague')}</span>` : ''}${vp.muda ? '<span class="tag gold">muda</span>' : ''}${myHouse().fattori.includes(p.id) ? `<span class="tag gold">${t('pt_fattore')}</span>` : ''}</td></tr>`;
      }
      return h + '</table>';
    }
    const p = port(sel.port), i = portIx(sel.port), vp = V.ports[i];
    let h = `<h2>${esc(p.name_period || L(p, 'name'))}</h2><div class="small">${esc(p.name_it)} · ${esc(p.name_en)}</div>`;
    h += `<div class="row"><span style="color:${powerColour(vp.owner)}">●</span> ${t('pt_owner', { power: esc(powerName(vp.owner)) })}${vp.colony ? ` <span class="tag gold">${t('pt_colony')}</span>` : ''}${vp.closed ? `<span class="tag red">${t('pt_closed')}</span>` : ''}${vp.plague ? `<span class="tag red">${t('pt_plague')}</span>` : ''}${vp.muda ? '<span class="tag gold">muda</span>' : ''}</div>`;
    if (p.id !== homeId()) {
      const has = myHouse().fattori.includes(p.id);
      const cost = D.params.fattore_outfit * (vp.colony ? 0.5 : 1), sal = D.params.fattore_salary * (vp.colony ? 0.5 : 1);
      h += `<div class="box"><b>${t('pt_fattore')}</b><p class="note">${t('pt_fattore_why')}</p>`
        + (has ? `<div class="row">${t('pt_has')} <button class="mini" data-fattore="${p.id}" data-on="0">${t('pt_recall')}</button></div>`
          : `<button class="mini" data-fattore="${p.id}" data-on="1" ${vp.closed ? 'disabled' : ''}>${t('pt_send', { x: fmt(cost), y: fmt(sal) })}</button>`) + '</div>';
    }
    h += `<h3>${t('pt_prices')}</h3>`;
    h += marketTable(p.id, p.id === homeId() || myHouse().fattori.includes(p.id));
    const calls = D.routes.filter((r) => r.path.includes(p.id) && r.from <= V.year && V.year <= r.to);
    if (calls.length) h += `<h3>${t('pt_calls')}</h3><p class="small">${calls.map((r) => esc(rname(r.id)) + (r.markets.includes(p.id) ? ' ★' : '')).join(' · ')}</p>`;
    const links = [];
    if (p.wikidata) links.push(`<a href="https://www.wikidata.org/wiki/${p.wikidata}" target="_blank" rel="noopener">Wikidata ${p.wikidata}</a>`);
    if (p.pleiades) links.push(`<a href="${p.pleiades}" target="_blank" rel="noopener">Pleiades</a>`);
    if (links.length) h += `<p class="small">${links.join(' · ')}</p>`;
    return h;
  }

  // The ledger.
  function worthChart() {
    const W = 400, H = 170, P = 26;
    const series = V.houses.map((x) => x.series);
    const n = Math.max(2, ...series.map((s) => s.length));
    const max = Math.max(1, ...series.flat());
    const X = (i) => P + ((W - P - 6) * i) / (n - 1), Y = (v) => H - 18 - ((H - 26) * v) / max;
    let s = `<svg class="chart-svg" viewBox="0 0 ${W} ${H}">`;
    for (let k = 0; k <= 4; k++) { const v = (max * k) / 4; s += `<line x1="${P}" x2="${W}" y1="${Y(v)}" y2="${Y(v)}" stroke="#d8c59c" stroke-width="0.6"/><text x="2" y="${Y(v) + 3}">${fmt(v / 1000)}k</text>`; }
    V.houses.forEach((x, i) => {
      s += `<polyline fill="none" stroke="${x.color}" stroke-width="${i === me ? 2.6 : 1.4}" points="${x.series.map((v, j) => `${X(j).toFixed(1)},${Y(v).toFixed(1)}`).join(' ')}"/>`;
    });
    const y0 = V.settings.start;
    for (let j = 0; j < n; j += Math.max(4, Math.ceil(n / 24) * 4)) s += `<text x="${X(j) - 10}" y="${H - 4}">${y0 + j / 4}</text>`;
    return s + '</svg>';
  }

  function paneLedger() {
    const order = V.standing;
    let h = `<h2>${t('lg_standing')}</h2><table><tr><th></th><th>${t('lg_house')}</th><th class="n">${t('lg_fortune')}</th><th class="n">${t('lg_honour')}</th><th class="n">${t('lg_score')}</th></tr>`;
    order.forEach((i, k) => {
      const x = house(i);
      h += `<tr${i === me ? ' style="font-weight:bold"' : ''}><td>${k + 1}.</td><td>${hshield(i, 16)} ${esc(x.name)}${x.human && i !== me ? ' <span class="tag">♙</span>' : ''}</td><td class="n">${fmt(x.worth)}</td><td class="n">${fmt1(x.honour)}</td><td class="n">${fmt(x.score)}</td></tr>`;
    });
    h += `</table><h3>${t('lg_chart')}</h3>${worthChart()}`;
    const x = myHouse();
    h += `<div class="kv"><span>${t('lg_cash')}</span><span>${fmt(x.cash)}</span><span>${t('lg_monte')}</span><span>${fmt(x.monte)}</span><span>${t('honour')}</span><span>${fmt1(x.honour)}</span></div>`;
    h += `<h3>${t('lg_entries')}</h3><table class="ledger">`;
    let last = null;
    for (const e of V.ledger.slice(0, 120)) {
      const when = e.turn !== last ? dateOf(e.turn) : '';
      last = e.turn;
      const what = [t('k_' + e.kind.replace(/-/g, '_'))];
      if (e.good != null) what.push(`${fmt(e.qty)} ${esc(D.goods[e.good] ? L(D.goods[e.good], 'name') : '')}`);
      if (e.port != null) what.push(esc(pname(D.ports[e.port].id)));
      if (e.convoy != null) { const c = V.convoys.find((y) => y.id === e.convoy); if (c) what.push(esc(rname(c.route))); }
      if (e.event != null) what.push(esc(evTitle(D.events[e.event])));
      h += `<tr><td>${when}</td><td class="small">${what.join(' · ')}</td><td class="n ${e.amount < 0 ? 'neg' : 'pos'}">${e.amount > 0 ? '+' : ''}${fmt(e.amount)}</td></tr>`;
    }
    return h + '</table>';
  }

  // The chronicle.
  const fiction = () => V.settings.chance;
  const evTitle = (e) => (fiction() && e[`fiction_title_${lang}`]) || L(e, 'title');
  const evText = (e) => (fiction() && e[`fiction_${lang}`]) || L(e, 'text');
  function evDate(e, turn) {
    if (fiction()) return dateOf(turn);
    const [y, m, d] = e.date.split('-').map(Number);
    if (!m) return String(y);
    const mon = new Date(2000, m - 1, 1).toLocaleString(lang === 'it' ? 'it-IT' : 'en-GB', { month: 'long' });
    return d ? `${d} ${mon} ${y}` : `${mon} ${y}`;
  }
  function sources(e) {
    if (fiction() || !e.sources?.length) return '';
    return `<div class="sources">${t('ch_sources')}: ${e.sources.map((s) => s.url ? `<a href="${esc(s.url)}" target="_blank" rel="noopener">${esc(s.title || s.url)}</a>` : esc(s.title)).join(' · ')}</div>`;
  }

  /** What an effect line does, in words. */
  function effectText(line) {
    const w = line.split(/\s+/);
    const it = lang === 'it';
    const forN = (i) => (w[i] === 'for' ? (it ? ` per ${w[i + 1]} stagioni` : ` for ${w[i + 1]} seasons`) : '');
    const who = (x) => ({ all: it ? 'ogni casa' : 'every house', venetian: it ? 'le case veneziane' : 'Venetian houses', genoese: it ? 'le case genovesi' : 'Genoese houses', me: it ? 'la vostra casa' : 'your house' }[x] || x);
    const goodsName = (g) => (g === 'all' ? (it ? 'tutto' : 'everything') : good(g) ? gname(g) : ({ spice: it ? 'spezie' : 'spices', food: it ? 'viveri' : 'food', raw: it ? 'materie prime' : 'raw goods' }[g] || g));
    const sea = (x) => { const r = D.regions.find((y) => y.id === x); return r ? L(r, 'name') : route(x) ? rname(x) : x; };
    const pct = (x) => `${+x >= 1 ? '+' : '−'}${Math.round(Math.abs(+x - 1) * 100)}%`;
    switch (w[0]) {
      case 'owner': return it ? `${pname(w[1])} passa a: ${powerName(w[2])}` : `${pname(w[1])} passes to ${powerName(w[2])}`;
      case 'close': return w[1] === 'route' ? `${rname(w[2])}: ${it ? 'sospese' : 'suspended'}${forN(3)}` : `${pname(w[1])} ${it ? 'chiuso ai traffici' : 'closed to trade'}${forN(2)}`;
      case 'open': return `${w[1] === 'route' ? rname(w[2]) : pname(w[1])} ${it ? 'riapre' : 'opens again'}`;
      case 'risk': return w[1] === 'all' ? `${it ? 'Pericolo in ogni mare' : 'Danger on every sea'} ${pct(w[3])}${forN(4)}` : `${it ? 'Pericolo' : 'Danger'}: ${sea(w[1] === 'route' ? w[2] : w[1])} ${pct(w[1] === 'route' ? w[4] : w[3])}${forN(w[1] === 'route' ? 5 : 4)}`;
      case 'price': return `${it ? 'Prezzo' : 'Price'}: ${goodsName(w[2])} ${w[1] === 'all' ? (it ? 'ovunque' : 'everywhere') : (it ? 'a ' : 'at ') + pname(w[1])} ${pct(w[4])}${forN(5)}`;
      case 'seize': return `${it ? 'Sequestro delle merci nei fondachi di' : 'Goods in the fondachi seized at'} ${pname(w[1])}${w[2] === 'share' ? ` (${Math.round(+w[3] * 100)}%)` : ''}`;
      case 'plague': return `${it ? 'Peste a' : 'Plague at'} ${pname(w[1])}${forN(2)}`;
      case 'loan': return `${it ? 'Prestito forzoso al Monte' : 'Forced loan to the Monte'}: ${Math.round(+w[2] * 100)}% ${it ? 'dei ducati di' : 'of the ducats of'} ${who(w[1])}`;
      case 'route': return `${rname(w[1])}: ${w[2] === 'on' ? (it ? 'il viaggio comincia' : 'the voyage begins') : (it ? 'il viaggio cessa' : 'the voyage ends')}`;
      case 'trade': return `${it ? 'Merci di altri mercanti su' : 'Other merchants\' goods on'} ${rname(w[1])} ${pct(w[3])}${forN(4)}`;
      case 'toll': return `${rname(w[1])}: ${+w[2] < 0 ? (it ? 'sconto' : 'rebate') : (it ? 'dazio' : 'duty')} ${Math.abs(+w[2])} ${t('duc')} ${it ? 'a tonnellata' : 'a ton'}${forN(3)}`;
      case 'galleys': return `${rname(w[1])}: ${w[3]} ${t('galleys')}${forN(4)}`;
      case 'reserve': return `${rname(w[1])}: ${t('reserve').toLowerCase()} ${+w[3] > 0 ? '+' : ''}${w[3]} ${t('duc')}`;
      case 'cash': return `${who(w[1])}: ${w[2] === 'add' ? (+w[3] > 0 ? '+' : '') + w[3] + ' ' + t('duc') : '×' + w[3]}`;
      case 'honour': return `${who(w[1])}: ${t('honour').toLowerCase()} ${+w[3] > 0 ? '+' : ''}${w[3]}`;
      default: return line;
    }
  }
  const effects = (lines) => (lines?.length ? `<p class="small effects">${lines.map((l) => esc(effectText(l))).join(' · ')}</p>` : '');

  function options(ei) {
    const d = V.decisions.find((x) => x.event === ei);
    if (!d) return '';
    const e = D.events[ei];
    if (d.choice != null) return `<p class="small"><b>${t('decided')}:</b> ${esc(L(e.options[d.choice], 'label'))}</p>`;
    return `<p><b>${t('decide')}</b></p><div class="opts">${e.options.map((o) => `<button class="ghost" data-answer="${ei}|${o.id}">${esc(L(o, 'label'))}${o.do.length ? `<span class="small muted"> — ${o.do.map((l) => esc(effectText(l))).join(', ')}</span>` : ''}</button>`).join('')}</div>`;
  }

  function paneChronicle() {
    let h = `<h2>${t('t_chronicle')}</h2>`;
    if (fiction()) h += `<p class="note">${t('ch_fiction')}</p>`;
    const fired = V.fired.filter((f) => !f.past).slice().reverse();
    for (const f of fired) {
      const e = D.events[f.event];
      h += `<div class="box"><div class="small muted">${evDate(e, f.turn)}</div><h3>${esc(evTitle(e))}</h3><p>${esc(evText(e))}</p>${effects(e.do)}${options(f.event)}${sources(e)}</div>`;
    }
    if (!fired.length) h += `<p class="muted">${t('ch_none')}</p>`;
    const past = V.fired.filter((f) => f.past);
    if (past.length && !fiction()) h += `<details class="box"><summary>${t('ch_past')} (${past.length})</summary><ul>${past.map((f) => `<li class="small">${evDate(D.events[f.event])}: ${esc(evTitle(D.events[f.event]))}</li>`).join('')}</ul></details>`;
    h += `<h3>${lang === 'it' ? 'Notizie' : 'News'}</h3><ul class="news small">${V.news.slice().reverse().filter(newsFor).slice(0, 30).map((n) => `<li>${dateOf(n.turn)}: ${newsText(n)}</li>`).join('')}</ul>`;
    return h;
  }

  const newsFor = (n) => n.house == null || n.house === me;
  function newsText(n) {
    const c = n.convoy != null ? V.convoys.find((x) => x.id === n.convoy) : null;
    const routeId = c?.route;
    return esc(t('n_' + n.kind.replace(/-/g, '_'), { route: routeId ? rname(routeId) : '', port: n.port != null ? pname(D.ports[n.port].id) : '', x: fmt(n.amount) }));
  }

  // ------------------------------------------------------------------ refresh, events

  function refresh(skipChart) {
    view();
    bar();
    tabs();
    pane();
    if (!skipChart) MudeMap.draw(chartState());
  }

  let queue = [];
  function modal(html, onClose) {
    $('card').innerHTML = html;
    $('modal').hidden = false;
    $('modal').onclick = (e) => {
      const b = e.target.closest('[data-close]');
      if (!b) return;
      $('modal').hidden = true;
      if (onClose) onClose();
    };
  }
  function nextCard() {
    const c = queue.shift();
    if (c) c(); else if (V.over) endScreen();
  }

  /** After a season: what happened, then each new event's card. */
  function report(before) {
    const turn = V.turn;
    const news = V.news.filter((n) => n.turn === turn - 1 && newsFor(n) && n.kind !== 'decree');
    const fired = V.fired.filter((f) => !f.past && f.turn === turn);
    const income = V.ledger.filter((e) => e.turn === turn - 1).reduce((a, e) => a + e.amount, 0);
    queue = [];
    queue.push(() => {
      const delta = myHouse().worth - (before ? before.houses[me].worth : myHouse().worth);
      modal(`<div class="date">${t('season_report', { season: seasonName(SEASONS[(SEASONS.indexOf(V.season) + 3) % 4]), year: V.season === 'spring' ? V.year - 1 : V.year })}</div><h2>${lang === 'it' ? 'Lettere e notizie' : 'Letters and news'}</h2>`
        + (news.length ? `<ul class="news">${news.map((n) => `<li>${newsText(n)}</li>`).join('')}</ul>` : `<p>${t('nothing_new')}</p>`)
        + `<div class="kv"><span>${lang === 'it' ? 'Movimenti di cassa' : 'Cash moved'}</span><span class="${income < 0 ? 'neg' : 'pos'}">${income > 0 ? '+' : ''}${fmt(income)} ${t('duc')}</span><span>${t('fortune')}</span><span class="${delta < 0 ? 'neg' : 'pos'}">${fmt(myHouse().worth)} (${delta > 0 ? '+' : ''}${fmt(delta)})</span></div>`
        + `<div class="opts"><button class="primary" data-close>${t('ok')}</button></div>`, nextCard);
    });
    for (const f of fired) queue.push(() => eventCard(f));
    nextCard();
  }

  function eventCard(f) {
    const e = D.events[f.event];
    const pending = V.decisions.some((d) => d.event === f.event && d.choice == null);
    modal(`<svg class="vignette" viewBox="-30 -30 60 40">${galleyVignette()}</svg><div class="date">${evDate(e, f.turn)}</div><h2>${esc(evTitle(e))}</h2><p>${esc(evText(e))}</p>${effects(e.do)}`
      + (pending ? options(f.event) : '') + sources(e)
      + `<div class="opts">${pending ? '' : `<button class="primary" data-close>${t('ok')}</button>`}</div>`, nextCard);
  }

  function galleyVignette() {
    return '<path d="M-26 0 Q-24 6 -14 6 L20 6 Q27 4 29 -1 Z" fill="#5a3a22" stroke="#2f2216"/><path d="M-12 -2 L22 -26 Q10 -8 6 1 Z" fill="#f4ead2" stroke="#2f2216"/><path d="M3 -24 L12 -21 L3 -18Z" fill="#9e2a2b"/>'
      + Array.from({ length: 8 }, (_, i) => `<line x1="${-18 + i * 5}" y1="6" x2="${-22 + i * 5}" y2="13" stroke="#2f2216"/>`).join('')
      + '<path d="M-30 10 Q-20 7 -10 10 T10 10 T30 10" fill="none" stroke="#4b6f8a"/>';
  }

  function endScreen() {
    const order = V.standing;
    const rank = order.indexOf(me);
    const x = myHouse();
    const landed = {};
    for (const l of V.landed) landed[l.good] = (landed[l.good] || 0) + l.qty;
    try { localStorage.setItem(LANDINGS, JSON.stringify({ game: 'mude', start: V.settings.start, years: V.settings.years, landed: V.landed.map((l) => ({ year: l.year, good: D.goods[l.good].id, qty: l.qty, price: l.price })) })); } catch (e) { /* none */ }
    modal(`<div class="date">${t('n_end')}</div><h2>${t('end_title')}</h2><p>${t('end_epilogue_' + Math.min(4, rank + 1))}</p><table>`
      + order.map((i, k) => `<tr${i === me ? ' style="font-weight:bold"' : ''}><td>${k + 1}.</td><td>${hshield(i, 18)} ${esc(hname(i))}</td><td class="n">${fmt(house(i).score)}</td></tr>`).join('')
      + `</table><p class="small">${t('end_score', { f: fmt(x.worth), h: fmt1(x.honour), v: D.params.honour_value, s: fmt(x.score) })}</p>${worthChart()}`
      + `<h3>${t('end_landed')}</h3><p class="small">${Object.entries(landed).map(([g, q]) => `${fmt(q)} ${esc(L(D.goods[g], 'unit'))} ${esc(L(D.goods[g], 'name'))}`).join(' · ') || '—'}</p><p class="note">${t('landed_note')}</p>`
      + `<div class="opts"><button class="primary" id="bAgain">${t('new_game')}</button><button class="ghost" data-close>${t('close')}</button></div>`);
    $('bAgain').onclick = () => { try { localStorage.removeItem(SAVE); } catch (e) { /* none */ } location.href = location.pathname; };
  }

  // ------------------------------------------------------------------ input

  function wire() {
    $('tabs').onclick = (e) => { const b = e.target.closest('[data-tab]'); if (b) { sel.tab = b.dataset.tab; tabs(); pane(); $('pane').scrollTop = 0; } };
    $('pane').addEventListener('input', (e) => {
      if (e.target.id?.startsWith('cov')) $('covl' + e.target.id.slice(3)).textContent = e.target.value + '%';
    });
    $('pane').onclick = (e) => {
      const b = e.target.closest('button, [data-port], [data-focus-convoy]');
      if (!b) return;
      const d = b.dataset;
      if (d.bid) act({ op: 'bid', lot: +d.bid, amount: +$('bid' + d.bid).value });
      else if (d.withdraw) act({ op: 'bid', lot: +d.withdraw, amount: +d.reserve - 1 });
      else if (d.charter) act({ op: 'charter', route: d.charter });
      else if (d.loadout) act({ op: 'load', convoy: +d.loadout, good: $('og' + d.loadout).value, port: $('om' + d.loadout).value, qty: +$('oq' + d.loadout).value, way: 'out' });
      else if (d.loadback) act({ op: 'load', convoy: +d.loadback, good: $('bg' + d.loadback).value, port: $('bm' + d.loadback).value, qty: +$('bq' + d.loadback).value, way: 'back' });
      else if (d.unload) act({ op: 'load', ...JSON.parse(d.unload) });
      else if (d.insure) act({ op: 'insure', convoy: +d.insure, cover: +$('cov' + d.insure).value });
      else if (d.buy || d.sell) {
        const [p, g] = (d.buy || d.sell).split('|');
        const q = Math.max(1, Math.floor(+$(`q_${p}_${g}`).value || 0));
        act({ op: 'trade', port: p, good: g, qty: d.buy ? q : -q });
      } else if (d.fattore) act({ op: 'fattore', port: d.fattore, on: +d.on });
      else if (d.answer) { const [ev, o] = d.answer.split('|'); act({ op: 'answer', event: +ev, option: o }); }
      else if (d.port && b.tagName === 'TR') { sel.port = d.port; pane(); MudeMap.draw(chartState()); focusPort(d.port); }
      else if (d.focusConvoy && b.tagName === 'DIV' && !e.target.closest('input, select, button')) { sel.convoy = +d.focusConvoy; MudeMap.draw(chartState()); pane(); }
    };
    $('card').addEventListener('click', (e) => {
      const b = e.target.closest('[data-answer]');
      if (!b) return;
      const [ev, o] = b.dataset.answer.split('|');
      act({ op: 'answer', event: +ev, option: o });
      $('modal').hidden = true;
      nextCard();
    });
    $('bEnd').onclick = endSeason;
    $('bLang').onclick = $('bLang2').onclick = () => {
      lang = lang === 'it' ? 'en' : 'it';
      try { localStorage.setItem('lemude.lang', lang); } catch (e) { /* none */ }
      document.documentElement.lang = lang;
      if (started) { initChart(); refresh(); } else { initChart(); titleScreen(); }
    };
    $('bMenu').onclick = () => {
      modal(`<h2>${t('menu')}</h2><p class="small">${t('fingerprint')}: <code>${V.fingerprint}</code> · seed ${V.seed}</p>`
        + (mode === 'online' && net?.owner ? `<p><button class="ghost" id="bPause">${paused ? t('resume') : t('pause')}</button></p>` + V.players.filter((p) => p !== me).map((p) => `<p><button class="ghost" data-release="${p}">${t('hand_over')}: ${esc(hname(p))}</button></p>`).join('') : '')
        + `<p><a href="https://ingmmo.com/lilienstern/mude.html" target="_blank" rel="noopener">${t('docs')}</a></p><div class="opts"><button class="ghost" id="bQuit">${t('save_quit')}</button><button class="primary" data-close>${t('close')}</button></div>`);
      $('bQuit').onclick = () => { location.href = location.pathname; };
      if ($('bPause')) $('bPause').onclick = () => send({ t: 'pause' });
      $('card').querySelectorAll('[data-release]').forEach((b) => { b.onclick = () => send({ t: 'release', faction: +b.dataset.release }); });
    };
    $('zoom').onclick = (e) => { const z = e.target.dataset.z; if (z === '0') MudeMap.home(); else if (z) MudeMap.zoom(+z); };
  }

  function focusPort(id) { const p = port(id); if (p && window.innerWidth > 760) MudeMap.focus(p.lon, p.lat, 900); }

  function endSeason() {
    if (V.over) { endScreen(); return; }
    if (mode === 'online') { send({ t: 'ready' }); ready.add(me); bar(); return; }
    const before = V;
    follow({ op: 'step' });
    save();
    refresh();
    report(before);
  }

  // ------------------------------------------------------------------ the title screen

  function initChart() {
    const words = lang === 'it'
      ? { adriatic: 'Golfo di Venezia', blacksea: 'Mar Maggiore', aegean: 'Arcipelago', ocean: 'Mare Oceano', levant: 'Mar di Levante', med: 'Mare Mediterraneo', channel: 'Canale di Fiandra', barbary: 'Mar di Barberia', cartouche: 'Carta da navegar per le mude di San Marco', cartouche2: 'e per le navi di Zenova', scale: 'Scala di miglia (di circa 1,25 km)' }
      : { adriatic: 'Gulf of Venice', blacksea: 'The Greater Sea', aegean: 'The Archipelago', ocean: 'The Ocean Sea', levant: 'Sea of the Levant', med: 'Mediterranean Sea', channel: 'Channel of Flanders', barbary: 'Sea of Barbary', cartouche: 'A sailing chart for the galleys of Saint Mark', cartouche2: 'and the carracks of Genoa', scale: 'Scale of miles (about 1.25 km each)' };
    const ports = JSON.parse(files['world/ports.geojson']).features.map((f) => ({ ...f.properties, lon: f.geometry.coordinates[0], lat: f.geometry.coordinates[1] }));
    MudeMap.init($('chart'), { ...world, ports, words }, {
      onPort: (id) => { if (!started) return; sel.port = id; sel.tab = 'port'; tabs(); pane(); MudeMap.draw(chartState()); },
      onConvoy: (id) => { if (!started) return; sel.convoy = id; sel.tab = 'convoys'; tabs(); pane(); MudeMap.draw(chartState()); const el = document.querySelector(`[data-focus-convoy="${id}"]`); if (el) el.scrollIntoView({ block: 'nearest' }); },
    });
  }

  let titleData = null;
  function titleScreen() {
    document.documentElement.lang = lang;
    if (!titleData) {
      // A throwaway game to read the houses and starts.
      call({ op: 'new', files, settings: { start: 1450, years: 1, houses: ['contarini', 'doria'] }, seed: 1, players: [] });
      titleData = call({ op: 'data' });
    }
    const T = titleData;
    $('tTag').textContent = t('tagline');
    $('tIntro').textContent = t('intro');
    $('tDocs').textContent = t('docs');
    $('bLang2').textContent = t('lang');
    let saved = null;
    try { saved = JSON.parse(localStorage.getItem(SAVE) || 'null'); } catch (e) { /* none */ }
    $('tContinue').innerHTML = saved ? `<button class="ghost" id="bContinue">${t('continue_game', { house: esc(T.houses.find((x) => x.id === saved.settings.houses[saved.me || 0])?.name || ''), season: '', year: '' }).replace(/,\s*$/, '')}</button>` : '';
    if (saved) $('bContinue').onclick = () => resume(saved);
    const m = radio('mode') || 'solo';
    $('modes').innerHTML = [['solo', t('play_alone')], ['host', t('open_room')], ['join', t('join_room')]]
      .map(([v, l]) => `<label><input type="radio" name="mode" value="${v}"${v === m ? ' checked' : ''}>${l}</label>`).join('');
    const q = new URLSearchParams(location.search);
    if (q.get('join') && !radio('modeSet')) { $('modes').querySelector('[value=join]').checked = true; }
    setup();
    $('modes').onchange = setup;
  }

  const radio = (name) => document.querySelector(`input[name=${name}]:checked`)?.value;

  function setup() {
    const T = titleData;
    const m = radio('mode');
    const box = $('setup');
    $('lobby').hidden = true;
    $('startError').textContent = '';
    $('bStart').hidden = false;
    $('bStart').disabled = false;
    if (m === 'join') {
      const code = new URLSearchParams(location.search).get('join') || '';
      box.innerHTML = `<div class="form"><span>${t('room_code')}</span><input id="joinCode" value="${esc(code)}" autocapitalize="characters" style="text-transform:uppercase;letter-spacing:3px"></div>`;
      $('bStart').textContent = t('join');
      $('bStart').onclick = joinRoom;
      return;
    }
    const prev = { house: radio('house') || 'contarini', start: $('fStart')?.value || '1450', years: $('fYears')?.value || '10', ven: $('fVen')?.value || '3', gen: $('fGen')?.value || '2', hist: $('fHist')?.value || 'real', inc: $('fInc')?.value || 'sealed' };
    const starts = T.starts.map((s) => `<option value="${s.year}"${String(s.year) === prev.start ? ' selected' : ''}>${s.year} — ${esc(L(s, 'title'))}</option>`).join('');
    const sit = T.starts.find((s) => String(s.year) === prev.start);
    box.innerHTML = `<div class="form"><span>${t('your_house')}</span><div class="houses">${T.houses.map((x) => `<label title="${esc(x.city)}"><input type="radio" name="house" value="${x.id}"${x.id === prev.house ? ' checked' : ''}>${shield(x.arms, 18)}${esc(x.name)}</label>`).join('')}</div>`
      + `<span></span><div class="small muted" id="houseNote"></div>`
      + `<span>${t('start_year')}</span><select id="fStart">${starts}</select><span></span><div class="small">${esc(L(sit, 'text'))}</div>`
      + `<span>${t('length')}</span><select id="fYears">${[5, 10, 20, 40].map((y) => `<option value="${y}"${String(y) === prev.years ? ' selected' : ''}>${y}</option>`).join('')}<option value="end"${prev.years === 'end' ? ' selected' : ''}>${t('to_end')}</option></select>`
      + `<span>${t('rivals_ven')}</span><select id="fVen">${[0, 1, 2, 3, 4, 5].map((n) => `<option${String(n) === prev.ven ? ' selected' : ''}>${n}</option>`).join('')}</select>`
      + `<span>${t('rivals_gen')}</span><select id="fGen">${[0, 1, 2, 3].map((n) => `<option${String(n) === prev.gen ? ' selected' : ''}>${n}</option>`).join('')}</select>`
      + `<span>${t('history')}</span><select id="fHist"><option value="real">${t('as_was')}</option><option value="chance"${prev.hist === 'chance' ? ' selected' : ''}>${t('by_chance')}</option></select>`
      + `<span>${t('incanto_style')}</span><select id="fInc"><option value="sealed">${t('sealed')}</option><option value="ascending"${prev.inc === 'ascending' ? ' selected' : ''}>${t('ascending')}</option></select>`
      + (m === 'host' ? `<span>${t('pace')}</span><select id="fPace">${PACES.map((p) => `<option value="${p}">${paceName(p)}</option>`).join('')}</select>` : '')
      + '</div>';
    const note = () => { const h = T.houses.find((x) => x.id === radio('house')); $('houseNote').textContent = h?.city === 'venezia' ? t('venetian_note') : t('genoese_note'); };
    note();
    box.onchange = (e) => { if (e.target.id === 'fStart') setup(); else note(); };
    $('bStart').textContent = m === 'host' ? t('open_room') : t('begin');
    $('bStart').onclick = m === 'host' ? openRoom : startSolo;
  }

  function paceName(p) {
    if (p === 'wait') return t('p_wait');
    const s = +p.split('-')[1];
    return t('p_limit', { n: s >= 60 ? t('minutes', { n: s / 60 }) : t('seconds', { n: s }) });
  }

  function chosenSettings() {
    const T = titleData;
    const mine = radio('house');
    const start = +$('fStart').value;
    const yearsSel = $('fYears').value;
    const years = yearsSel === 'end' ? 1510 - start : Math.min(+yearsSel, 1510 - start);
    const others = (city, n) => T.houses.filter((x) => x.city === city && x.id !== mine).slice(0, n).map((x) => x.id);
    const houses = [mine, ...others('venezia', +$('fVen').value), ...others('genova', +$('fGen').value)];
    if (houses.length < 2) houses.push(T.houses.find((x) => x.id !== mine).id);
    return { start, years, chance: $('fHist').value === 'chance', ascending: $('fInc').value === 'ascending', houses };
  }

  function launch(settings, seed, players, commands) {
    newGame(settings, seed, players);
    for (const c of commands || []) follow(c);
    for (const r of D.routes) for (const m of r.markets) markets.add(m);
    started = true;
    $('title').hidden = true;
    $('bar').hidden = false;
    $('panel').hidden = false;
    $('zoom').hidden = false;
    document.body.classList.add('playing');
    refresh();
    requestAnimationFrame(() => MudeMap.home());
    window.WavedashHook?.ready();
  }

  function startSolo() {
    const s = chosenSettings();
    mode = 'solo';
    me = 0;
    launch(s, (Math.random() * 2 ** 31) >>> 0, [0], []);
    save();
    queue = V.fired.filter((f) => !f.past && f.turn === 0).map((f) => () => eventCard(f));
    nextCard();
  }

  function resume(saved) {
    mode = 'solo';
    me = saved.me || 0;
    launch(saved.settings, saved.seed, saved.players, saved.log);
  }

  // ------------------------------------------------------------------ online

  let net = null, paused = false, deadline = null;
  const ready = new Set(), away = new Set();
  let inbox = Promise.resolve();

  function send(msg) { return !!net?.conn && net.conn.send(msg); }

  async function connectServer() {
    return LilNet.connect((msg) => { inbox = inbox.then(() => serverMessage(msg)).catch((e) => console.error(e)); }, (s) => {
      if (s === 'lost') { if (started) toast(t('lost_conn'), 'bad'); } else { if (started) toast(t('back_conn'), 'good'); hello(); }
    });
  }

  function hello() { send({ t: 'hello', game: 'mude', code: net.code, token: net.token, have: started ? log.length : 0 }); }

  async function openRoom() {
    const s = chosenSettings();
    $('bStart').disabled = true;
    $('bStart').textContent = t('opening');
    try {
      net = { token: LilNet.token(), code: null, owner: true };
      net.conn = await connectServer();
      mode = 'online';
      const families = s.houses.map((id, i) => { const x = titleData.houses.find((h) => h.id === id); return { i, name: x.name, color: x.color }; });
      send({ t: 'create', game: 'mude', token: net.token, params: s, seed: (Math.random() * 2 ** 31) >>> 0, version, families, seat: 0, pace: $('fPace').value });
    } catch (e) {
      $('startError').textContent = e.message;
      $('bStart').disabled = false;
      $('bStart').textContent = t('open_room');
    }
  }

  async function joinRoom() {
    const code = LilNet.cleanCode($('joinCode').value);
    if (!code) { $('startError').textContent = t('type_code'); return; }
    $('bStart').disabled = true;
    $('bStart').textContent = t('joining');
    try {
      net = { token: LilNet.token(), code, owner: false };
      net.conn = await connectServer();
      mode = 'online';
      hello();
    } catch (e) {
      $('startError').textContent = e.message;
      $('bStart').disabled = false;
      $('bStart').textContent = t('join');
    }
  }

  function showLobby(msg) {
    const box = $('lobby');
    box.hidden = false;
    $('setup').innerHTML = '';
    $('modes').innerHTML = '';
    const link = `${location.origin}${location.pathname}?join=${msg.code}`;
    const taken = new Map(msg.taken.map(([f, who, gone]) => [f, { who, gone }]));
    const seated = msg.taken.some(([, who]) => who === 'you');
    const seat = (f) => {
      const x = taken.get(f.i);
      if (x) {
        const who = x.who === 'you' ? t('you') : x.who === 'host' ? t('the_host') : t('a_friend');
        return x.gone && !seated ? `${who} ${t('away')} <button class="mini" data-f="${f.i}">${t('take_over')}</button>` : who + (x.gone ? ' ' + t('away') : '');
      }
      return seated ? t('the_computer') : `<button class="mini" data-f="${f.i}">${t('play')}</button>`;
    };
    const p = msg.params;
    const arms = (i) => titleData.houses.find((h) => h.id === p.houses[i])?.arms;
    box.innerHTML = `<div class="code">${t('room', { code: `<b>${msg.code}</b>` })} ${msg.started ? `<span class="muted small">${t('under_way')}</span>` : ''}</div>`
      + `<p class="small muted" style="text-align:center">${msg.owner ? t('friends_open', { link: `<a href="${link}" target="_blank">${link}</a>` }) : seated ? t('host_begins') : t('choose_house', { late: msg.started ? t('late') : '' })}</p>`
      + `<p class="small" style="text-align:center">${p.start}, ${p.years} ${t('length').toLowerCase()} · ${p.chance ? t('by_chance') : t('as_was')} · ${p.ascending ? t('ascending') : t('sealed')} · ${t('pace')}: ${paceName(msg.pace)}</p>`
      + `<div class="seats">${msg.families.map((f) => `<div>${shield(arms(f.i), 18)} ${esc(f.name)}<span class="n">${seat(f)}</span></div>`).join('')}</div>`;
    $('bStart').hidden = !(msg.owner && !msg.started);
    $('bStart').disabled = false;
    $('bStart').textContent = t('begin');
    $('bStart').onclick = () => { $('bStart').disabled = true; send({ t: 'begin' }); };
    box.querySelectorAll('button[data-f]').forEach((b) => { b.onclick = () => { send({ t: 'pick', faction: +b.dataset.f }); box.querySelectorAll('button[data-f]').forEach((x) => { x.disabled = true; }); }; });
  }

  function catchUp(commands) {
    for (const c of commands) follow(c);
    refresh();
  }

  async function serverMessage(msg) {
    if (msg.t === 'lobby') {
      net.code = msg.code;
      net.owner = msg.owner;
      if (started) return;
      if (msg.version !== version) { $('startError').textContent = t('other_version'); return; }
      showLobby(msg);
    } else if (msg.t === 'start') {
      net.code = msg.code;
      net.owner = msg.owner;
      if (started && msg.from > 0 && msg.from === log.length) { catchUp(msg.commands); return; }
      me = msg.faction;
      launch(msg.settings.params, msg.settings.seed, msg.settings.players, msg.commands);
      $('lobby').hidden = true;
    } else if (msg.t === 'cmd') {
      if (!started) return;
      if (msg.seq !== log.length + 1) { send({ t: 'resync' }); return; }
      const err = follow(msg.cmd);
      if (err && msg.cmd.faction === me) toast(errText(err.message), 'bad');
      refresh();
    } else if (msg.t === 'step') {
      if (!started) return;
      if (msg.seq !== log.length + 1) { send({ t: 'resync' }); return; }
      const before = V;
      follow({ op: 'step' });
      ready.clear();
      refresh();
      send({ t: 'fp', seq: log.length, fp: V.fingerprint });
      if (V.over) send({ t: 'over' });
      report(before);
    } else if (msg.t === 'away') {
      away.clear(); msg.away.forEach((f) => away.add(f));
      ready.clear(); msg.ready.forEach((f) => ready.add(f));
      if (started) bar();
    } else if (msg.t === 'clock') {
      paused = msg.paused;
      deadline = msg.ms == null ? null : performance.now() + msg.ms;
    } else if (msg.t === 'note') {
      if (started) toast(msg.msg, msg.kind);
    } else if (msg.t === 'err') {
      if (started) toast(msg.msg, 'bad'); else $('startError').textContent = msg.msg;
      $('lobby').querySelectorAll('button[data-f]').forEach((x) => { x.disabled = false; });
      if (!net?.code) { $('bStart').disabled = false; $('bStart').textContent = radio('mode') === 'join' ? t('join') : t('open_room'); }
    }
  }

  setInterval(() => {
    const c = $('clock');
    if (!started || mode !== 'online') { c.textContent = ''; return; }
    if (paused) c.textContent = t('paused');
    else if (deadline != null) c.textContent = t('clock', { s: Math.max(0, Math.round((deadline - performance.now()) / 1000)) });
    else c.textContent = '';
  }, 500);

  function toast(text, kind) {
    const d = document.createElement('div');
    d.className = kind || '';
    d.textContent = text;
    $('toast').appendChild(d);
    setTimeout(() => d.remove(), 4200);
  }

  // ------------------------------------------------------------------ boot

  async function boot() {
    $('bStart').textContent = t('loading');
    $('bStart').disabled = true;
    try {
      const [mod] = await Promise.all([
        fetch('mude.wasm').then((r) => r.arrayBuffer()).then((b) => WebAssembly.instantiate(b, {})),
        loadFiles(),
      ]);
      wasm = mod.instance.exports;
      window.WavedashHook?.progress(0.8);
      initChart();
      wire();
      titleScreen();
      window.WavedashHook?.ready();
    } catch (e) {
      $('startError').textContent = e.message;
      window.WavedashHook?.ready();
    }
    // The app: installable where the browser offers it.
    let prompt = null;
    window.addEventListener('beforeinstallprompt', (e) => { e.preventDefault(); prompt = e; $('bInstall').hidden = false; $('bInstall').textContent = t('install'); });
    $('bInstall').onclick = () => { if (prompt) prompt.prompt(); };
    if ('serviceWorker' in navigator && location.protocol === 'https:' && !window.Wavedash) navigator.serviceWorker.register('sw.js').catch(() => {});
  }

  // A hook for tests and other games: the engine, the view, the commands.
  window.__mude = { call, act, get V() { return V; }, get D() { return D; }, get log() { return log; }, get me() { return me; }, endSeason, refresh, sel };
  boot();
})();
