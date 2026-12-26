// Photos in a real window, narrow and wide: below the menu and the title the
// grid shows its photos, as far down as the window goes, and scrolls to more.
// And a photo open while the window is made wide again fills it, zoomed
// meanwhile or not.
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
  const answers = { session: { token: "t" }, summary, open: { token: "t", summary, first: { month: 202512, entries: month(202512) } }, importState: { running: false, folders: [], failures: [] }, deep: { width: 4000, height: 3000 } };
  // Trash: one photo of one month, number __inTrash
  const trash = () => { const k = window.__inTrash; return { token: "t", drawn: "with " + id(202512, k), summary: [{ month: 202512, count: 1 }], first: { month: 202512, entries: [month(202512)[k]] } }; };
  window.__TAURI__ = { core: { convertFileSrc: () => "/photo/", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["photos"], settings: {} });
    if (name !== "photos") return new Promise(() => {});
    const { do: what, month: m } = args.action;
    if (window.__inTrash >= 0 && args.action.view === "trash" && what === "open") return new Promise((r) => setTimeout(r, 300, trash()));
    if (window.__inTrash >= 0 && args.action.view === "trash" && what === "month") return Promise.resolve(trash().first.entries);
    if (what === "emptyTrash") window.__emptied = args.action.drawn;
    if (what === "albums") return Promise.resolve(Array.from({ length: 9 }, (_, i) => ({ name: "Album " + (i + 1), count: i })));
    if (what.startsWith("shared")) return Promise.resolve([]);
    return Promise.resolve(what === "month" ? month(m) : answers[what] ?? { ok: true });
  } } };
  // the screen's picture of a 4000x3000 photo for the size asked, as the
  // device makes it, and pieces of the original
  const drawn = (w, h) => { const c = document.createElement("canvas"); c.width = w; c.height = h; c.getContext("2d").fillRect(0, 0, w, h); return c.toDataURL(); };
  const src = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, "src");
  Object.defineProperty(HTMLImageElement.prototype, "src", { ...src, set(url) {
    const at = /\\/v\\/(\\d+)x(\\d+)\\//.exec(url);
    if (at) { const k = Math.min(at[1] / 4000, at[2] / 3000); src.set.call(this, drawn(Math.round(4000 * k), Math.round(3000 * k))); }
    else src.set.call(this, String(url).includes("/photo/") ? drawn(256, 256) : url);
  } });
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
// narrow, then wide: at rest, and zoomed before the picture for the new size
// is there
for (const zoomed of [false, true]) {
  const what = zoomed ? "made wide and zoomed at once" : "made wide";
  const p = await page(b, { width: 390, height: 844, script: APP });
  const size = (width, height) => p.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await go(p, "photo", { view: "timeline", month: 202512, id: (202512).toString(16).padStart(32, "0") + "3".padStart(32, "0") });
  await p.until("document.querySelector('.ph-pic img')?.naturalWidth > 300", "the photo, narrow");
  await size(1280, 800);
  await p.until("innerWidth === 1280 && document.querySelector('.ph-stage').clientWidth > 1200", "the wide window");
  // the frame in which the photo learns of it is over
  await p.run("window.__drawn = new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r())))");
  if (zoomed) await p.key("+", 187, "+");
  const fills = `(() => { const i = document.querySelector(".ph-pic").getBoundingClientRect(), t = document.querySelector(".ph-stage").getBoundingClientRect(); return Math.max(i.width / t.width, i.height / t.height); })()`;
  if (!zoomed) { const now = await p.run(fills); hold(now > 0.99, `${what}: the photo fills ${Math.round(now * 100)}% before its new picture is there`); }
  const before = zoomed && await p.run(fills);
  await new Promise((r) => setTimeout(r, 1500));
  hold(await p.run("document.querySelector('.ph-pic img').naturalWidth > 800"), `${what}: the picture is still the narrow window's`);
  if (zoomed) {
    const after = await p.run(fills);
    hold(Math.abs(after / before - 1) < 0.01, `${what}: the zoomed photo went from ${before.toFixed(2)} to ${after.toFixed(2)} of the window as its picture came`);
    await p.key("0", 48, "0");
    await p.rest();
  }
  const at = await p.run(fills);
  hold(at > 0.99 && at < 1.01, `${what}: fitted, the photo fills ${Math.round(at * 100)}% of the window`);
  if (pictures) await writeFile(join(pictures, `refit-${zoomed}.png`), await p.shot());
  await p.close();
}
// Trash looked at again after another device put one photo in and took one
// out of the same month: what is on the glass is what emptying it takes
{
  const p = await page(b, { width: 1000, height: 700, script: APP });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  const photo = (k) => (202512).toString(16).padStart(32, "0") + k.toString(16).padStart(32, "0");
  const asked = () => p.run("[...document.querySelectorAll('.ph-head button')].find((x) => x.textContent === 'Empty Trash').click()");
  const yes = () => p.run("[...document.querySelectorAll('.c-popup-foot button')].at(-1).click()");
  await p.run("window.__inTrash = 0");
  await go(p, "photos", { view: "trash" });
  let on = await seenOnce(p, (s) => s.ids[0] === photo(0));
  hold(on.ids.join() === photo(0), "Trash shows its photo");
  await go(p, "photos", { view: "timeline" });
  await seenOnce(p, (s) => s.n > 2);
  await p.run("window.__inTrash = 7");
  await go(p, "photos", { view: "trash" });
  // drawn from what was kept: that photo and no other
  on = await seenOnce(p, (s) => s.n === 1);
  await asked(); await yes(); await p.rest();
  const early = await p.run("window.__emptied");
  hold(early === `with ${on.ids[0]}`, `emptied "${early}" with ${on.ids[0]} on the glass`);
  await new Promise((r) => setTimeout(r, 800));
  on = await seenOnce(p, (s) => s.ids[0] === photo(7));
  await asked();
  const says = await p.run("document.querySelector('.c-popup-text').textContent");
  hold(says === "Everything in Trash will be deleted for good: 1 photo. This cannot be undone.", `the question says "${says}"`);
  await yes(); await p.rest();
  const emptied = await p.run("window.__emptied");
  hold(on.ids.join() === photo(7) && emptied === `with ${photo(7)}`, `then emptied "${emptied}" with ${on.ids} on the glass`);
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
console.log("Photos shows its photos in narrow and wide windows, and an open one fills a window made wide");
