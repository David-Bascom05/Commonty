// Photos' dates and places in a real window, wide and on a phone: headings no
// surer than what is known, and one photo's and many photos' dates and places
// corrected and undone.
//   node photos-dates.mjs <app/web> <chromium> [folder for pictures]
// The app's own pages with made-up answers (corner.mjs); nothing is asked of
// any network.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

const APP = `(() => {
  const all = Array.from({ length: 24 }, (_, k) => ({ id: (k + 1).toString(16).padStart(64, "0"), taken: Date.parse("2024-06-14T09:00:00Z") / 1000 - k * 86400 * 2, offset: 120, sure: 0 }));
  all.push({ id: "a".padStart(64, "9"), taken: Date.parse("1974-01-01T00:00:00Z") / 1000, offset: 0, sure: 5 }, { id: "b".padStart(64, "9"), taken: Date.parse("1990-01-01T00:00:00Z") / 1000, offset: 0, sure: 6 });
  const file = new Map(all.map((e) => [e.id, { ...e }]));
  const dev = (window.__dev = { all, asked: [], undo: null });
  const head = (e) => { const d = new Date((e.taken + e.offset * 60) * 1000), y = d.getUTCFullYear() * 100; return e.sure === 6 ? y + 50 : e.sure >= 4 ? y : y + d.getUTCMonth() + 1; };
  const given = (e) => ({ ...e, w: 4000, h: 3000, media: 0, flags: 0, duration: 0, tile: true });
  const sorted = () => [...all].sort((a, b) => b.taken - a.taken);
  const summary = () => { const m = new Map(); for (const e of sorted()) m.set(head(e), (m.get(head(e)) ?? 0) + 1); return [...m].map(([month, count]) => ({ month, count })); };
  const month = (m) => sorted().filter((e) => head(e) === m).map(given);
  const said = (e) => ({ taken: e.taken, offset: e.offset, sure: e.sure, words: e.sure === 5 ? "about " + new Date(e.taken * 1000).getUTCFullYear() : new Date((e.taken + e.offset * 60) * 1000).toISOString().slice(0, 16).replace("T", " ") });
  const some = (a) => all.filter((e) => a.ids.includes(e.id)).sort((x, y) => x.taken - y.taken);
  // a few of the ways the device reads a date
  const made = (e, c, first) => {
    if (c.place !== undefined) return { ...e, place: c.place };
    if (c.right) return { ...e, right: true };
    if (c.proposed) return e.says ? { ...e, ...e.says, right: true } : e;
    if (c.fileDate) return { ...file.get(e.id) };
    if (c.zone !== undefined) return { ...e, offset: c.zone };
    if (c.shift !== undefined) return { ...e, taken: e.taken + c.shift };
    const t = c.date ?? c.first, about = /^about (\\d{4})$/.exec(t), at = Date.parse(t.replace(" ", "T") + (t.includes(":") ? "Z" : "")) / 1000;
    if (about) return { ...e, taken: Date.parse(about[1] + "-01-01T00:00:00Z") / 1000, offset: 0, sure: 5 };
    if (!at) throw new Error("Write it like 14 June 1974, June 1974, summer 1974, about 1974 or the 90s");
    return c.date ? { ...e, taken: at - e.offset * 60, sure: 0 } : { ...e, taken: e.taken + at - first.offset * 60 - first.taken };
  };
  const answers = {
    session: () => ({ token: "t" }), summary, importState: () => ({ running: false, folders: [], failures: [] }), addedLater: () => [], shot: () => ({}), deep: () => ({ width: 4000, height: 3000 }),
    open: () => { const s = summary(); return { token: "t", summary: s, first: { month: s[0].month, entries: month(s[0].month) }, suggest: [] }; },
    month: (a) => month(a.month),
    details: (a) => { const e = all.find((x) => x.id === a.id); return { ...given(e), offset_minutes: e.offset, name: "IMG_1.JPG", camera: "NIKON Z 50", bytes: 8300000, width: 4000, height: 3000, near: e.place ? "Hallstatt" : null, inFile: e.taken === file.get(e.id).taken ? null : { ...given(file.get(e.id)), place: null, copy: true } }; },
    download: () => ({ saved: true }),
    places: () => [], albums: () => [], sharedList: () => [], mapStatus: () => ({ planet: false }),
    towns: (a) => [["Hallstatt", "Upper Austria, Austria", 47.56, 13.65], ["Halle (Saale)", "Saxony-Anhalt, Germany", 51.48, 11.97], ["Hauptstraße 12", "Halle (Saale), Saxony-Anhalt, Germany", 51.49, 11.98]].filter(([n]) => n.toLowerCase().startsWith(a.text.toLowerCase())).map(([name, of, lat, lon]) => ({ name, of, lat, lon })),
    datesPlan: (a) => { const l = some(a), to = l.map((e) => made(e, a.change, l[0])), same = l.filter((e, i) => e.taken === to[i].taken && e.sure === to[i].sure && e.offset === to[i].offset && e.place === to[i].place).length;
      const near = (p) => p && { ...p, near: Math.abs(p.lat - 47.5) < 0.2 ? "Hallstatt" : null };
      const row = (i) => ({ id: l[i].id, tile: true, was: said(l[i]), to: said(to[i]), wasPlace: near(l[i].place) ?? null, toPlace: near(to[i].place) ?? null });
      return { count: l.length - same, same, corrected: l.filter((e) => e.taken !== file.get(e.id).taken).length, placed: l.filter((e) => e.place).length, first: row(0), last: row(l.length - 1) }; },
    datesSet: (a) => { const l = some(a), first = { ...l[0] }; dev.undo = l.map((e) => [e, { ...e }]); for (const e of l) Object.assign(e, made(e, a.change, first)); return { done: l.length, undo: 1, failed: null }; },
    datesDoubted: (a) => {
      const kinds = [...new Set(all.filter((e) => e.why && !e.right).map((e) => e.why))].map((why) => {
        const of = all.filter((e) => e.why === why && !e.right), row = (e) => ({ id: e.id, name: e.name, tile: true, was: said(e), to: e.says ? said({ ...e, ...e.says }) : null, by: e.says ? "name" : null });
        return { why, ids: of.map((e) => e.id), proposed: of.filter((e) => e.says).map((e) => e.id), rows: of.slice(a.from ?? 0, (a.from ?? 0) + 3).map(row) };
      });
      return a.rows ? { count: kinds.reduce((n, k) => n + k.ids.length, 0), kinds } : { count: kinds.reduce((n, k) => n + k.ids.length, 0) };
    },
    datesUndo: () => { for (const [e, was] of dev.undo) Object.assign(e, { right: false }, was); return { back: dev.undo.length, kept: 0 }; },
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "/photo/", invoke: async (name, args) => {
    if (name === "status") return { setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["photos"], settings: {} };
    if (name !== "photos") return new Promise(() => {});
    dev.asked.push(args.action);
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
  // a message stays as under a pointer: on a busy machine its seconds are over before the page is looked at
  new MutationObserver(() => { for (const t of document.querySelectorAll(".c-toast")) t.dispatchEvent(new PointerEvent("pointerenter")); }).observe(document, { childList: true, subtree: true });
  const real = window.fetch;
  // a map without land: what is pressed on it counts here
  window.fetch = async (url, o) => /\\/photo\\/.*\\/[wtf]\\//.test(String(url)) ? new Response(new ArrayBuffer(0)) : String(url).includes("/photo/") ? new Response(await new Promise((done) => drawn(256, 192, of(url)).toBlob(done))) : real(url, o);
})();`;

const [web, chromium, pictures] = process.argv.slice(2);
const failed = [];
const hold = (ok, what) => { if (!ok) { failed.push(what); console.error(`NOT SO: ${what}`); } };
const site = await serve(web), b = await browser(chromium);
const SAY = "document.querySelector('.ph-correct')", HEADS = "[...document.querySelectorAll('.ph-month, .ph-row-head, .ph-sizer > *')].map((x) => x.textContent.trim()).filter(Boolean)";
for (const size of [{ width: 1280, height: 800 }, { width: 390, height: 844, coarse: true }]) {
  const p = await page(b, { ...size, scale: 2, script: APP });
  const at = ` at ${size.width}`;
  const picture = async (name) => { if (!pictures) return; await p.rest(); await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `${name}-${size.width}.png`), await p.shot()); };
  const button = (label) => `[...document.querySelectorAll('button')].filter((x) => (x.ariaLabel || x.textContent.trim()) === ${JSON.stringify(label)} && x.checkVisibility()).at(-1)`;
  // seen to be on and pressed in one go: a preview asked for meanwhile turns it off
  const press = (label) => p.until(`((b) => Boolean(b) && !b.disabled && (b.click(), true))(${button(label)})`, `a button ${label}${at}`);
  // the newest from one to another, by their ids: the grid's rows are used again, and older ones may stand first in the page
  const pick = async (from, to) => {
    await p.run("document.querySelector('.ph-scroll').scrollTop = 0");
    await p.until(`((all) => all.every(Boolean) && (all.forEach((t) => t.click()), true))([...window.__dev.all].sort((a, b) => b.taken - a.taken).slice(${from}, ${to}).map((e) => document.querySelector('.ph-tile[data-id="' + e.id + '"]')))`, `their tiles${at}`);
  };
  const settles = async (what, why) => { try { await p.until(what, why + at); } catch { hold(false, why + at); } };
  const types = (text) => p.run(`(() => { const i = ${SAY}.querySelector('c-field input'); i.value = ${JSON.stringify(text)}; i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  const change = (label) => `[...document.querySelectorAll('.c-popup-foot button')].some((x) => x.textContent.trim() === ${JSON.stringify(label)} && !x.disabled)`;
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await p.run("window.__went = import('./app.js').then((m) => m.go('photos', {}))");
  await p.until("document.querySelectorAll('.ph-tile canvas, .ph-tile img').length > 3", "its tiles");

  // headings: June, May, April 2024, then the nineties, then 1974 and no January
  await p.run("document.querySelector('.ph-scroll').scrollTop = 1e6");
  await settles(`${HEADS}.some((t) => t === "1990s") && ${HEADS}.some((t) => t === "1974")`, "a time known by its year stands under that year");
  hold(!await p.run(`${HEADS}.some((t) => /January/.test(t))`), `and under no January${at}`);
  await picture("dates-headings");
  await p.run("document.querySelector('.ph-scroll').scrollTop = 0");

  // one, from its details: nothing to press until something would change, a
  // date that can't be read is said at the field, and what it becomes is shown
  await settles("document.querySelector('.ph-tile canvas, .ph-tile img')", "the grid again");
  await p.run("document.querySelector('.ph-tile').click()");
  await p.until("document.querySelector('.ph-facts')", "its details");
  await p.run("document.querySelector('.ph-facts').scrollIntoView()");
  await picture("dates-details");
  const details = (row, what) => `[...document.querySelectorAll('.ph-fact')].some((x) => x.firstChild.textContent === ${JSON.stringify(row)} && ${what}.test(x.children[1].textContent))`;
  const inRow = (row) => p.run(`[...document.querySelectorAll('.ph-fact')].find((x) => x.firstChild.textContent === ${JSON.stringify(row)}).querySelector('button').click()`);
  await inRow("Taken");
  await p.until(`${SAY}?.querySelector('.ph-dates-row')`, "the dialog");
  hold(await p.run("[...document.querySelectorAll('.c-popup-foot button')].at(-1).disabled"), `nothing to change at first${at}`);
  await types("the day before");
  await settles(`/Write it like/.test(${SAY}.querySelector('c-field .wrong').textContent)`, "what can't be read is said");
  await types("about 1974");
  await settles(`${change("Change")} && ${SAY}.querySelector('.ph-dates-row .to').textContent === "About 1974"`, "what it becomes is shown before it does");
  await picture("dates-one");
  await press("Change");
  await p.until(`!${SAY}`, "closed");
  await settles("[...document.querySelectorAll('.ph-fact')].some((x) => /Taken.*About 1974/.test(x.textContent))", "the details say it");
  // and what the file has instead, with a copy that says the new; only once corrected
  await settles(details("In the file", "/2024.*no place|2024.*Hallstatt/"), "what the file says is there too");
  await picture("dates-in-file");
  await inRow("In the file");
  await settles("window.__dev.asked.some((a) => a.do === 'download' && a.what === 'corrected')", "the copy is asked for");
  await press("Undo");
  await settles("[...document.querySelectorAll('.ph-fact')].some((x) => /Taken.*2024/.test(x.textContent))", "and Undo has it back");

  // its place: a town looked for, then a press on the map, then none
  const PLACE = "document.querySelector('.ph-places')", town = (text) => p.run(`(() => { const i = ${PLACE}.querySelector('c-field input'); i.value = ${JSON.stringify(text)}; i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  hold(await p.run(details("Place", "/Not known/")), `no place is said to be not known${at}`);
  await inRow("Place");
  await settles(`${PLACE}?.querySelector('.ph-map')?.dataset.drawn`, "the map is drawn");
  await town("nowhere");
  await settles(`/Nothing found/.test(${PLACE}.querySelector('c-field .wrong').textContent)`, "a town that is not known is said");
  await town("hal");
  await settles(`${PLACE}.querySelectorAll('.ph-places-towns button').length === 2`, "the towns that begin so");
  await picture("places-towns");
  await press("Hallstatt, Upper Austria, Austria");
  await settles(`${change("Set place")} && ${PLACE}.querySelector('.ph-places-at').textContent === "Hallstatt, Upper Austria, Austria"`, "it is picked");
  await picture("places-one");
  const middle = await p.run(`(() => { const r = ${PLACE}.querySelector('canvas').getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
  await p.click(...middle);
  await settles(`${PLACE}.querySelector('.ph-places-at').textContent === "Hallstatt" && ${PLACE}.querySelector('c-field input').value === ""`, "a press on the map picks the place there");
  await press("Set place");
  await settles(`!${PLACE} && ${details("Place", "/Near Hallstatt|Hallstatt/")}`, "the details say it");
  await inRow("Place");
  await press("Take the place away");
  await settles(`!${PLACE} && ${details("Place", "/Not known/")}`, "taken away");
  await press("Undo");
  await settles(details("Place", "/Hallstatt/"), "and Undo has it back");

  // three of the grid, moved together by what the first one is said to be
  await p.key("Escape");
  await p.until("document.querySelectorAll('.ph-tile').length > 3", "the grid");
  await press("Select");
  await pick(0, 3);
  await picture("dates-selected");
  await press("More");
  await press("Change date");
  await p.until(`${SAY}?.querySelectorAll('.ph-dates-row').length === 2`, "the first and the last");
  await press("Cancel");
  await settles(`!${SAY} && document.querySelectorAll('.ph-tile.picked').length === 3`, "given up, they stay selected");
  await press("More");
  await press("Change date");
  await p.until(`${SAY}?.querySelectorAll('.ph-dates-row').length === 2`, "and asked for again");
  await types("2019-07-01 10:00");
  await settles(change("Change 3 photos"), "how many change is on the button");
  hold(await p.run(`${SAY}.offsetHeight > 150 && ${SAY}.offsetWidth > 200`), `all of it is seen${at}`);
  await picture("dates-many");
  await p.run("[...document.querySelectorAll('.ph-correct [role=tab]')].at(-1).click()");
  await settles(`${SAY}.querySelector('c-select').checkVisibility() && !${SAY}.querySelector('c-field').checkVisibility()`, "the time zone alone");
  await picture("dates-zone");
  await p.run("document.querySelector('.ph-correct [role=tab]').click()");
  await settles(change("Change 3 photos"), "what was typed is still there");
  await press("Change 3 photos");
  await settles("window.__dev.all.filter((e) => new Date(e.taken * 1000).getUTCFullYear() === 2019).length === 3", "three are changed");
  await p.run("document.querySelector('.ph-scroll').scrollTop = 1e6");
  await settles(`!document.querySelector('.ph-selecting') && ${HEADS}.some((t) => /July 2019/.test(t))`, "the grid shows them there, and nothing is selected");
  await press("Undo");
  await settles("!window.__dev.all.some((e) => new Date(e.taken * 1000).getUTCFullYear() === 2019)", "one step has all three back");
  // and their place
  await p.run("document.querySelector('.ph-scroll').scrollTop = 0");
  await settles("document.querySelectorAll('.ph-tile').length > 3", "the grid once more");
  await press("Select");
  await pick(1, 4);
  await press("More");
  await press("Change place");
  await p.until(PLACE, "the place of three");
  await town("hal");
  await press("Halle (Saale), Saxony-Anhalt, Germany");
  await press("Set on 3 photos");
  await settles(`!${PLACE} && !document.querySelector('.ph-selecting') && window.__dev.all.filter((e) => e.place?.lat === 51.48).length === 3`, "three are there");

  // Check dates: in the menu only while there is something to check, by why,
  // each with what is proposed; nothing changes but by a press
  const MENU = "[...document.querySelectorAll('.ph-nav button')].some((x) => /^Check dates/.test(x.textContent))", LEFT = "window.__dev.all.filter((e) => e.why && !e.right).length", ROWS = "document.querySelectorAll('.ph-doubt-row').length";
  const inCheck = (label) => p.run(`[...document.querySelectorAll('.ph-doubt button')].find((x) => x.textContent.trim() === ${JSON.stringify(label)}).click()`);
  hold(!await p.run(MENU), `no Check dates while every date is believed${at}`);
  await p.run(`window.__dev.all.slice(0, 6).forEach((e, n) => { e.why = n < 5 ? "file" : "future"; e.name = n < 2 ? "IMG-2019070" + (n + 1) + "-WA0001.jpg" : "a" + n + ".jpg"; if (n < 2) e.says = { taken: Date.parse("2019-07-0" + (n + 1) + "T00:00:00Z") / 1000, offset: 0, sure: 1 }; })`);
  await p.run("window.__went = import('./app.js').then((m) => m.go('photoAlbums', {}))");
  await settles(MENU, "it is in the menu");
  await p.run("[...document.querySelectorAll('.ph-nav button')].find((x) => /^Check dates/.test(x.textContent)).click()");
  await settles(`${ROWS} === 4`, "the first few of each kind");
  hold(await p.run("[...document.querySelectorAll('.ph-doubt-row')].every((r) => r.getBoundingClientRect().width > 300 && r.querySelector('.pic').getBoundingClientRect().width === 56)"), `its rows are as wide as the page${at}`);
  await picture("dates-check");
  await inCheck("Show more");
  await settles(`${ROWS} === 6`, "and the rest");
  hold(await p.run(LEFT) === 6, `nothing was changed by looking${at}`);
  await inCheck("Use all 2 found");
  await settles(`${LEFT} === 4 && ${ROWS} === 4 && window.__dev.all.filter((e) => new Date(e.taken * 1000).getUTCFullYear() === 2019).length === 2`, "what the names say is used");
  await press("Undo");
  await settles(`${LEFT} === 6 && ${ROWS} === 6`, "and undone in one step, as far as it was shown");
  await inCheck("All are right");
  await settles(`${LEFT} === 1 && ${ROWS} === 1`, "kept as they are");
  await inCheck("It is right");
  await settles("/Every date looks right/.test(document.querySelector('.ph-doubt').textContent)", "and none is left");
  // a photo opened with nothing but its id, as Check dates opens one: More is there
  await p.run("window.__went = import('./app.js').then((m) => m.go('photo', { id: window.__dev.all[0].id }))");
  await settles("document.querySelector('.ph-view [aria-label=More], .lb [aria-label=More], [aria-label=More]')", "a photo opens by its id alone");
  await p.run("[...document.querySelectorAll('[aria-label=More]')].find((x) => x.offsetWidth).click()");
  await settles("document.querySelector('.c-menu')", "and its More opens before its day is known");
  await p.run("window.__went = import('./app.js').then((m) => m.go('photoAlbums', {}))");
  await settles(`document.querySelector('.ph-albums') && !${MENU}`, "gone from the menu");
  await p.close();
}
await b.close();
await site.close();
if (failed.length) { console.error(`${failed.length} not so`); process.exit(1); }
console.log("Photos' dates: as they should be");
