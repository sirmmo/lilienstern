// Each log entry in plain words. indexLog() reads the loaded entries once (who sits where, which
// proposal was decided by which entry, roll results, reveals, sessions); describe() turns one
// entry into {cat, title, quote, dialogue, lines, status, links, compact}, which the page draws
// and the chronicle export writes. Nothing here touches the DOM.
import { t, tn, getLang } from './i18n.js';
import { commitment } from './tabula-hash.js';

// The five system models of the protocol: names and calendars (table-protocol models/*/model.json).
const MODELS = {
  blades: { name: 'Forged in the Dark (Blades SRD)', units: [['score', 'score', 'downtime'], ['downtime', 'downtime phase', 'free-play'], ['day', 'day']] },
  'dnd-5.2': { name: 'Fifth edition (SRD 5.2.1)', units: [['day', 'day'], ['week', 'week', null, ['day', 7]]] },
  mothership: { name: 'Mothership-style d100 horror', units: [['day', 'day'], ['week', 'week', null, ['day', 7]], ['job', 'job', 'shore-leave'], ['leave', 'shore leave', 'job']] },
  'scum-and-villainy': { name: 'Forged in the Dark in space', units: [['job', 'job', 'downtime'], ['downtime', 'downtime phase', 'free-play'], ['day', 'day']] },
  sta: { name: '2d20 crew and vessel', units: [['mission', 'mission', 'between'], ['day', 'day'], ['week', 'week', null, ['day', 7]]] },
};
const IT_WORDS = {
  score: 'colpo', 'downtime phase': 'fase di tempo libero', day: 'giorno', week: 'settimana', job: 'lavoro',
  'shore leave': 'licenza a terra', mission: 'missione',
  'free-play': 'gioco libero', downtime: 'tempo libero', adventure: 'avventura', 'shore-leave': 'licenza a terra', between: 'tra le missioni',
};
const word = (w) => (getLang() === 'it' && IT_WORDS[w]) || String(w).replace(/-/g, ' ');

export const modelName = (id) => MODELS[id]?.name || id || '';

/** "score 1, downtime phase 0, day 0 (downtime)" */
export function gameTime(modelId, time) {
  if (!time?.t) return '';
  const m = MODELS[modelId];
  const units = m ? m.units.filter((u) => !u[3]) : Object.keys(time.t).map((k) => [k, k]);
  const parts = units.filter((u) => time.t[u[0]] !== undefined).map((u) => `${word(u[1])} ${time.t[u[0]]}`);
  return `${parts.join(', ')}${time.phase ? ` (${word(time.phase)})` : ''}`;
}

/** The time after a time.advance (calendar.js's advanceTime, for the five models). */
function advance(modelId, now, body) {
  const m = MODELS[modelId];
  if (!m || !now?.t) return null;
  const out = { t: { ...now.t }, phase: now.phase };
  for (const step of body.by || []) {
    const u = m.units.find((x) => x[0] === step.unit);
    if (!u) return null;
    const [base, n] = u[3] || [u[0], 1];
    out.t[base] = (out.t[base] || 0) + step.n * n;
    if (u[2]) out.phase = u[2];
  }
  if (body.phase) out.phase = body.phase;
  return out;
}

const PLURAL = {
  en: { 'downtime phase': 'downtime phases', 'shore leave': 'shore leaves' },
  it: { score: 'colpi', 'downtime phase': 'fasi di tempo libero', day: 'giorni', week: 'settimane', job: 'lavori', 'shore leave': 'licenze a terra', mission: 'missioni' },
};

function unitWord(modelId, unit, n = 1) {
  const u = MODELS[modelId]?.units.find((x) => x[0] === unit);
  const w = u ? u[1] : unit;
  if (n === 1) return word(w);
  const lang = getLang();
  return PLURAL[lang]?.[w] || (lang === 'en' ? `${String(w).replace(/-/g, ' ')}s` : word(w));
}

export const CATEGORIES = ['talk', 'rolls', 'proposals', 'characters', 'resources', 'handouts', 'time', 'holdings', 'sessions', 'table', 'receipts', 'hidden'];

export function categoryOf(e) {
  if (e.redacted) return 'hidden';
  const ty = e.type || '';
  if (ty === 'chat.message' || ty.startsWith('transcript.')) return 'talk';
  if (ty.startsWith('roll.')) return 'rolls';
  if (ty === 'accept' || ty === 'reject') return 'proposals';
  if (ty === 'character.patch' || ty.startsWith('downtime.') || ty === 'event.raise') return 'characters';
  if (ty === 'resource.transfer') return 'resources';
  if (ty.startsWith('handout.')) return 'handouts';
  if (ty === 'time.advance') return 'time';
  if (ty.startsWith('holding.')) return 'holdings';
  if (ty.startsWith('session.')) return 'sessions';
  if (ty === 'receipt') return 'receipts';
  return 'table';
}

/** Reads the loaded entries (in seq order) once. `party`: GET /tabula/parties/{pid}. */
export function indexLog(list, party) {
  const ix = {
    model: party?.model, master: party?.master,
    byId: new Map(), outcome: new Map(), results: new Map(), reveals: new Map(), segLatest: new Map(),
    holdings: new Map(), chars: new Map(), seats: new Map(), charSeat: new Map(), prevSync: new Map(),
    session: new Map(), sessions: new Set(), apps: new Set(),
  };
  const seat = (s) => {
    if (!s?.seat) return;
    ix.seats.set(s.seat, { user: s.user, character: s.character || null });
    if (s.character?.id) {
      if (s.character.name) ix.chars.set(s.character.id, s.character.name);
      ix.charSeat.set(s.character.id, s.seat);
    }
  };
  let lastSync = null;
  let cur = null;
  for (const e of list) {
    if (e.redacted) { ix.session.set(e.seq, cur); continue; }
    ix.byId.set(e.id, e);
    const b = e.body || {};
    if (e.from?.role === 'app' && e.from.app) ix.apps.add(e.from.app);
    switch (e.type) {
      case 'party.sync':
        ix.prevSync.set(e.seq, lastSync);
        lastSync = e;
        if (b.master?.user) ix.master = b.master.user;
        for (const s of b.seats || []) seat(s);
        break;
      case 'accept': case 'reject': if (b.ref) ix.outcome.set(b.ref, e); break;
      case 'roll.result': if (b.request) { if (!ix.results.has(b.request)) ix.results.set(b.request, []); ix.results.get(b.request).push(e); } break;
      case 'handout.reveal': if (b.handout) ix.reveals.set(b.handout, e); break;
      case 'transcript.segment': if (b.segment) ix.segLatest.set(b.segment, e.seq); break;
      case 'holding.attach': if (b.holding?.id) ix.holdings.set(b.holding.id, b.holding.name || b.holding.id); break;
      case 'session.start': cur = b.number; ix.sessions.add(b.number); break;
      default:
    }
    ix.session.set(e.seq, e.type === 'session.end' ? b.number : cur);
    if (e.type === 'session.end') { ix.sessions.add(b.number); cur = null; }
  }
  // The live roster wins for the names it knows.
  for (const s of party?.seats || []) seat(s);
  return ix;
}

const ref = (e) => (e ? `#${e.seq}` : '');
const signed = (n) => (typeof n === 'number' ? (n > 0 ? `+${n}` : n < 0 ? `−${-n}` : '±0') : String(n));
const fmt = (v) => (typeof v === 'string' ? v : JSON.stringify(v));
const list = (xs) => {
  const a = xs.filter(Boolean);
  try { return new Intl.ListFormat(getLang(), { style: 'long', type: 'conjunction' }).format(a); } catch { return a.join(', '); }
};

export const charName = (ix, id) => ix.chars.get(id) || id || '';

export function seatLabel(ix, seat) {
  const s = ix.seats.get(seat);
  const c = s?.character?.name || (s?.character?.id && charName(ix, s.character.id));
  return c ? `${seat} (${c})` : seat;
}

/** Who sent it, in words. */
export function whoOf(e, ix) {
  const f = e.from || {};
  switch (f.role) {
    case 'master': return t('whoMaster', { user: f.user || ix.master || '' });
    case 'player': {
      const s = ix.seats.get(f.seat);
      const c = s?.character?.name;
      return c ? `${c} (${f.seat}, ${f.user})` : `${f.user || t('whoUnknown')}${f.seat ? ` (${f.seat})` : ''}`;
    }
    case 'app': return t('whoApp', { app: f.app || 'app' });
    case 'holding': return ix.holdings.get(f.holding) || f.holding || t('whoUnknown');
    case 'aotm': return e.auth?.by === 'lilienstern' ? t('whoServer') : t('whoAotm');
    default: return f.user || t('whoUnknown');
  }
}

/** The sender's key for the "who" filter: master, seat:<id>, app:<name>, server. */
export function whoKey(e) {
  const f = e.from || {};
  if (f.role === 'master') return 'master';
  if (f.role === 'player' && f.seat) return `seat:${f.seat}`;
  if (f.role === 'app') return `app:${f.app}`;
  if (f.role === 'aotm') return 'server';
  return f.role || '';
}

/** The seats an entry is about (its sender's, a character's, a speaker's, a roll's). */
export function seatsOf(e, ix) {
  const out = new Set();
  const b = e.body || {};
  if (e.from?.seat) out.add(e.from.seat);
  if (b.seat) out.add(b.seat);
  const ch = (id) => { const s = ix.charSeat.get(id); if (s) out.add(s); };
  if (b.character) ch(b.character);
  if (b.speaker?.seat) out.add(b.speaker.seat);
  for (const x of [b.from, b.to, b.target]) { if (x?.character) ch(x.character); if (x?.seat) out.add(x.seat); }
  for (const x of b.effects || []) { if (x.target?.character) ch(x.target.character); if (x.target?.seat) out.add(x.target.seat); }
  for (const r of e.to || []) if (r.startsWith('seat:') && e.type !== 'party.sync' && e.type !== 'key.publish') out.add(r.slice(5));
  return out;
}

function endpoint(ix, x) {
  if (!x) return '';
  if (x.character) return charName(ix, x.character);
  if (x.seat) return seatLabel(ix, x.seat);
  if (x.holding) return ix.holdings.get(x.holding) || x.holding;
  if (x.party) return t('epParty');
  if (x.world) return x.note ? `${t('epWorld')} (${x.note})` : t('epWorld');
  return fmt(x);
}

const item = (x) => `${x.qty ?? 1} × ${x.name || x.id}`;
const field = (f) => String(f || '').replace(/^tracks\./, '').replace(/\./g, ' › ');
const path = (p) => String(p || '').replace(/^\//, '').split('/').map((s) => s.replace(/~1/g, '/').replace(/~0/g, '~')).join(' › ');
const recipientWord = (ix, r) => (r === 'master' ? t('theMaster') : r.startsWith('seat:') ? seatLabel(ix, r.slice(5)) : r === 'table' ? t('toTable') : r);

function effect(ix, x) {
  const tg = x.target ? `${endpoint(ix, x.target)}: ` : '';
  switch (x.op) {
    case 'adjust': return `${tg}${field(x.field)} ${signed(x.delta)}`;
    case 'set': return `${tg}${field(x.field)} = ${fmt(x.value)}`;
    case 'item.add': return `${tg}+ ${item(x.item || {})}`;
    case 'item.remove': return `${tg}− ${item(x.item || {})}`;
    case 'condition.add': return `${tg}+ ${word(x.condition)}`;
    case 'condition.remove': return `${tg}− ${word(x.condition)}`;
    case 'clock': return `${tg}${x.label || x.clock} ${signed(x.ticks ?? 0)}${x.size ? ` / ${x.size}` : ''}`;
    case 'track': return `${tg}${word(x.track)} ${signed(x.delta)}`;
    case 'note': return `${tg}${x.text || ''}`;
    default: return `${tg}${x.op}`;
  }
}

function rollWords(r) {
  if (!r) return '';
  return `${r.dice} → [${(r.results || []).join(', ')}]${r.value !== undefined ? ` = ${r.value}` : ''}${r.critical ? ' ★' : ''} (${t(r.mode === 'seeded' ? 'seeded' : 'declared')})`;
}

const checkWord = (c) => (c ? c.label || word(c.slot) : '');

function kindOf(e) { return t(`k_${e.type}`) === `k_${e.type}` ? e.type : t(`k_${e.type}`); }

/** A short "what" for a proposal another entry decides. */
function proposalWhat(ix, refId) {
  const p = ix.byId.get(refId);
  return p ? { text: t('proposalOf', { who: whoOf(p, ix), kind: kindOf(p) }), seq: p.seq } : { text: `${t('aProposal')} (${refId})`, seq: null };
}

function syncWords(e, ix, out) {
  const b = e.body || {};
  const prev = ix.prevSync.get(e.seq);
  const name = (s) => s.character?.name || charName(ix, s.character?.id) || s.character?.id || '?';
  const roster = (b.seats || []).map((s) => t('rosterLine', { seat: s.seat, char: name(s), user: s.user }));
  if (!prev && e.seq === 1) {
    out.title = t('syncFirst', { name: b.party?.name || '', master: b.master?.user || '' });
    out.lines = roster;
    return;
  }
  if (!prev) { out.title = t('syncSame', { master: b.master?.user || '', n: (b.seats || []).length }); out.lines = roster; return; }
  const pb = prev.body || {};
  const old = new Map((pb.seats || []).map((s) => [s.seat, s]));
  const now = new Map((b.seats || []).map((s) => [s.seat, s]));
  const changes = [];
  if ((pb.master?.user || '') !== (b.master?.user || '')) changes.push(t('syncMaster', { master: b.master?.user || '' }));
  for (const [k, s] of now) {
    const o = old.get(k);
    if (!o || o.user !== s.user) changes.push(t('syncTook', { user: s.user, seat: k, char: name(s) }));
    else if (o.character?.id !== s.character?.id) changes.push(t('syncChar', { user: s.user, seat: k, char: name(s) }));
    else if ((o.character?.rev ?? 0) !== (s.character?.rev ?? 0)) changes.push(t('syncRev', { char: name(s), rev: s.character?.rev ?? 0 }));
  }
  for (const [k, o] of old) if (!now.has(k)) changes.push(t('syncLeft', { seat: k, user: o.user }));
  if (!changes.length) { out.title = t('syncSame', { master: b.master?.user || '', n: now.size }); out.lines = roster; out.compact = true; return; }
  out.title = changes[0];
  out.lines = changes.slice(1);
}

/** One entry in plain words. */
export function describe(e, ix) {
  const out = { cat: categoryOf(e), title: '', quote: null, dialogue: null, lines: [], status: null, links: [], compact: false };
  if (e.redacted) { out.title = t('hiddenTitle'); out.quote = null; out.lines = [t('hiddenLead')]; return out; }
  const b = e.body || {};
  const who = whoOf(e, ix);
  const propose = e.mode === 'propose';
  const model = ix.model;
  switch (e.type) {
    case 'party.sync': syncWords(e, ix, out); break;
    case 'key.publish': {
      out.title = t('keysPublished', { who, keys: list((b.keys || []).map((k) => (k.device ? `${k.kid} (${k.device})` : k.kid))) });
      if (b.revoke?.length) out.lines.push(t('keysRevoked', { keys: list(b.revoke) }));
      out.compact = true;
      break;
    }
    case 'accept': {
      const w = proposalWhat(ix, b.ref);
      out.title = t('acceptT', { who, what: w.text });
      if (w.seq) out.links.push({ text: `#${w.seq}`, seq: w.seq });
      break;
    }
    case 'reject': {
      const w = proposalWhat(ix, b.ref);
      const key = b.code === 'withdrawn' ? 'withdrawT' : b.code === 'conflict' ? 'conflictT' : 'rejectT';
      out.title = t(key, { who, what: w.text });
      if (b.code && b.code !== 'withdrawn') out.lines.push(b.code);
      if (b.why) out.quote = b.why;
      if (w.seq) out.links.push({ text: `#${w.seq}`, seq: w.seq });
      break;
    }
    case 'time.advance': {
      const steps = list((b.by || []).map((s) => `+${s.n} ${unitWord(model, s.unit, s.n)}`));
      out.title = t(propose ? 'timeProposeT' : 'timeT', { who, steps });
      const after = advance(model, e.at?.game, b);
      if (after && !propose) out.lines.push(t('timeNow', { time: gameTime(model, after) }));
      else if (b.phase) out.lines.push(t('phaseTo', { phase: word(b.phase) }));
      if (b.reason) out.quote = b.reason;
      break;
    }
    case 'downtime.declare': {
      const char = charName(ix, b.character) || seatLabel(ix, b.seat);
      out.title = t('declareT', { char, activity: b.label || word(b.activity) });
      if (b.params && Object.keys(b.params).length) out.lines.push(Object.entries(b.params).map(([k, v]) => `${k}: ${fmt(v)}`).join(', '));
      for (const c of b.costs || []) out.lines.push(`− ${item(c)}`);
      if (b.holding) out.lines.push(ix.holdings.get(b.holding) || b.holding);
      if (b.text) out.quote = b.text;
      break;
    }
    case 'downtime.resolve': {
      const d = ix.byId.get(b.declare);
      const activity = d ? (d.body?.label || word(d.body?.activity)) + ` — ${charName(ix, d.body?.character) || ''}` : b.declare;
      out.title = t('resolveT', { activity, outcome: word(b.outcome || '') });
      if (b.roll) out.lines.push(rollWords(b.roll));
      for (const x of b.effects || []) out.lines.push(effect(ix, x));
      if (b.text) out.quote = b.text;
      if (d) out.links.push({ text: `#${d.seq}`, seq: d.seq });
      break;
    }
    case 'resource.transfer': {
      out.title = t(propose ? 'transferProposeT' : 'transferT', { who, from: endpoint(ix, b.from), to: endpoint(ix, b.to), items: list((b.items || []).map(item)) });
      if (b.reason) out.quote = b.reason;
      break;
    }
    case 'character.patch': {
      const char = charName(ix, b.character);
      out.title = t(propose ? 'patchProposeT' : 'patchT', { who, char });
      if (b.origin === 'external') out.lines.push(t('patchExternal', { source: b.source || '?' }));
      for (const op of b.ops || []) {
        if (op.op === 'test') continue;
        const key = op.op === 'remove' ? 'opRemove' : op.op === 'add' ? 'opAdd' : op.op === 'move' || op.op === 'copy' ? 'opMove' : 'opSet';
        out.lines.push(t(key, { path: path(op.path), value: fmt(op.value), from: path(op.from) }));
      }
      if (b.base?.rev !== undefined) out.lines.push(t('patchRev', { from: b.base.rev }));
      if (b.reason) out.quote = b.reason;
      break;
    }
    case 'event.raise': {
      out.title = propose ? t('eventProposeT', { who }) : t('eventT', { event: word(b.event || '') });
      if (b.target) out.lines.push(endpoint(ix, b.target));
      if (b.tracks && Object.keys(b.tracks).length) out.lines.push(t('tracksT', { tracks: Object.entries(b.tracks).map(([k, v]) => `${word(k)} ${signed(v)}`).join(', ') }));
      for (const c of b.clocks || []) out.lines.push(effect(ix, { op: 'clock', ...c }));
      for (const x of b.effects || []) out.lines.push(effect(ix, x));
      if (b.roll) out.lines.push(rollWords(b.roll));
      if (b.location) out.lines.push(t('locationT', { place: [b.location.place, b.location.world].filter(Boolean).join(', ') || fmt(b.location) }));
      if (b.text) out.quote = b.text;
      break;
    }
    case 'handout.send': {
      if (b.sealed) {
        out.title = t('handoutSealedT', { title: b.title || '' });
        const rec = (e.to || []).filter((r) => r !== 'master');
        const names = rec.map((r) => recipientWord(ix, r));
        if ((e.to || []).includes('master') || (b.sealed.keys || []).some((k) => k.to === 'master')) names.push(t('theMaster'));
        out.lines.push(t('sealedFor', { who: list(names) }));
        out.sealed = true;
      } else {
        out.title = t('handoutPublicT', { title: b.title || '' });
        out.quote = b.public?.text || null;
        for (const m of b.public?.media || []) out.lines.push(m);
      }
      const rv = ix.reveals.get(e.id);
      if (rv) out.status = { kind: 'revealed', text: t('revealedAt', { ref: ref(rv) }), seq: rv.seq };
      break;
    }
    case 'handout.reveal': {
      const h = ix.byId.get(b.handout);
      out.title = t('revealT', { title: h?.body?.title || b.handout });
      const c = b.content || {};
      out.quote = typeof c.text === 'string' ? c.text : fmt(c);
      if (h?.body?.sealed) {
        let ok = false;
        try { ok = commitment(b.salt, b.content) === h.body.sealed.commit; } catch { ok = false; }
        out.status = { kind: ok ? 'ok' : 'bad', text: t(ok ? 'revealOk' : 'revealBad') };
      } else out.lines.push(t('revealUnknown'));
      if (h) out.links.push({ text: `#${h.seq}`, seq: h.seq });
      break;
    }
    case 'holding.attach': {
      const h = b.holding || {};
      out.title = t(propose ? 'attachProposeT' : 'attachT', { who, name: h.name || h.id, type: word(h.type || '') });
      if (h.owners?.length) out.lines.push(t('ownedBy', { owners: list(h.owners.map((o) => (o === 'party' ? t('epParty') : o.startsWith('seat:') ? seatLabel(ix, o.slice(5)) : o))) }));
      const st = h.init?.stores;
      if (st && Object.keys(st).length) out.lines.push(t('storesT', { stores: Object.entries(st).map(([k, v]) => `${k} ${v}`).join(', ') }));
      if (h.package?.id) out.lines.push(`${h.package.id} ${h.package.version || ''} · ${h.engine || ''}`.trim());
      break;
    }
    case 'holding.order': {
      const o = b.order || {};
      const order = Object.values(o).every((v) => typeof v === 'string' || typeof v === 'number') ? Object.values(o).map((v) => word(String(v))).join(' ') : fmt(o);
      out.title = t(propose ? 'orderProposeT' : 'orderT', { who, holding: ix.holdings.get(b.holding) || b.holding, order });
      break;
    }
    case 'holding.report': {
      out.title = t('reportT', { holding: ix.holdings.get(b.holding) || b.holding, tick: b.tick ?? '?' });
      if (b.stores) out.lines.push(t('storesT', { stores: Object.entries(b.stores).map(([k, v]) => `${k} ${v}`).join(', ') }));
      if (b.delta && Object.keys(b.delta).length) out.lines.push(t('reportDelta', { delta: Object.entries(b.delta).map(([k, v]) => `${k} ${signed(v)}`).join(', ') }));
      for (const n of b.notes || []) out.lines.push(n);
      const th = ix.byId.get(b.through);
      if (th) out.links.push({ text: `#${th.seq}`, seq: th.seq });
      break;
    }
    case 'session.start': {
      out.title = t('sessionStartT', { n: b.number });
      if (b.room?.code) out.lines.push(t('roomT', { code: b.room.code }));
      if (b.transcript) out.lines.push(t('transcriptOn'));
      break;
    }
    case 'session.end': {
      out.title = t('sessionEndT', { n: b.number });
      if (b.xp?.length) out.lines.push(t('xpT', { xp: b.xp.map((x) => `${seatLabel(ix, x.seat)} ${signed(x.amount)}`).join(', ') }));
      if (b.summary) out.quote = b.summary;
      break;
    }
    case 'transcript.segment': {
      const sp = b.speaker || {};
      const name = sp.label || (sp.seat ? seatLabel(ix, sp.seat) : sp.role === 'master' ? t('theMaster') : t('whoUnknown'));
      const how = sp.attribution ? t(`attribution_${sp.attribution}`) : '';
      const conf = typeof (sp.confidence ?? b.confidence) === 'number' ? `${Math.round((sp.confidence ?? b.confidence) * 100)}%` : '';
      out.dialogue = { speaker: name, seat: sp.seat || (sp.role === 'master' ? 'master' : ''), text: b.text || '', meta: [how && conf ? t('segmentMeta', { how, conf }) : how || conf, b.lang].filter(Boolean).join(' · ') };
      out.title = name;
      const latest = ix.segLatest.get(b.segment);
      if (latest && latest !== e.seq) out.status = { kind: 'replaced', text: t('stReplaced', { ref: `#${latest}` }), seq: latest };
      break;
    }
    case 'transcript.suggest': {
      const d = b.draft || {};
      const db = d.body || {};
      const draft = `${kindOf(d)}${db.label || db.activity ? `: ${db.label || word(db.activity)}` : ''}`;
      out.title = t('suggestT', { who, for: recipientWord(ix, b.for || ''), draft });
      if (typeof b.confidence === 'number') out.lines.push(`${Math.round(b.confidence * 100)}%`);
      if (b.why) out.quote = b.why;
      break;
    }
    case 'roll.request': {
      const dc = b.dc !== undefined ? t('dcT', { dc: b.dc }) : b.difficulty !== undefined ? t('diffT', { d: b.difficulty }) : '';
      const seats = b.seats?.length ? list(b.seats.map((s) => seatLabel(ix, s))) : t('everyone');
      out.title = t('rollReqT', { who, check: checkWord(b.check), dc, seats });
      if (b.dice) out.lines.push(b.dice);
      const rs = ix.results.get(e.id) || [];
      out.lines.push(rs.length ? t('resultsT', { list: rs.map((r) => `${charName(ix, r.body.character) || seatLabel(ix, r.body.seat)} ${r.body.total ?? r.body.roll?.value ?? '?'}${r.body.outcome ? ` (${word(r.body.outcome)})` : ''}`).join('; ') }) : t('noResults'));
      for (const r of rs) out.links.push({ text: `#${r.seq}`, seq: r.seq });
      if (b.text) out.quote = b.text;
      break;
    }
    case 'roll.result': {
      const r = b.roll || {};
      const char = charName(ix, b.character) || seatLabel(ix, b.seat);
      const total = b.total !== undefined ? t('totalT', { total: b.total }) : r.value !== undefined ? t('totalT', { total: r.value }) : '';
      const vars = { char, check: checkWord(b.check), dice: r.dice || '', results: `[${(r.results || []).join(', ')}]`, total, dc: b.dc !== undefined ? t('vsDc', { dc: b.dc }) : '' };
      out.title = t(b.request ? 'rollT' : 'rollFree', vars);
      if (b.outcome) out.lines.push(t('outcomeT', { outcome: word(b.outcome) }));
      out.lines.push(t(r.mode === 'seeded' ? 'seeded' : 'declared'));
      const req = ix.byId.get(b.request);
      if (req) out.links.push({ text: `#${req.seq}`, seq: req.seq });
      if (b.text) out.quote = b.text;
      break;
    }
    case 'chat.message': {
      out.title = t('chatT', { who });
      out.dialogue = { speaker: who, seat: e.from?.seat || (e.from?.role === 'master' ? 'master' : ''), text: b.text || '', meta: '' };
      const re = ix.byId.get(b.re);
      if (b.re) out.lines.push(t('chatRe', { ref: re ? ref(re) : b.re }));
      if (re) out.links.push({ text: `#${re.seq}`, seq: re.seq });
      break;
    }
    case 'receipt': {
      const refs = (b.refs || []).map((id) => ix.byId.get(id)).filter(Boolean);
      const who2 = b.character ? charName(ix, b.character) : who;
      out.title = t('receiptT', { who: who2, state: t(`receiptState_${b.state}`), n: refs.length ? refs.map(ref).join(', ') : tn('entries', (b.refs || []).length) });
      if (b.why) out.quote = t('receiptWhy', { why: b.why });
      out.compact = true;
      break;
    }
    default:
      out.title = t('unknownT', { type: e.type });
  }
  if (propose) {
    const o = ix.outcome.get(e.id);
    if (!o) out.status = { kind: 'open', text: t('stOpen') };
    else if (o.type === 'accept') out.status = { kind: 'accepted', text: t('stAccepted', { ref: ref(o) }), seq: o.seq };
    else if (o.body?.code === 'withdrawn') out.status = { kind: 'withdrawn', text: t('stWithdrawn', { ref: ref(o) }), seq: o.seq };
    else out.status = { kind: 'refused', text: `${t('stRefused', { ref: ref(o) })}${o.body?.code ? ` (${o.body.code})` : ''}`, seq: o.seq };
    out.proposal = true;
  }
  return out;
}

/** The recipients of an entry, in words ("for the table", "for s1 (Isra Kell)"). */
export function audience(e, ix) {
  return (e.to || []).map((r) => (r === '*' ? t('toAll') : r === 'table' ? t('toTable') : r === 'master' ? t('toMaster') : r.startsWith('seat:') ? t('toSeat', { seat: seatLabel(ix, r.slice(5)) }) : r.startsWith('holding:') ? t('toHolding', { h: ix.holdings.get(r.slice(8)) || r.slice(8) }) : r));
}

/** Everything searchable in an entry: its words and its JSON. */
export function haystack(e, d) {
  return [d.title, d.quote, d.dialogue?.speaker, d.dialogue?.text, ...d.lines, JSON.stringify(e)].filter(Boolean).join('\n').toLowerCase();
}
