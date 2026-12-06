// The browser library against a running server (lilienstern-server, its /rt):
//   LIL_ADDR=127.0.0.1:8099 LIL_DATA= LIL_ORIGINS='*' ./target/debug/lilienstern-server &
//   RT_URL=ws://127.0.0.1:8099/rt node --test web/realtime/realtime.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { Realtime } from './realtime.js';

const URL = process.env.RT_URL || 'ws://127.0.0.1:8080/rt';
const game = 'rt-test';
let n = 0;
const open = [];

function client(opts = {}) {
  n++;
  const rt = new Realtime(URL, { game, token: `testtoken${process.pid}x${n}`, name: `p${n}`, color: '#abc', ...opts });
  open.push(rt);
  return rt;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Resolves with the arguments of the first `name` for which `pred` holds. */
function next(rt, name, pred = () => true, ms = 3000) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => { off(); reject(new Error(`no ${name} in ${ms} ms`)); }, ms);
    const off = rt.on(name, (...a) => {
      if (!pred(...a)) return;
      clearTimeout(timer);
      off();
      resolve(a);
    });
  });
}

async function until(f, ms = 3000) {
  const end = Date.now() + ms;
  while (!f()) {
    if (Date.now() > end) throw new Error('timed out');
    await sleep(10);
  }
}

test.after(() => open.forEach((rt) => rt.leave()));

test('opens and joins a room, with presence', async () => {
  const a = client({ meta: { city: 'bologna' }, cap: 8 });
  const w = await a.join('');
  assert.match(w.room, /^[A-Z2-9]{5}$/);
  assert.equal(a.you, 1);
  assert.equal(a.host, 1);
  assert.deepEqual(a.meta, { city: 'bologna' });
  const b = client();
  const seen = next(a, 'presence', (p) => p.on && p.id === 2);
  const wb = await b.join(w.room.toLowerCase());
  assert.equal(wb.you, 2);
  assert.equal(b.peers.size, 2);
  const [p] = await seen;
  assert.equal(p.name, b.name);
  await assert.rejects(client().join('ZZZZZ'), (e) => e.code === 'no-room');
});

test('publishes, receives and interpolates states', async () => {
  const a = client(), b = client();
  const { room } = await a.join('');
  await b.join(room);
  const got = [];
  b.on('state', (id, s, ts) => id === a.you && got.push({ s, ts }));
  a.publish({ x: 0, y: 0, h: 0, v: 0, f: 1 });
  await until(() => got.length === 1);
  await sleep(150);
  a.publish({ x: 100, y: 50, h: 0.5, v: 0, f: 2 });
  await until(() => got.length === 2);
  const [s0, s1] = got;
  assert.ok(s1.ts > s0.ts);
  const mid = b.sample(a.you, (s0.ts + s1.ts) / 2);
  assert.ok(Math.abs(mid.x - 50) < 1e-9 && Math.abs(mid.y - 25) < 1e-9, JSON.stringify(mid));
  assert.ok(Math.abs(mid.h - 0.25) < 1e-9);
  assert.equal(mid.f, 2, 'other fields from the newer sample');
  // Heading across ±π takes the short way round.
  const r = new Realtime(URL, { game });
  r._state({ id: 9, s: { x: 0, y: 0, h: 3.0 }, ts: 1000 });
  r._state({ id: 9, s: { x: 0, y: 0, h: -3.0 }, ts: 1100 });
  const h = r.sample(9, 1050).h;
  assert.ok(Math.abs(Math.abs(h) - Math.PI) < 0.01, `h ${h}`);
  // Past the last sample: moved along h and v, at most 250 ms.
  r._state({ id: 8, s: { x: 0, y: 0, h: Math.PI / 2, v: 10 }, ts: 2000 });
  const ahead = r.sample(8, 2100);
  assert.ok(Math.abs(ahead.x) < 1e-9 && Math.abs(ahead.y - 1) < 1e-9);
  assert.ok(Math.abs(r.sample(8, 9000).y - 2.5) < 1e-9);
  const p = a.predict({ x: 1, y: 1, h: Math.PI, v: 4 }, 500);
  assert.ok(Math.abs(p.x + 1) < 1e-9 && Math.abs(p.y - 1) < 1e-9);
  // Throttled: 30 publishes in a burst send about one per 1/rate.
  const before = a.traffic.msgsOut;
  for (let i = 0; i < 30; i++) a.publish({ x: i, y: 0 });
  await sleep(250);
  const sent = a.traffic.msgsOut - before;
  assert.ok(sent >= 1 && sent <= 4, `sent ${sent}`);
  await until(() => b.peers.get(a.you).s.x === 29);
});

test('a circle of interest filters states with x, y', async () => {
  const a = client(), b = client();
  const { room } = await a.join('');
  await b.join(room);
  b.subscribe({ x: 0, y: 0, r: 100 });
  const got = [];
  b.on('state', (id, s) => got.push(s));
  await sleep(50);
  a.publish({ x: 500, y: 500, k: 'far' });
  await sleep(150);
  a.publish({ x: 10, y: -10, k: 'near' });
  await sleep(150);
  a.publish({ k: 'nowhere' });
  await until(() => got.length === 2);
  await sleep(100);
  assert.deepEqual(got.map((s) => s.k), ['near', 'nowhere']);
  b.subscribe(null);
  a.publish({ x: 500, y: 500, k: 'far again' });
  await until(() => got.length === 3);
});

test('a claim race has exactly one winner', async () => {
  const a = client(), b = client(), c = client();
  const { room } = await a.join('');
  await b.join(room);
  await c.join(room);
  for (let i = 0; i < 5; i++) {
    const res = `order:${i}`;
    const results = await Promise.all([a.claim(res, { i }), b.claim(res), c.claim(res)]);
    assert.equal(results.filter((r) => r.ok).length, 1, JSON.stringify(results));
    const owner = results.find((r) => r.ok).owner;
    assert.ok(results.every((r) => r.owner === owner));
    await until(() => [a, b, c].every((rt) => rt.claims.get(res) === owner));
  }
  // Released by its owner, then free again.
  const won = await b.claim('gate');
  assert.ok(won.ok);
  assert.deepEqual(await a.claim('gate'), { ok: false, owner: b.you });
  b.release('gate');
  await until(() => !a.claims.has('gate'));
  assert.deepEqual(await a.claim('gate'), { ok: true, owner: a.you });
});

test('every client sees the same events in the same order', async () => {
  const a = client(), b = client();
  const { room } = await a.join('');
  await b.join(room);
  const seen = { a: [], b: [] };
  a.on('event', (e) => seen.a.push(e));
  b.on('event', (e) => seen.b.push(e));
  for (let i = 0; i < 20; i++) {
    a.send('tick', { who: 'a', i });
    b.send('tick', { who: 'b', i });
  }
  const ticks = (l) => l.filter((e) => e.type === 'tick');
  await until(() => ticks(seen.a).length === 40 && ticks(seen.b).length === 40);
  const key = (e) => `${e.seq}:${e.from}:${e.type}:${JSON.stringify(e.data)}`;
  const tail = (l) => l.slice(l.findIndex((e) => e.type === 'tick')).map(key);
  assert.deepEqual(tail(seen.a), tail(seen.b));
  // a, which opened the room, got every event from seq 1, each once, in order.
  assert.deepEqual(seen.a.map((e) => e.seq), seen.a.map((_, i) => i + 1));
  assert.ok(seen.a.every((e) => typeof e.ts === 'number'));
});

test('comes back after a drop, with the events it missed exactly once', async () => {
  const a = client(), b = client();
  const { room } = await a.join('');
  await b.join(room);
  const got = [];
  b.on('event', (e) => got.push(e));
  a.send('before', 1);
  await until(() => got.some((e) => e.type === 'before'));
  const lost = next(b, 'lost');
  const back = next(b, 'back', () => true, 5000);
  const offline = next(a, 'presence', (p) => p.id === b.you && !p.on);
  b._ws.close(); // the line drops
  await lost;
  await offline;
  for (let i = 0; i < 5; i++) a.send('missed', i);
  await back;
  assert.equal(b.you, 2, 'the same peer');
  await until(() => got.filter((e) => e.type === 'missed').length === 5);
  await sleep(100);
  const seqs = got.map((e) => e.seq);
  assert.equal(new Set(seqs).size, seqs.length, 'no event twice');
  assert.deepEqual(seqs, [...seqs].sort((x, y) => x - y));
  assert.deepEqual(got.filter((e) => e.type === 'missed').map((e) => e.data), [0, 1, 2, 3, 4]);
  assert.ok(a.peers.get(b.you).on || (await next(a, 'presence', (p) => p.id === b.you && p.on)));
  // Sent while away: delivered after the welcome.
  b._ws.close();
  await next(b, 'lost');
  b.send('queued', 7);
  await next(a, 'event', (e) => e.type === 'queued', 5000);
});

test('the server clock', async () => {
  const a = client();
  await a.join('');
  await sleep(700);
  assert.ok(a.rtt != null && a.rtt < 100, `rtt ${a.rtt}`);
  // Same machine, same clock: the offset is about nothing.
  assert.ok(Math.abs(a.now() - Date.now()) < 50, `off by ${a.now() - Date.now()}`);
});

test('a late joiner gets the room as it is, and the host moves on', async () => {
  const a = client(), b = client();
  const { room } = await a.join('');
  await b.join(room);
  a.send('x', 1);
  await a.claim('pickup:1');
  a.publish({ x: 3, y: 4 });
  await sleep(100);
  const c = client();
  const w = await c.join(room);
  assert.equal(w.claims['pickup:1'], a.you);
  assert.deepEqual(c.peers.get(a.you).s, { x: 3, y: 4 });
  const events = [];
  c.on('event', (e) => events.push(e.type));
  await until(() => events.length >= 5);
  assert.deepEqual(events.slice(0, 5), ['join', 'join', 'x', 'claim', 'join']);
  const host = next(c, 'host');
  const gone = next(c, 'presence', (p) => p.id === a.you && p.gone);
  a.leave();
  assert.deepEqual(await host, [b.you]);
  await gone;
  await until(() => !c.claims.has('pickup:1'));
});
