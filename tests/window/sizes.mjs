// Sizes are watched by one part (app/web/kit/sizes.js), which acts once the
// browser has told them all. A page that acts on a size while sizes are told
// is told of it by the browser as an error of the page ("ResizeObserver loop
// completed with undelivered notifications"), and more often the slower the
// machine is. So: the pages Monty's tours go through, one after the other as
// the walk's MontyToursAll does, after the end of a tour, with answers that
// come late, on a processor slowed as Chromium can, and in windows whose size
// changes: no error of the page.
//   node sizes.mjs <app/web> <chromium> <app/tauri/src>
// The app's own page with made-up answers; nothing is asked of any network.
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

const APP = `(() => {
  const id = (m, i) => m.toString(16).padStart(32, "0") + i.toString(16).padStart(32, "0");
  const summary = Array.from({ length: 12 }, (_, k) => ({ month: 202512 - k, count: 40 }));
  const month = (m) => Array.from({ length: 40 }, (_, i) => ({ id: id(m, i), taken: 1764000000 - i * 3600, offset: 0, w: 4000, h: 3000, media: 0, flags: 0, duration: 0, tile: true }));
  const now = Math.floor(Date.now() / 1000), box = (k, more) => ({ key: k.repeat(16), lifecycle: "active", owner: "ann", seen: now - 60, ...more });
  const tours = [{ id: "files.tour", title: "Tour of Files", app: "files", steps: [{ text: "These are your files", place: "files.home" }, { text: "Search", control: "files.search" }, { text: "That is all" }] }];
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", version: "1.0", organisations: true, signIn: ["recovery"], settings: { background: true, cacheMb: 200 }, homesShort: 0, notOnBoxes: [],
      apps: ["mail", "files", "photos", "movies", "music", "pages", "git", "games", "computers", "projects", "passwords"], uploads: { waiting: 0, error: null },
      account: { username: "ann", admin: true, vouched: true, deviceChangesLeft: 10, removals: [], ways: [{ key: "1", kind: "device", name: "Laptop", thisDevice: true }] } }),
    apps: () => ({ apps: {}, running: {} }), org: () => [], my_boxes: () => [{ id: "1", name: "Living room", up: true }], storage_usage: () => ({ used: 4e9, limit: 189e9 }),
    control: (a) => ({ joined: [box("a1b2"), box("c3d4")], adminBoxes: { published: true, boxes: [box("a1b2")] } })[a.do],
    monty: (a) => (a.do === "face" ? { tucked: false } : { on: true, notes: [], tours }),
    files: (a) => ({ list: { things: Array.from({ length: 300 }, (_, i) => ({ name: "z" + i + ".txt", size: 9, time: now })), folders: ["Empty/"], apps: [] },
      uploads: { active: false, paused: false, count: 0, done: 0, total: 0, sent: 0, left: null, asks: 0, items: [], down: { active: false, count: 0, done: 0, sent: 0, total: 0, missing: 0, failed: [] } }, trash: [] })[a.do],
    here: () => ({ things: [], lately: 0, waits: { why: "nothing" }, busy: false }),
    photos: (a) => (a.do === "month" ? month(a.month) : { session: { token: "t" }, summary, open: { token: "t", summary, first: { month: 202512, entries: month(202512) } }, importState: { running: false, folders: [], failures: [] },
      backupView: { folders: [{ name: "Pictures", at: 0 }], running: false, last: now, lastSent: 3, failed: [], done: 0, total: 0 } }[a.do] ?? { ok: true }),
    movies: (a) => (a.do === "downloads" ? { videos: [], bytes: 0 } : { titles: [], downloads: { videos: {} }, subtitles: {} }),
  };
  window.__errors = []; window.__late = 0; window.__told = 0;
  window.addEventListener("error", (e) => window.__errors.push(e.message + " on " + window.__at));
  // the answers that have come are taken up in the turn after a watcher's act,
  // as on a machine that has fallen behind. (Deep in the
  // page: a deeper one than what is told can still be told in the same frame)
  const waiting = [];
  addEventListener("DOMContentLoaded", () => {
    const deep = Array.from({ length: 40 }, () => document.createElement("div")), beside = deep.at(-1);
    deep.reduce((a, c) => { a.append(c); return c; });
    deep[0].style = "position: fixed; left: 0; top: 0; pointer-events: none";
    document.body.append(deep[0]);
    const take = () => { for (const say of waiting.splice(0)) say(); };
    // (watched as the app watches; without the kit's part, by the browser)
    import("./kit/sizes.js").then((m) => m.watchSizes(take), () => new ResizeObserver(take)).then((w) => w.observe(beside));
    // how often the pages' own are told: one whose act changes what it watches
    // without end is seen too
    window.ResizeObserver = class extends ResizeObserver { constructor(f) { super((all, me) => { if (all.some((e) => e.target !== beside)) window.__told++; f(all, me); }); } };
    let n = 0;
    const next = () => { if (window.__still) return; beside.style.width = (n = (n + 1) % 7) + "px"; requestAnimationFrame(next); };
    next();
  });
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => new Promise((done) => {
    const say = () => done(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
    setTimeout(() => waiting.push(say), Math.random() * window.__late);
  }) } };
})();`;

const STOPS = [["files", { folder: "" }], ["photos", {}], ["photoImport", {}], ["photoSettings", {}], ["movies", { tab: "all" }],
  ["settings", { tab: "hardware" }], ["settings", { tab: "account" }], ["settings", { tab: "apps" }], ["home", {}]];

const [web, chromium, walk] = process.argv.slice(2);
const LOOK = (await Promise.all(["walk_look.js", "walk_layout.js"].map((f) => readFile(join(walk, f), "utf8")))).join("\n");
const site = await serve(web), b = await browser(chromium);
const failed = [];
await Promise.all([[1280, 800], [1000, 640], [390, 844]].map(async ([width, height]) => {
  const p = await page(b, { width, height, script: APP });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  for (const [slow, late] of [[1, 0], [6, 60], [12, 200]]) {
    await p.send("Emulation.setCPUThrottlingRate", { rate: slow });
    await p.run(`window.__late = ${late}; true`);
    for (let i = 0; i < STOPS.length; i++) {
      const [screen, params] = STOPS[i], at = `${screen} ${Object.values(params).join(" ")}`.trim();
      await p.run(`window.__at = ${JSON.stringify(at)}; window.__went = import("./app.js").then((m) => m.go(${JSON.stringify(screen)}, ${JSON.stringify(params)}))`);
      await new Promise((r) => setTimeout(r, 300));
      // the window made smaller and as it was, while what the page asked for comes
      await p.resize(width - 120, height - 90);
      await new Promise((r) => setTimeout(r, 120));
      await p.resize(width, height);
      await new Promise((r) => setTimeout(r, 180));
      if (slow === 1) {
        await p.rest();
        const told = await p.run("window.__told = 0; new Promise((r) => setTimeout(() => r(window.__told), 300))");
        if (told > 2) failed.push(`${width}x${height}: ${at}: sizes told ${told} times while nothing changed`);
      }
    }
    const wrong = await p.run("window.__errors.splice(0)");
    for (const w of new Set(wrong)) failed.push(`${width}x${height}, ${slow} times slower: ${w} (${wrong.filter((x) => x === w).length} times)`);
  }
  // a terminal made narrower: its lines are cut to the new width in the frame
  // after the size was told, not one later, where a person saw them run past
  // the edge and the walk's layout check (walk_layout.js) found them there
  await p.send("Emulation.setCPUThrottlingRate", { rate: 1 });
  const over = await p.run(`(async () => {
    const { Terminal } = await import("./shared/terminal/view.js"), frame = () => new Promise((r) => requestAnimationFrame(r));
    const t = new Terminal({}), box = document.createElement("div");
    box.style.cssText = "position: fixed; inset: 0 auto auto 0; width: 360px; height: 200px";
    box.append(t.el); document.body.append(box);
    for (let i = 0; i < 6; i++) await frame();
    await t.write(new TextEncoder().encode("a line as long as the terminal is wide, and longer than that"));
    for (let i = 0; i < 6; i++) await frame();
    const past = () => [...box.querySelectorAll(".line")].filter((l) => [...l.children].some((s) => s.getBoundingClientRect().right > l.getBoundingClientRect().right + 1.5)).length;
    const out = [box.querySelectorAll(".line span").length ? past() : "nothing drawn"];
    for (const w of [220, 330, 180]) { box.style.width = w + "px"; await frame(); await frame(); out.push(past()); }
    t.close(); box.remove();
    return JSON.stringify(out);
  })()`);
  if (over !== "[0,0,0,0]") failed.push(`${width}x${height}: lines past a terminal's edge two frames after its size changed, at its first and three later sizes: ${over}`);
  // the walk's layout check looks once a new size is laid out: three watched
  // boxes, each of which sizes the next, are done by then; and a clock that
  // ticks on does not hold the look up
  await p.run(`window.__still = true; ${LOOK}; true`);
  const early = await p.run(`(async () => {
    const { watchSizes } = await import("./kit/sizes.js"), boxes = Array.from({ length: 4 }, () => document.createElement("div"));
    document.body.append(...boxes);
    const watched = boxes.slice(0, 3).map((b, i) => { const w = watchSizes(() => { boxes[i + 1].style.width = b.clientWidth + "px"; }); w.observe(b); return w; });
    await new Promise((r) => setTimeout(r, 300));
    const out = [];
    let on = true;
    for (const w of [220, 330, 180, 240]) {
      if (w === 240) { (function tick() { if (on) setTimeout(tick, 16); })(); await new Promise((r) => setTimeout(r, 100)); window.__before(() => false); }
      boxes[0].style.width = w + "px"; const from = performance.now(); await window.__laidOut(true); out.push(boxes[3].clientWidth === w ? performance.now() - from < 5000 ? "done" : "held up" : "early");
    }
    on = false; for (const w of watched) w.disconnect(); for (const b of boxes) b.remove();
    return out.join();
  })()`);
  if (early !== "done,done,done,done") failed.push(`${width}x${height}: the walk's look after a new size, three times and beside a clock: ${early}`);
}));
for (const f of failed) console.error(`NOT SO: ${f}`);
if (!failed.length) console.log(`${STOPS.length} pages on a quick and a slowed machine, in windows whose size changes: sizes are told without an error`);
process.exit(failed.length ? 1 : 0);
