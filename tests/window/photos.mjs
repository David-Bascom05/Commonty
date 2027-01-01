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
  const album = { album: "a1", name: "Trip", canAdd: false, canManage: true, entries: [{ id: id(1, 1), taken: 1764000000, by: "ann", w: 4000, h: 3000, media: 0, duration: 0 }] };
  const guests = { count: 30, files: Array.from({ length: 30 }, (_, i) => ({ file: "f/" + i, name: (i === 1 ? "a film with a rather long name " : "IMG_") + i + (i === 1 ? ".mp4" : ".jpg"), size: 1, video: i === 1 })) };
  const square = () => { const c = document.createElement("canvas"); c.width = c.height = 64; c.getContext("2d").fillRect(0, 0, 64, 64); return { picture: c.toDataURL() }; };
  const own = { name: "Lake", about: "", cover: null, manual: false, entries: month(202512).slice(0, 5) };
  const answers = { album: own, details: { name: "a.jpg", width: 4000, height: 3000 }, guests, sharedOpen: album, sharedSync: album, session: { token: "t" }, summary, open: { token: "t", summary, first: { month: 202512, entries: month(202512) } }, importState: { running: false, folders: [], failures: [] }, deep: { width: 4000, height: 3000 } };
  window.__TAURI__ = { core: { convertFileSrc: () => "/photo/", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["photos"], settings: {} });
    // links are on; what is made is kept in window.__made
    if (name === "org") return Promise.resolve([]);
    if (name === "links") {
      if (args.action.do === "on") return Promise.resolve({ on: true, any: false });
      if (args.action.do === "make") (window.__made ??= []).push(args.action);
      return Promise.resolve({ made: "l1", links: [{ id: "l1", app: "photos", from: args.action.from ?? window.__made?.at(-1).from, title: "Trip", takes: !String((args.action.from ?? window.__made?.at(-1).from)[0]).startsWith("photo/"), state: "sending", address: "https://links.example/#x", until: 0, size: 5, items: 1 }] });
    }
    if (name !== "photos") return new Promise(() => {});
    const { do: what, month: m } = args.action;
    return Promise.resolve(what === "month" ? month(m) : what === "guestPicture" ? square() : answers[what] ?? { ok: true });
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
  await p.until("document.querySelector('.ph-shared-stage')", "its photo");
  const highs = await p.run(`[100, 700, 1500].map((h) => {
    const stage = document.querySelector(".ph-shared-stage"), v = Object.assign(document.createElement("video"), { style: "max-width: none; max-height: none; width: 200px; height: " + h + "px" });
    stage.replaceChildren(v);
    return Math.round(stage.getBoundingClientRect().height);
  })`);
  hold(highs[0] > 200 && highs.every((h) => h === highs[0]), `a shared video's place is as high as the window lets it be: ${highs}`);
  // turned before its size is known, it takes no room; then it is fitted at once
  const turned = await p.run(`import("./screens/photos/viewer.js").then(async ({ fitTurned }) => {
    const stage = document.querySelector(".ph-shared-stage"), at = () => { const b = v.getBoundingClientRect(); return [Math.round(b.width), Math.round(b.height)]; };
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
    const stage = document.querySelector(".ph-shared-stage"), page = document.querySelector("#view"), spilled = [], box = stage.getBoundingClientRect;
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
// what others added by an album's link, on a phone and a computer: all of it
// can be looked through, and the answers stay in the window
for (const [width, height] of [[390, 844], [1000, 700]]) {
  const p = await page(b, { width, height, coarse: width < 500, script: APP }), where = `added by link at ${width}x${height}`;
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await go(p, "photoShared", { album: "a1" });
  await p.until("document.querySelector('.ph-guests')?.getBoundingClientRect().width > 0", `${where}: the button`);
  hold((await p.run("document.querySelector('.ph-guests').textContent")).includes("30 photos to approve"), `${where}: it says how many`);
  await p.run("document.querySelector('.ph-guests').click()");
  await p.until("document.querySelectorAll('.ph-guests-popup .ph-sq img').length === 29", `${where}: the pictures`);
  const at = await p.run(`(() => { const box = (s) => document.querySelector(s).getBoundingClientRect(), g = document.querySelector(".ph-guests-popup .ph-sq-grid"), one = box(".ph-guests-popup .ph-sq");
    return { foot: box(".ph-guests-popup .c-popup-foot").bottom, right: box(".ph-guests-popup").right, wide: document.documentElement.scrollWidth, square: Math.abs(one.width - one.height), scrolls: g.scrollHeight > g.clientHeight, first: box(".ph-guests-popup .ph-sq").width }; })()`);
  hold(at.foot <= height && at.right <= width && at.wide <= width, `${where}: the answers are in the window: ${JSON.stringify(at)}`);
  hold(at.square < 2 && at.first > 80 && at.scrolls, `${where}: squares that scroll: ${JSON.stringify(at)}`);
  if (pictures) { await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `guests-${width}.png`), await p.shot()); }
  await p.close();
}
// a link is made where the photo or the album is, on a phone as on a computer:
// its button lies in the window, is large enough to hit, and its options open
for (const [width, height] of [[390, 844], [1000, 700]]) {
  for (const [screen, params, press, from] of [
    ["photoShared", { album: "a1" }, ["Copy link"], "shared/a1"],
    ["photoAlbum", { album: "b1" }, ["Share"], "album/b1"],
    ["photo", { id: (202512).toString(16).padStart(32, "0") + "0".repeat(32), view: "timeline" }, ["Copy link"], "photo/"],
  ]) {
    const p = await page(b, { width, height, coarse: width < 500, script: APP }), where = `a link from ${screen} at ${width}x${height}`;
    await p.open(site.url);
    await p.until("document.querySelector('.home-page .app')", "Home");
    await go(p, screen, params);
    for (const label of press) {
      const find = `[...document.querySelectorAll("c-button, c-iconbutton, button")].find((b) => [b.label, b.ariaLabel, b.title, b.textContent.trim()].includes(${JSON.stringify(label)}) && b.getBoundingClientRect().width > 0)`;
      await p.until(find, `${where}: ${label}`);
      await p.rest();
      const at = await p.run(`(() => { const r = (${find}).getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2, left: r.left, right: r.right, top: r.top, bottom: r.bottom }; })()`);
      hold(at.left >= 0 && at.right <= width && at.top >= 0 && at.bottom <= height, `${where}: ${label} is in the window: ${JSON.stringify(at)}`);
      hold(at.right - at.left >= 28 && at.bottom - at.top >= 28, `${where}: ${label} can be hit: ${JSON.stringify(at)}`);
      await p.click(at.x, at.y);
    }
    await p.until("document.querySelector('.c-popup .lk-adds')", `${where}: its options`);
    const made = await p.run("window.__made");
    hold(made?.length === 1 && made[0].app === "photos" && made[0].from.length === 1 && made[0].from[0].startsWith(from), `${where}: ${JSON.stringify(made)}`);
    const said = await p.run("document.querySelector('.c-popup').innerText");
    hold(said.includes("Others may add photos") === !from.startsWith("photo") && !said.includes("Others may add files"), `${where}: others may add to an album alone: ${said}`);
    const box = await p.run("(() => { const r = document.querySelector('.c-popup').getBoundingClientRect(); return [r.left, r.right, r.bottom, document.documentElement.scrollWidth]; })()");
    hold(box[0] >= 0 && box[1] <= width && box[2] <= height && box[3] <= width, `${where}: its options are in the window: ${box}`);
    if (pictures) { await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `link-${screen}-${width}.png`), await p.shot()); }
    await p.close();
  }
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
// the last album scrolls clear of Monty's corner: the page is as high as what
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
    return [grid.getBoundingClientRect().bottom, innerHeight - 84];
  })()`);
  hold(end <= clear + 1, `albums at ${width}x${height}: the last ends at ${Math.round(end)}, Monty begins at ${clear}`);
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
await b.close();
site.close();
if (failed.length) { console.error(`${failed.length} of Photos' checks failed`); process.exit(1); }
console.log("Photos shows its photos in narrow and wide windows, and an open one fills a window made wide");
