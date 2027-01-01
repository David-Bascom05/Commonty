// Live Photos in a real window, wide and on a phone: one tile each, whose film
// plays under the mouse, while held and with its button, and leaves the
// picture as it is when it can't be played.
//   node photos-live.mjs <app/web> <chromium> [folder for pictures]
// The app's own pages with made-up answers (corner.mjs); nothing is asked of
// any network.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

// made with ffmpeg: a second of a blue square that crosses orange, VP9 and Opus in MP4
const FILM = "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";
const APP = `(() => {
  const all = Array.from({ length: 12 }, (_, k) => ({ id: (k + 1).toString(16).padStart(64, "0"), taken: Date.parse("2024-06-14T09:00:00Z") / 1000 - k * 86400, offset: 120, sure: 0, w: 4000, h: 3000, media: 0, flags: 0, duration: 0, tile: true, ...(k < 2 ? { film: { effect: null, trim: null, sound: true } } : {}) }));
  const dev = (window.__dev = { all, films: [], live: true });
  const answers = {
    session: () => ({ token: "t" }), summary: () => [{ month: 202406, count: all.length }], importState: () => ({ running: false, folders: [], failures: [] }), addedLater: () => [], shot: () => ({}), deep: () => ({ width: 4000, height: 3000 }),
    open: () => ({ token: "t", summary: answers.summary(), first: { month: 202406, entries: all }, suggest: [] }), month: () => all,
    switches: () => [{ key: "live", name: "Live Photos play by themselves", of: null, on: dev.live }],
    details: (a) => ({ ...all.find((x) => x.id === a.id), offset_minutes: 120, name: "IMG_1.HEIC", bytes: 8300000, width: 4000, height: 3000 }),
    moment: (a) => { dev.moment = a; return { id: "ab" }; },
    motion: (a) => { dev.set = a.set; return a.set; },
    download: (a) => { dev.saved = a.what; dev.asked = a; return { saved: true }; },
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

  // a GIF, its pictures drawn here
  await press("Save as");
  await p.until(`Boolean(${button("GIF")})`, "its menu" + at);
  await wait(300);
  await press("GIF");
  await settles("window.__dev.saved === 'gif' && window.__dev.asked.frames.length > 8", "its pictures go out as a GIF");
  hold(await p.run("new Set(window.__dev.asked.frames).size > 4"), `and they are not one picture over and over${at}`);

  // another moment of it, and all of it in one picture
  const shade = "(async () => { const i = new Image(); i.src = 'data:image/jpeg;base64,' + window.__dev.moment.picture; await i.decode(); const c = document.createElement('canvas'); [c.width, c.height] = [i.naturalWidth, i.naturalHeight]; const g = c.getContext('2d'); g.drawImage(i, 0, 0); const at = (x) => [...g.getImageData(x, 60, 1, 1).data.slice(0, 3)]; return JSON.stringify([c.width, at(5), at(20), at(75), at(155)]); })()";
  const blue = ([r, , b]) => b > r + 60, orange = ([r, , b]) => r > b + 60;
  const keep = async (name) => {
    await p.until("document.querySelector('.ph-film-set .see canvas')", "its pictures" + at);
    await picture(name);
    await p.run("window.__dev.moment = null; [...document.querySelectorAll('.c-popup-foot button, .c-popup-foot c-button')].find((x) => x.textContent.trim() === 'Save as a photo').click()");
    await settles("window.__dev.moment && !document.querySelector('.ph-film-set')", `${name} is kept`);
    return JSON.parse(await p.run(shade));
  };
  await press("Another moment");
  await p.until("document.querySelector('.ph-film-set .see canvas')", "its pictures" + at);
  // (the square is at the left where it begins, and has crossed by its end)
  await p.run("(() => { const s = document.querySelector('.ph-film-set c-slider input'); s.value = 0; for (const k of ['input', 'change']) s.dispatchEvent(new Event(k)); })()");
  const begun = await keep("live-moment");
  hold(begun[0] === 160 && blue(begun[2]) && orange(begun[4]), `the moment that was picked, in its whole size${at}: ${JSON.stringify(begun)}`);
  await press("Another moment");
  await p.until("document.querySelector('.ph-film-set .see canvas')", "its pictures" + at);
  await p.run("[...document.querySelectorAll('.ph-film-set [role=tab]')].find((t) => t.textContent === 'Long exposure').click()");
  const drawn = await keep("live-exposure");
  hold(drawn[2][2] > begun[4][2] + 20 && drawn[2][0] > begun[2][0] + 40 && await p.run("window.__dev.moment.at === null"), `what moves is drawn out${at}: ${JSON.stringify(drawn)}`);

  // how it plays: back and forth, its first part cut off
  await press("Film");
  await p.until("document.querySelector('.ph-film-set .ph-moment.on')", "it plays in its dialog" + at);
  await p.run("[...document.querySelectorAll('.ph-film-set [role=tab]')].find((t) => t.textContent === 'Back and forth').click()");
  await p.run("(() => { const s = document.querySelector('.ph-film-set c-slider input'); s.value = 0.4; for (const k of ['input', 'change']) s.dispatchEvent(new Event(k)); })()");
  await settles("document.querySelector('.ph-film-set canvas.ph-moment.on')", "it goes back");
  await picture("live-film");
  await p.run("[...document.querySelectorAll('.c-popup-foot button, .c-popup-foot c-button')].find((x) => x.textContent.trim() === 'Save').click()");
  await settles("window.__dev.set?.effect === 'bounce' && window.__dev.set.trim[0] === 400 && !document.querySelector('.ph-film-set')", "and is saved so");
  await press("Play");
  await settles("document.querySelector('.ph-stage canvas.ph-moment.on')", "the photo plays so");
  await wait(1500);
  hold(await p.run("(() => { const v = document.querySelector('.ph-stage video.ph-moment'); return Boolean(v) && v.currentTime >= 0.35; })()"), `on and on, and from its new start${at}`);
  await press("Play");
  await settles(NONE, "until it is stopped");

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
