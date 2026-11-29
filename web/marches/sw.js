// Service worker: makes each of Lilienstern's browser games (Marches, Italia, Gangland's cities)
// installable as its own app and playable offline, alone or taking turns on one device. Online
// play needs a connection. tools/site.py copies this file into every game's folder and lists
// that game's files in CORE; each game's worker keeps to its own folder (its scope) and cache.
//
// Code and data are fetched from the network first, so a new deploy shows up on the next load,
// and fall back to the cache when offline. Pictures rarely change and are served from the cache
// first. Other sites are never touched: the game server (wss://lilienstern.fantasymaps.org/ws),
// OpenStreetMap's tiles under Gangland's streets and the map fonts (offline, the map simply has
// no street map under the blocks, and no names, unless the browser kept them). Nor are
// non-GET requests.

const BUILD = '__BUILD__'; // replaced with the commit id when deploying
const SCOPE = new URL(self.registration.scope);
const PREFIX = `lilienstern:${SCOPE.pathname}:`;
const CACHE = PREFIX + BUILD;
const CORE = ['./']; // the game's files: tools/site.py writes them here
const STATIC = /\.(png|jpg|svg)$/;

self.addEventListener('install', (event) => {
  event.waitUntil((async () => {
    const cache = await caches.open(CACHE);
    await cache.addAll(CORE);
    await self.skipWaiting();
  })());
});

self.addEventListener('activate', (event) => {
  event.waitUntil((async () => {
    for (const key of await caches.keys()) {
      if (key.startsWith(PREFIX) && key !== CACHE) await caches.delete(key);
    }
    await self.clients.claim();
  })());
});

self.addEventListener('fetch', (event) => {
  const req = event.request;
  const url = new URL(req.url);
  if (req.method !== 'GET' || url.origin !== SCOPE.origin || !url.pathname.startsWith(SCOPE.pathname)) return;
  event.respondWith(STATIC.test(url.pathname) ? cacheFirst(req) : networkFirst(req));
});

async function cacheFirst(req) {
  const hit = await caches.match(req, { cacheName: CACHE });
  return hit || refresh(req);
}

async function networkFirst(req) {
  try {
    return await refresh(req);
  } catch (err) {
    // The page is opened with a query string (?join=…, ?server=…); any copy of it will do.
    const hit = await caches.match(req, { cacheName: CACHE, ignoreSearch: req.mode === 'navigate' });
    if (hit) return hit;
    throw err;
  }
}

async function refresh(req) {
  const res = await fetch(req);
  if (res.ok && res.type === 'basic') {
    const copy = res.clone();
    caches.open(CACHE).then((c) => c.put(req, copy));
  }
  return res;
}
