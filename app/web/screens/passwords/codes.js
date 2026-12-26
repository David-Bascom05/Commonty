// One-time codes (RFC 6238) from what a login keeps for them: a bare secret, or an otpauth:// address
// with its own hash, length and time. The key never leaves the page's memory
"use strict";

const HASHES = { SHA1: "SHA-1", SHA256: "SHA-256", SHA512: "SHA-512" };

// RFC 4648 base32, as people paste it: any case, spaces, dashes, no padding
function base32(s) {
  const a = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
  const clean = s.replace(/[\s=-]/g, "").toUpperCase();
  let bits = 0, value = 0;
  const out = [];
  for (const c of clean) {
    const v = a.indexOf(c);
    if (v < 0) return null;
    value = ((value << 5) | v) & 0xfff;
    bits += 5;
    if (bits >= 8) { out.push((value >>> (bits - 8)) & 255); bits -= 8; }
  }
  return new Uint8Array(out);
}

// how a login's codes are made, or null for what cannot be read: no code is better than a wrong one
export function codeParams(kept) {
  if (!kept) return null;
  let secret = kept, hash = "SHA-1", digits = 6, period = 30;
  if (/^otpauth:\/\//i.test(kept)) {
    let u;
    try { u = new URL(kept); } catch { return null; }
    if (!/^otpauth:\/\/totp/i.test(kept)) return null; // a counter's codes are used up one by one: not made here
    const has = new Map([...u.searchParams].map(([k, v]) => [k.toLowerCase(), v]));
    secret = has.get("secret") ?? "";
    hash = HASHES[(has.get("algorithm") || "SHA1").toUpperCase().replace("-", "")];
    digits = Number(has.get("digits") || 6);
    period = Number(has.get("period") || 30);
    if (!hash || !(Number.isInteger(digits) && digits >= 5 && digits <= 10) || !(Number.isInteger(period) && period >= 1 && period <= 3600)) return null;
  }
  const key = base32(secret);
  return key?.length ? { key, hash, digits, period } : null;
}

export async function totp(kept, now = Date.now()) {
  const p = codeParams(kept);
  if (!p) return null;
  const secs = Math.floor(now / 1000), msg = new DataView(new ArrayBuffer(8));
  msg.setBigUint64(0, BigInt(Math.floor(secs / p.period)));
  const k = await crypto.subtle.importKey("raw", p.key, { name: "HMAC", hash: p.hash }, false, ["sign"]);
  const h = new Uint8Array(await crypto.subtle.sign("HMAC", k, msg.buffer));
  const o = h[h.length - 1] & 15;
  const n = ((h[o] & 127) << 24 | h[o + 1] << 16 | h[o + 2] << 8 | h[o + 3]) % 10 ** p.digits;
  return { code: String(n).padStart(p.digits, "0"), left: p.period - (secs % p.period), period: p.period };
}

// a code in two halves, as it is read out
export const halves = (code) => `${code.slice(0, Math.floor(code.length / 2))} ${code.slice(Math.floor(code.length / 2))}`;
