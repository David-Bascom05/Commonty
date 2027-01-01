// Live Photos in a real window, wide and on a phone: one tile each, whose film
// plays under the mouse, while held and with its button, and leaves the
// picture as it is when it can't be played.
//   node photos-live.mjs <app/web> <chromium> [folder for pictures]
// The app's own pages with made-up answers (corner.mjs); nothing is asked of
// any network.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

// made with ffmpeg: a second of a blue square on orange, VP9 and Opus in MP4
const FILM = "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";
const APP = `(() => {
  const all = Array.from({ length: 12 }, (_, k) => ({ id: (k + 1).toString(16).padStart(64, "0"), taken: Date.parse("2024-06-14T09:00:00Z") / 1000 - k * 86400, offset: 120, sure: 0, w: 4000, h: 3000, media: 0, flags: 0, duration: 0, tile: true, ...(k < 2 ? { film: true } : {}) }));
  const dev = (window.__dev = { all, films: [], live: true });
  const answers = {
    session: () => ({ token: "t" }), summary: () => [{ month: 202406, count: all.length }], importState: () => ({ running: false, folders: [], failures: [] }), addedLater: () => [], shot: () => ({}), deep: () => ({ width: 4000, height: 3000 }),
    open: () => ({ token: "t", summary: answers.summary(), first: { month: 202406, entries: all }, suggest: [] }), month: () => all,
    switches: () => [{ key: "live", name: "Live Photos play by themselves", of: null, on: dev.live }],
    details: (a) => ({ ...all.find((x) => x.id === a.id), offset_minutes: 120, name: "IMG_1.HEIC", bytes: 8300000, width: 4000, height: 3000 }),
    download: (a) => { dev.saved = a.what; return { saved: true }; },
    places: () => [], albums: () => [], sharedList: () => [], mapStatus: () => ({ planet: false }), datesDoubted: () => ({ count: 0 }),
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "/photo/", invoke: async (name, args) => {
    if (name === "status") return { setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["photos"], settings: {} };
    if (name !== "photos") return new Promise(() => {});
    return answers[args.action.do]?.(args.action) ?? { ok: true };
  } } };
  // hills under a sky, of the size asked
  const drawn = (w, h, k) => { const c = document.createElement("canvas"), g = c.getContext("2d"); c.width = w; c.height = h;
    g.fillStyle = "hsl(" + (190 + k * 7 % 50) + " 60% 70%)"; g.fillRect(0, 0, w, h);
    for (let i = 0; i < 3; i++) { g.fillStyle = "hsl(" + (k * 47 + i * 20) % 360 + " 35% " + (46 - i * 12) + "%)"; g.beginPath(); g.moveTo(0, h); for (let x = 0; x <= 12; x++) g.lineTo(x / 12 * w, h * (0.5 + i * 0.15 + 0.07 * Math.sin(x + i + k))); g.lineTo(w, h); g.fill(); }
    return c; };
  const of = (url) => parseInt(String(url).slice(-6).replace(/\\W/g, ""), 16) % 97;
  const src = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, "src");
  Object.defineProperty(HTMLImageElement.prototype, "src", { ...src, set(url) { src.set.call(this, String(url).includes("/photo/") ? drawn(...(String(url).includes("/v/") ? [800, 600] : [256, 192]), of(url)).toDataURL() : url); } });
  const real = window.fetch, film = Uint8Array.from(atob("${FILM}"), (c) => c.charCodeAt(0));
  window.fetch = async (url, o) => {
    const m = /\\/photo\\/t\\/m\\/(\\w+)/.exec(String(url));
    if (m) {
      dev.films.push(m[1]);
      // the second one's file is no film
      const from = Number(/bytes=(\\d+)/.exec(new Headers(o?.headers).get("range"))?.[1] ?? 0), bytes = m[1] === all[1].id ? new Uint8Array(3000).fill(9) : film;
      return new Response(bytes.slice(from), { status: 206, headers: { "content-range": "bytes " + from + "-" + (bytes.length - 1) + "/" + bytes.length } });
    }
    return String(url).includes("/photo/") ? new Response(await new Promise((done) => drawn(256, 192, of(url)).toBlob(done))) : real(url, o);
  };
})();`;

const [web, chromium, pictures] = process.argv.slice(2);
const failed = [];
const hold = (ok, what) => { if (!ok) { failed.push(what); console.error(`NOT SO: ${what}`); } };
const site = await serve(web), b = await browser(chromium);
const PLAYS = "[...document.querySelectorAll('.ph-moment.on')].some((v) => v.currentTime > 0)", NONE = "!document.querySelector('.ph-moment')";
for (const size of [{ width: 1280, height: 800 }, { width: 390, height: 844, coarse: true }]) {
  const p = await page(b, { ...size, scale: 2, script: APP });
  const at = ` at ${size.width}`;
  const picture = async (name) => { if (!pictures) return; await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `${name}-${size.width}.png`), await p.shot()); };
  const button = (label) => `[...document.querySelectorAll('.ph-viewer button, .c-menu button, [role=menuitem], [role=menuitemcheckbox]')].filter((x) => (x.ariaLabel || x.textContent.trim()) === ${JSON.stringify(label)} && x.checkVisibility()).at(-1)`;
  const settles = async (what, why) => { try { await p.until(what, why + at); } catch { hold(false, why + at); } };
  const middle = (of) => p.run(`(() => { const r = ${of}.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
  const wait = (ms) => p.run(`new Promise((done) => setTimeout(done, ${ms}))`);
  // what stands under More on a phone is pressed there
  const press = async (label) => {
    if (!await p.run(`Boolean(${button(label)})`)) { await p.until(`((m) => m && (m.click(), true))(${button("More")})`, "More" + at); }
    await p.until(`Boolean(${button(label)})`, label + at);
    // the person's own click: a window gives sound to no other
    await p.click(...await middle(button(label)));
  };
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await p.run("window.__went = import('./app.js').then((m) => m.go('photos', {}))");
  await p.until("document.querySelectorAll('.ph-tile canvas, .ph-tile img').length > 3", "its tiles");
  const tile = (k) => `document.querySelector('.ph-tile[data-id="' + window.__dev.all[${k}].id + '"]')`;
  await settles("document.querySelectorAll('.ph-film').length === 2", "the two with a film say so");

  if (!size.coarse) {
    const [x, y] = await middle(tile(0));
    await p.move(x, y);
    await settles(PLAYS, "it plays under the mouse");
    hold(await p.run("document.querySelector('.ph-moment').muted"), `without sound${at}`);
    await picture("live-grid");
    await settles(NONE, "and is over by itself");
    await p.move(...await middle(tile(1)));
    await settles("window.__dev.films.includes(window.__dev.all[1].id)", "the next is asked for");
    await settles(`${NONE} && ${tile(1)}.querySelector('canvas, img')`, "one that is no film leaves the picture");
    await p.move(...await middle(tile(4)));
    await wait(500);
    hold(await p.run(NONE), `a picture without a film stays still${at}`);
  }

  await p.run(`${tile(0)}.click()`);
  await p.until("document.querySelector('.ph-stage canvas, .ph-stage img')", "the photo");
  await press("Play");
  await settles(PLAYS, "it plays with its button");
  hold(await p.run("document.querySelector('.ph-moment').muted"), `its sound begins off${at}`);
  hold(await p.run("(() => { const a = document.querySelector('.ph-moment').getBoundingClientRect(), b = document.querySelector('.ph-stage :is(canvas, img)').getBoundingClientRect(); return ['left', 'top', 'width', 'height'].every((k) => Math.abs(a[k] - b[k]) < 1.5); })()"), `the film lies on the picture${at}`);
  await picture("live-viewer");
  await settles(NONE, "the picture again");
  await press("Sound");
  await settles("document.querySelector('.ph-stage canvas, .ph-stage img')", "the photo still");
  await press("Play");
  await settles("document.querySelector('.ph-moment') && !document.querySelector('.ph-moment').muted", "then with sound");
  await settles(NONE, "the picture once more");

  // a part of it saved
  await press("Save as");
  await p.until(`Boolean(${button("Film without sound")})`, "its menu" + at);
  await press("Film without sound");
  await settles("window.__dev.saved === 'quiet'", "its film alone is saved");

  // held: it plays for as long, without sound
  const [x, y] = await middle("document.querySelector('.ph-stage')");
  const touch = (type) => p.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y }] });
  const down = () => (size.coarse ? touch("touchStart") : p.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", clickCount: 1 }));
  const up = () => (size.coarse ? touch("touchEnd") : p.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 }));
  await p.move(x, y);
  await down();
  await settles(PLAYS, "it plays while held");
  hold(await p.run("document.querySelector('.ph-moment')?.muted !== false"), `held, without sound${at}`);
  await up();
  await settles(NONE, "until it is let go");
  hold(await p.run("Boolean(document.querySelector('.ph-stage'))"), `and the photo stays open${at}`);

  // off in Settings: nothing by itself, and its button still plays it
  await p.run("window.__dev.live = false; window.__went = import('./app.js').then((m) => m.go('photos', {}))");
  await p.until(tile(0), "the grid");
  const before = await p.run("window.__dev.films.length");
  if (!size.coarse) { await p.move(...await middle(tile(4))); await p.move(...await middle(tile(0))); await wait(700); }
  await p.run(`${tile(0)}.click()`);
  await p.until("document.querySelector('.ph-stage canvas, .ph-stage img')", "the photo");
  await down();
  await wait(700);
  await up();
  hold(await p.run(`${NONE} && window.__dev.films.length === ${before}`), `off, none is read or played by itself${at}`);
  await press("Play");
  await settles(PLAYS, "its button plays it all the same");
  await p.close();
}
await b.close();
await site.close();
if (failed.length) { console.error(`${failed.length} not so`); process.exit(1); }
console.log("Live Photos: as they should be");
