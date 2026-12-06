// Realtime rooms, the browser side: presence, states (throttled, interpolated, filtered by
// interest), one ordered stream of events, first-come-wins claims, the server's clock, and
// reconnecting by itself. A plain ES module with no dependencies; it works in browsers and in
// Node 22 (its global WebSocket).
//
// From Lilienstern (https://github.com/sirmmo/lilienstern, web/realtime/realtime.js,
// GPL-3.0-or-later); the protocol is docs/REALTIME.md (https://ingmmo.com/lilienstern/realtime.html).
// The server is lilienstern-server, at wss://lilienstern.fantasymaps.org/rt.
//
//   import { Realtime } from './realtime.js';
//   const rt = new Realtime('wss://lilienstern.fantasymaps.org/rt', { game: 'rider', token, name, color });
//   const w = await rt.join('');          // open a room, or rt.join('K7Q2M')
//   rt.on('event', (e) => apply(e));      // every ordered event, in order, exactly once
//   rt.publish({ x, y, h, v });           // throttled to opts.rate a second
//   rt.sample(id, rt.now() - 100);        // a peer's state 100 ms ago, interpolated

/** The local clock, in ms (monotonic where there is one). */
const clock = () => (globalThis.performance?.timeOrigin ? performance.timeOrigin + performance.now() : Date.now());
const num = (x) => typeof x === 'number' && Number.isFinite(x);
const TAU = Math.PI * 2;
/** How far a peer's state is moved past its last sample, at most (ms). */
const EXTRAPOLATE = 250;
/** Samples kept per peer: about this long (ms), and at most this many. */
const BUFFER_MS = 1500;
const BUFFER_MAX = 64;
/** Refusals after which reconnecting is pointless. */
const FATAL = ['kicked', 'ended', 'replaced', 'no-room', 'full', 'version'];

/** A random token of 24 letters and digits (keep it, e.g. in localStorage, to stay the same peer). */
export function randomToken() {
  const a = 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789';
  const b = new Uint8Array(24);
  globalThis.crypto.getRandomValues(b);
  return Array.from(b, (x) => a[x % a.length]).join('');
}

/** The shortest turn from angle a to angle b, in radians (-π to π). */
function turn(a, b) {
  const d = (((b - a) % TAU) + TAU) % TAU;
  return d > Math.PI ? d - TAU : d;
}

export class Realtime {
  /**
   * @param {string} url the server, e.g. wss://lilienstern.fantasymaps.org/rt
   * @param {object} opts game (required), token, name, color, rate (states a second, default 10),
   *   and for opening a room: meta, cap (2 to 64, default 16), keep (events kept, default 2000)
   */
  constructor(url, opts = {}) {
    if (!opts.game) throw new Error('Realtime: which game?');
    this.url = url;
    this.game = opts.game;
    this.token = opts.token || randomToken();
    this.name = opts.name || '';
    this.color = opts.color || '';
    this.rate = opts.rate || 10;
    this.opts = opts;
    /** id -> { id, name, color, on, s } */
    this.peers = new Map();
    /** resource -> owner id */
    this.claims = new Map();
    this.you = 0;
    this.host = 0;
    this.room = '';
    this.meta = null;
    this.cap = 0;
    /** The last event's seq this side has (delivered or waiting for a listener). */
    this.seq = 0;
    /** In a room, with a live connection. */
    this.connected = false;
    /** Shortest round trip to the server seen lately (ms). */
    this.rtt = null;
    /** What went over the socket (message payloads; framing not counted). */
    this.traffic = { in: 0, out: 0, msgsIn: 0, msgsOut: 0 };
    this._on = {};
    this._queue = [];
    this._flushing = false;
    this._ws = null;
    this._left = false;
    this._welcomed = false;
    this._joining = null;
    this._outbox = [];
    this._waiting = new Map();
    this._latest = null;
    this._sent = 0;
    this._timer = 0;
    this._sub = null;
    this._pongs = [];
    this._offset = null;
    this._pingTimer = 0;
    this._burstTimers = [];
    this._buf = new Map();
    this._retry = 0;
    this._retryTimer = 0;
  }

  // ---- listening

  /**
   * Listens: 'welcome' (w), 'event' (e), 'state' (id, s, ts), 'presence' (peer), 'host' (id),
   * 'claimed' ({res, owner}), 'lost' (), 'back' (w), 'error' (Error with .code), 'gap' ({first, have}).
   * Returns a function that stops listening.
   */
  on(name, fn) {
    (this._on[name] ||= []).push(fn);
    if (name === 'event') queueMicrotask(() => this._flush());
    return () => this.off(name, fn);
  }

  off(name, fn) {
    const l = this._on[name];
    if (l) this._on[name] = l.filter((f) => f !== fn);
  }

  _emit(name, ...args) {
    for (const fn of this._on[name] || []) {
      try {
        fn(...args);
      } catch (e) {
        setTimeout(() => { throw e; }); // a listener's bug must not break the stream
      }
    }
  }

  // ---- the room

  /** Opens a room ('' or nothing) or joins one by its code; resolves to the welcome. */
  join(code = '') {
    code = String(code || '').toUpperCase();
    if (code !== this.room || !this._welcomed) this._reset();
    this.room = code;
    this._left = false;
    return new Promise((resolve, reject) => {
      this._joining = { resolve, reject };
      if (this._ws && this._ws.readyState === 1) this._hello();
      else if (!this._ws) this._connect();
    });
  }

  /** Leaves the room for good (a 'leave' event for the others, claims released). */
  leave() {
    this._left = true;
    this._raw({ t: 'leave' });
    this._stop();
    const ws = this._ws;
    this._ws = null;
    this.connected = false;
    if (ws) ws.close();
    if (this._joining) {
      this._joining.reject(Object.assign(new Error('left'), { code: 'left' }));
      this._joining = null;
    }
  }

  _reset() {
    this.peers = new Map();
    this.claims = new Map();
    this._buf = new Map();
    this._queue = [];
    this.seq = 0;
    this.you = this.host = 0;
    this._welcomed = false;
  }

  // ---- sending

  /** Publishes this peer's state (an object, at most 512 bytes): the latest is sent, at most `rate` a second. */
  publish(s) {
    this._latest = s;
    const me = this.peers.get(this.you);
    if (me) me.s = s;
    if (this._timer) return;
    const wait = this._sent + 1000 / this.rate - clock();
    if (wait <= 0) this._publishNow();
    else this._timer = setTimeout(() => { this._timer = 0; this._publishNow(); }, wait);
  }

  _publishNow() {
    if (!this._latest || !this.connected) return;
    if (this._raw({ t: 'state', s: this._latest })) {
      this._latest = null;
      this._sent = clock();
    }
  }

  /** Receives only the states within r of (x, y) (states without x, y always); null: all of them. */
  subscribe(c) {
    this._sub = c ? { x: c.x, y: c.y, r: c.r } : null;
    this._raw(this._sub ? { t: 'sub', ...this._sub } : { t: 'sub' });
  }

  /** Asks for a resource: resolves to {ok, owner} (ok: this peer has it). First come wins. */
  claim(res, data) {
    return new Promise((resolve) => {
      if (this.connected && this.claims.get(res) === this.you) return resolve({ ok: true, owner: this.you });
      let w = this._waiting.get(res);
      if (!w) {
        w = { data, fns: [] };
        this._waiting.set(res, w);
        if (this.connected) this._raw({ t: 'claim', res, data });
        // otherwise sent with the next welcome
      }
      w.fns.push(resolve);
    });
  }

  /** Gives a resource back (its owner, or the host for anyone's). */
  release(res) {
    this._send({ t: 'release', res });
  }

  /** An ordered event (type: a word of at most 24 letters, digits and -; data at most 2 KB). */
  send(type, data) {
    this._send({ t: 'ev', type, data });
  }

  /** The host changes the room's meta (a 'meta' event for everyone). */
  setMeta(meta) {
    this._send({ t: 'meta', meta });
  }

  /** Changes this peer's name or colour. */
  rename(name, color) {
    if (name != null) this.name = name;
    if (color != null) this.color = color;
    this._send({ t: 'peer', name: this.name, color: this.color });
  }

  /** The host sends a peer away (its token may not come back). */
  kick(id) {
    this._send({ t: 'kick', id });
  }

  // ---- time and motion

  /** The server's clock, in ms since 1970. */
  now() {
    return clock() + (this._offset ?? 0);
  }

  /**
   * Peer `id`'s state at server time `t` (default 100 ms ago): x, y interpolated linearly and h
   * by the shortest turn between the two samples around t, the other fields from the newer one;
   * past the last sample, moved ahead (along h and v, or as it was going) by at most 250 ms.
   */
  sample(id, t = this.now() - 100) {
    const b = this._buf.get(id);
    if (!b || !b.length) {
      const s = this.peers.get(id)?.s;
      return s ? { ...s } : null;
    }
    if (t <= b[0].t) return { ...b[0].s };
    const last = b[b.length - 1];
    if (t >= last.t) {
      const dt = Math.min(t - last.t, EXTRAPOLATE);
      const s = last.s;
      if (dt <= 0) return { ...s };
      if (num(s.h) && num(s.v)) return this.predict(s, dt);
      const a = b[b.length - 2];
      if (a && last.t > a.t && num(s.x) && num(s.y) && num(a.s.x) && num(a.s.y)) {
        const k = dt / (last.t - a.t);
        return { ...s, x: s.x + (s.x - a.s.x) * k, y: s.y + (s.y - a.s.y) * k };
      }
      return { ...s };
    }
    let i = b.length - 2;
    while (i > 0 && b[i].t > t) i--;
    const a = b[i], c = b[i + 1];
    const k = c.t > a.t ? (t - a.t) / (c.t - a.t) : 1;
    const out = { ...c.s };
    for (const f of ['x', 'y']) if (num(a.s[f]) && num(c.s[f])) out[f] = a.s[f] + (c.s[f] - a.s[f]) * k;
    if (num(a.s.h) && num(c.s.h)) out.h = a.s.h + turn(a.s.h, c.s.h) * k;
    return out;
  }

  /** A state moved `ms` ahead along its heading h (radians, 0 = +x east, y north) at speed v (units a second). */
  predict(s, ms) {
    if (!num(s.x) || !num(s.y) || !num(s.h) || !num(s.v)) return { ...s };
    const d = (s.v * ms) / 1000;
    return { ...s, x: s.x + Math.cos(s.h) * d, y: s.y + Math.sin(s.h) * d };
  }

  // ---- the connection

  _connect() {
    clearTimeout(this._retryTimer);
    let ws;
    try {
      ws = new WebSocket(this.url);
    } catch (e) {
      this._ws = null;
      return this._closed();
    }
    this._ws = ws;
    ws.onopen = () => {
      if (this._ws !== ws) return;
      this._hello();
      this._burst();
    };
    ws.onmessage = (e) => {
      if (this._ws === ws && typeof e.data === 'string') this._message(e.data);
    };
    ws.onclose = () => {
      if (this._ws === ws) {
        this._ws = null;
        this._closed();
      }
    };
    ws.onerror = () => {}; // a close follows
  }

  _hello() {
    const m = { t: 'hello', v: 1, game: this.game, room: this.room, token: this.token, name: this.name, color: this.color, have: this.seq };
    if (!this.room) for (const k of ['meta', 'cap', 'keep']) if (this.opts[k] != null) m[k] = this.opts[k];
    this._raw(m);
  }

  _raw(m) {
    const ws = this._ws;
    if (!ws || ws.readyState !== 1) return false;
    const text = JSON.stringify(m);
    ws.send(text);
    this.traffic.out += text.length;
    this.traffic.msgsOut++;
    return true;
  }

  /** Sends now, or after the next welcome if the connection is down. */
  _send(m) {
    if (!this.connected || !this._raw(m)) this._outbox.push(m);
  }

  _stop() {
    clearInterval(this._pingTimer);
    this._burstTimers.forEach(clearTimeout);
    this._burstTimers = [];
    clearTimeout(this._timer);
    this._timer = 0;
    clearTimeout(this._retryTimer);
  }

  _closed() {
    const was = this.connected;
    this.connected = false;
    this._stop();
    if (this._left) return;
    if (this._joining && !this._welcomed) {
      const j = this._joining;
      this._joining = null;
      this._left = true;
      j.reject(Object.assign(new Error('Could not reach the server.'), { code: 'net' }));
      return;
    }
    if (was) this._emit('lost');
    const wait = Math.min(10000, 500 * 2 ** this._retry++) * (0.75 + Math.random() * 0.5);
    this._retryTimer = setTimeout(() => this._connect(), wait);
  }

  _burst() {
    this._burstTimers.forEach(clearTimeout);
    this._burstTimers = [0, 120, 240, 360, 480].map((d) => setTimeout(() => this._ping(), d));
    clearInterval(this._pingTimer);
    this._pingTimer = setInterval(() => this._ping(), 3000);
  }

  _ping() {
    this._raw({ t: 'ping', c: clock() });
  }

  _pong(m) {
    const now = clock(), rtt = now - m.c;
    if (!(rtt >= 0) || !num(m.s)) return;
    this._pongs.push({ rtt, off: m.s - (m.c + rtt / 2) });
    if (this._pongs.length > 20) this._pongs.shift();
    const best = [...this._pongs].sort((a, b) => a.rtt - b.rtt).slice(0, 3);
    this._offset = best.reduce((a, p) => a + p.off, 0) / best.length;
    this.rtt = best[0].rtt;
  }

  _message(text) {
    this.traffic.in += text.length;
    this.traffic.msgsIn++;
    let m;
    try {
      m = JSON.parse(text);
    } catch {
      return;
    }
    switch (m.t) {
      case 'welcome': return this._welcome(m);
      case 'state': return this._state(m);
      case 'ev':
        this._event(m);
        return this._flush();
      case 'presence': return this._presence(m);
      case 'claimed':
        if (m.owner === this.you) this.claims.set(m.res, m.owner);
        this._settle(m.res, m.owner === this.you, m.owner);
        return this._emit('claimed', { res: m.res, owner: m.owner });
      case 'pong': return this._pong(m);
      case 'err': return this._err(m);
    }
  }

  _welcome(w) {
    const back = this._welcomed;
    this.room = w.room;
    this.you = w.you;
    this.host = w.host;
    this.meta = w.meta;
    this.cap = w.cap;
    this.connected = true;
    this._welcomed = true;
    this._retry = 0;
    if (this._offset == null) this._offset = w.now - clock();
    this.peers = new Map(w.peers.map((p) => [p.id, { id: p.id, name: p.name, color: p.color, on: p.on, s: p.s ?? null }]));
    for (const id of [...this._buf.keys()]) if (!this.peers.has(id)) this._buf.delete(id);
    for (const p of w.peers) if (p.s && p.id !== w.you && !this._buf.has(p.id)) this._buf.set(p.id, [{ t: w.now, s: p.s }]);
    this.claims = new Map(Object.entries(w.claims).map(([r, o]) => [r, o]));
    // The events this side does not have: the welcome's are already in the snapshot above, so
    // they are only handed on, not applied again.
    if (w.first > this.seq + 1) {
      this._queue.push({ gap: { first: w.first, have: this.seq } });
      this.seq = w.first - 1;
    }
    for (const e of w.events) {
      if (e.seq > this.seq) {
        this.seq = e.seq;
        this._queue.push(e);
      }
    }
    if (this._sub) this._raw({ t: 'sub', ...this._sub });
    for (const [res, wt] of [...this._waiting]) {
      const owner = this.claims.get(res);
      if (owner) this._settle(res, owner === this.you, owner);
      else this._raw({ t: 'claim', res, data: wt.data });
    }
    const outbox = this._outbox;
    this._outbox = [];
    for (const m of outbox) this._raw(m);
    this._publishNow();
    const j = this._joining;
    this._joining = null;
    if (j) j.resolve(w);
    if (back) this._emit('back', w);
    this._emit('welcome', w);
    setTimeout(() => this._flush(), 0); // after whoever awaited join() has added its listeners
  }

  _event(e) {
    if (e.seq <= this.seq) return; // already have it
    this.seq = e.seq;
    const d = e.data ?? {};
    switch (e.type) {
      case 'leave': {
        const p = this.peers.get(e.from);
        this.peers.delete(e.from);
        this._buf.delete(e.from);
        this._emit('presence', { ...(p || { id: e.from, name: d.name, color: '' }), on: false, gone: true });
        break;
      }
      case 'join':
        if (!this.peers.has(e.from)) this.peers.set(e.from, { id: e.from, name: d.name, color: d.color, on: true, s: null });
        break;
      case 'host':
        this.host = d.id;
        this._emit('host', d.id);
        break;
      case 'claim':
        this.claims.set(d.res, e.from);
        if (e.from === this.you) this._settle(d.res, true, this.you);
        break;
      case 'release':
        this.claims.delete(d.res);
        break;
      case 'meta':
        this.meta = d;
        break;
    }
    this._queue.push(e);
  }

  /** Hands the waiting events on, in order, once someone listens to 'event'. */
  _flush() {
    if (this._flushing || !this._on.event?.length) return;
    this._flushing = true;
    try {
      while (this._queue.length) {
        const e = this._queue.shift();
        if (e.gap) this._emit('gap', e.gap);
        else this._emit('event', e);
      }
    } finally {
      this._flushing = false;
    }
  }

  _presence(m) {
    const old = this.peers.get(m.id);
    const p = { id: m.id, name: m.name, color: m.color, on: m.on, s: old?.s ?? null };
    this.peers.set(m.id, p);
    this._emit('presence', p);
  }

  _state(m) {
    let p = this.peers.get(m.id);
    if (!p) this.peers.set(m.id, (p = { id: m.id, name: '', color: '', on: true, s: null }));
    p.s = m.s;
    let b = this._buf.get(m.id);
    if (!b) this._buf.set(m.id, (b = []));
    if (b.length && m.ts < b[b.length - 1].t) b.length = 0; // out of order: start again
    b.push({ t: m.ts, s: m.s });
    while (b.length > BUFFER_MAX || (b.length > 2 && b[1].t < m.ts - BUFFER_MS)) b.shift();
    this._emit('state', m.id, m.s, m.ts);
  }

  _settle(res, ok, owner, error) {
    const w = this._waiting.get(res);
    if (!w) return;
    this._waiting.delete(res);
    for (const f of w.fns) f(error ? { ok: false, owner, error } : { ok, owner });
  }

  _err(m) {
    const e = Object.assign(new Error(m.msg), { code: m.code, re: m.re, res: m.res });
    if (m.re === 'claim' && m.res) this._settle(m.res, false, 0, m.code);
    const refused = m.re === 'hello' && !this.connected;
    if (refused || ['kicked', 'ended', 'replaced'].includes(m.code)) {
      if (refused && !FATAL.includes(m.code) && !this._joining) return this._emit('error', e);
      // Nothing to come back to.
      this._left = true;
      this.connected = false;
      this._stop();
      const ws = this._ws;
      this._ws = null;
      if (ws) ws.close();
      if (this._joining) {
        const j = this._joining;
        this._joining = null;
        return j.reject(e);
      }
    }
    this._emit('error', e);
  }
}
