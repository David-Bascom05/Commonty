// The text in a picture that is open in any app, and in a scanned page
// (docs/design/photos-text.md), in a real window on a desktop and a phone: it
// lies on the picture's letters and moves with it, is taken and translated in
// its place, and what reads is fetched at a press alone.
//   node reading.mjs <app/web> <chromium> [folder for pictures]
// The app's own page with made-up answers (corner.mjs) and a made-up letter;
// nothing is asked of any network.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

// a letter drawn in the window itself: W by H, its lines where they are drawn
const LETTER = ["Gemeente Zuidwijk", "Kerkplein 4, 3011 AB Zuidwijk", "Uw afspraak is op dinsdag.", "Neem uw paspoort mee.", "Bel 010 555 0144"];
const APP = `(() => {
  const W = 1200, H = 1600, LINES = ${JSON.stringify(LETTER)};
  const c = Object.assign(document.createElement("canvas"), { width: W, height: H }), g = c.getContext("2d");
  g.fillStyle = "#fbf9f2"; g.fillRect(0, 0, W, H); g.fillStyle = "#222"; g.textBaseline = "middle";
  const lines = LINES.map((text, i) => {
    const size = i ? 44 : 68, x = 130, y = 180 + i * 130, high = size * 1.25;
    g.font = size + "px Georgia, serif";
    g.fillText(text, x, y + high / 2);
    const long = g.measureText(text).width, at = [[x, y], [x + long, y], [x + long, y + high], [x, y + high]].map(([a, b]) => [a / W, b / H]);
    return { text, at, ends: Array.from(text, (_, n) => g.measureText(text.slice(0, n + 1)).width / long), sure: 0.97, fits: i === 4 ? [{ kind: "phone", from: 4, to: 16, value: "0105550144" }] : [] };
  });
  const PNG = c.toDataURL("image/png"), bytes = Uint8Array.from(atob(PNG.split(",")[1]), (x) => x.charCodeAt(0));
  window.__asked = []; window.__here ??= true; window.__can ??= true; window.__soon ??= 0; window.__opened = [];
  const real = window.fetch;
  window.fetch = async (url, o) => (String(url).startsWith("x://") ? new Response(bytes, { headers: { "content-range": "bytes 0-" + (bytes.length - 1) + "/" + bytes.length } }) : real(url, o));
  const src = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, "src");
  Object.defineProperty(HTMLImageElement.prototype, "src", { ...src, set(u) { src.set.call(this, String(u).startsWith("x://") ? PNG : u); } });
  Object.defineProperty(navigator, "clipboard", { value: { writeText: async (t) => { window.__copied = t; } } });
  const THINGS = ["letter.png", "scan.pdf", "words.pdf", "blank.jpg"].map((name) => ({ name, size: 9000, time: 1798800000 }));
  const tr = { out: [] };
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", mailDomain: "commonty.org", account: { username: "ann", ways: [] }, apps: ["mail", "files"], settings: { reads: "en", idleMinutes: 15 }, signIn: [], version: "1" }),
    files: (a) => (a.do === "list" ? { token: "t", things: THINGS, folders: [] } : null),
    open_pdf: (_, a) => (a.name === "scan.pdf" ? 1 : 2),
    pdf: (a) => ({ info: { pages: [{ w: 595, h: 793 }, { w: 595, h: 793 }], title: "" }, links: { links: [] }, contents: { contents: [] }, text: { lines: a.session === 2 ? [{ text: "its own words", box: [60, 60, 300, 80] }] : [] }, marks: { marks: [] }, form: { fields: [] } })[a.do] ?? null,
    reading: (a) => {
      if (a.do === "able") return { can: window.__can, here: window.__here };
      if (a.do === "stop") return null;
      if (!window.__here && !a.asked) return { lines: null };
      if (!window.__here && window.__soon-- > 0) return { lines: null, soon: true };
      window.__here = true;
      return { lines: window.__blank ? [] : lines };
    },
    open_fit: (_, a) => { window.__opened.push(a.asked); return {}; },
    translation: (a) => {
      if (a.do === "able") return { can: true, to: "en", tongues: [["en", "English", "English"], ["nl", "Nederlands", "Dutch"]], files: {} };
      if (a.do === "ask") { tr.out = a.lines.map((l) => "English for: " + l); return { id: 1, from: "nl", to: "en", same: false, at: 0, lines: tr.out, working: false, error: null, files: null }; }
      return null;
    },
  };
  window.__TAURI__ = { event: { listen: () => Promise.resolve(() => {}) }, core: { convertFileSrc: () => "x://localhost/", invoke: (name, args) => {
    window.__asked.push(name + "." + (args?.action?.do ?? ""));
    if (name === "reading") window.__last = args.action;
    try { const r = answers[name]?.(args?.action ?? {}, args); return r === undefined ? new Promise(() => {}) : Promise.resolve(structuredClone(r)); } catch (e) { return Promise.reject(e); }
  } } };
})();`;

const [web, chromium, pictures] = process.argv.slice(2);
const failed = [];
let held = 0;
const hold = (ok, what, got) => { if (ok) { held++; return; } failed.push(what); console.error(`NOT SO: ${what}${got === undefined ? "" : `: ${JSON.stringify(got)}`}`); };
const site = await serve(web), b = await browser(chromium);
const button = (label) => `[...document.querySelectorAll('button')].find((x) => (x.ariaLabel || x.textContent.trim()) === ${JSON.stringify(label)} && x.checkVisibility())`;

for (const size of [{ width: 1280, height: 800 }, { width: 390, height: 844, coarse: true }]) {
  const at = size.width;
  const shot = async (p, name) => { if (pictures) { await p.rest(); await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `reading-${name}-${at}.png`), await p.shot()); } };
  const settles = async (p, what, why) => { try { await p.until(what, why); held++; return true; } catch { hold(false, `${why} (${at})`, await p.run("[document.querySelector('.fv')?.innerText.slice(0, 200), window.__asked.slice(-12)]")); return false; } };
  const open = async (name, script = "") => {
    const p = await page(b, { ...size, still: true, script: `${script};${APP}` });
    await p.open(site.url);
    await p.until("import('/app.js').then(() => document.querySelector('.home-page'))", "Home");
    await p.run(`import("/app.js").then((m) => { m.go("file", { name: ${JSON.stringify(name)}, size: 9000 }); })`);
    await p.until("document.querySelector('.fv')", "the file");
    return p;
  };
  const laid = (box) => `(() => { const b = document.querySelector('${box}').getBoundingClientRect(), l = document.querySelectorAll('.rt-line')[2].getBoundingClientRect(); return [(l.left - b.left) / b.width - 130 / 1200, (l.top - b.top) / b.height - 440 / 1600]; })()`;

  // a picture
  let p = await open("letter.png");
  if (await settles(p, "document.querySelectorAll('.rt-line').length === 5", "an open picture's text lies on it")) {
    const off = await p.run(laid(".pv-laid"));
    hold(off.every((d) => Math.abs(d) < 0.006), `${at}: each line where the picture has it`, off);
    await p.run("document.querySelector('c-preview').view.closer(1.6, 200, 200)");
    await p.rest();
    const near = await p.run("(() => { const v = document.querySelector('c-preview').view.camera(), b = document.querySelector('.pv-laid').getBoundingClientRect(); return b.width / (v.k * 1200); })()");
    hold(Math.abs(near - 1) < 0.01, `${at}: closer, it is as large as the picture`, near);
    // a wheel over its words is the picture's
    const k = await p.run("(() => { const v = document.querySelector('c-preview').view, was = v.camera().k; document.querySelector('.rt-line').dispatchEvent(new WheelEvent('wheel', { deltaY: -200, bubbles: true, cancelable: true, clientX: 200, clientY: 300 })); return v.camera().k / was; })()");
    hold(k > 1.05, `${at}: a wheel over the words still goes closer`, k);
    await p.run("document.querySelector('c-preview').view.fit()");
    await p.run(`${button("Select the text")}.click()`);
    await settles(p, `document.querySelector('.rt-over.on') && ${button("Copy")} && ${button("Translate")}`, "all of it is taken");
    await shot(p, "all");
    await p.run(`${button("Copy")}.click()`);
    await settles(p, `window.__copied === ${JSON.stringify(LETTER.join("\n"))}`, "copied line by line");
    // the translation over the lines, and the picture as it was
    await p.run(`${button("Select the text")}.click()`);
    await p.until(button("Translate"));
    await p.run(`[...document.querySelectorAll('.rt-bar button')].find((x) => x.textContent.trim() === 'Translate').click()`);
    await settles(p, "document.querySelectorAll('.rt-said').length === 5 && document.querySelector('.rt-said').textContent === 'English for: Gemeente Zuidwijk'", "translated in its place");
    const fits = await p.run("[...document.querySelectorAll('.rt-said')].every((s) => s.scrollWidth <= s.clientWidth + 1)");
    hold(fits, `${at}: no translation is longer than its line`);
    await shot(p, "translated");
    await p.run(`${button("Show original")}.click()`);
    hold(await p.run("!document.querySelector('.rt-said, .rt-tells')"), `${at}: and gone again`);
    // what fits a number
    await p.run("getSelection().removeAllRanges(); document.querySelector('.rt-fit').click()");
    await settles(p, "document.querySelector('.c-menu .group')?.textContent === '0105550144'", "a number is said before it is called");
    hold(await p.run("window.__opened.length") === 0, `${at}: nothing by itself`);
    await p.key("Escape");
  }
  hold((await p.run("window.__last.picture.length")) > 1000, `${at}: the picture itself is what is read`);
  await p.close();

  // a scan: the page being read, and no other
  p = await open("scan.pdf");
  if (await settles(p, "document.querySelectorAll('.pdfv-page[data-page=\"1\"] .rt-line').length === 5", "a scanned page's text lies on it")) {
    const off = await p.run(laid('.pdfv-page[data-page="1"]'));
    hold(off.every((d) => Math.abs(d) < 0.006), `${at}: on a page too`, off);
    const asked = await p.run("[window.__last.page, window.__asked.filter((x) => x === 'reading.page').length]");
    hold(asked[0] === 0 && asked[1] === 1, `${at}: only the page being read is read`, asked);
    await shot(p, "scan");
    await p.run("(() => { const s = document.querySelector('.pdfv-page[data-page=\"2\"]'); s.scrollIntoView(); })()");
    await settles(p, "document.querySelectorAll('.pdfv-page[data-page=\"2\"] .rt-line').length === 5 && !document.querySelector('.pdfv-page[data-page=\"1\"] .rt-line')", "and the next one when it is come to");
  }
  await p.close();
  p = await open("words.pdf");
  await settles(p, "document.querySelector('.pdfv-text span')", "a PDF with words");
  await p.rest();
  hold(await p.run("!window.__asked.includes('reading.page')"), `${at}: one with its own words is not read`);
  await p.close();

  // what reads is not here: nothing is fetched until it is asked for
  p = await open("letter.png", "window.__here = false; window.__soon = 1");
  if (await settles(p, button("Read the text"), "offered where it has to be fetched")) {
    hold(await p.run("!window.__asked.includes('reading.picture')"), `${at}: and not fetched for looking`);
    await p.run(`${button("Read the text")}.click()`);
    await settles(p, "document.querySelectorAll('.rt-over.on .rt-line').length === 5", "pressed, it comes, and the text is taken");
  }
  await p.close();
  // a picture with no text, and a device that can't read
  p = await open("blank.jpg", "window.__blank = true");
  await settles(p, "window.__asked.includes('reading.picture')", "read");
  await p.rest();
  hold(await p.run(`!${button("Select the text")} && !${button("Read the text")}`), `${at}: no button without a text`);
  await p.close();
  p = await open("letter.png", "window.__can = false");
  await settles(p, "window.__asked.includes('reading.able')", "asked");
  await p.rest();
  hold(await p.run(`!${button("Read the text")} && !document.querySelector('.rt-line')`), `${at}: nor where nothing reads`);
  await p.close();
}
b.close?.();
site.close();
if (failed.length) { console.error(`${failed.length} not so`); process.exit(1); }
console.log(`the text in an open picture: ${held} things as they should be`);
