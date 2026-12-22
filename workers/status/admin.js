// An admin's device asking to read (box health, the error history). It signs,
// with its device key, which service it asks, of which fleet (usersOwner),
// when, and a value used once; the users Worker signs, with its names key, the
// table of the devices that are admins' now (core/accounts/worker, admins)
const SKEW = 600;
const HEX64 = /^[0-9a-f]{64}$/;
const NONCE = /^[0-9a-f]{32}$/;
const HEX128 = /^[0-9a-f]{128}$/;
const encoder = new TextEncoder();
export const ADMINS_CONTEXT = 'commonty admins v1\0';
export const askMessage = (service, fleet, device, at, nonce) => `commonty admin ask v1\0${service}\0${fleet}\0${device}\0${at}\0${nonce}`;

const unhex = (s) => Uint8Array.from(s.match(/../g), (h) => parseInt(h, 16));

async function verify(key, message, signature) {
  try {
    const k = await crypto.subtle.importKey('raw', unhex(key), 'Ed25519', false, ['verify']);
    return await crypto.subtle.verify('Ed25519', k, unhex(signature), encoder.encode(message));
  } catch {
    return false;
  }
}

// The table says when it was signed: an old one, from before an admin was
// removed, is not taken again. Kept a minute, so asks cost the users service
// little however many arrive
const TABLE_AGE = 300;
const TABLE_KEPT = 60;
const tables = new WeakMap();
export async function admins(env) {
  const now = Math.floor(Date.now() / 1000);
  const kept = tables.get(env);
  if (kept && now - kept.read < TABLE_KEPT && now - kept.at < TABLE_AGE) return kept.devices;
  const answer = await env.USERS.fetch(new Request('https://users/v1/admins'));
  if (answer.status !== 200) throw new Error(`the users service answered ${answer.status}`);
  const { table, signature } = await answer.json();
  if (typeof table !== 'string' || !HEX128.test(signature ?? '') || !HEX64.test(env.USERS_KEY ?? '') ||
      !(await verify(env.USERS_KEY, ADMINS_CONTEXT + table, signature))) {
    throw new Error('not signed by the names key');
  }
  const t = JSON.parse(table);
  if (!Array.isArray(t.devices) || !t.devices.every((d) => HEX64.test(d))) throw new Error('not a table of devices');
  if (!Number.isInteger(t.at) || now - t.at >= TABLE_AGE) throw new Error('an old table of admins');
  tables.set(env, { read: now, at: t.at, devices: t.devices });
  return t.devices;
}

// Is `ask` = {device, at, nonce, sig} an admin's, made for this `service` of
// this fleet, fresh, and not seen before? Kept per device as the storage
// Worker keeps its signers': the newest second taken and the nonces taken in it
export async function adminDevice(env, storage, service, ask) {
  const { device, at, nonce, sig } = ask ?? {};
  if (!HEX64.test(device ?? '') || !HEX128.test(sig ?? '') || !Number.isInteger(at) || !NONCE.test(nonce ?? '')) return false;
  if (!HEX64.test(env.FLEET_ID ?? '') || Math.abs(Math.floor(Date.now() / 1000) - at) > SKEW) return false;
  if (!(await verify(device, askMessage(service, env.FLEET_ID, device, at, nonce), sig))) return false;
  if (!(await admins(env)).includes(device)) return false;
  // read and write with nothing but storage between: a copy sent at the same
  // moment cannot pass while the users service is asked
  const seen = (await storage.get(`asked:${device}`)) ?? { at: 0, nonces: [] };
  if (at < seen.at || (at === seen.at && (seen.nonces.includes(nonce) || seen.nonces.length >= 16))) return false;
  await storage.put(`asked:${device}`, { at, nonces: at === seen.at ? [...seen.nonces, nonce] : [nonce] });
  return true;
}
