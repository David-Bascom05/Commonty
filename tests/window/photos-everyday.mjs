// Photos used as one uses it every day, in a real window: what is pressed and
// what then stands on the page and in the (made-up) library.
//   node photos-everyday.mjs <app/web> <chromium> [folder for pictures]
// The app's own pages with a made-up device (photos-device.mjs); nothing is
// asked of any network.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";
import { DEVICE } from "./photos-device.mjs";

const [web, chromium, pictures] = process.argv.slice(2);
const failed = [];
const hold = (ok, what) => { if (!ok) { failed.push(what); console.error(`NOT SO: ${what}`); } };
const go = (p, name, params) => p.run(`window.__went = import("./app.js").then((m) => m.go(${JSON.stringify(name)}, ${JSON.stringify(params)}))`);
const site = await serve(web), b = await browser(chromium);
const WIDE = { width: 1280, height: 800 }, PHONE = { width: 390, height: 844, coarse: true };
// Photos on a made-up device, open at the timeline
async function photos(size, device = {}, view = "timeline") {
  const p = await page(b, { ...size, script: DEVICE(device) });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await p.run("window.__dev.ready.then(() => 0)");
  await go(p, "photos", { view });
  if (!device.empty) await p.until("document.querySelectorAll('.ph-tile canvas').length > 3", `${view}: its tiles`);
  p.picture = async (name) => { if (!pictures) return; await p.rest(); await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `${name}-${size.width}.png`), await p.shot()); };
  p.press = (label) => p.run(`[...document.querySelectorAll('button')].find((x) => (x.ariaLabel || x.textContent.trim()) === ${JSON.stringify(label)} && x.offsetParent)?.click()`);
  p.settles = async (what, why) => { try { await p.until(what, why); return true; } catch { hold(false, why); return false; } };
  return p;
}
// the photo in the viewer, by its place in the library
const AT = "window.__dev.all.findIndex((e) => e.id === (document.querySelector('.ph-viewer .ph-video')?.dataset.id ?? window.__dev.asked.filter((a) => a.do === 'details').at(-1)?.id))";
const parts = {};

// Next goes on into the month before, as far as the library goes
parts.along = async () => {
  for (const size of [WIDE, PHONE]) {
    const p = await photos(size, { photos: 60, years: 1 });
    const shown = await p.run("window.__dev.all.filter((e) => !e.trashed && !e.hidden).map((e) => window.__dev.all.indexOf(e))");
    await p.run("document.querySelector('.ph-tile').click()");
    await p.settles(`document.querySelector('.ph-viewer') && ${AT} === ${shown[0]}`, "the first photo");
    for (const at of shown.slice(1)) { await p.key("ArrowRight"); if (!await p.settles(`${AT} === ${at}`, `Next comes to the photo ${at} of ${shown.at(-1)}, in every month`)) break; }
    hold(await p.run("document.querySelector('.ph-next').hidden"), "no Next after the last photo of the library");
    await p.picture("viewer-end");
    await p.key("Escape");
    await p.settles(`[...document.querySelectorAll('.ph-tile')].some((t) => { const r = t.getBoundingClientRect(); return t.dataset.id === window.__dev.all[${shown.at(-1)}].id && r.top >= 0 && r.bottom <= innerHeight; })`, "back in the grid, the photo last looked at is on the screen");
    await p.close();
  }
};

// Trash and Hide go on to the next, and Undo brings it back
parts.undo = async () => {
  const p = await photos(WIDE, { photos: 60, years: 1 });
  await p.run("document.querySelectorAll('.ph-tile')[2].click()");
  await p.until("document.querySelector('.ph-viewer .ph-pic')", "a photo");
  const first = await p.run(AT), toast = (t) => `[...document.querySelectorAll('.c-toast')].at(-1)?.textContent.includes(${JSON.stringify(t)})`;
  await p.key("Delete");
  await p.settles(toast("Moved to Trash"), "it is said");
  await p.settles(`${AT} === ${first + 1}`, "the next one is shown");
  hold(await p.run(`Boolean(window.__dev.all[${first}].trashed)`), "it is in Trash");
  await p.picture("viewer-trashed");
  await p.press("Undo");
  await p.settles(`${AT} === ${first}`, "Undo shows it again");
  hold(await p.run(`!window.__dev.all[${first}].trashed`), "and it is out of Trash");
  await p.press("Hide");
  await p.settles(`${toast("Hidden")} && ${AT} === ${first + 1}`, "hidden, and on to the next");
  // gone back to the grid meanwhile, Undo puts it there
  await p.key("Escape");
  await p.until("document.querySelector('.ph-tile canvas')", "the grid");
  const there = `document.querySelector('.ph-tile[data-id="' + window.__dev.all[${first}].id + '"]')`;
  hold(!await p.run(`Boolean(${there})`), "it is not in the grid");
  await p.press("Undo");
  await p.settles(`${there} && !window.__dev.all[${first}].hidden`, "Undo brings it back into the grid");
  // what the device does not do is said, and nothing goes on
  await p.run(`${there}.click(); window.__dev.fail = "trash"`);
  await p.until("document.querySelector('.ph-viewer .ph-pic')", "the photo");
  await p.until(`${AT} === ${first}`, "its details");
  await p.key("Delete");
  await p.settles("document.querySelector('.c-toast.error')", "a failure is said");
  hold(await p.run(AT) === first, "the photo stays");
  await p.close();
  // the only photo of a view: nothing is left to go on to
  const q = await photos(WIDE, { photos: 800 }, "trash");
  await q.run("window.__dev.all.forEach((e, i) => { if (e.trashed && i > 60) e.trashed = null; }); window.__dev.changed(); window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['photos'] } }))");
  await q.until("document.querySelectorAll('.ph-tile').length === 1", "one photo in Trash");
  await q.run("document.querySelector('.ph-tile').click()");
  await q.until("document.querySelector('.ph-viewer')", "it");
  await q.press("Restore");
  await q.settles("document.querySelector('.ph-scroll .empty') && [...document.querySelectorAll('.c-toast')].at(-1)?.textContent.includes('Restored')", "restored, and back to an empty Trash");
  await q.close();
};

// a favourite is a heart, filled and said to be pressed
parts.heart = async () => {
  const p = await photos(WIDE, { photos: 60, years: 1 });
  await p.picture("grid");
  const n = await p.run("window.__dev.all.findIndex((e) => !e.favourite && !e.media && !e.trashed)");
  await p.run(`document.querySelector('.ph-tile[data-id="' + window.__dev.all[${n}].id + '"]').click()`);
  await p.until("document.querySelector('.ph-viewer .ph-pic')", "a photo");
  const heart = "document.querySelector('.ph-act[aria-label=Favourite]')";
  hold(await p.run(`${heart}.ariaPressed === 'false' && Boolean(${heart}.querySelector('.i-heart'))`), "an outline at first");
  await p.key("f");
  await p.settles(`${heart}.ariaPressed === 'true' && ${heart}.querySelector('.i-heart-full') && window.__dev.all[${n}].favourite`, "f fills it");
  await p.picture("viewer-favourite");
  await p.key("ArrowRight");
  await p.key("ArrowLeft");
  await p.settles(`${AT} === ${n} && ${heart}.ariaPressed === 'true'`, "it is the photo's own");
  await p.run("window.__dev.fail = 'favourite'");
  await p.key("f");
  await p.settles(`document.querySelector('.c-toast.error') && ${heart}.ariaPressed === 'true'`, "one that could not be changed is drawn as it is");
  await p.close();
};

const only = process.env.ONLY?.split(",") ?? Object.keys(parts);
for (const name of only) { await parts[name](); console.log(`${name}: looked at`); }
await b.close();
await site.close();
if (failed.length) { console.error(`${failed.length} not so`); process.exit(1); }
console.log("Photos every day: as it should be");
