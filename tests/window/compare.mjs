// Comparing photos in a real window (docs/design/photos.md, Similar photos and
// comparing): photos picked in the timeline beside each other, zoomed and moved
// together, kept or not by a key, by a press and by a swipe, taken back step by
// step; what goes to Trash is what the last page showed and nothing else; and
// how soon the next photo is there at 100 %. And Clean up (docs/design/
// photos-similar.md): many groups approved at once.
//   node compare.mjs <app/web> <chromium> [folder for pictures]
// The app's own page with made-up answers and drawn pictures (corner.mjs);
// nothing is asked of any network.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

const APP = `(() => {
  const N = 400, W = 4000, H = 3000;
  const id = (i) => i.toString(16).padStart(64, "0");
  const num = (x) => parseInt(x.slice(-8), 16);
  // shots of one place, five to a moment, each a little further on
  const fact = (i) => ({ id: id(i), stamp: "s" + i + (window.__moved?.has(i) ? "x" : ""), taken: 1764000000 - Math.floor(i / 5) * 7200 + (i % 5) * 2, offset: 0, w: W, h: H, bytes: 2400000 + (i * 7919) % 900000, media: 0, duration: 0,
    name: i + ".jpg", kind: "jpeg", camera: "Made Up 1", caption: null, favourite: i % 11 === 4, edit: null, albums: i % 13 === 6 ? ["Trip"] : [], place: i % 5 === 1 });
  const entry = (i) => ({ id: id(i), taken: fact(i).taken, offset: 0, w: W, h: H, media: 0, flags: 0, duration: 0, tile: true });
  const summary = [{ month: 202511, count: N }], entries = Array.from({ length: N }, (_, i) => entry(i));
  const trash = new Set(), log = (window.__asked = []);
  let held = [];
  window.__trash = trash;
  const away = (window.__away = new Set());
  // what Clean up finds: series of five of which the last two are less sure, and the rest by months
  const there = (s) => ({ ...s, ids: s.ids.filter((x) => !trash.has(x) && !away.has(x)), go: s.go.filter((x) => !trash.has(x) && !away.has(x)) });
  const through = new Set(), key = (ids) => [...ids].sort().join();
  const offered = (s) => s.ids.length > 1 && !through.has(key(s.ids));
  const spared = (i) => i % 11 === 4 || i % 13 === 6;
  const some = (from, n) => Array.from({ length: n }, (_, i) => from + i);
  const kinds = {
    proposed: () => [{ ids: [400, 401, 402].map(id), best: id(400), go: [401, 402].map(id), sure: false }, { ids: [410, 411].map(id), best: id(410), go: [], sure: false }].map(there).filter(offered),
    copies: () => [], videos: () => [], edited: () => [{ ids: [0, 1].map(id), best: null, go: [], sure: true }].map(there).filter(offered),
    series: () => some(0, 48).map((g) => ({ ids: some(g * 5, 5).map(id), best: id(g * 5), go: some(g * 5 + 1, 4).filter((i) => !spared(i)).map(id), sure: g !== 3 && g !== 7 })).map(there).filter(offered),
    blurred: () => [{ ids: some(300, 7).map(id), best: null, go: [], sure: true }].map(there).filter((s) => s.ids.length),
    clutter: () => [some(0, 130), some(200, 9)].map((l) => ({ ids: l.map(id), best: null, go: l.filter((i) => !spared(i)).map(id), sure: true })).map(there).filter((s) => s.ids.length),
  };
  const does = {
    session: () => ({ token: "t" }), summary: () => summary, open: () => ({ token: "t", summary, first: { month: 202511, entries } }), month: () => entries,
    albums: () => [], sharedList: () => [], importState: () => ({ running: false, folders: [], failures: [] }),
    compare: (a) => a.ids.filter((x) => !trash.has(x)).map((x) => fact(num(x))),
    compareWant: (a) => { held = held.filter((x) => a.ids.includes(x)); return { held }; },
    compareDeep: (a) => { held.push(a.id); return { width: W, height: H }; },
    compareMeasure: (a) => a.ids.map((x) => ({ id: x, sharp: [20, 12, 19.5, 6, 19][num(x) % 5], by: x === a.ids[0] ? null : [0.01 * (num(x) % 5), 0] })),
    compareApprove: (a) => {
      const now = (g) => g.all.every(([x, s]) => !trash.has(x) && fact(num(x)).stamp === s);
      const went = a.groups.filter(now).flatMap((g) => g.go);
      went.forEach((x) => trash.add(x));
      return { at: 5, went, changed: a.groups.map((g, n) => [g, n]).filter(([g]) => !g.go.some((x) => went.includes(x))).map(([, n]) => n), stopped: null };
    },
    compareUndo: (a) => { a.ids.forEach((x) => trash.delete(x)); return { back: a.ids.length }; },
    clean: () => ({ left: 120, kinds: ["proposed", "copies", "series", "edited", "blurred", "clutter", "videos"].map((key) => { const s = kinds[key](), go = s.flatMap((x) => x.go), ids = s.flatMap((x) => x.ids); return { key, sets: s.length, photos: ids.length, go: go.length, space: (go.length || ids.length) * 2700000 }; }) }),
    cleanSets: (a) => ({ sets: kinds[a.kind](), more: 0 }),
    many: (a) => { a.ids.forEach((x) => away.add(x)); return { changed: a.ids, undo: "w" }; },
    undo: () => { const changed = [...away]; away.clear(); return { changed }; },
    cleanSeen: (a) => { a.groups.forEach((g) => (a.on ? through.add(key(g)) : through.delete(key(g)))); return { ok: true }; },
    album: () => ({ id: "a", name: "Trip", manual: true, entries: [0, 1, 2].map(entry) }),
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "/photo/", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["photos"], settings: {} });
    if (name !== "photos") return new Promise(() => {});
    log.push(args.action);
    const f = does[args.action.do];
    return new Promise((r) => setTimeout(() => r(f ? f(args.action) : { ok: true }), 2));
  } } };
  // a made-up hill, a lake and three people, drawn for the shot asked
  function scene(x, i, k) {
    const s = i % 5, g = Math.floor(i / 5), hue = (g * 47) % 360;
    x.scale(k, k);
    x.translate(s * 40, 0);
    const sky = x.createLinearGradient(0, 0, 0, 1700);
    sky.addColorStop(0, "hsl(" + (200 + hue % 30) + " 60% 62%)"); sky.addColorStop(1, "hsl(35 70% 82%)");
    x.fillStyle = sky; x.fillRect(-400, 0, W + 800, H);
    x.fillStyle = "hsl(" + (90 + hue % 60) + " 28% 34%)"; x.beginPath(); x.moveTo(-400, 1900); x.lineTo(900, 900); x.lineTo(1900, 1700); x.lineTo(3000, 800); x.lineTo(4500, 1900); x.fill();
    x.fillStyle = "hsl(205 45% 48%)"; x.fillRect(-400, 1800, W + 800, 1400);
    x.strokeStyle = "rgba(255,255,255,.35)"; x.lineWidth = 6;
    for (let l = 0; l < 26; l++) { x.beginPath(); x.moveTo((l * 733) % W - 200, 1880 + l * 42); x.lineTo((l * 733) % W + 340, 1880 + l * 42); x.stroke(); }
    for (let p = 0; p < 3; p++) {
      const at = 1100 + p * 800, y = 1500 + (p === s ? 40 : 0);
      x.fillStyle = "hsl(" + (hue + p * 110) + " 45% 42%)"; x.beginPath(); x.ellipse(at, y + 950, 330, 620, 0, 0, 7); x.fill();
      x.fillStyle = ["#8d5a3b", "#e0b08c", "#c48a63"][p]; x.beginPath(); x.ellipse(at, y, 230, 280, 0, 0, 7); x.fill();
      x.fillStyle = "#2b1a12"; x.beginPath(); x.ellipse(at, y - 190, 240, 130, 0, 0, 7); x.fill();
      for (const e of [-85, 85]) { if (s === 3 && p === 1) { x.fillRect(at + e - 34, y - 6, 68, 9); continue; } x.fillStyle = "#fff"; x.beginPath(); x.ellipse(at + e, y, 36, 24, 0, 0, 7); x.fill(); x.fillStyle = "#1c2b2a"; x.beginPath(); x.arc(at + e, y, 17, 0, 7); x.fill(); }
      x.strokeStyle = "#5b2320"; x.lineWidth = 14; x.beginPath(); x.arc(at, y + 90, 80, .25, 2.9 - s * .2); x.stroke();
    }
  }
  const made = new Map();
  const drawn = (i, w, h, paint) => {
    const key = [i, w, h, paint.key].join();
    if (!made.has(key)) { const c = document.createElement("canvas"); c.width = w; c.height = h; paint(c.getContext("2d")); made.set(key, c.toDataURL("image/jpeg", .85)); }
    return made.get(key);
  };
  const src = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, "src");
  window.__pieces = 0;
  Object.defineProperty(HTMLImageElement.prototype, "src", { ...src, set(url) {
    url = String(url);
    if (!url.includes("/photo/")) return src.set.call(this, url);
    const i = num(url.split("/").pop().split(".")[0]);
    const v = /\\/v\\/(\\d+)x(\\d+)\\//.exec(url), d = /\\/d\\/(\\d)\\/(\\d+)-(\\d+)\\//.exec(url);
    if (d) {
      const [level, c, r] = d.slice(1).map(Number), own = 2 ** level, x0 = c * 512, y0 = r * 512;
      window.__pieces++;
      const w = Math.min(513, Math.ceil(W / own) - x0), h = Math.min(513, Math.ceil(H / own) - y0);
      return src.set.call(this, drawn(i, w, h, Object.assign((x) => { x.translate(-x0, -y0); scene(x, i, 1 / own); }, { key: url })));
    }
    if (v) { const k = Math.min(v[1] / W, v[2] / H); return src.set.call(this, drawn(i, Math.round(W * k), Math.round(H * k), Object.assign((x) => scene(x, i, k), { key: "v" }))); }
    src.set.call(this, drawn(i, 256, 256, Object.assign((x) => { x.translate(-43, 0); scene(x, i, 256 / H); }, { key: "t" })));
  } });
  const real = window.fetch;
  window.fetch = async (url, o) => {
    if (!String(url).includes("/photo/")) return real(url, o);
    if (String(url).includes("/gl/")) return new Response(new Uint8Array(), { status: 404 });
    const c = new OffscreenCanvas(256, 256), x = c.getContext("2d"); x.translate(-43, 0); scene(x, num(String(url).split("/").pop().split(".")[0]), 256 / H);
    return new Response(await c.convertToBlob());
  };
  window.__ids = (...n) => n.map(id);
  window.__num = num;
})();`;

const [web, chromium, pictures] = process.argv.slice(2);
const failed = [], dpr = pictures ? 2 : 1;
const hold = (ok, what) => { if (!ok) { failed.push(what); console.error(`NOT SO: ${what}`); } };
const site = await serve(web), b = await browser(chromium);
if (pictures) await mkdir(pictures, { recursive: true });
const shot = async (p, name) => { if (pictures) await writeFile(join(pictures, `compare-${name}.png`), await p.shot()); };
const go = (p, name, params) => p.run(`window.__went = import("./app.js").then((m) => m.go(${JSON.stringify(name)}, ${params}))`);
// what stands on the page
const STATE = `(() => {
  const n = (x) => x?.querySelector(".ph-pic:not(.aside)") ? [...x.querySelectorAll(".ph-pic:not(.aside)")].length : 0;
  const at = [...document.querySelectorAll(".ph-cmp-pane")];
  return { title: document.querySelector(".ph-cmp-main:not([hidden]) .ph-cmp-title")?.textContent, panes: at.length, one: at.every((x) => n(x) === 1),
    focus: [...document.querySelectorAll(".ph-cmp-cell")].filter((c) => c.classList.contains("focus")).map((c) => window.__num(c.dataset.id))[0],
    shown: [...document.querySelectorAll('.ph-cmp-cell[aria-selected="true"]')].map((c) => window.__num(c.dataset.id)).sort((a, b) => a - b),
    go: [...document.querySelectorAll(".ph-cmp-cell.go")].map((c) => window.__num(c.dataset.id)).sort((a, b) => a - b),
    facts: at.map((x) => x.querySelector(".ph-cmp-facts").textContent),
    boxes: at.map((x) => { const r = x.querySelector(".ph-pic:not(.aside)").getBoundingClientRect(), s = x.querySelector(".ph-stage").getBoundingClientRect(); return [r.x - s.x, r.y - s.y, r.width, r.height].map((v) => Math.round(v)); }),
    button: document.querySelector(".ph-cmp-list .ph-cmp-bar c-button")?.textContent, trash: [...window.__trash].map(window.__num).sort((a, b) => a - b) };
})()`;
const state = async (p) => { await p.rest(); return p.run(STATE); };
const key = { right: ["ArrowRight", 39], k: ["k", 75, "k"], x: ["x", 88, "x"], z: ["z", 90, "z"], u: ["u", 85, "u"], a: ["a", 65, "a"], enter: ["Enter", 13, "\r"], one: ["1", 49, "1"], two: ["2", 50, "2"], three: ["3", 51, "3"] };
const press = async (p, ...names) => { for (const n of names) await p.key(...key[n]); };
const SHOWN = `document.querySelectorAll(".ph-cmp-pane .ph-pic:not(.aside) > img").length > 0 && document.querySelectorAll(".ph-cmp-pane .ph-pic:not(.aside) > img").length === document.querySelectorAll(".ph-cmp-pane").length`;
// how much of each place is covered by the photo's own pixels, the least of them
const COVER = `((aside) => Math.min(...[...document.querySelectorAll(".ph-cmp-pane")].map((x) => { const s = x.querySelector(".ph-stage").getBoundingClientRect();
  return Math.min(...[...x.querySelectorAll(aside ? ".ph-pic" : ".ph-pic:not(.aside)")].map((q) => [...q.querySelectorAll(".ph-deep:not([hidden]) img")].reduce((a, i) => { const r = i.getBoundingClientRect(); return a + Math.max(0, Math.min(r.right, s.right) - Math.max(r.left, s.left)) * Math.max(0, Math.min(r.bottom, s.bottom) - Math.max(r.top, s.top)); }, 0) / (s.width * s.height))); })))`;
const open = async (p, groups) => { await go(p, "photoCompare", `{ groups: ${groups}, back: ["photos", {}] }`); await p.until(SHOWN, "the photos beside each other"); };

// at a desk
{
  const p = await page(b, { width: 1280, height: 800, scale: pictures ? 2 : 1, script: APP });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  // picked in the timeline
  await go(p, "photos", "{}");
  await p.until("document.querySelectorAll('.ph-tile').length > 8", "the timeline");
  await p.run(`[...document.querySelectorAll("c-button")].find((x) => x.textContent === "Select").querySelector("button").click()`);
  await p.run(`[...document.querySelectorAll(".ph-tile")].slice(0, 1).forEach((t) => t.click())`);
  const button = `[...document.querySelectorAll(".ph-many-acts button")].find((x) => x.ariaLabel === "Compare")`;
  hold(await p.run(`${button}.disabled`), "one photo alone is not compared");
  await p.run(`[...document.querySelectorAll(".ph-tile")].slice(1, 5).forEach((t) => t.click())`);
  await shot(p, "picked");
  await p.run(`${button}.click()`);
  await p.until(SHOWN, "the photos beside each other");
  let s = await state(p);
  hold(s.panes === 2 && s.one && s.title === "5 photos" && String(s.shown) === "0,1" && s.focus === 0, `two beside each other: ${JSON.stringify(s)}`);
  hold(s.facts[0].startsWith("Sharpest") && s.facts[1].startsWith("Softer") && !s.facts[0].includes("4000"), `only what differs is said: ${s.facts}`);
  await shot(p, "two");

  // zoomed together, each at the same place of what it shows
  await press(p, "z");
  await p.until(`${COVER}(false) > .98`, "its own pixels");
  s = await state(p);
  hold(s.boxes.every((x) => x[2] === 4000 / dpr) && s.boxes[1][0] - s.boxes[0][0] === -40 / dpr, `both at 100 %, the same place in each: ${JSON.stringify(s.boxes)}`);
  const at = await p.run(`(() => { const r = document.querySelector(".ph-cmp-pane .ph-stage").getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
  const drag = async (dx, dy, mods = 0) => {
    const e = (type, x, y, buttons) => p.send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons, clickCount: 1, modifiers: mods });
    await e("mousePressed", at[0], at[1], 1);
    for (let i = 1; i <= 5; i++) await e("mouseMoved", at[0] + (dx * i) / 5, at[1] + (dy * i) / 5, 1);
    await e("mouseReleased", at[0] + dx, at[1] + dy, 0);
  };
  const was = s.boxes;
  await drag(120, 60);
  s = await state(p);
  hold(s.boxes.every((x, i) => x[0] - was[i][0] === 120 && x[1] - was[i][1] === 60), `moved together: ${JSON.stringify([was, s.boxes])}`);
  await shot(p, "zoomed");
  // one by itself
  await p.run(`document.querySelector('.ph-cmp-bar [aria-label="Move together"]').click()`);
  await drag(50, 0);
  const alone = await state(p);
  hold(alone.boxes[0][0] - s.boxes[0][0] === 50 && alone.boxes[1][0] === s.boxes[1][0], `one moved alone: ${JSON.stringify([s.boxes, alone.boxes])}`);
  await p.run(`document.querySelector('.ph-cmp-bar [aria-label="Move together"]').click()`);

  // held, the other one is seen in the same place; let go, it is back
  const front = `document.querySelector(".ph-cmp-pane .ph-pic:not(.aside) > img").src.length + "/" + document.querySelector(".ph-cmp-pane .ph-pic:not(.aside) > img").src.slice(-400)`;
  const first = await p.run(front);
  await p.send("Input.dispatchKeyEvent", { type: "keyDown", key: " ", code: "Space", windowsVirtualKeyCode: 32 });
  const blinked = await p.run(front);
  await shot(p, "blink");
  await p.send("Input.dispatchKeyEvent", { type: "keyUp", key: " ", code: "Space", windowsVirtualKeyCode: 32 });
  hold(first !== blinked && first === (await p.run(front)), "a held key blinks between the two");
  await p.send("Input.dispatchMouseEvent", { type: "mousePressed", x: at[0], y: at[1], button: "left", buttons: 1, clickCount: 1 });
  await p.until(`${front} !== ${JSON.stringify(first)}`, "a held press blinks too");
  await p.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: at[0], y: at[1], button: "left", buttons: 0, clickCount: 1 });
  hold(first === (await p.run(front)), "and lets go");

  // one key each, and the next
  await press(p, "k", "x");
  s = await state(p);
  hold(String(s.shown) === "0,2" && s.focus === 2 && String(s.go) === "1", `the next beside the one kept: ${JSON.stringify(s)}`);
  await press(p, "u", "u");
  s = await state(p);
  hold(String(s.shown) === "0,1" && !s.go.length, `back step by step: ${JSON.stringify(s)}`);
  await press(p, "three");
  s = await state(p);
  hold(s.panes === 3 && s.one, "three beside each other");
  await shot(p, "three");
  hold(!s.trash.length && !(await p.run("window.__asked.some((a) => a.do === 'compareApprove' || a.do === 'trash')")), "marks put nothing in Trash");
  // only the first kept: what goes is shown, and goes once it is approved
  await p.run(`document.querySelector(".ph-cmp-cell").click()`);
  await press(p, "enter");
  await p.until("document.querySelectorAll('.ph-cmp-thumb').length === 5", "what goes");
  s = await state(p);
  hold(s.button.startsWith("Move 4 to Trash") && !s.trash.length, `nothing before the approval: ${JSON.stringify(s)}`);
  await p.run(`document.querySelectorAll(".ph-cmp-thumb")[4].click()`);
  await shot(p, "approve");
  hold(await p.run(`document.querySelector(".ph-cmp-list .ph-clean-give").hidden`), "nothing is given where photos were only compared");
  await p.run(`document.querySelector(".ph-cmp-list .ph-cmp-bar c-button button").click()`);
  await p.until("document.querySelector('.ph-timeline')", "back in the timeline");
  hold(String((await p.run(STATE)).trash) === "1,2,3", "what the page showed, and nothing else");
  await p.run(`[...document.querySelectorAll("button")].find((x) => x.textContent === "Undo").click()`);
  await p.until("!window.__trash.size", "one step takes it back");

  // a group another device changed meanwhile is left, and shown again
  await open(p, `[{ ids: window.__ids(10, 11) }, { ids: window.__ids(15, 16) }]`);
  await press(p, "k", "x", "k", "x");
  await p.until("document.querySelectorAll('.ph-cmp-thumb').length === 4", "both groups");
  await p.run("window.__moved = new Set([16])");
  await p.run(`document.querySelector(".ph-cmp-list .ph-cmp-bar c-button button").click()`);
  await p.until(`document.querySelector(".ph-cmp-main") && !document.querySelector(".ph-cmp-list") && ${SHOWN}`, "the one that changed, again");
  s = await state(p);
  hold(String(s.trash) === "11" && String(s.shown) === "15,16", `only the group that is as it was shown: ${JSON.stringify(s)}`);

  // a hundred groups of five at 100 %, by keys: how long each next one takes
  await open(p, `Array.from({ length: 40 }, (_, g) => ({ ids: window.__ids(...[0, 1, 2, 3, 4].map((i) => 100 + g * 5 + i)) }))`);
  await press(p, "one", "z");
  await p.until(`${COVER}(false) > .98`, "its own pixels");
  const took = [];
  for (let i = 0; i < 4; i++) {
    // the next ones are ready out of sight; then it is there as the key is pressed
    await p.until(`document.querySelectorAll(".ph-pic.aside").length > 0 && ${COVER}(true) > .98`, "the next one's own pixels, ahead");
    const [there, ms] = await p.run(`(async () => {
      const stage = () => document.querySelector(".ph-cmp-pane .ph-pic:not(.aside)"), was = stage(), from = performance.now();
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
      const there = stage() !== was && ${COVER}(false) > .98;
      await new Promise((r) => requestAnimationFrame(() => setTimeout(r)));
      return [there, Math.round(performance.now() - from)];
    })()`);
    hold(there, "the next one whole at 100 % as the key is pressed");
    took.push(ms);
  }
  console.log(`the next photo at 100 %, drawn: ${took.join(", ")} ms`);
  await shot(p, "one");

  // a list of a thousand groups scrolls, and only what is near is in the page
  const list = await p.run(`(async () => {
    const [{ choosing }, { groupList }] = await Promise.all([import("./screens/photos/choices.js"), import("./screens/photos/grouplist.js")]);
    const groups = Array.from({ length: 1000 }, (_, g) => ({ ids: window.__ids(...Array.from({ length: 2 + g % 9 }, (_, i) => (g * 5 + i) % 400)).map((x, i) => x.slice(0, 40) + (g * 16 + i).toString(16).padStart(16, "0") + x.slice(-8)) }));
    const choices = choosing(groups), l = groupList({ groups, choices, facts: new Map(), which: groups.map((_, n) => n), changed() { l.draw(); }, open() {} });
    const box = document.querySelector(".ph-cmp");
    box.replaceChildren(Object.assign(document.createElement("div"), { className: "ph-cmp-list" }));
    box.firstChild.append(l.root);
    await new Promise((r) => setTimeout(r, 400));
    const frames = []; let most = 0, was = performance.now();
    for (let i = 0; i < 120; i++) { l.root.scrollTop += 300; await new Promise(requestAnimationFrame); const now = performance.now(); frames.push(now - was); was = now; most = Math.max(most, l.root.querySelectorAll(".ph-cmp-group").length); }
    frames.sort((a, b) => a - b);
    l.root.scrollTop = l.root.scrollHeight; await new Promise((r) => setTimeout(r, 300));
    return { most, middle: Math.round(frames[60]), slow: Math.round(frames[114]), last: l.root.querySelectorAll(".ph-cmp-group").length > 0, high: l.root.scrollHeight };
  })()`);
  console.log(`a thousand groups: ${JSON.stringify(list)}`);
  hold(list.most < 40 && list.last && list.high > 100000, `a thousand groups: ${JSON.stringify(list)}`);
  await p.close();
}

// Clean up: many groups approved at once, and only those
{
  const p = await page(b, { width: 1280, height: 800, scale: pictures ? 2 : 1, script: APP });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  const main = (label) => `[...document.querySelectorAll(".ph-clean-head c-button")].find((x) => x.label.startsWith(${JSON.stringify(label)}))`;
  // to the end of the list, as soon as there is one
  const LOW = `(() => { const s = document.querySelector(".ph-cmp-scroll"); if (s) s.scrollTop = 1e6; return Boolean(document.querySelector(".ph-cmp-over")); })()`;
  const sized = () => p.run("window.__trash.size");
  const says = (label) => p.until(`${main(label)} && !${main(label)}.disabled && Boolean(document.querySelector(".ph-cmp-thumb"))`, label);
  await go(p, "photoClean", "{}");
  await p.until("document.querySelectorAll('.ph-kind').length === 7", "the kinds");
  hold(await p.run(`document.querySelector('[data-kind="series"]').textContent.includes("48 groups · 240 photos")`), "a kind says how much there is of it");
  await shot(p, "clean");
  await p.run(`document.querySelector('[data-kind="series"]').click()`);
  await says("Approve 46 groups");
  const line = () => p.run(`document.querySelector(".ph-clean-head .ph-note").textContent`);
  const before = await line();
  hold(/^\d+ photos · .+B$/.test(before) && (await sized()) === 0, `how many and how much space: ${before}`);
  await shot(p, "clean-series");
  // never in it beforehand: a favourite, one in an album; and a group that was not looked at
  const marked = (i) => p.run(`[...document.querySelectorAll(".ph-cmp-thumbs")][${i}].querySelectorAll(".go").length`);
  hold((await marked(0)) === 3, "the favourite of the first group is kept");
  await p.run(`document.querySelector(".ph-cmp-thumb").click()`);
  hold((await marked(0)) === 4, "a press turns any");
  await p.key("u", 85, "u");
  hold((await line()) === before, "and a step back");
  await p.until(LOW, "the less sure ones, apart");
  await p.rest();
  await shot(p, "clean-unsure");
  await p.run(`[...document.querySelectorAll(".ph-cmp-group")].at(-1).querySelector("input").click()`);
  await says("Approve 47 groups");
  await p.run(`[...document.querySelectorAll(".ph-cmp-group")].at(-1).querySelector("input").click()`);
  await says("Approve 46 groups");
  const wanted = Number(before.match(/^\d+/)[0]);
  // one changed on another device meanwhile
  await p.run("window.__moved = new Set([12])");
  await p.run(`${main("Approve")}.querySelector("button").click()`);
  await p.until("window.__trash.size > 100", "approved");
  await says("Approve 1 group");
  const went = await p.run("[...window.__trash].map(window.__num)");
  hold(went.length === wanted - 4 && !went.some((i) => [0, 4].includes(i) || (i >= 10 && i < 20) || (i >= 35 && i < 40)), `what was shown and approved, and nothing else: ${went.length} of ${wanted}`);
  await shot(p, "clean-after");
  const requests = await p.run(`window.__asked.filter((a) => a.do === "compareApprove").map((a) => a.groups.reduce((n, g) => n + g.go.length, 0))`);
  hold(requests.length > 1 && Math.max(...requests) <= 60, `some at a time: ${requests}`);
  await p.run(`[...document.querySelectorAll("button")].find((x) => x.textContent === "Undo" && !x.closest(".ph-head")).click()`);
  await p.until("!window.__trash.size", "one Undo for all of them");
  await says("Approve 46 groups");

  // from a group to Compare and back: it was looked at
  await p.until(LOW, "the less sure ones, again");
  await p.run(`[...document.querySelectorAll(".ph-cmp-group")].at(-1).querySelector("c-button button").click()`);
  await p.until(SHOWN, "that group beside each other");
  await p.key("Escape", 27);
  await says("Approve 47 groups");
  // all kept there is gone through as well
  await p.until(LOW, "the less sure ones, once more");
  await p.run(`[...document.querySelectorAll(".ph-cmp-group")].at(-1).querySelector("c-button button").click()`);
  await p.until(SHOWN, "that group again");
  await p.key("a", 65, "a");
  await p.until(`window.__asked.some((a) => a.do === "cleanSeen" && a.groups.length === 1 && a.groups[0].length === 5)`, "said to the device");

  // what a program proposed is in no approval before the person looked at it
  await go(p, "photoClean", `{ kind: "proposed" }`);
  await p.until("document.querySelectorAll('.ph-cmp-thumb img').length === 5", "what was proposed");
  hold(await p.run(`document.querySelector(".ph-cmp-over").textContent.startsWith("Proposed by") && ${main("Approve")}.disabled && document.querySelectorAll(".ph-cmp-thumb.go").length === 2`), "a proposal is marked, and not approved");
  await p.rest();
  await shot(p, "clean-proposed");
  await p.run(`document.querySelector(".ph-cmp-group input").click()`);
  await says("Approve 1 group");
  await p.run(`${main("Approve")}.querySelector("button").click()`);
  await p.until(`[...window.__trash].map(window.__num).join() === "401,402"`, "approved by the person");
  await p.run(`[...document.querySelectorAll("button")].find((x) => x.textContent === "Undo" && !x.closest(".ph-head")).click()`);
  await p.until("!window.__trash.size", "and back");

  // clutter to the archive, in one press and back
  await go(p, "photoClean", `{ kind: "clutter" }`);
  await says("Archive");
  await p.rest();
  await shot(p, "clean-clutter");
  const many = Number((await p.run(`${main("Archive")}.label`)).split(" ")[1]);
  await p.run(`${main("Archive")}.querySelector("button").click()`);
  await p.until(`window.__away.size === ${many}`, "archived");
  hold((await sized()) === 0 && (await p.run("[...window.__away].every((x) => { const i = window.__num(x); return i % 11 !== 4 && i % 13 !== 6; })")), "never a favourite or one in an album by itself, and none in Trash");
  await p.run(`[...document.querySelectorAll("button")].find((x) => x.textContent === "Undo" && !x.closest(".ph-head")).click()`);
  await p.until("!window.__away.size", "and back");
  await says(`Archive ${many}`);

  // blurred: nothing is marked, each goes for itself
  await go(p, "photoClean", `{ kind: "blurred" }`);
  await p.until("document.querySelectorAll('.ph-cmp-thumb').length === 7", "blurred ones");
  await p.rest();
  hold(await p.run(`${main("Move to Trash")}.disabled && !document.querySelector(".ph-cmp-thumb.go")`), "none of them marked");
  await p.run(`[...document.querySelectorAll(".ph-cmp-thumb")].slice(0, 2).forEach((t) => t.click())`);
  await shot(p, "clean-blurred");
  await p.run(`${main("Move to Trash")}.querySelector("button").click()`);
  await p.until("window.__trash.size === 2 && document.querySelectorAll('.ph-cmp-thumb').length === 5", "two gone");
  hold(await p.run(`window.__asked.filter((a) => a.do === "compareApprove").at(-1).groups.every((g) => g.all.length === 1 && g.none)`), "each for itself");

  // edited copies of an album: taken out of it, never to Trash
  await p.run("window.__trash.clear()");
  await go(p, "photoClean", `{ kind: "edited", album: "a" }`);
  await p.until("document.querySelectorAll('.ph-cmp-thumb').length === 2", "a copy and its original");
  await p.rest();
  hold(await p.run(`!document.querySelector(".ph-cmp-thumb.go")`), "neither is marked");
  await p.run(`document.querySelector(".ph-cmp-thumb").click()`);
  await shot(p, "clean-album");
  await p.run(`${main("Take 1")}.querySelector("button").click()`);
  await p.until(`window.__asked.some((a) => a.do === "albumRemove")`, "out of the album");
  hold((await sized()) === 0, "and not in Trash");
  await p.close();
}

// by thumb
{
  const p = await page(b, { width: 390, height: 844, scale: pictures ? 2 : 1, coarse: true, script: APP });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await open(p, `[{ ids: window.__ids(0, 1, 2) }, { ids: window.__ids(5, 6) }]`);
  await shot(p, "phone-two");
  await p.run(`document.querySelector('.ph-cmp-bar [aria-label="More"]').click()`);
  await p.rest();
  await shot(p, "phone-more");
  await p.run(`[...document.querySelectorAll("[role=menuitem]")].find((x) => x.textContent === "One at a time").click()`);
  let s = await state(p);
  hold(s.panes === 1 && s.one, `one at a time: ${JSON.stringify(s)}`);
  const swipe = async (dx, name) => {
    const e = (type, x) => p.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y: 350 }] });
    await e("touchStart", 195);
    for (let i = 1; i <= 4; i++) await e("touchMove", 195 + (dx * i) / 4);
    if (name) await shot(p, name);
    await e("touchEnd");
  };
  await swipe(-130, "phone-swipe");
  s = await state(p);
  hold(String(s.go) === "0" && s.focus === 1, `a swipe to the left: not kept, and the next: ${JSON.stringify(s)}`);
  await swipe(130);
  await swipe(-130);
  s = await state(p);
  hold(s.title === "2 of 2" && s.focus === 5, `then the next group: ${JSON.stringify(s)}`);
  await shot(p, "phone-one");
  // the answers' buttons lie on the glass, clear of everything
  hold(await p.run(`[...document.querySelectorAll(".ph-cmp-foot .ph-act")].every((x) => { const r = x.getBoundingClientRect(), at = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); return r.width >= 48 && r.height >= 48 && r.right <= innerWidth && x.contains(at); })`), "both answers under the thumb");
  hold(await p.run(`[...document.querySelectorAll(".ph-cmp-bar > *")].every((x) => x.getBoundingClientRect().right <= innerWidth) && document.querySelector(".ph-cmp-bar").scrollWidth <= innerWidth`), "the bar fits a phone");
  await p.run(`document.querySelector(".ph-cmp-no").click()`);
  await p.run(`document.querySelector(".ph-cmp-yes").click()`);
  await p.until("document.querySelectorAll('.ph-cmp-thumb').length === 5", "what goes");
  await p.rest();
  await shot(p, "phone-approve");
  hold(!(await p.run(STATE)).trash.length, "nothing before the approval");
  for (const [name, params] of [["clean", "{}"], ["clean-series", `{ kind: "series" }`], ["clean-clutter", `{ kind: "clutter" }`]]) {
    await go(p, "photoClean", params);
    await p.until(name === "clean" ? "document.querySelectorAll('.ph-kind').length === 7" : "document.querySelector('.ph-cmp-thumb img') && [...document.querySelectorAll('.ph-clean-head c-button')].some((x) => /^(Approve|Archive) [0-9]/.test(x.label))", name);
    await p.rest();
    await shot(p, `phone-${name}`);
    hold(await p.run(`document.querySelector(".ph-main").scrollWidth <= innerWidth && [...document.querySelectorAll(".ph-clean-head c-button:not([hidden])")].every((x) => x.getBoundingClientRect().right <= innerWidth)`), `${name} fits a phone`);
  }
  await p.close();
}
await b.close();
site.close();
if (failed.length) { console.error(`${failed.length} not so`); process.exit(1); }
console.log("comparing photos: all so");
