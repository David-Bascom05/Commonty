// Sizes are watched by one part (app/web/kit/sizes.js), which acts once the
// browser has told them all. A page that acts on a size while sizes are told
// is told of it by the browser as an error of the page ("ResizeObserver loop
// completed with undelivered notifications"), and more often the slower the
// machine is. So: the pages Monty's tours go through, one after the other as
// the walk's MontyToursAll does, after the end of a tour, with answers that
// come late, on a processor slowed as Chromium can, and in windows whose size
// changes: no error of the page. And a press in the moment a size changes, before
// the browser has told it, goes where it would have gone after.
//   node sizes.mjs <app/web> <chromium>
// The app's own page with made-up answers; nothing is asked of any network.
import { browser, page, serve } from "./corner.mjs";

const APP = `(() => {
  const id = (m, i) => m.toString(16).padStart(32, "0") + i.toString(16).padStart(32, "0");
  const summary = Array.from({ length: 12 }, (_, k) => ({ month: 202512 - k, count: 40 }));
  const month = (m) => Array.from({ length: 40 }, (_, i) => ({ id: id(m, i), taken: 1764000000 - i * 3600, offset: 0, w: 4000, h: 3000, media: 0, flags: 0, duration: 0, tile: true }));
  const now = Math.floor(Date.now() / 1000), box = (k, more) => ({ key: k.repeat(16), lifecycle: "active", owner: "ann", seen: now - 60, ...more });
  const tours = [{ id: "files.tour", title: "Tour of Files", app: "files", steps: [{ text: "These are your files", place: "files.home" }, { text: "Search", control: "files.search" }, { text: "That is all" }] }];
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", version: "1.0", organisations: true, signIn: ["recovery"], developer: true, settings: { background: true, cacheMb: 200 }, homesShort: 0, notOnBoxes: [],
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
    const next = () => { beside.style.width = (n = (n + 1) % 7) + "px"; requestAnimationFrame(next); };
    next();
  });
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => new Promise((done) => {
    const say = () => done(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
    setTimeout(() => waiting.push(say), Math.random() * window.__late);
  }) } };
})();`;

const STOPS = [["files", { folder: "" }], ["photos", {}], ["photoImport", {}], ["photoSettings", {}], ["movies", { tab: "all" }],
  ...["hardware", "account", "apps", "admin", "storage", "monty", "device", "network", "keys", "orgs", "developer"].map((tab) => ["settings", { tab }]), ["home", {}]];

const [web, chromium, only] = process.argv.slice(2);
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
  // a press in the same moment as a new size: a photo is zoomed at the place
  // pressed, and a PDF goes to the page asked for and stays there
  const pressed = JSON.parse(await p.run(`(async () => {
    const wait = (ms) => new Promise((r) => setTimeout(r, ms)), out = {};
    const box = document.createElement("div"); box.style.cssText = "position: fixed; inset: 0 auto auto 0; width: 380px; height: 500px; display: grid; z-index: 9";
    document.body.append(box);
    const { viewer } = await import("./shared/photo/viewer.js");
    const c = Object.assign(document.createElement("canvas"), { width: 1600, height: 1000 }), img = new Image(); c.getContext("2d").fillRect(0, 0, 1600, 1000); img.src = c.toDataURL(); await img.decode();
    const v = viewer({ actions: [], step() {}, again: async () => null, original: async () => null, letGo() {} }); v.root.style.cssText = "position: absolute; inset: 0"; box.append(v.root);
    await wait(100);
    const spot = async (late) => {
      box.style.width = "380px"; v.show("a" + late, img.cloneNode(), { w: 1600, h: 1000 }); await wait(150);
      box.style.width = "240px"; if (late) await wait(150);
      const r = v.stage.getBoundingClientRect(), x = r.left + r.width * 0.7, y = r.top + r.height / 2;
      v.stage.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, clientX: x, clientY: y })); await wait(150);
      const b = v.stage.querySelector(".ph-pic").getBoundingClientRect(); return Math.round((x - b.left) / b.width * 100);
    };
    out.photo = [await spot(false), await spot(true)]; v.leave(); box.replaceChildren();
    const { mountPdf } = await import("./shared/pdf/pdf.js"), pages = Array.from({ length: 9 }, () => ({ w: 595, h: 842 }));
    const pdf = mountPdf(box, { session: "s", title: "lease", call: async (a) => (a.do === "info" ? { pages } : { lines: [], links: [], marks: [], fields: [], contents: [] }) });
    await wait(400);
    const field = box.querySelector(".pdfv-where input");
    out.pdf = [];
    for (const [width, page] of [[260, 6], [380, 3]]) {
      box.style.width = width + "px"; field.focus(); field.value = page; field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })); field.blur();
      await wait(300); out.pdf.push(page, Number(field.value));
    }
    pdf.close?.(); box.remove();
    return JSON.stringify(out);
  })()`));
  if (Math.abs(pressed.photo[0] - pressed.photo[1]) > 1) failed.push(`${width}x${height}: a photo pressed as its size changed is zoomed at ${pressed.photo[0]} % of its width, not at ${pressed.photo[1]} %`);
  if (pressed.pdf.join() !== "6,6,3,3") failed.push(`${width}x${height}: a PDF's pages asked for as its size changed, and where it is then: ${pressed.pdf}`);
}));
for (const f of failed) console.error(`NOT SO: ${f}`);
if (!failed.length) console.log(`${STOPS.length} pages on a quick and a slowed machine, in windows whose size changes: sizes are told without an error`);
process.exit(failed.length ? 1 : 0);
