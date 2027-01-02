// The one search in a real window, a phone's and a computer's (docs/design/
// search.md, One search): the chip begins right in each app and, taken off,
// keeps the words; results come as one types, a slow app holding up no other
// and moving none that is there; and no letter typed asks a box.
//   node one_search.mjs <app/web> <chromium> [folder for pictures]
// The app's own page with made-up answers (corner.mjs)
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

const APP = `(() => {
  window.__asked = []; window.__broken = new Set(); window.__wrong = []; addEventListener("error", (e) => __wrong.push(e.message + " " + e.error?.stack)); addEventListener("unhandledrejection", (e) => __wrong.push(String(e.reason?.stack ?? e.reason))); window.__late = { mail: 0, files: 0, photos: 0 };
  const hit = (app, title, how, open, more = {}) => ({ id: app + title, title, under: "", at: 1764000000, how, open, ...more });
  const all = {
    mail: [hit("mail", "The boat at the lake", "said", ["mail", { open: "m1" }], { under: "ann@example.org" })],
    files: [hit("files", "lake.txt", "named", ["file", { name: "lake.txt" }]), hit("files", "notes.md", "said", ["file", { name: "notes.md" }], { under: "Trips", line: { line: "we swam in the lake", number: 3 } })],
    photos: Array.from({ length: 30 }, (_, i) => hit("photos", "lake " + i, "named", ["photo", { id: "p" + i }], { picture: "p" + i })),
  };
  const places = [{ kind: "place", value: "Lisbon", n: 4 }, { kind: "year", value: "2024", n: 9 }];
  const find = (a) => {
    const hits = a.chips.length ? all[a.app].slice(0, 4) : all[a.app].filter((h) => (h.title + " " + (h.line?.line ?? "")).toLowerCase().includes(a.words.toLowerCase()));
    return { hits: a.words || a.chips.length ? hits.slice(0, a.most) : [], n: hits.length, more: hits.length > a.most, chips: a.app === "photos" && hits.length ? places.filter((p) => !a.chips.some((c) => c.value === p.value)) : [], left: 0, ended: false };
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "/photo/", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["mail", "files", "photos", "git"], settings: {} });
    if (name === "findable") return Promise.resolve(["files", "mail", "photos"]);
    if (name === "find") { __asked.push(["find", args.asked.app, args.asked.words]); if (__broken.has(args.asked.app)) return Promise.reject("not read"); return new Promise((done) => setTimeout(() => done(find(args.asked)), __late[args.asked.app])); }
    if (name === "git" && args.action.do === "search") { __asked.push(["git", "git", args.action.q]); return Promise.resolve({ hits: [{ owner: "ann", name: "lake-levels", description: "", updated: 1764000000 }] }); }
    if (name === "photos") {
      const what = args.action.do, none = { token: "t", summary: [], first: null };
      if (what === "session") return Promise.resolve({ token: "t" });
      if (what === "open") return Promise.resolve(none);
      return Promise.resolve({ ok: true });
    }
    return new Promise(() => {});
  } } };
  const src = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, "src");
  Object.defineProperty(HTMLImageElement.prototype, "src", { ...src, set(url) {
    if (!String(url).includes("/photo/")) { src.set.call(this, url); return; }
    const c = document.createElement("canvas"); c.width = c.height = 64;
    const x = c.getContext("2d"); x.fillStyle = "hsl(" + url.length * url.charCodeAt(url.length - 1) * 7 % 360 + " 50% 55%)"; x.fillRect(0, 0, 64, 64);
    src.set.call(this, c.toDataURL());
  } });
  window.__field = () => document.querySelector("c-header .search input");
  window.__type = (t) => { const f = __field(); f.focus(); f.select(); document.execCommand("insertText", false, t); };
  window.__backspace = () => { const f = __field(); f.setSelectionRange(0, 0); f.dispatchEvent(new KeyboardEvent("keydown", { key: "Backspace", cancelable: true, bubbles: true })); };
})();`;
const STATE = `(() => ({
  chips: [...document.querySelectorAll("c-header .chip")].map((c) => c.textContent), words: __field()?.value, typing: document.activeElement === __field(),
  groups: [...document.querySelectorAll(".results .sect")].map((s) => s.dataset.app), wide: document.documentElement.scrollWidth - innerWidth,
  offers: [...document.querySelectorAll(".offers button")].map((b) => b.querySelector(".t").textContent), title: document.querySelector(".results h1")?.textContent,
}))()`;

const [web, chromium, pictures] = process.argv.slice(2);
const failed = [];
const hold = (ok, what) => { if (!ok) { failed.push(what); console.error(`NOT SO: ${what}`); } };
const site = await serve(web), b = await browser(chromium);
for (const [width, height] of [[390, 844], [1100, 800]]) {
  const phone = width < 720, at = ` at ${width}`;
  const p = await page(b, { width, height, coarse: phone, script: APP });
  const go = (name, params = {}) => p.run(`window.__went = import("./app.js").then((m) => { m.go(${JSON.stringify(name)}, ${JSON.stringify(params)}); })`);
  const look = () => p.run(STATE);
  const groups = (want) => p.until(`[...document.querySelectorAll(".results .sect")].map((s) => s.dataset.app).join() === ${JSON.stringify(want)}`, `the groups ${want}${at}`);
  const picture = async (name) => { if (pictures) { await p.rest(); await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `search-${name}-${width}.png`), await p.shot()); } };
  const open = async () => { if (phone) await p.run("document.querySelector('c-header .search-open').click()"); };
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");

  // on Home it begins with none, and the first letter brings the results
  await p.run("(() => { const f = document.querySelector('.big-search input'); f.focus(); document.execCommand('insertText', false, 'l'); })()");
  await p.until("document.querySelectorAll('.results .sect').length === 3", "the first results");
  let s = await look();
  hold(!s.chips.length && s.words === "l" && s.typing, `from Home the letter goes on in the header${at}: ${JSON.stringify(s)}`);
  await p.run("document.execCommand('insertText', false, 'ake')");
  await p.until("document.querySelector('.results h1').textContent.includes('lake')", "the words typed on");
  hold((await look()).words === "lake", `typing goes on${at}`);
  await p.until("document.querySelectorAll('.results .sect').length === 3", "three groups");
  s = await look();
  hold(s.groups.at(-1) === "mail", `what is only said comes last${at}: ${s.groups}`);
  s = await look();
  hold(s.wide <= 0, `the page is no wider than the window${at}: ${s.wide}`);
  hold(!(await p.run("__asked.some((a) => a[0] === 'git')")), `no letter typed asks a box${at}`);
  await picture("all");
  await p.run("__field().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))");
  await p.until("document.querySelector('.results .sect[data-app=git]')", `Git at Enter${at}`);

  // in each app its own chip; taken off, the words stay
  for (const [app, name] of [["photos", "Photos"], ["files", "Files"], ["mail", "Mail"]]) {
    await go(app);
    await p.until(`document.querySelector("c-header .chip")?.textContent === ${JSON.stringify(name)}`, `${name}'s chip${at}`);
    await open();
    await p.run("__type('lake')");
    await p.run("__backspace()");
    await p.until("document.querySelector('.results .sect')", `${name}: everything${at}`).catch(async (e) => { throw new Error(`${e.message}: ${JSON.stringify(await look())} ${await p.run("document.querySelector(\"#view\").innerText.slice(0, 300) + JSON.stringify(__wrong)")}`); });
    s = await look();
    hold(!s.chips.length && s.words === "lake" && s.typing, `${name}: the chip off, the words stay${at}: ${JSON.stringify(s)}`);
  }
  // no chip where the page is no app's
  await go("docs");
  hold(!(await look()).chips.length, `Docs begins with none${at}`);

  // on a phone the results' own field is there without a press
  await go("search", { query: "lake" });
  hold(await p.run("__field().checkVisibility() && document.querySelector('c-header .home').checkVisibility()"), `the field and the way Home are there${at}`);
  // and the button of the spaces does not lie on it
  await p.run("document.querySelector('c-header').update({ spaces: { list: [{ id: null, title: 'ann', kind: 'own', colour: 'green' }, { id: 'f', title: 'ourfamily', kind: 'family', colour: 'navy' }], current: null } })");
  hold(await p.run("(() => { const r = document.querySelector('c-header .search').getBoundingClientRect(); return [0.1, 0.5, 0.9].every((x) => document.querySelector('c-header .search').contains(document.elementFromPoint(r.left + r.width * x, r.top + r.height / 2))); })()"), `the field is free of the spaces${at}`);

  // narrowed by what an app offers, and by two apps; the last is taken first
  await go("search", { query: "lake" });
  await p.until("[...document.querySelectorAll('.offers button')].some((x) => x.textContent.startsWith('Lisbon'))", "what Photos offers");
  await p.run("[...document.querySelectorAll('.offers button')].find((x) => x.textContent.startsWith('Lisbon')).click()");
  await groups("photos");
  hold((await p.run("document.querySelectorAll('.shots img').length")) === 4, `the place leaves four${at}`);
  await picture("place");
  await p.run("__field().focus(); __field().setSelectionRange(0, 0); document.execCommand('insertText', false, 'mail')");
  await p.run("document.execCommand('insertText', false, ' ')");
  s = await look();
  hold(s.chips.join() === "Lisbon,Mail" && s.words === "lake", `an app's name typed is its chip${at}: ${JSON.stringify(s)}`);
  await p.run("__backspace()");
  hold((await look()).chips.join() === "Lisbon", `Backspace takes the last${at}`);

  // a slow app holds up no other, and moves none that is there
  await go("home");
  await p.run("__late.files = 1200; window.__from = performance.now()");
  await go("search", { query: "lake" });
  await groups("photos,mail");
  const took = await p.run("performance.now() - __from");
  hold(took < 1000, `the others wait for no slow one${at}: ${Math.round(took)} ms`);
  await groups("photos,mail,files");
  // an app that fails takes nothing from the others
  await p.run("__late.files = 0; __broken.add('files'); __type('lake')");
  await groups("photos,mail");
  await p.run("__broken.clear()");
  // the answer to older words is never shown over newer ones
  await p.run("__late.files = 400; __type('lake'); setTimeout(() => { __late.files = 0; __type('swam'); }, 100)");
  await p.run("new Promise((r) => setTimeout(r, 900))");
  s = await look();
  hold(s.groups.join() === "files" && s.title.includes("swam"), `only what the last words find${at}: ${JSON.stringify(s)}`);

  // nothing in the app chosen: how many elsewhere; nothing typed: the apps
  await go("search", { query: "lake 7", chips: [{ app: "mail" }] });
  await p.until("document.querySelector('.results .elsewhere:not([hidden])')?.textContent === '1 in other apps'", `how many elsewhere${at}`);
  await picture("elsewhere");
  await go("photos", { view: "search/lake.txt", query: "lake.txt" });
  await p.until("document.querySelector('.ph-sizer .elsewhere:not([hidden])')?.textContent === '1 in other apps'", `Photos says how many elsewhere${at}`);
  await go("search", {});
  await p.until("document.querySelectorAll('.offers button').length >= 3", `the apps to choose${at}`);
  await picture("empty");
  await p.close();
}
site.close();
await b.close();
if (failed.length) { console.error(`${failed.length} not so`); process.exit(1); }
console.log("the one search holds");
