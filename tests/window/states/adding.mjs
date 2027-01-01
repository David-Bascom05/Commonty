// Adding a device, on both screens. The signed-in one keeps its code, and says
// who was added, whatever a sync or a removal that ends late changes; the new
// one says what it waits for, and goes on after the app was closed.
//   node states/adding.mjs <app/web> <chromium>
// The app's own page with made-up answers; nothing is asked of any network.
import assert from "node:assert/strict";
import { browser, page, serve } from "../corner.mjs";

const IN = `(() => {
  window.__offers = 0;
  const ways = [{ key: "aa", kind: "device", name: "Laptop", thisDevice: true }, { key: "bb", kind: "device", name: "Old phone", vouched: true }];
  window.__adding = { state: "waiting", code: "ABCD-EFGH-JKMN-PQRS", qr: [], name: "", kind: "" };
  const manage = { offer: () => { window.__offers++; return { adding: window.__adding }; }, watch: () => ({ adding: window.__adding }), deny: () => ({}),
    allow: () => ({ adding: { ...window.__adding, state: "added" }, done: true }), tvs: () => ({ tvs: [] }), revoke: () => new Promise((r) => { window.__removed = () => r({ done: true }); }) };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", mailDomain: "example.org", signIn: [], apps: ["mail"], settings: {}, account: { username: "ann", ways } });
    return Promise.resolve(name === "manage" ? manage[args.action.do]?.() ?? null : null);
  } } };
})();`;
const NEW = (joining) => `(() => {
  window.__joining = ${JSON.stringify(joining)};
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: false, unlocked: false, needsPin: true, canScan: true, signIn: [], apps: [], settings: {}, joining: structuredClone(window.__joining) });
    if (name !== "sign_in") return Promise.resolve(null);
    window.__asked = [...(window.__asked ?? []), args.way];
    if (args.way.way === "stop") { window.__joining = null; return Promise.resolve({}); }
    if (args.way.pin === "111111") return Promise.reject("wrong PIN");
    if (window.__joining?.kept) window.__joining = { ...window.__joining, kept: false, approved: true, waits: "away" };
    return Promise.resolve({ joining: structuredClone(window.__joining) });
  } } };
})();`;

const [web, chromium] = process.argv.slice(2);
const site = await serve(web), b = await browser(chromium);
const text = "document.querySelector('#view').innerText";
const button = (words) => `[...document.querySelectorAll("#view button")].find((x) => x.checkVisibility() && x.textContent.trim() === "${words}")`;
let failed = 0;
const test = async (name, script, first, run) => {
  const p = await page(b, { width: 1280, height: 800, script });
  try {
    await p.open(site.url);
    await p.until(first, "the first screen");
    await run(p);
    console.log(`ok   ${name}`);
  } catch (e) { failed++; console.error(`FAIL ${name}: ${e.message}`); }
  await p.close();
};
const home = "document.querySelector('.home-page .app')";
const changed = `window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["settings"] } }))`;
const code = `document.querySelector(".show-code code")?.textContent === "ABCD-EFGH-JKMN-PQRS"`;
const adds = async (p) => { await p.run(`import("./app.js").then((m) => { m.go("addDevice"); })`); await p.until(code, "the code"); };
const wait = (p) => p.run("new Promise((r) => setTimeout(r, 300))");

await test("a sync's change leaves the code, and Added, where they are", IN, home, async (p) => {
  await adds(p);
  await p.run(changed); await wait(p);
  assert.equal(await p.run("window.__offers"), 1, "a second code was made");
  await p.run(`window.__adding = { ...window.__adding, state: "ready", name: "Phone", kind: "phone", check: "12 34" }`);
  await p.until(`${button("Approve")} && !${button("Approve")}.disabled`, "Approve");
  await p.run(`${button("Approve")}.click()`);
  await p.until(`${text}.includes("Added “Phone”")`, "who was added");
  await p.run(changed); await wait(p);
  assert.ok((await p.run(text)).includes("Added “Phone”"), "Added went away");
  assert.equal(await p.run("window.__offers"), 1, "a second code was made after Added");
});
await test("a removal that ends late leaves the code in use", IN, home, async (p) => {
  await p.run(`import("./app.js").then((m) => { m.go("settings", { tab: "account" }); })`);
  const row = `[...document.querySelectorAll("#view c-row")].find((x) => x.textContent.includes("Old phone"))`;
  await p.until(row, "the old phone");
  await p.run(`void ${row}.onaction()`);
  await p.until("window.__removed", "the removal sent");
  await adds(p);
  await p.run("window.__removed()"); await wait(p);
  assert.ok(await p.run(code), "the code went away");
  assert.equal(await p.run("window.__offers"), 1, "a second code was made");
});
const joins = { name: "ann", code: "", qr: [], check: "12 34", approved: false, waits: null, kept: false };
await test("a device let in says what it waits for", NEW(joins), `${text}.includes("Check the number")`, async (p) => {
  const says = { unheard: "haven't heard of this device yet", away: "None of your boxes can be reached", offline: "This device is offline", clock: "clock is wrong" };
  for (const [waits, words] of Object.entries(says)) {
    await p.run(`window.__joining = { ...window.__joining, approved: true, waits: "${waits}" }`);
    await p.until(`${text}.includes(${JSON.stringify(words)})`, words);
    const read = await p.run(text);
    assert.ok(read.includes("let this one in") && !read.includes("12 34") && !read.includes("Waiting for the other device"), read);
  }
});
await test("a join from before the app was closed goes on", NEW({ ...joins, check: null, kept: true }), `${text}.includes("Continue where you left off")`, async (p) => {
  await wait(p);
  assert.equal(await p.run("window.__asked"), undefined, "the key is opened only when the person says so");
  const pin = async (n) => { await p.run(`(() => { const f = document.querySelector("#kept-pin"); f.value = "${n}"; })()`); await p.run(`${button("Continue")}.click()`); };
  await pin("111111");
  await p.until(`${text}.includes("wrong PIN")`, "the wrong PIN said");
  await pin("246802");
  await p.until(`${text}.includes("None of your boxes can be reached")`, "what it waits for");
  await p.until("window.__asked.length > 3", "asked again by itself");
  assert.equal(await p.run("window.__asked.at(-1).pin"), null, "no PIN is asked twice");
});
await b.close();
site.close();
process.exit(failed ? 1 : 0);
