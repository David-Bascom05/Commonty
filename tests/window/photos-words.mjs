// The text read in a photo, taken and used in a real window
// (docs/design/photos-text.md): it lies on the letters of the picture, is
// taken as in any text, and what fits it is said whole before it is done.
//   node photos-words.mjs <app/web> <chromium> [folder for pictures]
// The app's own pages with a made-up device (photos-device.mjs) whose first
// photo is a made-up receipt; nothing is asked of any network.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";
import { DEVICE } from "./photos-device.mjs";

const [web, chromium, pictures] = process.argv.slice(2);
const failed = [];
const hold = (ok, what) => { if (!ok) { failed.push(what); console.error(`NOT SO: ${what}`); } };
const LINES = [
  { text: "Harbour Café", size: 0.07 },
  { text: "12 Pier Road, Boston, MA 02110", size: 0.034, fits: [{ kind: "address", from: 0, to: 30, value: "12 Pier Road, Boston, MA 02110" }] },
  { text: "Tel. +1 555 010 4477", size: 0.034, fits: [{ kind: "phone", from: 5, to: 20, value: "+15550104477" }] },
  { text: "www.harbour.example/menu", size: 0.034, fits: [{ kind: "link", from: 0, to: 24, value: "https://www.harbour.example/menu" }] },
  { text: "Table for 4 on 14 March 2027, 18:30", size: 0.034, fits: [{ kind: "date", from: 15, to: 35, value: "2027-03-14T18:30" }] },
  { text: "Write to ann@harbour.example", size: 0.034, turn: -0.06, fits: [{ kind: "mail", from: 9, to: 28, value: "ann@harbour.example" }] },
  { text: "Total 42.50", size: 0.06 },
];
// what the made-up device adds: the receipt as the first photo's picture,
// and its lines as the reader gives them, measured as they are drawn
const RECEIPT = `(${(lines) => {
  const dev = window.__dev, W = 4000, H = 3000, id = dev.all[0].id;
  const g = new OffscreenCanvas(10, 10).getContext("2d");
  let y = 0.12;
  const placed = lines.map((l) => {
    const high = l.size * 1.25, font = `${l.size * H}px Georgia, serif`;
    g.font = font;
    const letters = Array.from(l.text), long = g.measureText(l.text).width, t = l.turn ?? 0;
    const at = (x, v) => [0.28 + (x * Math.cos(t) - v * Math.sin(t)) / W, y + (x * Math.sin(t) + v * Math.cos(t)) / H];
    const one = { text: l.text, font, x: 0.28 * W, y: y * H, turn: t, high: high * H,
      at: [at(0, 0), at(long, 0), at(long, high * H), at(0, high * H)], ends: letters.map((_, i) => g.measureText(letters.slice(0, i + 1).join("")).width / long), fits: l.fits ?? [], sure: 0.98, found: false };
    y += high + 0.045;
    return one;
  });
  const core = window.__TAURI__.core, before = core.invoke;
  dev.opened = [];
  core.invoke = async (name, args) => {
    if (name === "open_fit") { dev.opened.push(args.asked); return { ok: true }; }
    if (name !== "photos" || args.action.do !== "words") return before(name, args);
    if (args.action.ids) return { said: args.action.ids.includes(id) ? { [id]: "Write to ann@harbour.example" } : {} };
    if (args.action.id !== id) return { lines: null };
    const typed = (args.action.find ?? "").toLowerCase();
    return { lines: placed.map(({ text, at, ends, fits, sure }) => ({ text, at, ends, fits, sure, found: Boolean(typed) && text.toLowerCase().includes(typed) })) };
  };
  const src = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, "src");
  Object.defineProperty(HTMLImageElement.prototype, "src", { ...src, set(url) {
    const m = /\/v\/(\d+)x(\d+)\//.exec(url);
    if (!m || !url.includes(id)) return src.set.call(this, url);
    const k = Math.min(m[1] / W, m[2] / H), c = document.createElement("canvas");
    c.width = Math.round(W * k); c.height = Math.round(H * k);
    const d = c.getContext("2d");
    d.scale(k, k);
    d.fillStyle = "#6b5a48"; d.fillRect(0, 0, W, H);
    d.fillStyle = "#fbf8f0"; d.fillRect(W * 0.24, 60, W * 0.52, H - 120);
    d.fillStyle = "#26221e"; d.textBaseline = "middle";
    for (const l of placed) { d.save(); d.translate(l.x, l.y); d.rotate(l.turn); d.font = l.font; d.fillText(l.text, 0, l.high / 2); d.restore(); }
    src.set.call(this, c.toDataURL("image/png"));
  } });
  Object.defineProperty(navigator, "clipboard", { value: { writeText: async (t) => { dev.copied = t; } } });
}})(${JSON.stringify(LINES)});`;

const site = await serve(web), b = await browser(chromium);
const WIDE = { width: 1280, height: 800 }, PHONE = { width: 390, height: 844, coarse: true };
const go = (p, name, params) => p.run(`window.__went = import("./app.js").then((m) => m.go(${JSON.stringify(name)}, ${JSON.stringify(params)}))`);
for (const size of [WIDE, PHONE]) {
  const p = await page(b, { ...size, script: `${DEVICE({ photos: 60, years: 1 })}${RECEIPT}` });
  const picture = async (name) => { if (!pictures) return; await p.rest(); await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `words-${name}-${size.width}.png`), await p.shot()); };
  const settles = async (what, why) => { try { await p.until(what, why); return true; } catch { hold(false, `${why} (${size.width})`); return false; } };
  const button = (label) => `[...document.querySelectorAll('button')].find((x) => (x.ariaLabel || x.textContent.trim()) === ${JSON.stringify(label)} && x.offsetParent)`;
  const fit = (word) => `[...document.querySelectorAll('.rt-fit')].find((x) => x.textContent.includes(${JSON.stringify(word)}))`;
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await p.run("window.__dev.ready.then(() => 0)");
  await go(p, "photos", { view: "timeline" });
  await p.until("document.querySelectorAll('.ph-tile canvas').length > 3", "the tiles");
  await p.run("document.querySelector('.ph-tile').click()");
  await settles("document.querySelectorAll('.rt-line').length === 7", "the lines lie over the photo");
  // on the letters: each line where it was read, a word as wide as it is there
  const off = await p.run(`(() => { const box = document.querySelector('.ph-pic').getBoundingClientRect(); const r = [...document.querySelectorAll('.rt-fit')].find((x) => x.textContent.includes('4477')).getBoundingClientRect(), l = document.querySelectorAll('.rt-line')[2].getBoundingClientRect();
    return [(l.left - box.left) / box.width - 0.28, (r.right - l.right) / box.width]; })()`);
  hold(Math.abs(off[0]) < 0.004 && Math.abs(off[1]) < 0.01, `a number stands where the photo has it, ${off}`);
  hold(await p.run("document.querySelectorAll('.rt-line.found').length") === 0, "nothing is marked that nobody searched");
  await picture("there");
  // all of it, from the bar
  await p.run(`(${button("Select the text")} ?? ${button("More")})?.click()`);
  if (!await p.run("Boolean(document.querySelector('.rt-over.on'))")) { await p.rest(); await p.run(`${button("Select the text")}?.click()`); }
  await settles(`document.querySelector('.rt-over.on') && ${button("Copy")}`, "all of the text is taken");
  await picture("all");
  await p.run(`${button("Copy")}.click()`);
  await settles(`window.__dev.copied?.split("\\n").length === 7 && window.__dev.copied.startsWith("Harbour Café\\n12 Pier")`, "copied line by line");
  // a link shows its whole address, and nothing is opened before it is pressed
  await p.run(`getSelection().removeAllRanges(); ${fit("www.")}.click()`);
  await settles("document.querySelector('.c-menu .group')?.textContent === 'https://www.harbour.example/menu'", "a link says where it goes");
  hold(await p.run("window.__dev.opened.length") === 0, "nothing is opened by itself");
  await picture("link");
  await p.run("[...document.querySelectorAll('.c-menu button')].find((x) => x.textContent.includes('Open')).click()");
  await settles("window.__dev.opened[0]?.value === 'https://www.harbour.example/menu'", "pressed, it opens");
  await p.run(`${fit("March")}.click()`);
  await settles("document.querySelector('.c-menu')?.textContent.includes('Save as an event') && document.querySelector('.c-menu .group').textContent.includes('14')", "a date is said whole, and can be an event");
  await picture("date");
  await p.key("Escape");
  hold(await p.run("Boolean(document.querySelector('.ph-viewer'))"), "Escape closed the menu and not the photo");
  if (!size.coarse) {
    // pressed and drawn over, as in any text; the photo does not move under it
    const at = await p.run("(() => { const r = document.querySelectorAll('.rt-line')[0].getBoundingClientRect(), e = document.querySelectorAll('.rt-line')[1].getBoundingClientRect(); return [r.left + 2, r.top + r.height / 2, e.right - 2, e.top + e.height / 2]; })()");
    const box = "JSON.stringify(document.querySelector('.ph-pic').getBoundingClientRect())", was = await p.run(box);
    const mouse = (type, x, y) => p.send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1 });
    await p.move(at[0], at[1]);
    await mouse("mousePressed", at[0], at[1]);
    await mouse("mouseMoved", (at[0] + at[2]) / 2, (at[1] + at[3]) / 2);
    await mouse("mouseMoved", at[2], at[3]);
    await mouse("mouseReleased", at[2], at[3]);
    await settles(`${button("Copy")} && ${button("Show on OpenStreetMap")}`, "drawn over, it is taken, with what fits the address in it");
    hold(await p.run(box) === was, "the photo stays where it is while its text is taken");
    await picture("drag");
    await p.run(`window.__dev.copied = null; ${button("Copy")}.click()`);
    await settles("window.__dev.copied?.startsWith('Harbour Café\\n12 Pier Road')", "both lines are copied");
  }
  // the next photo has none
  await p.run("getSelection().removeAllRanges()");
  await p.key("ArrowRight");
  await settles("!document.querySelector('.rt-line')", "another photo has not this one's text");
  // found by the search, its line is marked
  await p.run(`window.__dev.searches.harbour = (e) => e.id === window.__dev.all[0].id`);
  await go(p, "photos", { view: "search/harbour" });
  await settles("document.querySelectorAll('.ph-tile canvas').length === 1", "the search finds it");
  await settles("document.querySelector('.ph-tile').dataset.says === '… ann@harbour.example'", "and says by which line");
  await picture("tile");
  await p.run("document.querySelector('.ph-tile').click()");
  await settles("document.querySelectorAll('.rt-line.found').length === 3", "the lines that the search found are marked");
  await picture("found");
  await p.close();
}
b.close?.();
site.close();
if (failed.length) { console.error(`${failed.length} not so`); process.exit(1); }
console.log("the text in a photo: all as it should be");
