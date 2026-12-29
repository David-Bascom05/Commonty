// "You have mail", to a member's phones: a Web Push message (RFC 8030)
// encrypted to the device's own push key (RFC 8291, aes128gcm), with a VAPID
// signature (RFC 8292) when the service has a key. It says that mail came:
// the same few bytes every time, no sender, subject, size or key; for a
// phone that left its notify key, then who wrote and the subject sealed to
// that key (docs/design/feed.md, Notify-only key). The push service and the
// phone's distributor see only that a device was woken. Devices give their
// push address signed (worker.js, op "push").

const encoder = new TextEncoder();

// what every wake carries, encrypted all the same
export const WAKE = encoder.encode('mail');

const b64url = (bytes) => btoa(String.fromCharCode(...bytes)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
export function unb64url(s) {
  if (typeof s !== 'string' || !/^[A-Za-z0-9_-]*={0,2}$/.test(s)) throw new Error('not base64url');
  const t = s.replace(/=+$/, '').replace(/-/g, '+').replace(/_/g, '/');
  return Uint8Array.from(atob(t + '='.repeat((4 - (t.length % 4)) % 4)), (c) => c.charCodeAt(0));
}
const concat = (...parts) => {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
};

async function hkdf(salt, ikm, info, length) {
  const key = await crypto.subtle.importKey('raw', ikm, 'HKDF', false, ['deriveBits']);
  return new Uint8Array(await crypto.subtle.deriveBits({ name: 'HKDF', hash: 'SHA-256', salt, info }, key, length * 8));
}

// Push services the Worker sends to: Google's (FCM, also UnifiedPush's FCM
// distributor) and ntfy's public server. PUSH_HOSTS (comma separated)
// replaces the list, for a distributor the members add (a self-hosted ntfy)
export const PUSH_HOSTS = ['fcm.googleapis.com', 'ntfy.sh'];
export const hostsOf = (env) => (env?.PUSH_HOSTS ? env.PUSH_HOSTS.split(',').map((h) => h.trim().toLowerCase()).filter(Boolean) : PUSH_HOSTS);

// never: an address, this machine, our own services, or a name of one label
export function hostRefused(host) {
  const h = host.toLowerCase().replace(/\.$/, '');
  if (/^[\d.]+$/.test(h) || h.startsWith('[') || h.includes(':')) return 'an address, not a name';
  if (h === 'localhost' || h.endsWith('.localhost') || !h.includes('.')) return 'not a public name';
  if (h === 'commonty.org' || h.endsWith('.commonty.org')) return 'one of our own';
  return null;
}

/// A device's push subscription as it registers it: an https address of at
/// most 1000 bytes on port 443 of a listed push service, its P-256 key (65
/// bytes, uncompressed) and its 16-byte auth secret, both base64url
export function checkSubscription(s, env) {
  if (!s || typeof s !== 'object') throw new Error('no subscription');
  const { endpoint, p256dh, auth } = s;
  if (typeof endpoint !== 'string' || endpoint.length > 1000) throw new Error('endpoint');
  const url = new URL(endpoint);
  if (url.protocol !== 'https:' || url.username || url.password) throw new Error('endpoint: https only');
  if (url.port && url.port !== '443') throw new Error('endpoint: port 443 only');
  const refused = hostRefused(url.hostname);
  if (refused) throw new Error(`endpoint: ${refused}`);
  if (!hostsOf(env).includes(url.hostname.toLowerCase())) throw new Error('endpoint: not a push service the mail service sends to');
  const key = unb64url(p256dh);
  if (key.length !== 65 || key[0] !== 4) throw new Error('p256dh: an uncompressed P-256 key');
  if (unb64url(auth).length !== 16) throw new Error('auth: 16 bytes');
  return { endpoint: url.href, p256dh, auth };
}

// addresses no push service is at: private, loopback, link-local, shared,
// multicast and the rest
export function privateAddress(ip) {
  if (ip.includes(':')) {
    const a = ip.toLowerCase();
    return a === '::1' || a === '::' || /^f[cd]/.test(a) || /^fe[89ab]/.test(a) || /^ff/.test(a) || a.startsWith('::ffff:') || a.startsWith('64:ff9b');
  }
  const [a, b] = ip.split('.').map(Number);
  return a === 10 || a === 127 || a === 0 || (a === 169 && b === 254) || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168)
    || (a === 100 && b >= 64 && b <= 127) || a >= 224 || (a === 192 && b === 0) || (a === 198 && (b === 18 || b === 19));
}

// what the name points at, by DNS over HTTPS; refused when any of it is private
async function resolvesPublic(host) {
  for (const type of ['A', 'AAAA']) {
    const r = await fetch(`https://cloudflare-dns.com/dns-query?name=${encodeURIComponent(host)}&type=${type}`, { headers: { accept: 'application/dns-json' } });
    if (!r.ok) return false;
    const answer = (await r.json()).Answer ?? [];
    if (answer.some((x) => (x.type === 1 || x.type === 28) && privateAddress(String(x.data)))) return false;
  }
  return true;
}

/// A preview sealed to a phone's notify key (docs/design/feed.md,
/// Notify-only key; core/feed's notify.rs seals and opens the same way): an
/// ephemeral P-256 key, ECDH, HKDF-SHA256 over both public keys and the
/// label, AES-256-GCM under that once-used key. `to` is the phone's key,
/// 65 bytes uncompressed
export async function sealNotify(to, label, plain) {
  const pair = await crypto.subtle.generateKey({ name: 'ECDH', namedCurve: 'P-256' }, true, ['deriveBits']);
  const eph = new Uint8Array(await crypto.subtle.exportKey('raw', pair.publicKey));
  const them = await crypto.subtle.importKey('raw', to, { name: 'ECDH', namedCurve: 'P-256' }, false, []);
  const shared = new Uint8Array(await crypto.subtle.deriveBits({ name: 'ECDH', public: them }, pair.privateKey, 256));
  const ikm = await crypto.subtle.importKey('raw', shared, 'HKDF', false, ['deriveKey']);
  const key = await crypto.subtle.deriveKey(
    { name: 'HKDF', hash: 'SHA-256', salt: concat(eph, to), info: encoder.encode(`commonty notify v1 ${label}`) },
    ikm, { name: 'AES-GCM', length: 256 }, false, ['encrypt'],
  );
  const iv = new Uint8Array(12);
  return concat(eph, new Uint8Array(await crypto.subtle.encrypt({ name: 'AES-GCM', iv, additionalData: encoder.encode(label) }, key, plain)));
}

// a notify key as a phone gives it: 65 bytes, uncompressed, in hex
export const NOTIFY_KEY = /^04[0-9a-f]{128}$/;
// one that is a point of P-256, as the seal will import it
export async function notifyKeyOk(hexKey) {
  if (!NOTIFY_KEY.test(hexKey)) return false;
  try {
    await crypto.subtle.importKey('raw', Uint8Array.from(hexKey.match(/../g), (h) => parseInt(h, 16)), { name: 'ECDH', namedCurve: 'P-256' }, false, []);
    return true;
  } catch {
    return false;
  }
}
// What a mail preview says: who it is from, as the sender checks proved it
// (the From address DMARC passed for; a display name proves nothing), and
// its subject, cut. None when the checks did not pass: the phone then says
// "New mail" alone, so nobody can make it say "New mail from Your Bank"
// `id` is the message's, for the notice's own Archive and, where mail to
// people outside can be sent, Reply
export function mailNote(summary, at, id, reply = false) {
  if (summary?.checks?.dmarc !== 'pass' || !summary?.from_address) return null;
  const clean = (s, most) => {
    const t = String(s ?? '').replace(/[\u0000-\u001f\u007f]/g, '').trim();
    return t.length > most ? `${t.slice(0, most - 1)}…` : t;
  };
  return { v: 1, service: 'mail', who: clean(String(summary.from_address).toLowerCase(), 64), text: clean(summary.subject, 120), at, id, reply };
}

/// RFC 8291: `plain` encrypted to one subscription, as one record
export async function encrypt(plain, sub, { salt = crypto.getRandomValues(new Uint8Array(16)), local } = {}) {
  const uaPublic = unb64url(sub.p256dh);
  const auth = unb64url(sub.auth);
  const pair = local ?? (await crypto.subtle.generateKey({ name: 'ECDH', namedCurve: 'P-256' }, true, ['deriveBits']));
  const asPublic = new Uint8Array(await crypto.subtle.exportKey('raw', pair.publicKey));
  const ua = await crypto.subtle.importKey('raw', uaPublic, { name: 'ECDH', namedCurve: 'P-256' }, false, []);
  const shared = new Uint8Array(await crypto.subtle.deriveBits({ name: 'ECDH', public: ua }, pair.privateKey, 256));
  const ikm = await hkdf(auth, shared, concat(encoder.encode('WebPush: info\0'), uaPublic, asPublic), 32);
  const cek = await hkdf(salt, ikm, encoder.encode('Content-Encoding: aes128gcm\0'), 16);
  const nonce = await hkdf(salt, ikm, encoder.encode('Content-Encoding: nonce\0'), 12);
  const key = await crypto.subtle.importKey('raw', cek, 'AES-GCM', false, ['encrypt']);
  // the one record ends with the last-record delimiter
  const sealed = new Uint8Array(await crypto.subtle.encrypt({ name: 'AES-GCM', iv: nonce }, key, concat(plain, new Uint8Array([2]))));
  const rs = new Uint8Array(4);
  new DataView(rs.buffer).setUint32(0, 4096);
  return concat(salt, rs, new Uint8Array([asPublic.length]), asPublic, sealed);
}

/// RFC 8292's header for one push service, from the service's VAPID key (a
/// JWK of a P-256 private key, with x and y)
export async function vapid(endpoint, jwk, subject, at = Math.floor(Date.now() / 1000)) {
  const key = await crypto.subtle.importKey('jwk', jwk, { name: 'ECDSA', namedCurve: 'P-256' }, false, ['sign']);
  const head = b64url(encoder.encode(JSON.stringify({ typ: 'JWT', alg: 'ES256' })));
  const claims = b64url(encoder.encode(JSON.stringify({ aud: new URL(endpoint).origin, exp: at + 12 * 3600, sub: subject })));
  const sig = new Uint8Array(await crypto.subtle.sign({ name: 'ECDSA', hash: 'SHA-256' }, key, encoder.encode(`${head}.${claims}`)));
  const pub = concat(new Uint8Array([4]), unb64url(jwk.x), unb64url(jwk.y));
  return `vapid t=${head}.${claims}.${b64url(sig)}, k=${b64url(pub)}`;
}

/// One wake to one subscription. Its status: 404 and 410 mean the address is
/// gone and the caller forgets it. The host is checked again as it is now
/// (listed, and every address it resolves to public); 0 when refused
export async function wake(sub, env, payload = WAKE) {
  const url = new URL(sub.endpoint);
  if (hostRefused(url.hostname) || !hostsOf(env).includes(url.hostname) || !(await resolvesPublic(url.hostname))) return 0;
  const headers = { 'content-encoding': 'aes128gcm', 'content-type': 'application/octet-stream', ttl: '86400', urgency: 'high' };
  if (env.PUSH_VAPID) headers.authorization = await vapid(sub.endpoint, JSON.parse(env.PUSH_VAPID), env.PUSH_SUBJECT ?? 'https://commonty.org');
  const r = await fetch(sub.endpoint, { method: 'POST', headers, body: await encrypt(payload, sub), redirect: 'manual' });
  return r.status;
}
