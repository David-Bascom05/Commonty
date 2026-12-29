// The one file that makes a frame for a website (app/web/shared/embed-frame.js). Its own
// text is held by the audit (app/core/src/audit.rs); here is what it does
import { test } from "node:test";
import assert from "node:assert/strict";

class Part { constructor(tag) { Object.assign(this, { tag, attrs: {}, heard: {}, isConnected: true, contentWindow: { parent: globalThis.window } }); } setAttribute(k, v) { this.attrs[k] = v; } addEventListener(k, f) { this.heard[k] = f; } append() {} }
const heard = {};
globalThis.window = { addEventListener(kind, fn, down) { Object.assign(heard, { kind, fn, down }); } };
window.parent = window;
globalThis.HTMLElement = Part;
globalThis.document = { createElement: (tag) => new Part(tag) };
const agent = (userAgent) => Object.defineProperty(globalThis, "navigator", { value: { userAgent }, configurable: true });
agent("Mozilla/5.0 (X11; Linux x86_64)");
const { showButton } = await import("../../app/web/shared/embed-frame.js");
const src = `live://localhost/${"0a".repeat(16)}`;
// pressed: [what was asked for, the frame, what went wrong]
async function press(url, to = src) {
  const out = [[], null, null], b = showButton({ url, title: "A site", ask: async (u) => { out[0].push(u); return to; }, put: (f) => { out[1] = f; }, fail: (e) => { out[2] = e; } });
  assert.deepEqual(out, [[], null, null], "nothing before the press");
  await b.heard.click();
  return out;
}

test("pressed, the site has scripts of its own, no permission and no word of where it stands", async () => {
  const [asked, f, wrong] = await press("https://example.com/");
  assert.deepEqual([asked, wrong, f.tag, f.src, f.title], [["https://example.com/"], null, "iframe", src, "A site"]);
  assert.deepEqual(f.attrs, { sandbox: "allow-scripts allow-same-origin", referrerpolicy: "no-referrer" });
  assert.ok((await press("https://example.com/", `http://live.localhost/${"0a".repeat(16)}`))[1]);
});

test("only a website over https, only an address of the app's, never on Android", async () => {
  for (const no of ["http://example.com/", "tauri://localhost/", "javascript:alert(1)", ""]) { const [asked, f, wrong] = await press(no); assert.ok(!asked.length && !f && wrong, no); }
  for (const no of ["https://example.com/", "live://localhost/", `${src}/x`, `https://live.localhost/${"0a".repeat(16)}`, "tauri://localhost/", "about:blank"]) { const [, f, wrong] = await press("https://example.com/", no); assert.ok(!f && wrong, no); }
  agent("Mozilla/5.0 (Linux; Android 15; Pixel 8; wv) AppleWebKit/537.36");
  const [, f, wrong] = await press("https://example.com/");
  agent("Mozilla/5.0 (X11; Linux x86_64)");
  assert.ok(!f && wrong);
});

test("no message of a shown site goes further than the first listener", async () => {
  const [, f] = await press("https://example.com/"), site = f.contentWindow;
  assert.deepEqual([heard.kind, heard.down], ["message", true]);
  const stopped = (source) => { let s = false; heard.fn({ source, stopImmediatePropagation: () => { s = true; } }); return s; };
  const alone = {}; alone.parent = alone;
  for (const no of [site, { parent: site }, { parent: { parent: site } }, { parent: null }, alone, null, undefined]) assert.equal(stopped(no), true);
  // the window itself, and a frame the app is built with
  for (const own of [window, { parent: window }]) assert.equal(stopped(own), false);
});
