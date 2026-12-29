// The very first script (docs/design/links.md), so small that it is here before
// all others: the link's id from what stands after the #, and the question for
// its list, which is answered while the rest is still on its way (opens.js
// takes the answer). It imports nothing, or it would wait for that.
"use strict";

const VERSION = 1; // the version says the rounds of a password, never a box
export const FIRST = 64 << 10; // asked for of the list at first: the door gives what there is
export const words = new TextEncoder();
export const hex = (b) => Array.from(new Uint8Array(b), (x) => x.toString(16).padStart(2, "0")).join("");
export class Newer extends Error {} // a link of a version made after this page

// the link in what stands after the #, or null
export function read(hash) {
  const text = hash.replace(/^#/, "");
  if (!/^[A-Za-z0-9_-]{44}$/.test(text)) return null;
  const all = Uint8Array.from(atob(text.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
  if (all[0] !== VERSION) throw new Newer("newer");
  return { secret: all.slice(1) };
}

export async function derived(from, what) {
  const key = await crypto.subtle.importKey("raw", from, "HKDF", false, ["deriveBits"]);
  return new Uint8Array(await crypto.subtle.deriveBits({ name: "HKDF", hash: "SHA-256", salt: new Uint8Array(0), info: words.encode(`commonty link v1 ${what}`) }, key, 256));
}

export const pathOf = (id, pack, from, to) => `/v1/packs/${hex(id)}/${pack}?from=${from}&to=${to}`;
export const HOW = { cache: "no-store", credentials: "omit", redirect: "error" };

let asked = null;
// the answer to this very question, once
export async function taken(path) {
  const a = await asked;
  if (a?.path !== path) return null;
  asked = null;
  return a.answer;
}

try {
  const link = read(location.hash);
  if (link) asked = derived(link.secret, "id").then((id) => {
    const path = pathOf(id, "list", 0, FIRST), answer = fetch(path, HOW);
    answer.catch(() => { /* opens.js asks again */ });
    return { path, answer };
  }, () => null); // opens.js derives it again, and says why it cannot
} catch { /* a link of a newer version: the page says so */ }
