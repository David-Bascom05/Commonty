// Recovery contacts in a real window (app/web/screens/settings/contacts.js):
// nothing of it while the app says it doesn't show; choosing, "No" from Home,
// the switches, being somebody's contact, and the page for the papers, which
// has no recovery key on it.
//   node contacts.mjs <app/web> <chromium> [folder for pictures]
// The app's own page with made-up answers; nothing is asked of any network.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

const APP = `(() => {
  const now = Math.floor(Date.now() / 1000), day = 86400;
  const w = window.__world = { asked: [], shows: false, contact: null, on: true, apps: { photos: true }, theirs: [] };
  const list = () => ({ shows: w.shows, me: "ann", on: w.on, waits: [14, 30, 60, 90], oldApp: false, boxes: 3, friends: [{ id: "5", name: "bo" }, { id: "7", name: "cleo" }], contact: w.contact, theirs: w.theirs,
    apps: ["photos", "files", "mail", "passwords"].map((app) => ({ app, on: Boolean(w.apps[app]), chosen: app in w.apps, can: ["photos", "files"].includes(app), state: w.contact ? "kept" : "", inside: w.apps[app] ? 1204 : 0 })) });
  const recovery = (a) => {
    if (a.do !== "list") w.asked.push(a);
    if (a.do === "name") w.contact = { id: a.person, name: "bo", state: "invited", since: now, until: null, days: a.days };
    if (a.do === "end") w.contact = null;
    if (a.do === "no") w.contact = { ...w.contact, state: "refused", until: now + 30 * day };
    if (a.do === "switch") w.on = a.on;
    if (a.do === "app") w.apps[a.app] = a.on;
    if (a.do === "askThem") w.theirs[0] = { ...w.theirs[0], state: "asks", since: now, until: now + 30 * day };
    if (a.do === "look" && a.app === "mail") throw "The boxes don't give it yet";
    if (a.do === "look" && a.app !== "photos") return { all: 0, things: [] };
    if (a.do === "look") return { all: 2, things: [{ id: "1", title: "2024/Lake.jpg", at: now, kind: "image/jpeg", size: 4e6, file: true }, { id: "2", title: "bank", file: false }] };
    if (a.do === "thing") return { id: a.thing, title: "bank", kind: "", more: { user: "ann", note: "<b>no markup</b>" }, picture: null };
    if (a.do === "save") return { saved: ["From cleo/Lake.jpg"] };
    return list();
  };
  const answers = {
    recovery, manage: () => ({ tvs: [] }), apps: () => ({ apps: {}, running: {} }), org: () => [], monty: () => ({ tucked: true }), photos: (a) => { if (a.do === "contactOriginals") { if ("on" in a) { w.asked.push(a); w.originals = a.on; } return { on: Boolean(w.originals) }; } return { ok: true }; },
    status: () => ({ setUp: true, unlocked: true, needsPin: true, username: "ann", mailDomain: "example.com", signIn: ["recovery"], settings: {}, notOnBoxes: [], uploads: { waiting: 0, error: null },
      apps: ["mail", "files", "photos", "passwords"], account: { username: "ann", vouched: true, deviceChangesLeft: 10, removals: [], ways: [{ key: "1", kind: "device", name: "Laptop", thisDevice: true }], contact: w.contact && { ...w.contact, name: undefined } } }),
  };
  window.__errors = [];
  window.addEventListener("error", (e) => window.__errors.push(e.message));
  window.addEventListener("unhandledrejection", (e) => window.__errors.push(String(e.reason)));
  window.print = () => { window.__printed = true; };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: async (name, args) => (structuredClone(answers[name]?.(args?.action ?? {}) ?? null)) } };
})();`;

const [web, chromium, pictures] = process.argv.slice(2);
if (pictures) await mkdir(pictures, { recursive: true });
const site = await serve(web), b = await browser(chromium), failed = [];
const now = Math.floor(Date.now() / 1000);
await Promise.all([[1280, 900], [390, 844]].map(async ([width, height]) => {
  const p = await page(b, { width, height, still: true, script: APP });
  const hold = (ok, what) => { if (!ok) failed.push(`${width}: ${what}`); };
  const go = async (name, params = {}) => { await p.run(`import("./app.js").then((m) => m.go(${JSON.stringify(name)}, ${JSON.stringify(params)}))`); await p.rest(); };
  const shot = async (name) => { if (pictures) await writeFile(join(pictures, `${name}-${width}.png`), await p.shot()); };
  const world = (js) => p.run(`(() => { const w = window.__world; ${js}; })()`);
  const text = (sel) => p.run(`[...document.querySelectorAll(${JSON.stringify(sel)})].filter((e) => e.checkVisibility()).map((e) => e.textContent).join("|")`);
  const press = async (label, within = "body") => {
    hold(await p.run(`(() => { const e = [...document.querySelectorAll(${JSON.stringify(`${within} button`)})].find((x) => x.checkVisibility() && x.textContent.trim() === ${JSON.stringify(label)}); e?.click(); return Boolean(e); })()`), `no button “${label}”`);
    await p.rest();
  };
  const last = () => p.run("JSON.stringify(window.__world.asked.at(-1) ?? null)");
  const mine = ["settings", { tab: "account", contact: "mine" }];
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");

  // not shown: not a word of it, on the page or in its search
  await go("settings", { tab: "account" });
  hold(!(await text("h2")).includes("Recovery contact"), "it shows while the app says no");

  await world("w.shows = true");
  await go("settings", { tab: "account" });
  await p.until("[...document.querySelectorAll('h2')].some((h) => h.textContent === 'Recovery contact' && h.checkVisibility())", "the section");
  await shot("account");
  await go(...mine);
  await shot("choose");
  hold((await text(".contact-form")).includes("30 days"), "30 days is not what is offered");
  hold(await p.run("document.querySelectorAll('[data-app=passwords] c-toggle, [data-app=mail] c-toggle').length === 0"), "an app that can't say what is kept back has a switch");
  await p.run("(() => { const i = document.querySelector('.contact-form #again input'); i.value = '123456'; i.dispatchEvent(new Event('input', { bubbles: true })); })()");
  await press("Choose", ".contact-form");
  hold(await last() === JSON.stringify({ do: "name", person: "5", days: 30, pin: "123456" }), `choosing asked ${await last()}`);
  await shot("invited");
  // the originals of edited photos: a switch under Photos', off until it is pressed
  const originals = "[...document.querySelectorAll('.contacts c-toggle')].find((t) => t.label === 'Originals of edited photos')";
  hold(await p.run(`${originals}?.checkVisibility() && ${originals}.checked === false`), "originals of edited photos are not off");
  await p.run(`${originals}.querySelector('button').click()`); await p.rest();
  hold(await last() === JSON.stringify({ do: "contactOriginals", on: true }), `originals asked ${await last()}`);
  hold(await p.run(`${originals}.checked`), "originals were let in, and the switch says no");
  await p.run(`${originals}.querySelector('button').click()`); await p.rest();
  await p.run("document.querySelector('[data-app=files] c-toggle button').click()"); await p.rest();
  hold(await last() === JSON.stringify({ do: "app", app: "files", on: true }), `the switch asked ${await last()}`);

  // he asks: on Home, and one press says no
  await world(`w.contact = { ...w.contact, state: "asks", since: ${now}, until: ${now + 30 * 86400} }`);
  await p.run("import('./app.js').then((m) => m.refresh())");
  await go(...mine); await shot("asks");
  await go("home"); await shot("home");
  hold((await text(".home-page c-notice")).includes("asks to open your things"), "Home says nothing of it");
  await press("No", ".home-page");
  hold(await last() === JSON.stringify({ do: "no" }), `No asked ${await last()}`);
  hold(!(await text(".home-page c-notice")).includes("asks to open"), "Home still says it");

  // the papers: who, where by hand, never the key
  await go(...mine);
  await press("Print", ".contacts"); await shot("paper");
  const paper = await text(".recovery-paper");
  hold(paper.includes("ask bo") && paper.includes("kept at") && !/CRK1|[A-Z0-9]{5}-[A-Z0-9]{5}/u.test(paper), `the paper says ${paper}`);
  await press("Print", ".paper-shown");
  hold(await p.run("window.__printed === true"), "nothing is printed");
  await p.send("Emulation.setEmulatedMedia", { media: "print" });
  hold(await p.run("[...document.querySelectorAll('h1, h2, c-row .title')].every((e) => (getComputedStyle(e).visibility === 'visible') === Boolean(e.closest('.recovery-paper')))"), "more than the paper, or less, is printed");
  await shot("printed");
  await p.send("Emulation.setEmulatedMedia", { media: "" });
  await p.key("Escape", 27); await p.rest();

  await world(`w.contact = null; w.theirs = [{ id: "7", name: "cleo", state: "ready", since: ${now}, until: null, days: 30 }]`);
  await go("settings", { tab: "account", contact: "7" });
  await p.until("document.querySelector('.contacts c-row')", "being cleo's");
  hold(!(await text("h2")).includes("What you can open"), "what is not open is offered");
  hold((await text(".page-title")) === "cleo's things", "whose it is isn't said");
  await press("Ask", ".contacts"); await shot("ask"); await press("Ask", ".contacts");
  hold(await last() === JSON.stringify({ do: "askThem", person: "7" }), `asking asked ${await last()}`);
  hold(!(await text("h2")).includes("What you can open"), "what is asked for is offered before the wait");
  await world(`w.theirs[0] = { ...w.theirs[0], state: "open", since: ${now} }`);
  await go("settings", { tab: "account", contact: "7" });
  await p.until("document.querySelector('[data-app=mail]')", "what was let in");
  await shot("open");
  hold(await p.run("[...document.querySelectorAll('.contacts [data-app]')].map((r) => r.dataset.app + (r.querySelector('.act')?.textContent ?? '')).join()") === "photosOpen,mailTry again", "an app nothing was let in of is offered, or one that failed is not said");
  await go("settings", { tab: "account", contact: "7", app: "photos" });
  await p.until("document.querySelectorAll('.contacts c-row').length === 2", "what is in");
  await p.run("document.querySelectorAll('.c-toast').forEach((t) => t.remove())");
  await shot("things");
  await press("Save a copy", ".contacts");
  hold(await last() === JSON.stringify({ do: "save", person: "7", app: "photos", things: ["1"] }), `saving asked ${await last()}`);
  await p.run("[...document.querySelectorAll('.contacts c-row')].at(-1).querySelector('.act').click()"); await p.rest();
  hold((await text(".their-thing dd")).includes("<b>no markup</b>"), "what somebody else wrote is not shown as written");
  await shot("thing");
  const errors = await p.run("window.__errors.join('; ')");
  hold(!errors, errors);
  await p.close();
}));
await b.close();
site.close();
for (const f of failed) console.error(f);
console.log(`recovery contacts: ${failed.length} faults`);
process.exit(failed.length ? 1 : 0);
