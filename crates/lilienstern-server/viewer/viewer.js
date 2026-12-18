// The party log viewer: sign in, the caller's parties, a party's log as a timeline (filters,
// search, newest or oldest first, paged), the chain checked in the browser, and exports.
// Visibility is the server's: the page shows what /tabula/ gives this user's token.
import { t, tn, setLang, getLang, browserLang, LANGS, when, ago } from './i18n.js';
import { Auth } from './auth.js';
import { indexLog, describe, whoOf, whoKey, seatsOf, categoryOf, CATEGORIES, audience, haystack, modelName, seatLabel, gameTime } from './render.js';
import { verifyChain } from './tabula-hash.js';

const PAGE = 500; // entries a request
const CHUNK = 80; // entries drawn at a time
const $ = (id) => document.getElementById(id);

const prefs = {
  get(k, d) { try { return localStorage.getItem(`tabula-log:${k}`) ?? d; } catch { return d; } },
  set(k, v) { try { localStorage.setItem(`tabula-log:${k}`, v); } catch { /* not kept */ } },
};

/** An element: el('p', {class: 'x', text: 'y'}, child...). Text only, never HTML. */
function el(tag, attrs = {}, ...kids) {
  const n = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === null || v === false) continue;
    if (k === 'class') n.className = v;
    else if (k === 'text') n.textContent = v;
    else if (k.startsWith('on')) n.addEventListener(k.slice(2), v);
    else n.setAttribute(k, v === true ? '' : v);
  }
  for (const c of kids.flat()) if (c !== null && c !== undefined && c !== false) n.append(c);
  return n;
}

const ICONS = {
  talk: 'M4 5h16v10H10l-5 4v-4H4z',
  rolls: 'M5 5h14v14H5zM9 9h.01M15 15h.01M12 12h.01M15 9h.01M9 15h.01',
  proposals: 'M12 4v16M5 8h14M5 8l-2.5 6a3 3 0 0 0 5 0zM19 8l-2.5 6a3 3 0 0 0 5 0z',
  characters: 'M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM4.5 20c1.4-3.6 4.2-5.5 7.5-5.5s6.1 1.9 7.5 5.5',
  resources: 'M4 8l8-4 8 4-8 4zM4 8v8l8 4 8-4V8M12 12v8',
  handouts: 'M4 6h16v12H4zM4 7l8 6 8-6',
  time: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 7v5l3 2',
  holdings: 'M4 20V9l4-3 4 3 4-3 4 3v11zM10 20v-5h4v5',
  sessions: 'M6 21V4M6 4h11l-2 4 2 4H6',
  table: 'M9 11a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM3 19c.8-3 3.2-5 6-5s5.2 2 6 5M16 5a3 3 0 0 1 0 6M18 14c1.6.6 2.6 2.4 3 5',
  receipts: 'M2 13l4 4 8-9M10 15l2 2 8-9',
  hidden: 'M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3',
};
function icon(cat) {
  const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  s.setAttribute('viewBox', '0 0 24 24');
  s.setAttribute('aria-hidden', 'true');
  const p = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  p.setAttribute('d', ICONS[cat] || ICONS.table);
  s.append(p);
  return s;
}

// A colour per seat for the transcript's speakers.
const SEAT_HUES = [205, 25, 140, 285, 350, 60, 180, 100];
const seatColor = (seat) => {
  if (!seat) return '';
  if (seat === 'master') return 'var(--c-sessions)';
  let h = 0;
  for (const c of seat) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return `hsl(${SEAT_HUES[h % SEAT_HUES.length]} 55% var(--seat-l, 42%))`;
};

const S = {
  cfg: null, auth: null, user: '',
  pid: null, party: null, entries: new Map(), lo: 1, hi: 0, rev: 0, head: null,
  list: [], ix: null, desc: new Map(), hay: new Map(),
  filtered: [], shown: 0,
  f: { type: '', who: '', session: '', q: '' }, order: prefs.get('order', 'newest'),
  loading: false, target: null,
};

// ------------------------------------------------------------------ language, theme, chrome

function translate() {
  for (const n of document.querySelectorAll('[data-t]')) n.textContent = t(n.dataset.t);
  $('q').placeholder = t('searchPh');
  document.title = `${t('appTitle')} · Lilienstern`;
  const lang = $('lang');
  lang.replaceChildren(...LANGS.map(([k, name]) => el('option', { value: k, text: name, selected: k === getLang() })));
  lang.title = t('lang');
  const theme = $('theme');
  theme.title = t('theme');
  const cur = prefs.get('theme', 'auto');
  theme.replaceChildren(...[['auto', 'themeAuto'], ['light', 'themeLight'], ['dark', 'themeDark']].map(([k, w]) => el('option', { value: k, text: t(w), selected: k === cur })));
  $('help-body').replaceChildren(...t('helpBody').flatMap(([h, p]) => [el('h3', { text: h }), el('p', { text: p })]));
  $('f-order').replaceChildren(el('option', { value: 'newest', text: t('newest'), selected: S.order === 'newest' }), el('option', { value: 'oldest', text: t('oldest'), selected: S.order === 'oldest' }));
  showMe();
}

function applyTheme(v) {
  if (v === 'light' || v === 'dark') document.documentElement.dataset.theme = v;
  else delete document.documentElement.dataset.theme;
}

function showMe() {
  const s = S.auth?.saved();
  $('me').hidden = !s;
  $('signout').hidden = !s;
  if (s) $('me').textContent = t('signedInAs', { user: s.user });
}

function view(name) {
  $('boot').hidden = true;
  for (const v of ['signin', 'parties', 'log']) $(`v-${v}`).hidden = v !== name;
}

function showError(id, msg) {
  const n = $(id);
  n.hidden = !msg;
  n.textContent = msg || '';
}

// ------------------------------------------------------------------ the server

class ApiError extends Error {}

async function api(path) {
  for (let attempt = 0; attempt < 2; attempt++) {
    const token = await S.auth.token({ force: attempt > 0 });
    if (!token) throw Object.assign(new ApiError(t('errExpired')), { expired: true });
    let r;
    try {
      r = await fetch(`/tabula${path}`, { headers: { authorization: `Bearer ${token}` }, cache: 'no-store' });
    } catch {
      throw new ApiError(t('errNet'));
    }
    if (r.status === 401 && attempt === 0) continue;
    let body = null;
    try { body = await r.json(); } catch { /* not JSON */ }
    if (r.status === 401) throw Object.assign(new ApiError(t('errExpired')), { expired: true });
    if (!r.ok) throw Object.assign(new ApiError(t('errServer', { status: r.status, why: body?.why || r.statusText })), { status: r.status });
    return body;
  }
  throw new ApiError(t('errExpired'));
}

function onApiError(e, where) {
  if (e.expired) { S.auth.signOut(); showMe(); signInView(t('errExpired')); return; }
  showError(where, e.message);
}

// ------------------------------------------------------------------ sign-in

function signInView(err = '') {
  view('signin');
  showError('signin-error', err);
  $('dev').hidden = !S.cfg?.dev;
}

async function codeSignIn() {
  const dlg = $('d-code');
  const ctl = new AbortController();
  const stop = () => ctl.abort();
  dlg.addEventListener('close', stop, { once: true });
  $('code-value').textContent = '…';
  $('code-link').removeAttribute('href');
  $('code-url').textContent = '';
  try {
    await S.auth.deviceSignIn({
      signal: ctl.signal,
      onCode: ({ code, url, urlComplete }) => {
        $('code-value').textContent = code;
        $('code-link').href = urlComplete;
        $('code-url').textContent = url;
        if (!dlg.open) dlg.showModal();
      },
    });
    dlg.removeEventListener('close', stop);
    if (dlg.open) dlg.close();
    afterSignIn();
  } catch (e) {
    dlg.removeEventListener('close', stop);
    if (dlg.open) dlg.close();
    if (e.code === 'cancelled') return;
    signInView(e.code === 'device-off' ? t('errDeviceOff') : e.code === 'net' ? t('errNet') : t('errSignIn', { why: e.message }));
  }
}

function afterSignIn() {
  showMe();
  route();
}

// ------------------------------------------------------------------ parties

async function partiesView() {
  view('parties');
  showError('parties-error', '');
  const ul = $('parties');
  ul.replaceChildren(el('li', { class: 'hint', text: t('loading') }));
  let r;
  try { r = await api('/parties'); } catch (e) { ul.replaceChildren(); onApiError(e, 'parties-error'); return; }
  $('parties-empty').hidden = r.parties.length > 0;
  ul.replaceChildren(...r.parties.map((p) => {
    const role = p.role === 'master' ? t('roleMaster') : t('rolePlayer');
    const line = [modelName(p.model) || p.ruleset, p.world ? t('world', { world: p.world }) : null, p.role === 'player' && p.seats?.length ? t('seatsYours', { seats: p.seats.join(', ') }) : null].filter(Boolean).join(' · ');
    const stats = [tn('players', p.players ?? 0), p.rev ? tn('entries', p.rev) : t('noActivity'), p.last ? t('lastActivity', { when: ago(p.last) }) : null].filter(Boolean).join(' · ');
    return el('li', {}, el('a', { class: 'party', href: `#/p/${encodeURIComponent(p.id)}` },
      el('span', { class: `role role-${p.role}`, text: role }),
      el('h2', { text: p.name || p.id }),
      el('p', { class: 'p-line', text: line }),
      el('p', { class: 'p-line', text: `${t('roleMaster')}: ${p.master}` }),
      el('p', { class: 'p-stats', text: stats, title: p.last ? when(p.last) : '' })));
  }));
}

// ------------------------------------------------------------------ a party's log

function resetLog(pid) {
  Object.assign(S, { pid, party: null, entries: new Map(), lo: 1, hi: 0, rev: 0, head: null, list: [], ix: null, desc: new Map(), hay: new Map(), filtered: [], shown: 0, f: { type: '', who: '', session: '', q: '' } });
  $('q').value = '';
  $('chain').hidden = true;
  $('timeline').replaceChildren();
  $('status').textContent = '';
  showError('log-error', '');
}

async function fetchRange(after, limit) {
  const r = await api(`/parties/${encodeURIComponent(S.pid)}/log?after=${after}&limit=${limit}`);
  for (const e of r.entries) S.entries.set(e.seq, e);
  S.rev = r.rev;
  S.head = r.head;
  if (r.entries.length) {
    S.lo = S.hi === 0 ? r.entries[0].seq : Math.min(S.lo, r.entries[0].seq);
    S.hi = Math.max(S.hi, r.entries.at(-1).seq);
  }
  return r.entries.length;
}

async function openParty(pid, seq) {
  if (S.pid !== pid || !S.party) {
    resetLog(pid);
    view('log');
    $('p-name').textContent = '…';
    $('p-meta').textContent = '';
    $('p-you').textContent = '';
    $('status').textContent = t('loading');
    try {
      S.party = await api(`/parties/${encodeURIComponent(pid)}`);
      showParty();
      const after = Math.max(0, S.party.rev - PAGE);
      await fetchRange(after, PAGE);
      if (!S.entries.size) S.lo = 1;
    } catch (e) { $('status').textContent = ''; onApiError(e, 'log-error'); return; }
    rebuild();
  } else view('log');
  if (seq) await focusEntry(seq);
}

function showParty() {
  const p = S.party;
  $('p-name').textContent = p.name || p.id;
  document.title = `${p.name || p.id} · ${t('appTitle')}`;
  $('p-meta').textContent = [modelName(p.model) || p.ruleset, p.world ? t('world', { world: p.world }) : null, `${t('roleMaster')}: ${p.master}`, tn('players', (p.seats || []).length)].filter(Boolean).join(' · ');
  const you = p.you || {};
  const role = you.role === 'master' ? t('youMaster') : you.role === 'player' ? t('youPlayer', { seats: (you.seats || []).join(', ') }) : t('youApp');
  $('p-you').textContent = t('youAre', { role });
}

/** Indexes and describes the loaded entries, fills the filters, draws. */
function rebuild() {
  S.list = [...S.entries.values()].sort((a, b) => a.seq - b.seq);
  S.ix = indexLog(S.list, S.party);
  S.desc = new Map();
  S.hay = new Map();
  for (const e of S.list) {
    const d = describe(e, S.ix);
    S.desc.set(e.seq, d);
    S.hay.set(e.seq, haystack(e, d));
  }
  fillFilters();
  quickCheck();
  applyFilters();
}

function fillFilters() {
  const opt = (value, text, cur) => el('option', { value, text, selected: value === cur });
  const cats = new Set(S.list.map(categoryOf));
  if (S.list.some((e) => e.mode === 'propose')) cats.add('proposals');
  $('f-type').replaceChildren(opt('', t('all'), S.f.type), ...CATEGORIES.filter((c) => cats.has(c)).map((c) => opt(c, t(`c_${c}`), S.f.type)));
  const who = [];
  const master = S.ix.master;
  if (master) who.push(['master', t('whoMaster', { user: master })]);
  for (const seat of [...S.ix.seats.keys()].sort()) who.push([`seat:${seat}`, `${t('whoSeat', { seat: seatLabel(S.ix, seat) })} · ${S.ix.seats.get(seat).user}`]);
  for (const a of [...S.ix.apps].sort()) who.push([`app:${a}`, t('whoApp', { app: a })]);
  if (S.list.some((e) => e.from?.role === 'aotm')) who.push(['server', t('whoServer')]);
  $('f-who').replaceChildren(opt('', t('all'), S.f.who), ...who.map(([v, w]) => opt(v, w, S.f.who)));
  const sessions = [...S.ix.sessions].sort((a, b) => a - b);
  $('f-session').replaceChildren(opt('', t('all'), S.f.session), ...sessions.map((n) => opt(String(n), t('sessionN', { n }), S.f.session)), opt('none', t('betweenSessions'), S.f.session));
  const n = ['type', 'who', 'session'].filter((k) => S.f[k]).length;
  $('filters-count').hidden = !n;
  $('filters-count').textContent = String(n);
}

function matches(e) {
  const f = S.f;
  const hidden = !!e.redacted;
  if (f.type) {
    const cat = categoryOf(e);
    if (f.type === 'proposals' ? !(cat === 'proposals' || e.mode === 'propose') : cat !== f.type) return false;
  }
  if (f.who) {
    if (hidden) return false;
    if (f.who.startsWith('seat:')) { if (whoKey(e) !== f.who && !seatsOf(e, S.ix).has(f.who.slice(5))) return false; } else if (whoKey(e) !== f.who) return false;
  }
  if (f.session) {
    const s = S.ix.session.get(e.seq);
    if (f.session === 'none' ? s !== null && s !== undefined : String(s) !== f.session) return false;
  }
  if (f.q) {
    if (hidden) return false;
    const words = f.q.toLowerCase().split(/\s+/).filter(Boolean);
    const h = S.hay.get(e.seq) || '';
    if (!words.every((w) => h.includes(w))) return false;
  }
  return true;
}

function applyFilters() {
  S.filtered = S.list.filter(matches);
  if (S.order === 'newest') S.filtered.reverse();
  S.shown = Math.min(CHUNK, S.filtered.length);
  draw();
}

const timeOf = (e) => e.auth?.at || e.at?.real || null;
const dayKey = (iso) => (iso ? new Date(iso).toDateString() : '');

function draw() {
  const ol = $('timeline');
  ol.replaceChildren();
  appendItems(0, S.shown);
  updateStatus();
}

function appendItems(from, to) {
  const ol = $('timeline');
  let lastDay = from > 0 ? ol.dataset.lastDay || '' : '';
  const frag = document.createDocumentFragment();
  for (let i = from; i < to; i++) {
    const e = S.filtered[i];
    const iso = timeOf(e);
    const k = dayKey(iso);
    if (k && k !== lastDay) {
      frag.append(el('li', { class: 'day', text: when(iso, { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' }) }));
      lastDay = k;
    }
    frag.append(entryItem(e));
  }
  ol.dataset.lastDay = lastDay;
  ol.append(frag);
}

function updateStatus() {
  const loaded = S.list.length;
  $('status').textContent = loaded
    ? `${t('showing', { shown: S.filtered.length, loaded, rev: S.rev })} ${t('loadedRange', { from: S.lo, to: S.hi })}`
    : t('emptyLog');
  $('nothing').hidden = !(loaded && !S.filtered.length);
  $('show-more').hidden = S.shown >= S.filtered.length;
  $('load-older').hidden = !(S.lo > 1 && loaded);
  $('load-all').hidden = !(S.lo > 1 && loaded);
}

function link(seq, text = `#${seq}`) {
  return el('a', { href: `#/p/${encodeURIComponent(S.pid)}/${seq}`, text });
}

function entryItem(e) {
  const d = S.desc.get(e.seq);
  const cat = d.cat;
  const li = el('li', { class: `entry cat-${cat}${d.compact ? ' compact' : ''}${d.status?.kind === 'replaced' ? ' replaced' : ''}`, id: `e-${e.seq}` });
  const kind = e.redacted ? t('c_hidden') : t(`k_${e.type}`).startsWith('k_') ? e.type : t(`k_${e.type}`);
  const iso = timeOf(e);
  const head = el('div', { class: 'ehead' },
    e.redacted ? null : el('span', { class: 'who', text: whoOf(e, S.ix) }),
    e.redacted ? null : el('span', { class: 'kind', text: kind }),
    iso ? el('time', { datetime: iso, title: iso, text: when(iso) }) : null,
    el('a', { class: 'seq', href: `#/p/${encodeURIComponent(S.pid)}/${e.seq}`, title: t('copyLink'), text: `#${e.seq}` }));
  const card = el('article', { class: 'card' }, head);
  if (d.dialogue) {
    const say = el('div', { class: 'say' },
      el('span', { class: 'speaker', text: d.dialogue.speaker }),
      el('span', { class: 'words', text: d.dialogue.text }),
      d.dialogue.meta ? el('span', { class: 'smeta', text: d.dialogue.meta }) : null);
    const c = seatColor(d.dialogue.seat);
    if (c) say.style.setProperty('--seat', c);
    card.append(say);
  } else {
    card.append(el('p', { class: 'etitle', text: d.title }));
    if (d.quote) card.append(el('blockquote', { class: 'quote', text: d.quote }));
  }
  if (d.lines.length) card.append(el('ul', { class: 'lines' }, d.lines.map((x) => el('li', { text: x }))));
  const badges = [];
  if (d.proposal) badges.push(el('span', { class: 'badge proposal', text: t('proposal') }));
  if (d.sealed) badges.push(el('span', { class: 'badge sealed', text: t('sealedBadge') }));
  if (d.status) badges.push(d.status.seq ? el('a', { class: `badge st-${d.status.kind}`, href: `#/p/${encodeURIComponent(S.pid)}/${d.status.seq}`, text: d.status.text }) : el('span', { class: `badge st-${d.status.kind}`, text: d.status.text }));
  if (e.auth?.provisional) badges.push(el('span', { class: 'badge', text: t('provisional') }));
  if (e.at?.game && e.type !== 'time.advance' && !d.compact && cat !== 'hidden') {
    // The in-game time the sender believed it was, on entries that change the story.
    if (['characters', 'resources', 'holdings', 'rolls'].includes(cat)) {
      const txt = gameTime(S.party?.model, e.at.game);
      if (txt) badges.push(el('span', { class: 'badge', text: t('inGame', { time: txt }) }));
    }
  }
  if (badges.length) card.append(el('div', { class: 'badges' }, badges));
  const foot = el('div', { class: 'efoot' });
  if (!e.redacted) foot.append(el('span', { class: 'aud', text: audience(e, S.ix).join(' · ') }));
  if (d.links.length) foot.append(el('span', { class: 'refs' }, d.links.map((l) => link(l.seq, l.text))));
  const raw = el('details', { class: 'raw' }, el('summary', { text: t('rawJson') }));
  raw.addEventListener('toggle', () => { if (raw.open && !raw.querySelector('pre')) raw.append(el('pre', { text: JSON.stringify(e, null, 2) })); });
  foot.append(raw);
  card.append(foot);
  li.append(el('div', { class: 'dot' }, icon(cat)), card);
  return li;
}

async function loadOlder() {
  if (S.lo <= 1 || S.loading) return;
  S.loading = true;
  try {
    const after = Math.max(0, S.lo - 1 - PAGE);
    await fetchRange(after, S.lo - 1 - after);
  } finally { S.loading = false; }
}

async function loadEverything(progress) {
  while (S.lo > 1) {
    const before = S.lo;
    await loadOlder();
    if (S.lo === before) break;
    progress?.(S.hi - S.lo + 1, S.rev);
  }
}

async function withButton(id, fn) {
  const b = $(id);
  b.disabled = true;
  try { await fn(); } catch (e) { onApiError(e, 'log-error'); } finally { b.disabled = false; }
}

/** A check of the loaded run as it comes: only a break is shown. */
function quickCheck() {
  if (!S.list.length) return;
  const run = S.list.filter((e) => e.seq >= S.lo);
  const r = verifyChain(run, run[0].prev ?? null, run[0].seq);
  if (!r.ok) showChain(false, r);
}

function whyWords(r) {
  if (r.why === 'hash does not match') return t('whyHash');
  if (r.why?.startsWith('expected seq')) return t('whySeq', { expected: r.why.replace('expected seq ', '') });
  return t('whyPrev');
}

function showChain(ok, r, extra = []) {
  const box = $('chain');
  box.hidden = false;
  box.className = `chain ${ok === null ? 'busy' : ok ? 'ok' : 'bad'}`;
  if (ok === null) { box.replaceChildren(el('p', { text: r })); return; }
  if (!ok) {
    box.replaceChildren(el('p', {}, `✗ ${t('chainBroken', { seq: r.at, why: whyWords(r) })} `, link(r.at)));
    return;
  }
  box.replaceChildren(el('p', { text: r }), ...extra.map((x) => el('p', { text: x })));
}

async function verify() {
  await withButton('verify', async () => {
    showChain(null, t('verifying', { done: S.hi - S.lo + 1, total: S.rev }));
    await loadEverything((done, total) => showChain(null, t('verifying', { done, total })));
    rebuild();
    const all = S.list;
    if (!all.length) { showChain(true, t('emptyLog')); return; }
    const r = verifyChain(all, null, 1);
    if (!r.ok) { showChain(false, r); return; }
    const hidden = all.filter((e) => e.redacted).length;
    const extra = hidden ? [tn('chainHidden', hidden)] : [];
    const short = (h) => (h ? `${h.slice(0, 8)}…${h.slice(-6)}` : '—');
    if (S.head && r.head !== S.head) {
      showChain(true, '');
      $('chain').className = 'chain bad';
      $('chain').replaceChildren(el('p', { text: `✗ ${t('chainHeadDiffers', { head: short(S.head) })}` }));
      return;
    }
    showChain(true, `✓ ${t('chainOk', { from: 1, to: all.at(-1).seq, head: short(r.head) })}`, extra);
  });
}

async function refresh() {
  await withButton('refresh', async () => {
    const before = S.hi;
    let got = 1;
    while (got) got = await fetchRange(S.hi, PAGE);
    const n = S.hi - before;
    rebuild();
    $('status').textContent = `${n ? tn('newEntries', n) : t('noNew')} ${$('status').textContent}`;
  });
}

async function focusEntry(seq) {
  seq = Number(seq);
  if (!seq) return;
  if (seq < S.lo) { await withButton('load-older', async () => { while (S.lo > seq && S.lo > 1) await loadOlder(); }); rebuild(); }
  let i = S.filtered.findIndex((e) => e.seq === seq);
  if (i < 0 && S.entries.has(seq)) {
    S.f = { type: '', who: '', session: '', q: '' };
    $('q').value = '';
    fillFilters();
    applyFilters();
    i = S.filtered.findIndex((e) => e.seq === seq);
  }
  if (i < 0) return;
  if (i >= S.shown) { appendItems(S.shown, i + CHUNK > S.filtered.length ? S.filtered.length : i + CHUNK); S.shown = Math.min(S.filtered.length, i + CHUNK); updateStatus(); }
  const n = $(`e-${seq}`);
  if (!n) return;
  for (const x of document.querySelectorAll('.entry.target')) x.classList.remove('target');
  n.classList.add('target');
  n.scrollIntoView({ block: 'center', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
}

// ------------------------------------------------------------------ exports

function download(name, type, text) {
  const url = URL.createObjectURL(new Blob([text], { type }));
  const a = el('a', { href: url, download: name });
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 5000);
}

const visibleInOrder = () => [...S.filtered].sort((a, b) => a.seq - b.seq);

function exportJsonl() {
  const rows = visibleInOrder();
  download(`${S.pid}-log.jsonl`, 'application/x-ndjson', rows.map((e) => JSON.stringify(e)).join('\n') + (rows.length ? '\n' : ''));
}

const mdEsc = (s) => String(s ?? '').replace(/([\\`*_[\]<>|])/g, '\\$1');
const mdQuote = (s) => String(s ?? '').split('\n').map((l) => `> ${mdEsc(l)}`).join('\n');

function chronicle() {
  const rows = visibleInOrder();
  const shown = rows.filter((e) => !e.redacted);
  const p = S.party;
  const out = [`# ${mdEsc(t('mdTitle', { name: p.name || p.id }))}`, ''];
  const now = when(new Date().toISOString());
  out.push(`*${mdEsc(t('mdMeta', { url: `${location.origin}/tabula/log/#/p/${S.pid}`, date: now, user: S.auth.saved()?.user || '', n: shown.length, from: rows[0] ? `#${rows[0].seq}` : '—', to: rows.at(-1) ? `#${rows.at(-1).seq}` : '—' }))}*`, '');
  out.push(mdEsc([modelName(p.model) || p.ruleset, `${t('roleMaster')}: ${p.master}`].join(' · ')));
  for (const s of p.seats || []) out.push(`- ${mdEsc(seatLabel(S.ix, s.seat))} · ${mdEsc(s.user)}`);
  const filters = [S.f.type && t(`c_${S.f.type}`), S.f.who && $('f-who').selectedOptions[0]?.textContent, S.f.session && $('f-session').selectedOptions[0]?.textContent, S.f.q && `“${S.f.q}”`].filter(Boolean);
  if (filters.length) out.push('', `*${mdEsc(t('mdFilters', { filters: filters.join(', ') }))}*`);
  const hidden = rows.length - shown.length;
  if (hidden) out.push('', `*${mdEsc(tn('mdHidden', hidden))}*`);
  let session;
  for (const e of shown) {
    const s = S.ix.session.get(e.seq) ?? null;
    if (s !== session) {
      session = s;
      out.push('', `## ${mdEsc(s === null ? t('betweenSessions') : t('sessionN', { n: s }))}`, '');
    }
    const d = S.desc.get(e.seq);
    const time = timeOf(e) ? when(timeOf(e)) : '';
    if (d.dialogue) {
      // A corrected transcript line is told once, as corrected.
      if (d.status?.kind === 'replaced') continue;
      out.push(`> **${mdEsc(d.dialogue.speaker)}:** ${mdEsc(d.dialogue.text)}`, '');
      continue;
    }
    const who = whoOf(e, S.ix);
    const title = d.title.startsWith(who) ? d.title : `${who}: ${d.title}`;
    out.push(`- **${mdEsc(time)}** · ${mdEsc(title)}${d.status ? ` *(${mdEsc(d.status.text)})*` : ''} (#${e.seq})`);
    for (const l of d.lines) out.push(`  - ${mdEsc(l)}`);
    if (d.quote) out.push('', mdQuote(d.quote).split('\n').map((l) => `  ${l}`).join('\n'), '');
  }
  return `${out.join('\n').replace(/\n{3,}/g, '\n\n')}\n`;
}

function exportMd() { download(`${S.pid}-chronicle.md`, 'text/markdown', chronicle()); }

// ------------------------------------------------------------------ routing

async function route() {
  if (!S.auth.saved()) { signInView(); return; }
  const m = location.hash.match(/^#\/p\/([^/]+)(?:\/(\d+))?$/);
  if (m) await openParty(decodeURIComponent(m[1]), m[2]);
  else { S.pid = null; S.party = null; document.title = `${t('appTitle')} · Lilienstern`; await partiesView(); }
}

function wire() {
  $('lang').addEventListener('change', (ev) => { prefs.set('lang', ev.target.value); setLang(ev.target.value); translate(); if (S.party) { showParty(); rebuild(); } else if (!$('v-parties').hidden) partiesView(); });
  $('theme').addEventListener('change', (ev) => { prefs.set('theme', ev.target.value); applyTheme(ev.target.value); });
  $('help-btn').addEventListener('click', () => $('d-help').showModal());
  for (const b of document.querySelectorAll('[data-close]')) b.addEventListener('click', () => b.closest('dialog').close());
  for (const d of document.querySelectorAll('dialog')) d.addEventListener('click', (ev) => { if (ev.target === d) d.close(); });
  $('signout').addEventListener('click', () => { S.auth.signOut(); S.pid = null; S.party = null; showMe(); history.replaceState(null, '', location.pathname); signInView(); });
  $('signin').addEventListener('click', async () => {
    try { await S.auth.startRedirect(location.hash); } catch (e) { signInView(t('errSignIn', { why: e.message })); }
  });
  $('signin-code').addEventListener('click', codeSignIn);
  $('dev').addEventListener('submit', (ev) => {
    ev.preventDefault();
    try { S.auth.devSignIn($('dev-user').value.trim()); afterSignIn(); } catch (e) { signInView(e.message); }
  });
  let qTimer;
  $('q').addEventListener('input', () => { clearTimeout(qTimer); qTimer = setTimeout(() => { S.f.q = $('q').value.trim(); applyFilters(); }, 160); });
  for (const [id, k] of [['f-type', 'type'], ['f-who', 'who'], ['f-session', 'session']]) {
    $(id).addEventListener('change', (ev) => { S.f[k] = ev.target.value; fillFilters(); applyFilters(); });
  }
  $('f-order').addEventListener('change', (ev) => { S.order = ev.target.value; prefs.set('order', S.order); applyFilters(); });
  $('filters-btn').addEventListener('click', () => {
    const c = document.querySelector('.controls');
    const open = !c.classList.contains('open');
    c.classList.toggle('open', open);
    $('filters-btn').setAttribute('aria-expanded', String(open));
  });
  $('clear').addEventListener('click', () => { S.f = { type: '', who: '', session: '', q: '' }; $('q').value = ''; fillFilters(); applyFilters(); });
  $('show-more').addEventListener('click', () => { const to = Math.min(S.filtered.length, S.shown + CHUNK); appendItems(S.shown, to); S.shown = to; updateStatus(); });
  $('load-older').addEventListener('click', () => withButton('load-older', async () => { await loadOlder(); rebuild(); }));
  $('load-all').addEventListener('click', () => withButton('load-all', async () => { await loadEverything(); rebuild(); }));
  $('verify').addEventListener('click', verify);
  $('refresh').addEventListener('click', refresh);
  const menu = $('export-menu');
  const setMenu = (open) => { menu.hidden = !open; $('export-btn').setAttribute('aria-expanded', String(open)); };
  $('export-btn').addEventListener('click', (ev) => { ev.stopPropagation(); setMenu(menu.hidden); if (!menu.hidden) menu.querySelector('button').focus(); });
  document.addEventListener('click', (ev) => { if (!menu.hidden && !menu.contains(ev.target)) setMenu(false); });
  document.addEventListener('keydown', (ev) => { if (ev.key === 'Escape' && !menu.hidden) { setMenu(false); $('export-btn').focus(); } });
  $('x-jsonl').addEventListener('click', () => { setMenu(false); exportJsonl(); });
  $('x-md').addEventListener('click', () => { setMenu(false); exportMd(); });
  // Infinite scroll: more entries as the end comes into view.
  if ('IntersectionObserver' in window) {
    new IntersectionObserver((xs) => { if (xs.some((x) => x.isIntersecting) && !$('show-more').hidden) $('show-more').click(); }, { rootMargin: '600px' }).observe($('show-more'));
  }
  window.addEventListener('hashchange', () => route());
}

async function boot() {
  setLang(prefs.get('lang', '') || browserLang());
  applyTheme(prefs.get('theme', 'auto'));
  translate();
  wire();
  try {
    const r = await fetch('config.json', { cache: 'no-store' });
    S.cfg = await r.json();
  } catch {
    $('boot').textContent = t('errNet');
    return;
  }
  S.auth = new Auth(S.cfg);
  try {
    const s = await S.auth.finishRedirect();
    if (s) $('boot').textContent = t('signingIn');
  } catch (e) {
    signInView(t('errSignIn', { why: e.message }));
    return;
  }
  showMe();
  route();
}

// For the tests (Playwright): the state, read only.
window.__tabulaLog = { state: S, chronicle: () => chronicle() };

boot();
