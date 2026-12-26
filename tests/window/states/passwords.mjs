// Passwords in a real window: what is changed in an entry, and what stays as
// it was.
//   node states/passwords.mjs <app/web> <chromium>
// The app's own page with made-up answers (corner.mjs); nothing is asked of
// any network.
import assert from "node:assert/strict";
import { browser, page, serve } from "../corner.mjs";

// a vault of made-up entries; what the page sends is kept in window.__sent
const APP = `(() => {
  const entry = (id, name, more = {}, login = {}) => ({ id, type: 1, name, editable: true, favorite: false, folderId: null, notes: null, revisionDate: "2026-12-22T10:00:00.000Z", deletedDate: null,
    login: { username: "ana", password: "correct horse battery", totp: null, uris: [], ...login }, ...more });
  window.__sent = [];
  window.__items = [
    entry("a", "Bank", {}, { uris: [{ uri: "https://bank.example", match: 3, uriChecksum: "one" }, { uri: "https://pay.bank.example", match: 1, uriChecksum: "two" }, { uri: "androidapp://org.example.bank", match: null }] }),
    entry("b", "Cafe"),
  ];
  const answers = {
    status: () => ({ on: true, open: true, setUp: true }), items: () => ({ items: window.__items, folders: [], shared: [], revision: 1 }), sends: () => ({ available: false }), emergency: () => ({ available: false }), draftRead: () => ({ drafts: [] }),
    save: (a) => { const at = window.__items.findIndex((r) => r.id === a.item.id); const r = { ...a.item, id: a.item.id ?? "new" }; if (at < 0) window.__items.push(r); else window.__items[at] = r; return r; },
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["passwords"], settings: {} });
    if (name !== "passwords") return Promise.resolve(null);
    if (!["status", "items", "sends", "emergency", "draftRead"].includes(args.action.do)) window.__sent.push(structuredClone(args.action));
    return Promise.resolve(structuredClone(answers[args.action.do]?.(args.action) ?? null));
  } } };
})();`;

const [web, chromium] = process.argv.slice(2);
const site = await serve(web), b = await browser(chromium);
const failed = [];
const START = `
  window.__button = (label, within = document) => [...within.querySelectorAll("c-button")].find((x) => x.checkVisibility() && x.textContent.trim() === label);
  window.__press = (label, within) => { const x = window.__button(label, within); if (!x) throw new Error("no button " + label); (x.querySelector("button") ?? x).click(); };
  window.__fields = (label) => [...document.querySelectorAll(".pw-form c-field")].filter((f) => f.label === label || f.getAttribute("label") === label || f.textContent.trim().startsWith(label));
  window.__type = (f, text) => { const i = f.querySelector("input, textarea"); i.value = text; i.dispatchEvent(new InputEvent("input", { bubbles: true })); };
`;
// one step, on a page of its own
const step = async (name, does) => {
  const p = await page(b, { width: 1280, height: 800, script: APP });
  try {
    await p.open(site.url);
    await p.until("document.querySelector('.home-page .app')", "Home");
    await p.run(START);
    await p.run(`window.__went = import("./app.js").then((m) => { m.go("passwords"); })`);
    await p.until("document.querySelectorAll('.pw c-listitem').length > 1", "the list");
    const pick = async (title) => { await p.run(`[...document.querySelectorAll(".pw c-listitem")].find((x) => x.textContent.includes(${JSON.stringify(title)})).click()`); await p.until(`document.querySelector(".pw-it h1")?.textContent === ${JSON.stringify(title)}`, title); };
    const sent = async (what) => { await p.until(`window.__sent.some((a) => a.do === "${what}")`, `${what} sent`); return p.run(`window.__sent.filter((a) => a.do === "${what}").pop()`); };
    await does(p, { pick, sent, press: (l) => p.run(`window.__press(${JSON.stringify(l)})`) });
    console.log(`ok   ${name}`);
  } catch (e) { failed.push(name); console.error(`FAIL ${name}: ${e.message}`); }
  await p.close();
};

// another app's look reaches in by a class name of the same word: every word is told from what is behind it
await step("what an entry says can be read", async (p, { pick }) => {
  await pick("Bank");
  const poor = await p.run(`(() => {
    const rgb = (c) => { const [r, g, b, a = 1] = c.match(/[\\d.]+/g).map(Number); return { r, g, b, a }; };
    const light = ({ r, g, b }) => { const [x, y, z] = [r, g, b].map((v) => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4); return 0.2126 * x + 0.7152 * y + 0.0722 * z; };
    const behind = (e) => { for (let at = e; at; at = at.parentElement) { const c = rgb(getComputedStyle(at).backgroundColor); if (c.a > 0.99) return c; } return { r: 255, g: 255, b: 255 }; };
    const said = [...document.querySelectorAll(".pw-page *")].filter((e) => e.checkVisibility() && [...e.childNodes].some((n) => n.nodeType === 3 && n.data.trim()));
    if (said.length < 10) return ["only " + said.length + " words"];
    return said.map((e) => { const a = light(rgb(getComputedStyle(e).color)), b = light(behind(e)); return [(Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05), e.textContent.trim().slice(0, 30), e.className]; }).filter(([c]) => c < 3).map((x) => x.join(" "));
  })()`);
  assert.deepEqual(poor, []);
});

await step("one website changed, the others as they were", async (p, { pick, sent, press }) => {
  await pick("Bank");
  await press("Edit");
  await p.run(`window.__type(window.__fields("Website")[0], "https://new.bank.example")`);
  await press("Save");
  assert.deepEqual((await sent("save")).item.login.uris, [{ uri: "https://new.bank.example", match: 3 }, { uri: "https://pay.bank.example", match: 1, uriChecksum: "two" }, { uri: "androidapp://org.example.bank", match: null }]);
});

await step("a website added, and one emptied goes", async (p, { pick, sent, press }) => {
  await pick("Bank");
  await press("Edit");
  assert.equal(await p.run(`window.__fields("Website").length`), 3);
  await press("Add a website");
  await p.run(`window.__type(window.__fields("Website")[3], "https://help.bank.example")`);
  await p.run(`window.__type(window.__fields("Website")[1], "")`);
  await press("Save");
  assert.deepEqual((await sent("save")).item.login.uris.map((u) => u.uri), ["https://bank.example", "androidapp://org.example.bank", "https://help.bank.example"]);
});

await step("the first website of an entry that had none", async (p, { pick, sent, press }) => {
  await pick("Cafe");
  await press("Edit");
  await p.run(`window.__type(window.__fields("Website")[0], "https://cafe.example")`);
  await press("Save");
  assert.deepEqual((await sent("save")).item.login.uris, [{ uri: "https://cafe.example", match: null }]);
});

await b.close();
site.close();
if (failed.length) { console.error(`${failed.length} of Passwords' steps failed`); process.exit(1); }
console.log("Passwords keeps what was not changed");
