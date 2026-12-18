// Signing in with the identity provider AOTM and Lilienstern share (Zitadel), from this page:
//
// * authorization code with PKCE: the page goes to the provider and comes back to itself
//   (the redirect URI is this page, https://<server>/tabula/log/, registered for the client);
// * a code typed on another device (OAuth 2.0 device authorization grant, RFC 8628);
// * on a test server only (config.dev: LIL_TABULA_DEV_UNSIGNED=1), an unsigned token made here,
//   which a production server refuses.
//
// The ID token is the bearer (its audience is the client, which the server checks). Tokens are
// kept in sessionStorage: this tab only, gone when it closes. With a refresh token (the
// offline_access scope, when the client allows the grant), a token about to end is renewed.

const KEY = 'tabula-log:auth';
const PKCE = 'tabula-log:pkce';
const SCOPE = 'openid profile email offline_access';
const DEVICE_GRANT = 'urn:ietf:params:oauth:grant-type:device_code';

const store = {
  get(k) { try { return JSON.parse(sessionStorage.getItem(k) || 'null'); } catch { return null; } },
  set(k, v) { try { if (v === null) sessionStorage.removeItem(k); else sessionStorage.setItem(k, JSON.stringify(v)); } catch { /* private mode: this tab only */ } },
};
let memory = null; // when sessionStorage is not available

const fail = (code, message) => Object.assign(new Error(message), { code });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const b64url = (bytes) => btoa(String.fromCharCode(...bytes)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
const random = (n) => b64url(crypto.getRandomValues(new Uint8Array(n)));

/** The claims of a JWT, unverified (who is signed in, until when). */
export function claimsOf(token) {
  try {
    const p = String(token).split('.')[1].replace(/-/g, '+').replace(/_/g, '/');
    const bin = atob(p + '='.repeat((4 - (p.length % 4)) % 4));
    return JSON.parse(new TextDecoder().decode(Uint8Array.from(bin, (c) => c.charCodeAt(0))));
  } catch { return null; }
}

/** The user a token names, as the server reads it. */
export const userOf = (token) => { const c = claimsOf(token); return c ? (c.preferred_username || c.email || c.sub || '') : ''; };

export class Auth {
  constructor(config) {
    this.cfg = config; // {issuer, clientId, dev}
    this.base = String(config.issuer || '').replace(/\/+$/, '');
    this.endpoints = null;
  }

  get redirectUri() { return `${location.origin}/tabula/log/`; }

  saved() { return store.get(KEY) || memory; }
  keep(s) { memory = s; store.set(KEY, s); }
  signOut() { memory = null; store.set(KEY, null); store.set(PKCE, null); }

  /** The provider's endpoints (discovery, else Zitadel's paths). */
  async discover() {
    if (this.endpoints) return this.endpoints;
    const fallback = { authorization_endpoint: `${this.base}/oauth/v2/authorize`, token_endpoint: `${this.base}/oauth/v2/token`, device_authorization_endpoint: `${this.base}/oauth/v2/device_authorization` };
    try {
      const r = await fetch(`${this.base}/.well-known/openid-configuration`);
      this.endpoints = r.ok ? { ...fallback, ...(await r.json()) } : fallback;
    } catch { this.endpoints = fallback; }
    return this.endpoints;
  }

  async tokenCall(params) {
    const ep = await this.discover();
    let r;
    try {
      r = await fetch(ep.token_endpoint, { method: 'POST', headers: { 'content-type': 'application/x-www-form-urlencoded' }, body: new URLSearchParams(params).toString() });
    } catch (e) { throw fail('net', e.message); }
    let body = {};
    try { body = await r.json(); } catch { /* not JSON */ }
    return { ok: r.ok, status: r.status, body };
  }

  fromTokens(j) {
    const token = j.id_token || j.access_token;
    if (!token) throw fail('token', 'no token');
    const c = claimsOf(token) || {};
    const s = { token, refresh: j.refresh_token || this.saved()?.refresh || null, exp: c.exp || null, user: userOf(token), how: 'oidc' };
    this.keep(s);
    return s;
  }

  /** Goes to the provider's sign-in page; comes back to this page with a code. */
  async startRedirect(returnTo = '') {
    if (!crypto?.subtle) throw fail('insecure', 'this page is not served over https');
    const verifier = random(48);
    const state = random(16);
    const challenge = b64url(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(verifier))));
    store.set(PKCE, { verifier, state, returnTo, at: Date.now() });
    const ep = await this.discover();
    const u = new URL(ep.authorization_endpoint);
    u.search = new URLSearchParams({ client_id: this.cfg.clientId, response_type: 'code', redirect_uri: this.redirectUri, scope: SCOPE, state, code_challenge: challenge, code_challenge_method: 'S256' }).toString();
    location.assign(u.toString());
  }

  /** On the way back from the provider: exchanges the code; null when this is no such return. */
  async finishRedirect() {
    const q = new URLSearchParams(location.search);
    if (!q.has('code') && !q.has('error')) return null;
    const p = store.get(PKCE);
    store.set(PKCE, null);
    history.replaceState(null, '', `${location.pathname}${p?.returnTo || location.hash || ''}`);
    if (q.has('error')) throw fail('denied', q.get('error_description') || q.get('error'));
    if (!p || p.state !== q.get('state')) throw fail('state', 'the sign-in did not start here (or started in another tab)');
    const r = await this.tokenCall({ grant_type: 'authorization_code', code: q.get('code'), redirect_uri: this.redirectUri, client_id: this.cfg.clientId, code_verifier: p.verifier });
    if (!r.ok) throw fail('token', r.body.error_description || r.body.error || `HTTP ${r.status}`);
    return this.fromTokens(r.body);
  }

  /** Device sign-in: onCode({code, url, urlComplete}) shows the code; signal stops waiting. */
  async deviceSignIn({ onCode, signal }) {
    const ep = await this.discover();
    if (!ep.device_authorization_endpoint) throw fail('device-off', 'no device sign-in');
    let r;
    try {
      r = await fetch(ep.device_authorization_endpoint, { method: 'POST', headers: { 'content-type': 'application/x-www-form-urlencoded' }, body: new URLSearchParams({ client_id: this.cfg.clientId, scope: SCOPE }).toString() });
    } catch (e) { throw fail('net', e.message); }
    const d = await r.json().catch(() => ({}));
    if (!r.ok) throw refusal(d, r.status);
    // Ask once at once: a provider that refuses the grant for this client says so now, before
    // anyone is shown a code that could never work.
    const first = await this.tokenCall({ grant_type: DEVICE_GRANT, device_code: d.device_code, client_id: this.cfg.clientId });
    if (first.ok) return this.fromTokens(first.body);
    if (!['authorization_pending', 'slow_down'].includes(first.body.error)) throw refusal(first.body, first.status);
    onCode({ code: d.user_code, url: d.verification_uri, urlComplete: d.verification_uri_complete || d.verification_uri });
    let wait = Math.max(5, Number(d.interval) || 5) * 1000;
    const end = Date.now() + (Number(d.expires_in) || 300) * 1000;
    while (Date.now() < end) {
      await sleep(wait);
      if (signal?.aborted) throw fail('cancelled', 'cancelled');
      const t = await this.tokenCall({ grant_type: DEVICE_GRANT, device_code: d.device_code, client_id: this.cfg.clientId });
      if (signal?.aborted) throw fail('cancelled', 'cancelled');
      if (t.ok) return this.fromTokens(t.body);
      const e = t.body.error;
      if (e === 'authorization_pending') continue;
      if (e === 'slow_down') { wait += 5000; continue; }
      if (e === 'expired_token') break;
      throw refusal(t.body, t.status);
    }
    throw fail('expired', 'the code expired');
  }

  /** (Test servers) an unsigned token for `user`, which only LIL_TABULA_DEV_UNSIGNED=1 takes. */
  devSignIn(user) {
    if (!this.cfg.dev) throw fail('dev-off', 'this server takes no unsigned tokens');
    const enc = (o) => b64url(new TextEncoder().encode(JSON.stringify(o)));
    const exp = Math.floor(Date.now() / 1000) + 12 * 3600;
    const token = `${enc({ alg: 'none', typ: 'JWT' })}.${enc({ sub: `dev:${user}`, preferred_username: user, exp })}.`;
    const s = { token, refresh: null, exp, user, how: 'dev' };
    this.keep(s);
    return s;
  }

  /** The current token, renewed first when it ends within two minutes and can be; else null. */
  async token({ force = false } = {}) {
    const s = this.saved();
    if (!s) return null;
    const left = s.exp ? s.exp * 1000 - Date.now() : Infinity;
    if (!force && left > 120_000) return s.token;
    if (s.refresh) {
      const r = await this.tokenCall({ grant_type: 'refresh_token', refresh_token: s.refresh, client_id: this.cfg.clientId, scope: SCOPE }).catch(() => null);
      if (r?.ok) return this.fromTokens(r.body).token;
      if (r && (r.status === 400 || r.status === 401)) this.keep({ ...s, refresh: null });
    }
    return left > 5_000 && !force ? s.token : null;
  }
}

/** What a refusal of the device grant means (Zitadel: unauthorized_client until it is allowed). */
function refusal(body = {}, status = 400) {
  const e = body.error || '';
  const why = String(body.error_description || '');
  if (e === 'unauthorized_client' || /device_code not allowed|grant type.*not allowed/i.test(why)) return fail('device-off', why || e);
  if (e === 'access_denied') return fail('denied', why || e);
  return fail('device', why || e || `HTTP ${status}`);
}
