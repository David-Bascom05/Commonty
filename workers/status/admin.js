// An admin's device asking to read (box health, the error history). It signs
// the ask with its device key; the users Worker signs, with its names key, the
// table of the devices that are admins' now (core/accounts/worker, admins)
const SKEW = 600;
const HEX64 = /^[0-9a-f]{64}$/;
const HEX128 = /^[0-9a-f]{128}$/;
const encoder = new TextEncoder();
export const ADMINS_CONTEXT = 'commonty admins v1\0';
export const askMessage = (what, device, at) => `commonty admin ask v1\0${what}\0${device}\0${at}`;

const unhex = (s) => Uint8Array.from(s.match(/../g), (h) => parseInt(h, 16));

async function verify(key, message, signature) {
  try {
    const k = await crypto.subtle.importKey('raw', unhex(key), 'Ed25519', false, ['verify']);
    return await crypto.subtle.verify('Ed25519', k, unhex(signature), encoder.encode(message));
  } catch {
    return false;
  }
}

export async function admins(env) {
  const answer = await env.USERS.fetch(new Request('https://users/v1/admins'));
  if (answer.status !== 200) throw new Error(`the users service answered ${answer.status}`);
  const { table, signature } = await answer.json();
  if (typeof table !== 'string' || !HEX128.test(signature ?? '') || !HEX64.test(env.USERS_KEY ?? '') ||
      !(await verify(env.USERS_KEY, ADMINS_CONTEXT + table, signature))) {
    throw new Error('not signed by the names key');
  }
  const t = JSON.parse(table);
  if (!Array.isArray(t.devices) || !t.devices.every((d) => HEX64.test(d))) throw new Error('not a table of devices');
  return t.devices;
}

// Is `ask` = {device, at, sig} an admin's, fresh, and newer than the last one
// this device asked of `storage`?
export async function adminDevice(env, storage, what, ask) {
  const { device, at, sig } = ask ?? {};
  if (!HEX64.test(device ?? '') || !HEX128.test(sig ?? '') || !Number.isInteger(at)) return false;
  if (Math.abs(Math.floor(Date.now() / 1000) - at) > SKEW) return false;
  if (!(await verify(device, askMessage(what, device, at), sig))) return false;
  if (at <= ((await storage.get(`asked:${device}`)) ?? 0)) return false;
  if (!(await admins(env)).includes(device)) return false;
  await storage.put(`asked:${device}`, at);
  return true;
}
