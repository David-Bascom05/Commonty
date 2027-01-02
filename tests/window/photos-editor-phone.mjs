// The editor on a phone, each of its tools used by touch (docs/design/photos.md,
// The editor on a phone): what the tool did to the edit, and after each that
// the photo is whole, in the middle, as large as its room allows and under no
// control, and that Cancel and Save can be pressed.
//   node photos-editor-phone.mjs <app/web> <chromium> [folder for pictures]
// The app's own pages with a made-up device (photos-device.mjs).
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";
import { DEVICE } from "./photos-device.mjs";

const [web, chromium, pictures] = process.argv.slice(2);
const failed = [];
const site = await serve(web), b = await browser(chromium);
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const q = JSON.stringify;

// what is wrong with where things stand, "" where nothing is
const STANDS = `(() => {
  const at = (s) => document.querySelector(s).getBoundingClientRect(), out = [], w = innerWidth, h = innerHeight;
  const f = at(".ph-ed-frame"), s = at(".ph-ed-stage"), round = document.querySelector(".ph-ed-stage.cutting") ? 24 : 12;
  const free = { w: s.width - 2 * round, h: s.height - 2 * round };
  if (f.left < s.left || f.right > s.right || f.top < s.top || f.bottom > s.bottom) out.push("the photo is not whole");
  if (Math.abs(f.left + f.right - s.left - s.right) > 3 || Math.abs(f.top + f.bottom - s.top - s.bottom) > 3) out.push("the photo is not in the middle");
  if (f.width < free.w - 2 && f.height < free.h - 2) out.push(\`the photo is \${Math.round(f.width)}x\${Math.round(f.height)} in a room of \${free.w}x\${free.h}\`);
  if (Math.abs(s.width - w) > 1 || at(".ph-edit").top > 1 || at(".ph-edit").bottom < h - 1) out.push("the editor is not the whole window");
  for (let x = 1; x < 8; x++) for (let y = 1; y < 8; y++) { const e = document.elementFromPoint(f.left + f.width * x / 8, f.top + f.height * y / 8); if (e && !e.closest(".ph-ed-stage, .c-toast, .ph-ed-frame")) { out.push(\`over the photo: \${e.ariaLabel ?? e.className}\`); x = 9; break; } }
  for (const [name, e] of [["Cancel", document.querySelector('.ph-edit [aria-label="Cancel"]')], ["Save", [...document.querySelectorAll(".pe-bar c-button, .ph-ed-do c-button")].at(-1)]]) {
    const r = e.getBoundingClientRect(), on = document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    if (r.left < 0 || r.right > w || r.bottom > h || !e.contains(on)) out.push(\`\${name} is out of reach\`);
  }
  if (document.documentElement.scrollWidth > w) out.push("the page is wider than the window");
  // what can be pressed is large enough, and nothing lies on another
  for (const e of document.querySelectorAll(".pe-tools button, .ph-ed-parts button, .pe-bar button")) { const r = e.getBoundingClientRect(); if (e.offsetParent && getComputedStyle(e).visibility === "visible" && !e.matches(".ph-curve button") && (r.width < 32 || r.height < 32)) out.push(\`\${e.ariaLabel || e.textContent} is \${Math.round(r.width)}x\${Math.round(r.height)}\`); }
  // a card says what it is, and the one in hand can be read
  for (const e of document.querySelectorAll(".pe-card, .ph-shapes .ph-act")) {
    if (!e.offsetParent) continue;
    const word = [...e.querySelectorAll("span")].find((x) => x.textContent.trim()), c = getComputedStyle(e);
    if (!word?.offsetParent || word.getBoundingClientRect().width < 4) out.push((e.ariaLabel || "a card") + " has no word");
    if (c.color === c.backgroundColor) out.push((e.ariaLabel || "a card") + " can't be read");
  }
  // on its side too the photo has the greater part of the window
  if (w > h && s.height < h * 0.55) out.push("the photo's room is " + Math.round(s.height) + " px high of " + h);
  return [...new Set(out)].join("; ");
})()`;

async function editor(width, height, upright) {
  const name = `${width}x${height}${upright ? " upright" : ""}`;
  const p = await page(b, { width, height, coarse: true, still: true, script: DEVICE({ photos: 60, years: 1 }) });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await p.run("window.__dev.ready.then(() => 0)");
  await p.run(`window.__errors = []; for (const t of ["error", "unhandledrejection"]) addEventListener(t, (e) => window.__errors.push(String(e.reason?.stack ?? e.error?.stack ?? e.message).split(/\\n\\s*/).slice(0, 4).join(" ")))`);
  const open = () => p.run(`(() => { const e = window.__dev.all.find((e) => !e.media && !e.trashed && (e.h > e.w) === ${Boolean(upright)}); window.__went = import("./app.js").then((m) => m.go("photoEdit", { id: e.id, view: "timeline", month: 202612 })); })()`);
  await open();
  await p.until("document.querySelector('.ph-ed-src > img') && document.querySelector('.ph-dial')", `${name}: the editor`);
  const hold = (ok, what) => { if (!ok) { failed.push(`${name}: ${what}`); console.error(`NOT SO: ${name}: ${what}`); } };
  const touch = (type, x, y) => p.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y }] });
  const drag = async (x0, y0, x1, y1) => { await touch("touchStart", x0, y0); for (let i = 1; i <= 8; i++) { await touch("touchMove", x0 + (x1 - x0) * i / 8, y0 + (y1 - y0) * i / 8); await wait(12); } await touch("touchEnd"); await wait(60); };
  const box = (css) => p.run(`(() => { const r = document.querySelector(${q(css)})?.getBoundingClientRect(); return r && { l: r.left, t: r.top, r: r.right, b: r.bottom, x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width, h: r.height }; })()`);
  const photo = async (x, y) => { const f = await box(".ph-ed-frame"); return [f.l + f.w * x, f.t + f.h * y]; };
  const FIND = (label) => `[...document.querySelectorAll(".ph-edit button, .c-layer button, .c-menu button, .c-popup button")].filter((e) => e.offsetParent && ((e.ariaLabel || e.textContent).trim() === ${q(label)})).at(-1)`;
  // pressed by a finger where it stands; a row is moved until it is in sight
  async function tap(label) {
    for (let i = 0; i < 12; i++) {
      // (a row that was moved runs on for a while)
      await p.run(`(async () => { let was = null; for (let i = 0; i < 60; i++) { const x = ${FIND(label)}?.getBoundingClientRect().left; if (x === was) return; was = x; await new Promise((r) => setTimeout(r, 50)); } })()`);
      const s = await p.run(`(() => { const e = ${FIND(label)}; if (!e) return null; const r = e.getBoundingClientRect(), x = (r.left + r.right) / 2, y = (r.top + r.bottom) / 2; return { x, y, on: e.contains(document.elementFromPoint(x, y)) }; })()`);
      if (!s) { hold(false, `there is no ${label}`); return; }
      if (s.on) { await p.tap(s.x, s.y); await wait(90); return; }
      const by = Math.max(-width * 0.7, Math.min(width * 0.7, width / 2 - s.x));
      if (Math.abs(by) < 30) break;
      await drag(width / 2 - by / 2, s.y, width / 2 + by / 2, s.y);
    }
    hold(false, `${label} can't be reached`);
  }
  // the slider of that name taken to \`part\` of its way
  async function slide(label, part) {
    const s = await p.run(`(() => { const e = [...document.querySelectorAll(".pe-tools c-slider")].find((e) => e.label === ${q(label)})?.input; if (!e) return null; const r = e.getBoundingClientRect(), now = (e.value - e.min) / (e.max - e.min); return { l: r.left + 12, w: r.width - 24, y: (r.top + r.bottom) / 2, now, on: document.elementFromPoint(r.left + r.width / 2, (r.top + r.bottom) / 2) === e }; })()`);
    if (!s) { hold(false, `there is no slider ${label}`); return; }
    hold(s.on, `the slider ${label} is under something`);
    await drag(s.l + s.w * s.now, s.y, s.l + s.w * part, s.y);
  }
  const edit = () => p.run(`(async () => { await new Promise((r) => setTimeout(r, 560)); return window.__dev.asked.filter((a) => a.do === "draft").at(-1)?.recipe ?? null; })()`);
  let n = 0;
  // the tool is used, the edit has it, and everything stands as it should
  async function used(what, want) {
    const r = await edit();
    let ok = false;
    try { ok = Boolean(want(r ?? { tools: {} })); } catch { /* not there */ }
    hold(ok, `${what}: the edit has ${q(r?.tools)?.slice(0, 200)}, ${r?.markup.map((m) => m.kind)}`);
    await stands(what);
  }
  async function stands(what) {
    const said = await p.run(STANDS);
    hold(!said, `${what}: ${said}`);
    n++;
    if (pictures) { await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `${name.replace(" ", "-")}-${String(n).padStart(2, "0")}-${what.replace(/\W+/g, "-")}.png`), await p.shot()); }
  }

  // --- Crop
  await stands("Crop");
  const dial = await box(".ph-dial");
  await drag(dial.x, dial.y, dial.x - 60, dial.y);
  await used("Straighten", (r) => r.straighten > 1);
  await tap("Turn left"); await used("Turn left", (r) => r.turns === 3);
  await tap("Turn right"); await used("Turn right", (r) => r.turns === 0);
  await tap("Mirror"); await used("Mirror", (r) => r.flip);
  await tap("Straighten by itself"); await used("Straighten by itself", (r) => r.straighten === 1.5);
  for (const shape of ["Square", "4:3", "16:9"]) { await tap(shape); await used(shape, (r) => r.crop); }
  await tap("Turn the frame on its side"); await used("The frame on its side", (r) => r.crop);
  const cut = await box(".ph-ed-cut");
  await drag(cut.r - 2, cut.b - 2, cut.r - 60, cut.b - 50); await wait(300);
  await used("A corner dragged", (r) => r.crop);
  await tap("Perspective"); await stands("Perspective");
  await slide("Up and down", 0.7); await used("Up and down", (r) => r.tools.perspective.vertical > 20);
  await slide("Left and right", 0.3); await used("Left and right", (r) => r.tools.perspective.horizontal < -20);
  await tap("Add an upright line"); await used("An upright line", (r) => r.tools.perspective);
  await tap("Back to Crop");

  // --- Adjust
  await tap("Adjust"); await stands("Adjust");
  for (const [label, tool, part] of [["Exposure", "exposure", 0.6], ["Contrast", "contrast", 0.7], ["Highlights", "highlights", 0.2], ["Shadows", "shadows", 0.8], ["Whites", "whites", 0.6], ["Blacks", "blacks", 0.4],
    ["Temperature", "temperature", 0.3], ["Tint", "tint", 0.6], ["Vibrance", "vibrance", 0.8], ["Saturation", "saturation", 0.3], ["Sharpen", "sharpen", 0.5], ["Reduce noise", "noise", 0.5], ["Clarity", "clarity", 0.7], ["Dehaze", "dehaze", 0.7]]) {
    await tap(label); await slide(label, part);
    await used(label, (r) => (tool === "sharpen" || tool === "noise" ? Math.abs(r.tools[tool].amount - 50) < 12 : Math.sign(r.tools[tool].amount) === Math.sign(part - 0.5)));
  }
  await tap("Auto"); await used("Auto", (r) => r.tools.exposure.amount === 0.4);
  await slide("How much", 0.5); await used("How much", (r) => Math.abs(r.tools.exposure.amount - 0.2) < 0.06);
  await tap("Curves");
  const c = await box(".ph-curve");
  await drag(c.l + c.w * 0.5, c.t + c.h * 0.5, c.l + c.w * 0.5, c.t + c.h * 0.3);
  await used("Curves", (r) => r.tools.curves.light.length === 3 && r.tools.curves.light[1][1] > 0.6);
  await tap("Back to Adjust"); await tap("Colour mixer"); await tap("Blue");
  for (const [label, part] of [["Hue", 0.7], ["Saturation", 0.2], ["Lightness", 0.8]]) await slide(label, part);
  await used("Colour mixer", (r) => r.tools.mixer.blue.every((v) => Math.abs(v) > 20));
  await tap("Back to Adjust"); await tap("Graph of light"); await p.until("document.querySelector('.ph-lost c-button')?.offsetParent", "the graph"); await tap("Show where"); await stands("Graph of light"); await tap("Hide");
  await tap("Back to Adjust"); await tap("Masks");
  const add = async (kind) => { await tap("Add a mask"); await p.until(FIND(kind), kind); await tap(kind); };
  await add("Brush"); await slide("Size", 0.4); await drag(...await photo(0.3, 0.4), ...await photo(0.6, 0.5));
  await used("Mask, brush", (r) => r.tools.masks.list[0].shape.strokes.length === 1);
  await add("Line"); await drag(...await photo(0.5, 0.5), ...await photo(0.55, 0.55)); await used("Mask, line", (r) => r.tools.masks.list[1].shape.kind === "line");
  await add("Round"); await slide("Softness", 0.8); await used("Mask, round", (r) => r.tools.masks.list[2].shape.soft > 0.6);
  await add("Range of light"); await slide("From", 0.5); await used("Mask, range of light", (r) => r.tools.masks.list[3].shape.from > 0.3);
  await tap("Light"); await slide("Exposure", 0.7); await used("Mask, its exposure", (r) => r.tools.masks.list[3].tools.exposure.amount > 1);
  await tap("Colour"); await tap("Tint"); await slide("Tint", 0.3); await used("Mask, its tint", (r) => r.tools.masks.list[3].tools.tint.amount < 0);
  await tap("Place"); await tap("Turn inside out"); await used("Mask, inside out", (r) => r.tools.masks.list[3].invert);
  await tap("Delete the mask"); await used("Mask, deleted", (r) => r.tools.masks.list.length === 3);
  await tap("Back to Adjust"); await stands("Back in Adjust");

  // --- held: as it was taken
  const held = await box(".ph-compare");
  await touch("touchStart", held.x, held.y); await wait(150);
  hold(await p.run("document.querySelector('.ph-compare').ariaPressed === 'true'"), "held, it does not compare");
  await touch("touchEnd"); await wait(100);
  hold(await p.run("document.querySelector('.ph-compare').ariaPressed === 'false'"), "let go, it still compares");

  // --- Filters
  await tap("Filters"); await p.until("document.querySelectorAll('.ph-look').length > 8", "the looks"); await wait(300); await stands("Filters");
  const before = (await edit())?.tools ?? {};
  await tap("Mono"); await used("Mono", (r) => r.tools.look.name === "Mono");
  await slide("Strength", 0.25); await used("Strength", (r) => Math.abs(r.tools.look.strength - 50) < 12);
  await tap("Vignette"); await slide("Vignette", 0.2); await used("Vignette", (r) => r.tools.vignette.amount < 0 && !before.vignette);
  await tap("Grain"); await slide("Grain", 0.5); await used("Grain", (r) => r.tools.grain.amount > 30);

  // --- Markup
  await tap("Markup"); await stands("Markup");
  const last = (r) => r.markup.at(-1);
  for (const [tool, kind, points] of [["Pen", "pen"], ["Highlighter", "pen"], ["Arrow", "arrow"], ["Line", "pen", 2], ["Rectangle", "rect"], ["Ellipse", "ellipse"], ["Blur", "blur"]]) {
    await tap(tool); const was = (await edit())?.markup?.length ?? 0;
    await drag(...await photo(0.25, 0.3), ...await photo(0.6, 0.6));
    await used(tool, (r) => r.markup.length === was + 1 && last(r).kind === kind && (!points || last(r).points.length === points));
  }
  await slide("Blur", 0.8); await stands("Blur, how far");
  await tap("Eraser"); const had = (await edit()).markup, marks = had.length; await drag(...await photo(0.2, 0.45), ...await photo(0.7, 0.45)); await used("Eraser", (r) => r.markup.length < marks || q(r.markup).length !== q(had).length);
  await tap("Text"); await p.tap(...await photo(0.3, 0.8)); await p.until("document.querySelector('.ph-words')", "words to type");
  await p.send("Input.insertText", { text: "Hello" });
  // a keyboard takes 300 of the window
  await p.resize(width, height - 300); await wait(400); await stands("Typing over a keyboard");
  hold(await p.run("(() => { const r = document.querySelector('.ph-words').getBoundingClientRect(), s = document.querySelector('.ph-ed-stage').getBoundingClientRect(); return r.top >= s.top - 1 && r.bottom <= s.bottom + 1 && document.activeElement.className === 'ph-words'; })()"), "the words are not in sight, or not in hand, over a keyboard");
  await p.resize(width, height); await wait(400);
  await tap("Select"); await used("Text", (r) => r.markup.some((m) => m.text === "Hello"));
  await tap("Colour"); await p.until("document.querySelector('.c-colour')", "the colours"); await wait(200);
  hold(await p.run("(() => { const r = document.querySelector('.c-colour').getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth && r.top >= 0 && r.bottom <= innerHeight; })()"), "the colours are not whole in the window");
  if (pictures) await writeFile(join(pictures, `${name.replace(" ", "-")}-colours.png`), await p.shot());
  await p.key("Escape", 27); await wait(150);

  // --- the steps, and the ways out
  const all = (await edit()).markup.length;
  await tap("Undo"); await used("Undo", (r) => r.markup.length < all); await tap("Redo"); await used("Redo", (r) => r.markup.length === all);
  // on its side, and back: the same edit in hand
  await p.resize(height, width); await wait(500); await stands("On its side");
  await p.resize(width, height); await wait(500); await used("Upright again", (r) => r.markup.length === all);
  await tap("Cancel"); await p.until("document.querySelector('.c-popup')", "the question"); await wait(200);
  if (pictures) await writeFile(join(pictures, `${name.replace(" ", "-")}-question.png`), await p.shot());
  await tap("Keep editing"); await wait(200);
  await tap("Save"); await p.until("window.__dev.asked.some((a) => a.do === 'copy') && !document.querySelector('.ph-edit')", `${name}: saved, and back at the photo`).catch((e) => hold(false, e.message));
  const said = await p.run("window.__errors.join('; ') + [...document.querySelectorAll('.c-toast.error')].map((t) => t.textContent).join('; ')");
  hold(!said, `the page said: ${said}`);
  await p.close();
  return n;
}

// a video's two ends, by a finger
const held = (ok, what) => { if (!ok) { failed.push(what); console.log(`NOT SO: ${what}`); } };
async function trimmer(width, height) {
  const name = `a video at ${width}x${height}`;
  const p = await page(b, { width, height, coarse: true, still: true, script: DEVICE({ photos: 60, years: 1 }) });
  await p.open(site.url); await p.until("document.querySelector('.home-page .app')", "Home"); await p.run("window.__dev.ready.then(() => 0)");
  await p.run(`window.__went = import("./app.js").then((m) => m.go("photoTrim", { id: window.__dev.all[0].id, view: "timeline", month: 202612 }))`);
  await p.until("document.querySelector('.ph-trim c-slider')", "its ends");
  const drag = async (from, to, y) => { await p.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: from, y }] }); for (let i = 1; i <= 8; i++) { await p.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: from + (to - from) * i / 8, y }] }); await wait(12); } await p.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }); await wait(80); };
  const s = await p.run(`(() => { const r = document.querySelector(".ph-trim c-slider input").getBoundingClientRect(); return { l: r.left + 12, w: r.width - 24, y: (r.top + r.bottom) / 2 }; })()`);
  await drag(s.l, s.l + s.w * 0.31, s.y); await drag(s.l + s.w, s.l + s.w * 0.8, s.y);
  const at = (css) => p.run(`(() => { const r = ${css}.getBoundingClientRect(); return { l: r.left, t: r.top, r: r.right, b: r.bottom, x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 }; })()`);
  const room = await at(`document.querySelector(".ph-ed-stage")`), bar = await at(`document.querySelector(".pe-tools")`), save = await at(`document.querySelector(".ph-edit c-button")`), x = await at(`document.querySelector('.ph-edit [aria-label="Cancel"]')`);
  held(room.b <= bar.t && bar.b <= height && save.t >= 0 && save.r <= width && x.l >= 0 && room.b - room.t > height * 0.6, `${name}: ${q({ room, bar, save, x })}`);
  if (pictures) { await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `trim-${width}.png`), await p.shot()); }
  // as long as a hand takes from the bar to Save: Chromium makes no click of a tap
  // within a tenth of a second of a finger's drag
  await wait(300);
  await p.tap(save.x, save.y); await p.until("window.__dev.asked.some((a) => a.do === 'trim' && a.to !== undefined)", `${name}: Save pressed`);
  const made = await p.run("window.__dev.asked.filter((a) => a.do === 'trim' && a.to !== undefined).at(-1)");
  held(made?.from === 3000 && Math.abs(made.to - 8000) < 250, `${name}: cut at ${q(made)}`);
  await p.close();
}

// a computer's window, however narrow, keeps the computer's page
async function computer(width) {
  const p = await page(b, { width, height: 800, still: true, script: DEVICE({ photos: 60, years: 1 }) });
  await p.open(site.url); await p.until("document.querySelector('.home-page .app')", "Home"); await p.run("window.__dev.ready.then(() => 0)");
  await p.run(`window.__went = import("./app.js").then((m) => m.go("photoEdit", { id: window.__dev.all.find((e) => !e.media).id, view: "timeline", month: 202612 }))`);
  await p.until("document.querySelector('.ph-dial')", "the editor");
  held(await p.run(`Boolean(document.querySelector(".ph-ed-strip")) && !document.querySelector(".phone, .pe-tools, .pe-bar") && document.querySelector("#header, header").contains(document.elementFromPoint(innerWidth / 2, 10))`), `a mouse at ${width} px has the phone's page`);
  await p.close();
}

const rest = [...[1280, 900, 600, 412].map((w) => computer(w))].map((x) => x.catch((e) => failed.push(e.message)));
const seen = await Promise.all([[412, 867], [360, 740], [412, 867, true], [360, 740, true]].map((a) => editor(...a).catch((e) => { failed.push(`${a.join(" ")}: ${e.message}`); return 0; })));
await Promise.all(rest);
// (one after another: a tap in a window behind another's touch makes no click)
for (const [w, h] of [[412, 867], [360, 740]]) await trimmer(w, h).catch((e) => failed.push(e.message));
await b.close?.();
site.close();
console.log(failed.length ? `\n${failed.length} not as they should be:\n${failed.join("\n")}` : `the editor on a phone is as it should be (looked at ${seen.join(", ")} times)`);
process.exit(failed.length ? 1 : 0);
