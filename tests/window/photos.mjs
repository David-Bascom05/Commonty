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
  const album = { album: "a1", name: "Trip", canAdd: false, entries: [{ id: id(1, 1), taken: 1764000000, by: "ann", width: 4000, height: 3000, media: 0, duration: 0 }] };
  const answers = { sharedTalk: { likes: [], liked: false, lines: [], say: false }, sharedTalkCounts: {}, sharedNews: { on: true }, sharedFresh: { first: false, photos: [], comments: [], marks: [] }, sharedOpen: album, sharedSync: album, session: { token: "t" }, summary, open: { token: "t", summary, first: { month: 202512, entries: month(202512) } }, importState: { running: false, folders: [], failures: [], stage: "Done", total: 20000, done: 20000, failed: 1, waiting: 0, takeout: ["takeout-20260102T030405Z-001.zip", "takeout-20260102T030405Z-003.zip"],
    outcome: { files: 20413, came: 19870, already: 210, copies: 300, elsewhere: 2, trash: 20, partner: 10, albums: 41, missing: ["takeout-20260102T030405Z-002.zip"], broken: [["takeout-20260102T030405Z-003.zip", "it ends before its list of files"]],
      noFile: 1, noFileNames: ["IMG_20190704_183000_a_rather_long_name_as_phones_write_them.JPG"], bare: 12, lockedShown: 1, failed: 1, failures: [["VID_20200101_000000.MP4", "the file is empty"]], left: 0, again: true } }, deep: { width: 4000, height: 3000 } };
  window.__TAURI__ = { core: { convertFileSrc: () => "/photo/", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["photos"], settings: {} });
    if (name !== "photos") return new Promise(() => {});
    const { do: what, month: m } = args.action;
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
  // each by the part of it the grid's own box shows: the last row is cut by it
  const box = document.querySelector(".ph-scroll").getBoundingClientRect();
  const on = [...document.querySelectorAll(".ph-tile:has(canvas, img)")].map((t) => { const r = t.getBoundingClientRect(), y = Math.max(r.y, box.y), bottom = Math.min(r.bottom, box.bottom); return [t, { x: r.x, y, width: r.width, height: bottom - y, bottom }]; })
    .filter(([, r]) => r.height > 0)
    .filter(([t, r]) => { const at = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); return at && t.contains(at); });
  const menu = [...document.querySelectorAll(".ph-nav button")].filter((b) => b.checkVisibility()), one = document.querySelector('.ph-nav [aria-selected="true"]')?.getBoundingClientRect();
  const foot = menu.length > 0 && menu.every((b) => { const r = b.getBoundingClientRect(); return r.bottom <= innerHeight && r.bottom > innerHeight - 20 && r.x >= 0 && r.right <= innerWidth; });
  return { foot, top: Math.min(innerHeight, ...on.map(([, r]) => r.y)), menu: menu.length, rows: new Set(menu.map((b) => Math.round(b.getBoundingClientRect().y))).size, picked: Boolean(one) && one.x >= 0 && one.right <= innerWidth, n: on.length, ids: on.map(([t]) => t.dataset.id), end: Math.max(0, ...on.map(([, r]) => r.bottom)) };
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
// A video turned by the app is fitted to its place on a shared album's page:
// that place takes its height from the window alone. Were it to follow what
// lies in it, each would set the other's size without end, and a video would
// keep its size in a window made smaller
{
  const p = await page(b, { width: 1000, height: 700, script: APP });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await go(p, "photoShared", { album: "a1" });
  await p.until("document.querySelector('.ph-sq')", "the shared album");
  await p.run("document.querySelector('.ph-sq').click()");
  await p.until("document.querySelector('.ph-viewer .ph-stage')", "its photo");
  const highs = await p.run(`[100, 700, 1500].map((h) => {
    const stage = document.querySelector(".ph-viewer .ph-stage"), v = Object.assign(document.createElement("video"), { style: "max-width: none; max-height: none; width: 200px; height: " + h + "px" });
    stage.replaceChildren(v);
    return Math.round(stage.getBoundingClientRect().height);
  })`);
  hold(highs[0] > 200 && highs.every((h) => h === highs[0]), `a shared video's place is as high as the window lets it be: ${highs}`);
  // turned before its size is known, it takes no room; then it is fitted at once
  const turned = await p.run(`import("./screens/photos/viewer.js").then(async ({ fitTurned }) => {
    const stage = document.querySelector(".ph-viewer .ph-stage"), at = () => { const b = v.getBoundingClientRect(); return [Math.round(b.width), Math.round(b.height)]; };
    const v = Object.assign(new Image(1280, 720), { videoWidth: 0, videoHeight: 0 });
    stage.replaceChildren(v);
    fitTurned(stage, v, 270);
    const before = at();
    Object.assign(v, { videoWidth: 1280, videoHeight: 720 });
    v.dispatchEvent(new Event("resize"));
    const b = stage.getBoundingClientRect(), after = at();
    return { before, after, fits: after[0] > 100 && after[1] <= b.width && after[0] <= b.height };
  })`);
  // read ahead, its size is known: the page never scrolls while it is measured
  const known = await p.run(`import("./screens/photos/viewer.js").then(async ({ fitTurned }) => {
    const stage = document.querySelector(".ph-viewer .ph-stage"), page = document.querySelector("#view"), spilled = [], box = stage.getBoundingClientRect;
    const v = Object.assign(new Image(1280, 720), { videoWidth: 1280, videoHeight: 720 });
    stage.replaceChildren(v);
    v.style.transform = "rotate(270deg)";
    stage.getBoundingClientRect = () => { spilled.push(page.scrollHeight - page.clientHeight); return box.call(stage); };
    fitTurned(stage, v, 270);
    await new Promise((r) => setTimeout(r, 200));
    return spilled;
  })`);
  hold(known.length > 0 && known.every((x) => x <= 0), `the page does not scroll while a turned video is measured: ${known}`);
  hold(turned.before.every((x) => x === 0), `a turned video takes no room before its size is known: ${turned.before}`);
  hold(turned.fits, `a turned video is fitted once its size is known: ${turned.after}`);
  await p.close();
}
// a shared album of 5,000 photos with 2,000 comments: only those near the window
// are in the page, which is as long as with all of them; the last is there at
// its end, and the person comes back to the photo they opened
for (const [width, height] of [[390, 844], [1280, 800]]) {
  const many = APP.replace(/entries: \[\{ id: id\(1, 1\)[^\]]*\]/, "entries: Array.from({ length: 5000 }, (_, i) => ({ id: id(1, i + 1), tile: 'ab', taken: 1764000000 - i * 7200, by: 'ann', width: 4000, height: 3000, media: 0, duration: 0 }))")
    .replace("sharedTalkCounts: {}", "sharedTalkCounts: Object.fromEntries(Array.from({ length: 2000 }, (_, i) => [id(1, i * 2 + 1), [1, 1]]))");
  const p = await page(b, { width, height, coarse: width < 500, script: many });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  const where = `5,000 photos at ${width}x${height}`, tiles = [];
  for (let i = 0; i < 5; i++) {
    await go(p, "home");
    await p.until("document.querySelector('.home-page .app')", "Home again");
    tiles.push(await p.run(`import("./app.js").then(async (m) => {
      const t = performance.now(), frame = () => new Promise(requestAnimationFrame);
      m.go("photoShared", { album: "a1" });
      while (!document.querySelector(".ph-sq img") || !document.querySelector(".ph-said")) await frame();
      await frame();
      return Math.round(performance.now() - t);
    })`));
  }
  console.log(`${where}: shown in ${tiles.join(", ")} ms`);
  hold(Math.min(...tiles) < 60, `${where}: shown in ${tiles.join(", ")} ms, never under 60 (the device has the other 40)`);
  const at = () => p.run(`(() => { const s = [...document.querySelectorAll(".ph-sq")], r = s.map((x) => x.getBoundingClientRect()); return { n: s.length, high: document.querySelector(".ph-sq-grid").getBoundingClientRect().height, first: Number("0x" + s[0].dataset.id.slice(32)), last: Number("0x" + s.at(-1).dataset.id.slice(32)), seen: r.filter((x) => x.bottom > 0 && x.top < innerHeight).length, row: r[0].height, cols: r.filter((x) => x.top === r[0].top).length }; })()`);
  const top = await at();
  hold(top.first === 1 && top.n < 200 && top.seen > 5, `${where}: ${top.n} in the page, ${top.seen} seen, from ${top.first}`);
  hold(Math.abs(top.high - Math.ceil(5000 / top.cols) * top.row) < 5000 * 4, `${where}: the page is ${top.high} high`);
  await p.run(`(() => { const all = document.querySelectorAll(".ph-sq"); all[all.length - 1].scrollIntoView(); for (const e of document.querySelectorAll("*")) if (e.scrollHeight > e.clientHeight + 50000) e.scrollTop = e.scrollHeight; })()`);
  await p.until("[...document.querySelectorAll('.ph-sq')].some((s) => s.dataset.id.endsWith((5000).toString(16).padStart(32, '0')))", `${where}: the last photo`);
  const end = await at();
  hold(end.last === 5000 && end.n < 200 && Math.abs(end.high - top.high) < 2, `${where}: at its end ${end.n} in the page, to ${end.last}, ${end.high} high`);
  // into one of them and back
  const id = await p.run("(() => { const s = [...document.querySelectorAll('.ph-sq')].at(-3); s.click(); return s.dataset.id; })()");
  await p.until("document.querySelector('.ph-viewer .ph-pic')", `${where}: one opened`);
  await p.run("document.querySelector('.ph-viewer .ph-act[aria-label=Back]').click()");
  await p.until(`(() => { const r = document.querySelector('.ph-sq[data-id="${id}"]')?.getBoundingClientRect(); return r && r.top < innerHeight && r.bottom > 0; })()`, `${where}: back at the photo`);
  await p.close();
}
for (const [width, height] of [[390, 844], [411, 914], [700, 800], [780, 900], [1000, 700]]) {
  const p = await page(b, { width, height, coarse: width < 500, script: APP });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  for (const view of ["timeline", "favourites", "trash"]) {
    const where = `${view} at ${width}x${height}`;
    await go(p, "photos", { view });
    await p.until("window.__photos?.count === 3600", `${where}: the count`);
    const seen = await seenOnce(p, (s) => s.n > 2 && s.end > height * 0.8);
    hold(seen.n > 2, `${where}: ${seen.n} photos on the glass`);
    hold(seen.end > height * 0.8, `${where}: the photos end at ${Math.round(seen.end)}`);
    hold(seen.top < 300, `${where}: the photos begin at ${Math.round(seen.top)}`);
    // on a phone Favourites and Trash are under the bar's More
    if (width > 720 || view === "timeline") hold(seen.picked, `${where}: the menu's picked entry is not in the window`);
    if (width <= 720) hold(seen.menu === 4 && seen.rows === 1 && seen.foot, `${where}: the bar at the foot has ${seen.menu} in ${seen.rows} rows, at the foot: ${seen.foot}`);
    if (pictures) { await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `${view}-${width}.png`), await p.shot()); }
    if (!seen.n) continue;
    await p.run("document.querySelector('.ph-scroll').scrollTop = 6000");
    const other = (s) => s.n > 2 && !s.ids.some((id) => seen.ids.includes(id));
    const after = await seenOnce(p, other);
    hold(other(after), `${where}: scrolled, ${after.n} photos on the glass`);
  }
  await p.close();
}
// the grid is as wide with a few photos as with many: with a bar that came and
// went, its rows were laid out for a width that they themselves then changed
{
  const p = await page(b, { width: 1000, height: 700, script: APP });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await go(p, "photos", { view: "timeline" });
  await p.until("document.querySelectorAll('.ph-tile').length > 3", "the grid");
  const wide = "(() => { const s = document.querySelector('.ph-scroll'), z = document.querySelector('.ph-sizer'); const all = s.clientWidth; z.style.display = 'none'; const few = s.clientWidth; z.style.display = ''; return [all, few]; })()";
  const [all, few] = await p.run(wide);
  hold(all > 0 && all === few, `the grid is ${all} wide with many photos and ${few} with a few`);
  await p.close();
}
// the last album scrolls clear of Monty's corner, or of a phone's bar: the page is as high as what
// is on it, never squeezed into the window with its cards over its own end
for (const [width, height] of [[1000, 700], [800, 600], [390, 844]]) {
  const p = await page(b, { width, height, script: APP });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await go(p, "photoAlbums", {});
  await p.until("document.querySelector('#view .ph-albums')", "the albums");
  const [end, clear] = await p.run(`(() => {
    document.documentElement.classList.add("monty-out");
    const grid = [...document.querySelectorAll(".ph-albums")].pop();
    grid.replaceChildren(...Array.from({ length: 9 }, (_, i) => { const c = document.createElement("button"); c.className = "ph-album"; c.innerHTML = '<span class="ph-cover"></span><span class="name">Album ' + i + "</span>"; return c; }));
    const view = document.querySelector("#view");
    view.scrollTop = view.scrollHeight;
    // Monty's corner, or on a phone the bar at the foot, which has him under More
    const bar = document.querySelector("c-sidenav.foot"), low = bar && getComputedStyle(bar).position === "fixed";
    return [grid.getBoundingClientRect().bottom, low ? bar.getBoundingClientRect().top : innerHeight - 84];
  })()`);
  hold(end <= clear + 1, `albums at ${width}x${height}: the last ends at ${Math.round(end)}, what lies over the page begins at ${clear}`);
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
// The Import page, all it can say of the last import on it: nothing is wider
// than what it is in, and what can be pressed is whole
for (const [width, height] of [[390, 800], [800, 600], [1000, 700], [1500, 900]]) {
  const p = await page(b, { width, height, script: APP });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await go(p, "photoImport", {});
  await p.until("document.querySelector('.ph-outcome:not([hidden]) li')", "the last import");
  await p.rest();
  const out = await p.run(`[...document.querySelectorAll(".ph-cards.import button, .ph-cards.import input, .ph-cards.import li, .ph-cards.import .ph-line > *")].filter((e) => e.offsetWidth).flatMap((e) => {
    const r = e.getBoundingClientRect(), card = e.closest(".ph-card").getBoundingClientRect();
    return r.left < card.left || r.right > card.right - 1 || r.width < 20 ? [(e.textContent || e.type) + ": " + Math.round(r.left) + " to " + Math.round(r.right) + " in " + Math.round(card.left) + " to " + Math.round(card.right)] : [];
  }).concat([...document.querySelectorAll(".ph-page, .ph-page *"), document.documentElement].filter((e) => !e.matches(".ph-nav, .ph-nav *, .ph-picked, input") && e.clientWidth && (e.scrollWidth > e.clientWidth + 1 || (e.matches("button") && e.scrollHeight > e.clientHeight + 1))).map((e) => (e.className || e.tagName) + " holds " + e.scrollWidth + " by " + e.scrollHeight + " in " + e.clientWidth + " by " + e.clientHeight))
    .concat([...document.querySelectorAll(".ph-cards.import c-toggle")].filter((t) => !t.parentElement.innerText.trim()).map((t) => "a switch with no words"))`);
  hold(out.length === 0, `Import at ${width}x${height}: ${out.join("; ")}`);
  if (pictures) await writeFile(join(pictures, `import-${width}.png`), await p.shot());
  await p.close();
}
await b.close();
site.close();
if (failed.length) { console.error(`${failed.length} of Photos' checks failed`); process.exit(1); }
console.log("Photos shows its photos in narrow and wide windows, and an open one fills a window made wide");
