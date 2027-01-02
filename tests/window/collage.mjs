// A collage in a real window, narrow and wide (docs/design/photos.md,
// Collages): with 2, 9, 30 and 100 photos all of it is seen above its tools, on a phone
// with every tool in hand too; a line
// between photos is dragged, quickly enough to follow the hand; words are
// typed into a field that keeps them, also once the collage was kept.
//   node collage.mjs <app/web> <chromium> [folder for pictures]
// The app's own page with made-up answers (corner.mjs); nothing is asked of
// any network.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

const APP = `(() => {
  const rows = (ids) => { const n = Math.floor(Math.sqrt(ids.length)), out = []; for (let i = 0; i < ids.length; i += n) out.push(ids.slice(i, i + n));
    const line = (all, across) => all.length === 1 ? all[0] : { across, parts: all.map((node) => ({ share: 1 / all.length, node })) };
    return line(out.map((r) => line(r, true)), false); };
  const made = (n) => {
    const tiles = Array.from({ length: n }, (_, i) => ({ id: "t" + (i + 1), photo: (i + 1).toString(16).padStart(64, "0"), w: i % 3 ? 3000 : 4000, h: i % 3 ? 4000 : 3000, focus: [0.5, 0.5], score: 1 }));
    return { title: "", size: { w: 2160, h: 2700 }, made: 1, changed: 1, pages: [{ id: "p1", seed: 1, gap: 0.01, edge: 0.01, round: 0, ground: { kind: "color", color: "#F4EBDD" }, pieces: [], tiles, areas: [{ at: { x: 0, y: 0, w: 1, h: 1 }, tree: rows(tiles.map((t) => t.id)) }] }] };
  };
  const c = document.createElement("canvas"); c.width = 40; c.height = 30; const x = c.getContext("2d"); x.fillStyle = "#3a7"; x.fillRect(0, 0, 40, 30);
  const jpeg = c.toDataURL("image/jpeg").split(",")[1], png = c.toDataURL("image/png").split(",")[1];
  window.__kept = [];
  const answers = {
    collageNew: (a) => ({ id: "0".repeat(32), collage: made(a.ids.length) }),
    // kept as the device writes it: what is not set left out
    collageSave: (a) => { window.__kept.push(a.collage); return { collage: { ...a.collage, changed: 2 } }; },
    collageParts: () => ({ templates: [{ id: "birthday", name: "Birthday", group: "", least: 1, most: 40 }], sizes: [{ id: "post", name: "Post", group: "Screen", size: { w: 2160, h: 2700 } }] }),
    collagePhoto: () => ({ jpeg, width: 40, height: 30 }), collagePreview: () => ({ jpeg }), collagePiece: () => ({ png, width: 400, height: 80, left: -200, top: -40 }),
    collageShow: () => ({ entry: "1" }), stickers: () => ({ sets: [], own: [], styles: [] }),
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "/photo/", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["photos"], settings: {} });
    const f = name === "photos" && answers[args.action.do];
    return f ? Promise.resolve(structuredClone(f(args.action))) : new Promise(() => {});
  } } };
})();`;

const [web, chromium, pictures] = process.argv.slice(2);
const failed = [];
const hold = (ok, what) => { if (!ok) { failed.push(what); console.error(`NOT SO: ${what}`); } };
const go = (p, name, params) => p.run(`window.__went = import("./app.js").then((m) => m.go(${JSON.stringify(name)}, ${JSON.stringify(params)}))`);
const box = (p, sel) => p.run(`(() => { const r = document.querySelector(${JSON.stringify(sel)})?.getBoundingClientRect(); return r && { x: r.x, y: r.y, w: r.width, h: r.height, r: r.right, b: r.bottom }; })()`);
const site = await serve(web), b = await browser(chromium);
// on a phone, whatever tool is in hand, the whole page is between the bar and it
async function roomy(p, where) {
  await p.rest();
  const [top, sheet, strip] = [await box(p, ".ph-ed-top"), await box(p, ".co-page"), await box(p, ".ph-ed-strip")];
  hold(sheet.w >= 340 && sheet.x >= 0 && sheet.r <= 412 && sheet.y >= top.b - 1 && sheet.b <= strip.y && strip.b <= 870, `${where}: the page is seen whole: ${JSON.stringify([top, sheet, strip])}`);
  const ground = await p.run(`getComputedStyle(document.querySelector(".co-page")).backgroundColor`);
  hold(ground === "rgb(244, 235, 221)", `${where}: the page's ground is ${ground}`);
}
{
  const p = await page(b, { width: 412, height: 870, coarse: true, script: APP });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await go(p, "photoCollage", { ids: Array.from({ length: 9 }, (_, i) => String(i)) });
  await p.until('document.querySelectorAll(".co-tile img[src]").length === 9', "on a phone: its photos");
  const tabs = ["Layout", "Shape", "Look", "Text", "Stickers", "Photos"];
  for (const t of tabs) {
    await p.run(`[...document.querySelectorAll(".ph-ed-parts button")].find((x) => x.textContent === ${JSON.stringify(t)}).click()`);
    await roomy(p, `on a phone, ${t}`);
  }
  await p.run("[...document.querySelectorAll('.ph-ed-parts button')].find((x) => x.textContent === 'Text').click()");
  await p.until("[...document.querySelectorAll('.ph-ed-strip c-button')].some((x) => x.label === 'Add text')", "Add text");
  await p.run("[...document.querySelectorAll('.ph-ed-strip c-button')].find((x) => x.label === 'Add text').click()");
  await p.until("document.querySelector('.ph-ed-strip .pc-text')", "on a phone: the words' tools");
  await roomy(p, "on a phone, words in hand");
  await p.close();
}
for (const [width, height, n] of [[390, 844, 2], [390, 844, 30], [1000, 700, 9], [1000, 700, 100]]) {
  const p = await page(b, { width, height, coarse: width < 500, script: APP }), where = `${n} photos at ${width}x${height}`;
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await go(p, "photoCollage", { ids: Array.from({ length: n }, (_, i) => String(i)) });
  await p.until(`document.querySelectorAll(".co-tile img[src]").length === ${n}`, `${where}: its photos`);
  await p.until("document.querySelector('.co-card')", "the templates");
  await p.rest();
  if (pictures) { await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `collage-${n}-${width}.png`), await p.shot()); }
  const sheet = await box(p, ".co-page"), strip = await box(p, ".ph-ed-strip"), top = await box(p, ".ph-ed-top");
  hold(sheet.w > 200 && sheet.x >= 0 && sheet.r <= width && sheet.y >= top.b - 1 && sheet.b <= strip.y, `${where}: the page is seen whole: ${JSON.stringify([top, sheet, strip])}`);
  const out = await p.run(`[...document.querySelectorAll(".co-tile")].filter((t) => { const a = t.getBoundingClientRect(), s = document.querySelector(".co-page").getBoundingClientRect(); return a.x < s.x - 1 || a.right > s.right + 1 || a.y < s.y - 1 || a.bottom > s.bottom + 1 || a.width < 8 || a.height < 8; }).length`);
  hold(out === 0, `${where}: ${out} photos out of the page`);

  // the line under the first row, dragged by what a hand sends
  const first = await box(p, ".co-tile"), share = () => p.run(`document.querySelector(".co-tile").getBoundingClientRect().height`);
  const took = await p.run(`window.__took = (async () => {
    const root = document.querySelector(".co-stage"), at = { x: ${first.x + first.w / 2}, y: ${first.b + 1} };
    root.setPointerCapture = () => {};
    const send = (type, y) => root.dispatchEvent(new PointerEvent(type, { pointerId: 1, pointerType: "mouse", button: 0, buttons: 1, clientX: at.x, clientY: y, bubbles: true }));
    const frame = () => new Promise((r) => requestAnimationFrame(r));
    send("pointerdown", at.y);
    const work = [];
    for (let i = 1; i <= 40; i++) {
      // the page's work for a move is done in the frame before this one ends
      send("pointermove", at.y + Math.min(i, 12));
      const t = performance.now();
      await frame();
      document.querySelector(".co-page").getBoundingClientRect(); // its layout too
      work.push(performance.now() - Math.max(t, document.timeline.currentTime));
    }
    send("pointerup", at.y + 12);
    await frame();
    return work.sort((a, b) => a - b)[36];
  })()`);
  const now = await share();
  hold(Math.abs(now - first.h - 12) < 2, `${where}: the line went with the hand: ${first.h} to ${now}`);
  console.log(`${where}: nine frames of ten in a drag take ${took.toFixed(1)} ms of work at most`);
  // (a computer that runs other tests meanwhile: the aim is 16)
  hold(took < 50, `${where}: a drag takes ${took} ms a frame`);

  if (n !== 9 && n !== 30) { await p.close(); continue; }
  await p.run(`[...document.querySelectorAll(".ph-ed-parts button")].find((x) => x.textContent === "Text").click()`);
  await p.until("[...document.querySelectorAll('.ph-ed-strip c-button')].some((x) => x.label === 'Add text')", "Add text");
  await p.run("[...document.querySelectorAll('.ph-ed-strip c-button')].find((x) => x.label === 'Add text').click()");
  await p.until("document.activeElement?.matches('.pc-text textarea')", `${where}: the words' field has the keyboard`);
  const kept = await p.run("window.__kept.length");
  await p.run("document.execCommand('insertText', false, 'Summer ')");
  await p.until(`window.__kept.length > ${kept}`, `${where}: kept`);
  await p.rest();
  hold(await p.run("document.activeElement?.matches('.pc-text textarea')"), `${where}: keeping the collage took the keyboard from the words`);
  await p.run("document.execCommand('insertText', false, 'by the sea')");
  hold((await p.run("document.querySelector('.pc-text').value")) === "Summer by the sea", `${where}: what was typed is there`);
  await p.close();
}
await b.close();
site.close();
if (failed.length) { console.error(`${failed.length} of the collage's checks failed`); process.exit(1); }
console.log("A collage is seen whole in narrow and wide windows, its lines go with the hand, and its words keep the keyboard");
