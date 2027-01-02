// Cover text in a real window (docs/design/photos-markup.md): what there is
// to cover is shown where it stands, and what stays ticked is covered by a
// solid box, wherever the photo was turned since its text was read.
//   node photos-cover.mjs <app/web> <chromium> [folder for pictures]
// The app's own pages with a made-up device (photos-device.mjs) whose first
// photo is a made-up letter; nothing is asked of any network.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";
import { DEVICE } from "./photos-device.mjs";

const [web, chromium, pictures] = process.argv.slice(2);
const failed = [];
const hold = (ok, what) => { if (!ok) { failed.push(what); console.error(`NOT SO: ${what}`); } };
const LETTER = `(${() => {
  const dev = window.__dev, W = 4000, H = 3000, id = dev.all[0].id;
  const g = new OffscreenCanvas(10, 10).getContext("2d");
  const line = (text, y, size, fits = [], turn = 0) => {
    const font = `${size}px Georgia, serif`, letters = Array.from(text);
    g.font = font;
    const long = g.measureText(text).width, at = (x, v) => [(1100 + x * Math.cos(turn) - v * Math.sin(turn)) / W, (y + x * Math.sin(turn) + v * Math.cos(turn)) / H];
    return { text, y, font, turn, high: size, at: [at(0, 0), at(long, 0), at(long, size), at(0, size)], ends: letters.map((_, i) => g.measureText(letters.slice(0, i + 1).join("")).width / long), sure: 0.98, fits };
  };
  const fit = (kind, text, what) => ({ kind, from: text.indexOf(what), to: text.indexOf(what) + what.length, value: what });
  const of = (text, y, size, fits = [], turn = 0) => line(text, y, size, fits.map(([k, w]) => fit(k, text, w)), turn);
  const lines = [of("Green Lane Bank", 380, 190), of("Dear Ann Example,", 760, 110, [["name", "Ann Example"]]), of("your card 4000 1234 5678 9010 is ready.", 1060, 100, [["number", "4000 1234 5678 9010"]]),
    of("We post it to 12 Pier Road, Boston.", 1360, 100, [["address", "12 Pier Road, Boston"]]), of("Call +1 555 010 4477 until 14 March 2027.", 1760, 100, [["phone", "+1 555 010 4477"], ["date", "14 March 2027"]], -0.08)];
  const core = window.__TAURI__.core, before = core.invoke;
  core.invoke = async (name, args) => {
    const a = args?.action;
    if (name !== "photos" || !["words", "edits", "copy"].includes(a.do)) return before(name, args);
    if (a.do === "edits") return { edits: null };
    if (a.do === "copy") { dev.saved = a.recipe; return { id: dev.all[2].id }; }
    dev.read = a.read;
    return a.id === id ? { edit: null, lines: lines.map(({ text, at, ends, sure, fits }) => ({ text, at, ends, sure, fits })) } : { edit: null, lines: [] };
  };
  const src = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, "src");
  Object.defineProperty(HTMLImageElement.prototype, "src", { ...src, set(url) {
    if (!url.includes(id)) return src.set.call(this, url);
    const c = document.createElement("canvas"), d = c.getContext("2d");
    c.width = W / 2; c.height = H / 2;
    d.scale(0.5, 0.5);
    d.fillStyle = "#6b5a48"; d.fillRect(0, 0, W, H);
    d.fillStyle = "#fbf8f0"; d.fillRect(900, 100, 2200, H - 200);
    d.fillStyle = "#26221e"; d.textBaseline = "middle";
    for (const l of lines) { d.save(); d.translate(1100, l.y); d.rotate(l.turn); d.font = l.font; d.fillText(l.text, 0, l.high / 2); d.restore(); }
    src.set.call(this, c.toDataURL("image/png"));
  } });
}})();`;

const site = await serve(web), b = await browser(chromium);
for (const size of [{ width: 1280, height: 800 }, { width: 390, height: 844, coarse: true }]) {
  const p = await page(b, { ...size, script: `${DEVICE({ photos: 60, years: 1 })}${LETTER}` });
  const picture = async (name) => { if (!pictures) return; await p.rest(); await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `cover-${name}-${size.width}.png`), await p.shot()); };
  const settles = async (what, why) => { try { await p.until(what, why); return true; } catch { hold(false, `${why} (${size.width})`); return false; } };
  const button = (label) => `[...document.querySelectorAll('button')].find((x) => (x.ariaLabel || x.textContent.trim()) === ${JSON.stringify(label)} && x.offsetParent)`;
  const open = async (n) => {
    await p.run(`window.__went = import("./app.js").then((m) => m.go("photoEdit", { id: window.__dev.all[${n}].id, view: "timeline" }))`);
    await p.until("document.querySelector('.ph-ed-stage') && [...document.querySelectorAll('.ph-ed-stage img')].some((i) => i.complete && i.naturalWidth)", "the editor");
    await settles(button("Markup"), "the tabs");
    await p.run(`${button("Markup")}.click()`);
    await settles(button("Cover"), "the tools");
    await p.run(`${button("Cover")}.click()`);
  };
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await p.run("window.__dev.ready.then(() => 0)");
  await open(0);
  await settles(button("Cover text"), "it is offered beside Cover");
  hold(await p.run("window.__dev.read") === true, "a photo not read yet is read for it");
  await picture("offer");
  // turned since: the boxes go where the words are now
  await p.run(`${button("Cover text")}.click()`);
  await settles("document.querySelectorAll('.ph-hide.solid').length === 4 && document.querySelectorAll('.ph-hides input:checked').length === 4", "a name, a number, an address and a phone number, all ticked, and no date");
  const inside = await p.run("(() => { const f = document.querySelector('.ph-ed-frame').getBoundingClientRect(); return [...document.querySelectorAll('.ph-hide')].map((x) => { const r = x.getBoundingClientRect(); return [(r.left - f.left) / f.width, (r.top - f.top) / f.height, r.width / f.width, r.height / f.height]; }); })()");
  // the card's number is on the third line, from 1060 to 1160 of 3000
  hold(inside[1][1] < 1060 / 3000 && inside[1][1] + inside[1][3] > 1160 / 3000 && inside[1][3] < 0.06, `a box holds its letters, ${inside[1]}`);
  hold(await p.run("document.querySelector('.ph-hides').textContent.includes('4000 1234 5678 9010')"), "each says what it covers");
  await picture("asked");
  await p.run("[...document.querySelectorAll('.ph-hides input')].at(-1).click()");
  await settles("document.querySelectorAll('.ph-hide.solid').length === 3", "one not ticked is seen through");
  hold(await p.run(`${button("Save")}?.disabled ?? true`), "nothing is on the photo before it is asked for");
  await p.run("[...document.querySelectorAll('.ph-hides button')].find((x) => x.textContent.trim() === 'Cover').click()");
  await settles("!document.querySelector('.ph-hides') && !document.querySelector('.ph-hide')", "the list goes");
  await picture("covered");
  await p.run(`${button("Undo")}.click()`);
  await settles(`${button("Undo")}.disabled`, "all of it is one step to undo");
  await p.run(`${button("Redo")}.click()`);
  await settles(`${button("Save")} && !${button("Save")}.disabled`, "and back");
  await p.run(`${button("Save")}.click()`);
  await settles("window.__dev.saved", "saved");
  const marks = await p.run("window.__dev.saved?.markup");
  hold(marks?.length === 3 && marks.every((m) => m.kind === "cover" && m.color === "#1B2420" && m.rect.w > 0.05), `three solid covers, ${JSON.stringify(marks)}`);
  await p.close();
  // a photo without text offers nothing
  const q = await page(b, { ...size, script: `${DEVICE({ photos: 60, years: 1 })}${LETTER}` });
  await q.open(site.url);
  await q.until("document.querySelector('.home-page .app')", "Home");
  await q.run(`window.__went = import("./app.js").then((m) => m.go("photoEdit", { id: window.__dev.all[1].id, view: "timeline" }))`);
  await q.until(button("Markup"), "the editor of another");
  await q.run(`${button("Markup")}.click()`);
  await q.until(button("Cover"), "its tools");
  await q.run(`${button("Cover")}.click()`);
  await q.until("window.__dev.read === true", "it was asked");
  await q.rest();
  hold(!await q.run(`Boolean(${button("Cover text")})`), "a photo without text offers nothing");
  await q.close();
}
b.close?.();
site.close();
if (failed.length) { console.error(`${failed.length} not so`); process.exit(1); }
console.log("Cover text: all as it should be");
