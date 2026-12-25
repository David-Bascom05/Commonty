// Photos in a real window, narrow and wide: below the menu and the title the
// grid shows its photos, as far down as the window goes, and scrolls to more.
//   node photos.mjs <app/web> <chromium> [folder for pictures]
// The app's own page with made-up answers (corner.mjs); nothing is asked of
// any network.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

const APP = `(() => {
  const id = (m, i) => m.toString(16).padStart(32, "0") + i.toString(16).padStart(32, "0");
  const summary = Array.from({ length: 36 }, (_, k) => ({ month: 202512 - Math.floor(k / 12) * 100 - k % 12, count: 100 }));
  const month = (m) => Array.from({ length: 100 }, (_, i) => ({ id: id(m, i), taken: 1764000000 - i * 3600, offset: 0, w: 4000, h: 3000, media: 0, flags: 0, duration: 0, tile: true }));
  const answers = { session: { token: "t" }, summary, open: { token: "t", summary, first: { month: 202512, entries: month(202512) } }, importState: { running: false, folders: [], failures: [] } };
  window.__TAURI__ = { core: { convertFileSrc: () => "/photo/", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["photos"], settings: {} });
    if (name !== "photos") return new Promise(() => {});
    const { do: what, month: m } = args.action;
    if (what === "albums") return Promise.resolve(Array.from({ length: 9 }, (_, i) => ({ name: "Album " + (i + 1), count: i })));
    if (what.startsWith("shared")) return Promise.resolve([]);
    return Promise.resolve(what === "month" ? month(m) : answers[what] ?? { ok: true });
  } } };
  const real = window.fetch;
  window.fetch = async (url, o) => {
    if (!String(url).includes("/photo/")) return real(url, o);
    const c = new OffscreenCanvas(64, 48), x = c.getContext("2d");
    x.fillStyle = "#c02040"; x.fillRect(0, 0, 64, 48);
    return new Response(await c.convertToBlob());
  };
})();`;

// the photos that lie on the glass: in the window and hidden by nothing
const SEEN = `(() => {
  const on = [...document.querySelectorAll(".ph-tile:has(canvas, img)")].map((t) => [t, t.getBoundingClientRect()])
    .filter(([t, r]) => { const at = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); return at && t.contains(at); });
  const menu = [...document.querySelectorAll(".ph-nav button")], one = document.querySelector('.ph-nav [aria-selected="true"]')?.getBoundingClientRect();
  return { top: Math.min(innerHeight, ...on.map(([, r]) => r.y)), menu: menu.length, rows: new Set(menu.map((b) => Math.round(b.getBoundingClientRect().y))).size, picked: Boolean(one) && one.x >= 0 && one.right <= innerWidth, n: on.length, ids: on.map(([t]) => t.dataset.id), end: Math.max(0, ...on.map(([, r]) => r.bottom)) };
})()`;

const [web, chromium, pictures] = process.argv.slice(2);
const failed = [];
const hold = (ok, what) => { if (!ok) { failed.push(what); console.error(`NOT SO: ${what}`); } };
// kept by the page until Chromium answers: a promise nothing in the page
// holds may be collected before that
const go = (p, name, params) => p.run(`window.__went = import("./app.js").then((m) => m.go(${JSON.stringify(name)}, ${JSON.stringify(params)}))`);
// what lies on the glass once it is what it should be, or after some seconds
const seenOnce = async (p, ok) => { let seen; for (let i = 0; i < 20; i++) { await p.rest(); seen = await p.run(SEEN); if (ok(seen)) break; } return seen; };
const site = await serve(web), b = await browser(chromium);
for (const [width, height] of [[390, 844], [411, 914], [700, 800], [780, 900], [1000, 700]]) {
  const p = await page(b, { width, height, coarse: width < 500, script: APP });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  for (const view of ["timeline", "favourites", "trash"]) {
    const where = `${view} at ${width}x${height}`;
    await go(p, "photos", { view });
    await p.until("document.querySelector('.ph-count')?.textContent.replace(/[^0-9]/g, '') === '3600'", `${where}: the count`);
    const seen = await seenOnce(p, (s) => s.n > 2 && s.end > height * 0.8);
    hold(seen.n > 2, `${where}: ${seen.n} photos on the glass`);
    hold(seen.end > height * 0.8, `${where}: the photos end at ${Math.round(seen.end)}`);
    hold(seen.top < 300, `${where}: the photos begin at ${Math.round(seen.top)}`);
    hold(seen.picked, `${where}: the menu's picked entry is not in the window`);
    if (width <= 720) hold(seen.menu > 5 && seen.rows === 1, `${where}: the menu takes ${seen.rows} rows`);
    if (pictures) { await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `${view}-${width}.png`), await p.shot()); }
    if (!seen.n) continue;
    await p.run("document.querySelector('.ph-scroll').scrollTop = 6000");
    const other = (s) => s.n > 2 && !s.ids.some((id) => seen.ids.includes(id));
    const after = await seenOnce(p, other);
    hold(other(after), `${where}: scrolled, ${after.n} photos on the glass`);
  }
  await p.close();
}
// a page longer than the window: scrolled to its end, its menu's column still
// stands beside the last album
for (const [width, height] of [[800, 600], [1000, 500]]) {
  const p = await page(b, { width, height, script: APP });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await go(p, "photoAlbums");
  const where = `the albums at ${width}x${height}`;
  await p.until("document.querySelectorAll('.ph-album').length === 9", where);
  await p.rest();
  const end = await p.run(`(() => {
    const view = document.querySelector("#view"), foot = (e) => Math.round(e.getBoundingClientRect().bottom);
    view.scrollTop = view.scrollHeight;
    return { scrolled: view.scrollTop, menu: foot(document.querySelector(".ph-nav")), last: foot([...document.querySelectorAll(".ph-album")].at(-1)) };
  })()`);
  hold(end.scrolled > 0, `${where}: longer than the window`);
  hold(end.menu >= end.last, `${where}: the menu ends at ${end.menu}, the last album at ${end.last}`);
  if (pictures) await writeFile(join(pictures, `albums-${width}.png`), await p.shot());
  await p.close();
}
await b.close();
site.close();
if (failed.length) { console.error(`${failed.length} of Photos' checks failed`); process.exit(1); }
console.log("Photos shows its photos in narrow and wide windows");
