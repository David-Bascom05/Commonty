// People in a real window: who is on the page, a name given, somebody taken
// out, and "Same person?" for one pair and for many.
//   node photos-people.mjs <app/web> <chromium> [folder for pictures]
// The app's own pages with a made-up device (photos-device.mjs) and made-up,
// drawn faces; nothing is asked of any network.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";
import { DEVICE } from "./photos-device.mjs";

const [web, chromium, pictures] = process.argv.slice(2);
const failed = [];
const hold = (ok, what) => { if (!ok) { failed.push(what); console.error(`NOT SO: ${what}`); } };
const site = await serve(web), b = await browser(chromium);
const go = (p, name, params) => p.run(`window.__went = import("./app.js").then((m) => m.go(${JSON.stringify(name)}, ${JSON.stringify(params)}))`);
const sizes = [{ width: 1280, height: 800 }, { width: 390, height: 844, coarse: true }].filter((s) => !process.env.ONLY || process.env.ONLY === String(s.width));
for (const size of sizes) {
  const at = `at ${size.width}: `;
  const p = await page(b, { ...size, script: DEVICE({ photos: 120, years: 1, people: true }) });
  const picture = async (name) => { if (!pictures) return; await p.rest(); await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `people-${name}-${size.width}.png`), await p.shot()); };
  const settles = async (what, why) => { try { await p.until(what, at + why); return true; } catch { hold(false, at + why); return false; } };
  const press = (label) => p.run(`[...document.querySelectorAll('button, [role=menuitem]')].find((x) => (x.ariaLabel || x.textContent.trim()) === ${JSON.stringify(label)} && x.offsetParent && !x.closest('c-sidenav'))?.click()`);
  const last = (what) => `window.__dev.asked.filter((a) => a.do === ${JSON.stringify(what)}).at(-1)`;
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await p.run("window.__dev.ready.then(() => 0)");

  await go(p, "photoPeople", {});
  await settles("document.querySelectorAll('.ph-person canvas').length === 7", "seven people, each with a face");
  hold(await p.run("[...document.querySelectorAll('.ph-person .name')].slice(0, 4).map((n) => n.textContent).join()") === "Ada,Bo,Cy,Add a name", at + "who has a name stands first");
  hold(await p.run("document.documentElement.scrollWidth <= innerWidth && [...document.querySelectorAll('.ph-person')].every((x) => x.getBoundingClientRect().right <= innerWidth)"), at + "nothing hangs over the side");
  await picture("page");

  // a name, and one that somebody has
  const key = await p.run("document.querySelectorAll('.ph-person')[3].dataset.key");
  const write = (name) => p.run(`(() => { const i = document.querySelector('.ph-head c-inline-field input'); i.focus(); i.value = ${JSON.stringify(name)}; i.dispatchEvent(new Event('change', { bubbles: true })); i.blur(); })()`);
  await p.run("document.querySelectorAll('.ph-person')[3].click()");
  await settles("document.querySelectorAll('.ph-tile canvas').length > 3 && document.querySelector('.ph-head c-inline-field input')", "their photos");
  hold(await p.run(`document.querySelectorAll('.ph-tile').length > 0 && [...document.querySelectorAll('.ph-tile')].every((t) => window.__dev.who.find((w) => w.key === '${key}').photos.includes(t.dataset.id))`), at + "theirs alone");
  await picture("one");
  await write("Dee Example");
  await settles(`window.__dev.who.find((w) => w.key === '${key}').name === 'Dee Example'`, "the name is kept");
  await write("ada");
  await settles("document.querySelector('.c-popup')", "it is asked whether they are the same Ada");
  await picture("asked");
  await press("Somebody else");
  await settles(`window.__dev.who.find((w) => w.key === '${key}').name === 'ada'`, "two can have one name");

  // taken out of two photos, and given to a new person
  const pick = (n) => p.run(`(async () => { [...document.querySelectorAll('c-button button')].find((x) => x.textContent.trim() === 'Select').click(); await new Promise((r) => setTimeout(r, 50)); [...document.querySelectorAll('.ph-tile')].slice(0, ${n}).forEach((t) => t.click()); })()`);
  await pick(2);
  await settles("document.querySelector('.ph-many h2')?.textContent === '2 selected'", "two are selected");
  await press("More");
  await settles("[...document.querySelectorAll('[role=menuitem]')].some((x) => x.textContent.includes('Not this person'))", "what can be done with them");
  await picture("acts");
  await press("Somebody else…");
  await settles("document.querySelector('.ph-who .ph-person')", "who it is");
  await picture("who");
  await p.run("(() => { const i = document.querySelector('.ph-who input'); i.value = 'Eve'; i.dispatchEvent(new Event('input', { bubbles: true })); })()");
  await press("Save");
  await settles("window.__dev.who.some((w) => w.name === 'Eve' && w.photos.length === 2)", "a new person with the two");

  // the details of a photo say who is in it
  await p.run("document.querySelector('.ph-tile').click()");
  await settles("document.querySelector('.ph-viewer .ph-in .ph-person')", "who is in a photo");
  await p.run("[...document.querySelectorAll('.ph-viewer button')].find((x) => x.ariaLabel === 'Details')?.click()");
  await picture("in");
  await p.key("Escape");

  // one pair, then the rest at once; and one Undo for them
  await go(p, "photoSame", {});
  await settles("document.querySelectorAll('.ph-pair .ph-face canvas').length === 6", "three pairs");
  await picture("same");
  await p.run("[...document.querySelectorAll('.ph-pair')][0].querySelectorAll('.yes button')[0].click()");
  await settles(`document.querySelectorAll('.ph-pair').length === 2 && ${last("personSame")}.same === false`, "not the same: the question is gone");
  await press("Select all");
  await settles("[...document.querySelectorAll('.ph-head button')].some((x) => x.textContent.trim() === 'Same person (2)' && !x.disabled)", "both are selected");
  await picture("same-all");
  await press("Same person (2)");
  await settles(`document.querySelector('.ph-same .empty') && ${last("personSame")}.pairs.length === 2`, "both are said at once");
  hold(await p.run("window.__dev.who.filter((w) => !w.photos.length).length") === 2, at + "two are joined to others");
  await picture("none");
  await settles("[...document.querySelectorAll('button')].some((x) => x.textContent.trim() === 'Undo' && x.offsetParent)", "it is said, with Undo");
  await press("Undo");
  await settles("window.__dev.who.every((w) => w.photos.length)", "one Undo parts them again");

  // hidden, and shown again
  await go(p, "photos", { view: "person/" + key });
  await settles("document.querySelector('.ph-people-tools button')", "more to do");
  await press("More");
  await settles("[...document.querySelectorAll('[role=menuitem]')].some((x) => x.textContent.includes('Hide from People'))", "the menu");
  await picture("menu");
  await press("Hide from People");
  await settles(`document.querySelector('.ph-person') && !document.querySelector('.ph-person[data-key="${key}"]')`, "not on the page any more");
  await go(p, "photoPeople", { hidden: true });
  await settles(`document.querySelector('.ph-person[data-key="${key}"]')`, "among the hidden");
  await picture("hidden");

  // the model that tells faces apart, in Settings
  const says = (words) => `[...document.querySelectorAll('c-settings .sect p')].some((x) => x.offsetParent && x.textContent.includes(${JSON.stringify(words)}))`;
  const choose = (v) => p.run(`(() => { const s = document.querySelector('c-settings .sect c-select[data-of=faces] select'); s.value = ${JSON.stringify(v)}; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  await go(p, "photosSettings", {});
  await settles(says("Downloading, 44 %"), "how far the download is");
  await p.run("document.querySelector('c-settings .sect c-select[data-of=faces]').scrollIntoView({ block: 'center' })");
  await picture("model");
  await choose("b2");
  await settles(`${says("1,200 of 3,000 photos looked at")} && ${last("peopleModelChoose")}.model === 'b2'`, "another is chosen, and looks");
  await choose("own");
  await settles(`document.querySelector('c-settings .sect c-select[data-of=faces] select').selectedOptions[0].text === 'my faces.onnx' && !${says("looked at")}`, "a file of one's own, and nothing said once all is done");
  await picture("model-own");
  await p.close();

  const q = await page(b, { ...size, script: DEVICE({ photos: 20, years: 1 }) });
  await q.open(site.url);
  await q.until("document.querySelector('.home-page .app')", "Home");
  await go(q, "photoPeople", {});
  try { await q.until("document.querySelector('.ph-main .empty')?.textContent.includes('People is off')", "off"); } catch { hold(false, at + "switched off, it says so"); }
  if (pictures) await writeFile(join(pictures, `people-off-${size.width}.png`), await q.shot());
  await q.close();
}
await b.close?.();
site.close?.();
if (failed.length) { console.error(`${failed.length} not so`); process.exit(1); }
console.log("People: all as it should be");
process.exit(0);
