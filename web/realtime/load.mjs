// A load test for the realtime rooms: RIDERS simulated riders in one room, each publishing
// {x, y, h, v, f} at RATE a second while riding about a SIZE x SIZE city, with a few events and
// claims (the host posts an order every 3 s, three riders race for it, the winner delivers it
// later). With SUB set, each rider receives only the states within SUB of itself (interest
// management). Prints what each client sent and received, a second.
//
//   RT_URL=ws://127.0.0.1:8099/rt SECS=60 SUB=0 node web/realtime/load.mjs
import { Realtime } from './realtime.js';

const URL = process.env.RT_URL || 'ws://127.0.0.1:8080/rt';
const RIDERS = +(process.env.RIDERS || 12);
const RATE = +(process.env.RATE || 10);
const SECS = +(process.env.SECS || 60);
const SUB = +(process.env.SUB || 0);
const SIZE = +(process.env.SIZE || 2000);
const WARMUP = 3;

const rand = (a, b) => a + Math.random() * (b - a);
const riders = [];
for (let i = 0; i < RIDERS; i++) {
  const rt = new Realtime(URL, { game: 'rider-load', token: `loadrider${process.pid}x${i}`, name: `r${i}`, rate: RATE, cap: 64 });
  riders.push({ rt, x: rand(0, SIZE), y: rand(0, SIZE), h: rand(-Math.PI, Math.PI), v: rand(3, 8), f: 0, events: 0 });
}
const { room } = await riders[0].rt.join('');
for (const r of riders.slice(1)) await r.rt.join(room);
for (const r of riders) r.rt.on('event', () => r.events++);

// Riding: 60 frames a second of physics, publish() every frame (the library throttles).
let t = Date.now();
const physics = setInterval(() => {
  const now = Date.now(), dt = (now - t) / 1000;
  t = now;
  for (const r of riders) {
    r.h += rand(-0.6, 0.6) * dt;
    r.x += Math.cos(r.h) * r.v * dt;
    r.y += Math.sin(r.h) * r.v * dt;
    if (r.x < 0 || r.x > SIZE || r.y < 0 || r.y > SIZE) r.h += Math.PI; // turn back at the edge
    r.rt.publish({ x: Math.round(r.x * 10) / 10, y: Math.round(r.y * 10) / 10, h: Math.round(r.h * 100) / 100, v: Math.round(r.v * 10) / 10, f: r.f });
    // and render the others, as a game would
    for (const id of r.rt.peers.keys()) if (id !== r.rt.you) r.rt.sample(id);
  }
}, 1000 / 60);
const interest = SUB ? setInterval(() => riders.forEach((r) => r.rt.subscribe({ x: r.x, y: r.y, r: SUB })), 1000) : 0;

// Orders: the host posts one, three riders race for it, the winner delivers it 5 s later.
let order = 0, won = 0, lost = 0;
const orders = setInterval(async () => {
  const id = ++order;
  riders[0].rt.send('order', { id, from: [rand(0, SIZE), rand(0, SIZE)], to: [rand(0, SIZE), rand(0, SIZE)], pay: 7 });
  const racers = [...riders].sort(() => Math.random() - 0.5).slice(0, 3);
  const results = await Promise.all(racers.map((r) => r.rt.claim(`order:${id}`, { eta: 30 })));
  results.forEach((res, k) => {
    if (!res.ok) return lost++;
    won++;
    const r = racers[k];
    r.f = 1;
    setTimeout(() => { r.rt.send('deliver', { id, q: 90 }); r.rt.release(`order:${id}`); r.f = 0; }, 5000);
  });
}, 3000);

await new Promise((r) => setTimeout(r, WARMUP * 1000));
const start = riders.map((r) => ({ ...r.rt.traffic }));
const t0 = Date.now();
await new Promise((r) => setTimeout(r, SECS * 1000));
const secs = (Date.now() - t0) / 1000;
const per = riders.map((r, i) => ({
  down: (r.rt.traffic.in - start[i].in) / secs,
  up: (r.rt.traffic.out - start[i].out) / secs,
  msgsDown: (r.rt.traffic.msgsIn - start[i].msgsIn) / secs,
  msgsUp: (r.rt.traffic.msgsOut - start[i].msgsOut) / secs,
}));
const avg = (f) => per.reduce((a, p) => a + f(p), 0) / per.length;
const events = riders.map((r) => r.events);
console.log(JSON.stringify({
  riders: RIDERS, rate: RATE, sub: SUB, size: SIZE, secs: Math.round(secs),
  bytesDownPerClientPerSec: Math.round(avg((p) => p.down)),
  bytesUpPerClientPerSec: Math.round(avg((p) => p.up)),
  msgsDownPerClientPerSec: +avg((p) => p.msgsDown).toFixed(1),
  msgsUpPerClientPerSec: +avg((p) => p.msgsUp).toFixed(1),
  orders: order, claimsWon: won, claimsLost: lost,
  eventsSeen: { min: Math.min(...events), max: Math.max(...events) },
}));
clearInterval(physics);
clearInterval(interest);
clearInterval(orders);
riders.forEach((r) => r.rt.leave());
setTimeout(() => process.exit(0), 300);
