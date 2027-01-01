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

// Shots of one moment are one tile with a count; opened they are all there;
// another is put on top, one taken out, and what is done to one is done to all
parts.series = async () => {
  for (const size of [WIDE, PHONE]) {
    const p = await photos(size, { photos: 60, years: 1, series: [[2, 5], [9, 3]] });
    const id = (n) => p.run(`window.__dev.all[${n}].id`), ids = await Promise.all([2, 3, 4, 5, 6].map(id));
    const tile = (i) => `document.querySelector('.ph-tile[data-id="${i}"]')`, toast = (t) => `[...document.querySelectorAll('.c-toast')].at(-1)?.textContent.includes(${JSON.stringify(t)})`;
    const undo = () => p.run("[...[...document.querySelectorAll('.c-toast')].at(-1).querySelectorAll('button')].find((b) => b.textContent.includes('Undo')).click()");
    const count = (i, n) => `${tile(i)}?.querySelector('.ph-of')?.textContent === '${n}'`;
    await p.settles(count(ids[0], 5), "the one on top says how many it is");
    hold(await p.run(`${JSON.stringify(ids.slice(1))}.every((i) => !document.querySelector('.ph-tile[data-id="' + i + '"]'))`), "those under it are not in the grid");
    hold((await p.run(`${tile(ids[0])}.ariaLabel`)).endsWith(", 5 similar"), "a screen reader hears it");
    hold(await p.run(`document.querySelector(".ph-head").textContent.includes("59 photos")`), "the count is of all the photos, those under another too");
    await p.picture("series-grid");
    // opened: the strip, and another on top
    await p.run(`${tile(ids[0])}.click()`);
    await p.settles("document.querySelectorAll('.ph-shots button').length === 5", "opened, all five are there");
    hold(await p.run("document.querySelector('.ph-shots [aria-current]').ariaLabel") === "5 of 5, on top", "the one on top is shown");
    await p.until("document.querySelectorAll('.ph-shots button img, .ph-shots button canvas').length === 5", "their pictures");
    await p.picture("series-open");
    await p.run("document.querySelectorAll('.ph-shots button')[1].click()");
    await p.settles("document.querySelector('.ph-shots [aria-current]')?.ariaLabel === '2 of 5' && document.querySelector('.ph-viewer .ph-pic')", "another is shown by a press");
    await p.picture("series-other");
    // Next goes on through the timeline from there, and Back comes to it again
    await p.key("ArrowRight");
    await p.settles(`${AT} === 7`, "Next goes on to the photo after the series");
    await p.key("ArrowLeft");
    await p.settles(`${AT} === 5 && document.querySelector('.ph-shots [aria-current]')`, "and back to the shot picked");
    const act = async (t) => { if (await p.run(`Boolean([...document.querySelectorAll('.ph-bar button')].find((b) => b.ariaLabel === ${JSON.stringify(t)} && b.offsetParent))`)) return p.press(t); await p.press("More"); await p.until(`[...document.querySelectorAll('[role^=menuitem]')].some((b) => b.textContent.trim() === ${JSON.stringify(t)})`, `${t} in More`); await p.run(`[...document.querySelectorAll('[role^=menuitem]')].find((b) => b.textContent.trim() === ${JSON.stringify(t)}).click()`); };
    await act("Put on top");
    await p.settles(toast("Put on top"), "it is said");
    await p.settles("document.querySelector('.ph-shots [aria-current]')?.ariaLabel === '2 of 5, on top'", "and seen");
    await p.key("Escape");
    await p.settles(count(ids[3], 5), "the grid has the other one on top");
    // the open one on top is archived with all it shows for, and Undo brings them back
    await p.run(`${tile(ids[3])}.click()`);
    await p.until("document.querySelectorAll('.ph-shots button').length === 5", "opened");
    await act("Archive");
    await p.settles(toast("5 photos archived"), "Archive on the one on top takes the whole series");
    hold(await p.run(`${JSON.stringify(ids)}.every((i) => window.__dev.byId.get(i).archived) && window.__dev.all.filter((e) => e.archived).length === 5`), "those five and no other are archived");
    await undo();
    await p.settles("window.__dev.all.every((e) => !e.archived)", "and back");
    await p.key("Escape");
    await p.settles(count(ids[3], 5), "in the grid again");
    // one taken out stands by itself, and Undo puts it back
    await p.run(`${tile(ids[3])}.click()`);
    await p.until("document.querySelectorAll('.ph-shots button').length === 5", "opened again");
    await act("Show by itself");
    await p.settles(`${toast("Shows by itself")} && document.querySelector('.ph-viewer') && !document.querySelector('.ph-shots')`, "taken out, it has no strip");
    await p.key("Escape");
    await p.settles(`${tile(ids[3])} && !${tile(ids[3])}.querySelector('.ph-of') && [...document.querySelectorAll('.ph-of')].some((c) => c.textContent === '4')`, "by itself in the grid, and four are left");
    await undo();
    await p.settles(count(ids[3], 5), "Undo puts it back, on top as it was");
    // selected, it counts as all it is, and all of it goes and comes back
    await p.press("Select");
    await p.run(`${tile(ids[3])}.click()`);
    await p.settles("document.querySelector('.ph-many').textContent.includes('5 selected')", "one closed series selected is five photos");
    await p.picture("series-selected");
    await p.press("Move to Trash");
    await p.settles(toast("5 photos moved to Trash"), "all five are said");
    hold(await p.run(`${JSON.stringify(ids)}.every((i) => window.__dev.byId.get(i).trashed) && window.__dev.all.filter((e) => e.trashed).length === 5 + window.__dev.all.filter((e, k) => k % 97 === 50).length`), "those five and no other are in Trash");
    await undo();
    await p.settles(count(ids[3], 5), "and back with one Undo");
    // put together by hand
    const two = await Promise.all([0, 1].map(id));
    await p.press("Select");
    for (const i of two) await p.run(`${tile(i)}.click()`);
    await p.press("More");
    await p.until("[...document.querySelectorAll('[role^=menuitem]')].some((b) => b.textContent.trim() === 'Show as one')", "Show as one");
    await p.run("[...document.querySelectorAll('[role^=menuitem]')].find((b) => b.textContent.trim() === 'Show as one').click()");
    await p.settles(count(two[0], 2), "two put together show as one");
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

// many photos at once: the ring, a run, a drag, all; then what is done to them
parts.many = async () => {
  const toast = (t) => `[...document.querySelectorAll('.c-toast')].at(-1)?.textContent.includes(${JSON.stringify(t)})`;
  const said = (n) => `document.querySelector('.ph-many:not([hidden]) h2')?.textContent === '${n} selected'`;
  const spot = (p, n, dx = .5, dy = .5) => p.run(`(() => { const r = document.querySelectorAll('.ph-tile')[${n}].getBoundingClientRect(); return [r.left + ${dx <= 1 ? `r.width * ${dx}` : dx}, r.top + ${dy <= 1 ? `r.height * ${dy}` : dy}]; })()`);
  const mouse = (p, type, [x, y], more = {}) => p.send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: type === "mouseMoved" ? 0 : 1, ...more });
  const drag = async (p, from, to) => { await mouse(p, "mousePressed", from); for (let i = 1; i <= 6; i++) await mouse(p, "mouseMoved", [from[0] + (to[0] - from[0]) * i / 6, from[1] + (to[1] - from[1]) * i / 6]); await mouse(p, "mouseReleased", to); };
  const count = (p, what) => p.run(`window.__dev.all.filter((e) => e.${what}).length`);
  const p = await photos(WIDE, { photos: 300, years: 1 });
  await p.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: (await spot(p, 1))[0], y: (await spot(p, 1))[1] });
  await p.picture("many-hover");
  const stood = await spot(p, 1, 16, 16);
  await p.click(...stood);
  await p.settles(said(1), "the ring takes its photo");
  hold(String(await spot(p, 1, 16, 16)) === String(stood), "the grid stays where it was");
  hold(await p.run("getComputedStyle(document.querySelector('.ph-tile.picked'), '::after').content") !== '""', "a picked photo under the mouse has its tick");
  hold(await p.run("!document.querySelector('.ph-viewer')"), "and does not open it");
  await mouse(p, "mousePressed", await spot(p, 5), { modifiers: 8 });
  await mouse(p, "mouseReleased", await spot(p, 5), { modifiers: 8 });
  await p.settles(said(5), "shift takes the run");
  hold(await p.run("document.querySelector('.ph-many').getBoundingClientRect().right < innerWidth"), "the bar ends inside the window");
  await p.picture("many-five");
  await p.key("Escape");
  await p.settles("document.querySelector('.ph-many').hidden && !document.querySelector('.ph-tile.picked')", "Escape ends it");
  await drag(p, await spot(p, 0, 16, 16), await spot(p, 3));
  await p.settles(said(4), "a drag from a ring paints");
  // to Trash, and all back with one Undo
  const before = await count(p, "trashed"), favourites = await count(p, "favourite");
  await p.key("Delete");
  await p.settles(toast("4 photos moved to Trash"), "it is said");
  hold(await count(p, "trashed") === before + 4, "the four are in Trash");
  await p.picture("many-trashed");
  await p.press("Undo");
  await p.settles(`window.__dev.all.filter((e) => e.trashed).length === ${before}`, "one Undo brings them all back");
  await p.settles("document.querySelectorAll('.ph-tile canvas').length > 3", "the grid again");
  // all there is, months not on the screen included
  await p.send("Input.dispatchKeyEvent", { type: "keyDown", key: "a", code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 2 });
  const all = await p.run("window.__dev.all.filter((e) => !e.trashed && !e.hidden).length");
  await p.settles(said(all), `Ctrl and A takes all ${all}`);
  await p.press("Favourite");
  await p.settles(toast("added to Favourites"), "all are favourites");
  hold(await p.run("window.__dev.all.every((e) => e.trashed || e.hidden || e.favourite)"), "every one of them");
  await p.press("Undo");
  await p.settles(`window.__dev.all.filter((e) => e.favourite).length === ${favourites}`, "Undo leaves those that were favourites before");
  // into an album, and out again with Undo: only what was not in it
  await p.until("document.querySelectorAll('.ph-tile canvas').length > 3", "the grid");
  await p.click(...await spot(p, 0, 16, 16));
  await p.click(...await spot(p, 1));
  await p.settles(said(2), "two");
  await p.press("Add to album");
  await p.settles("[...document.querySelectorAll('.ph-to .name')].some((n) => n.textContent === 'Iceland')", "the albums are offered");
  await p.picture("many-albums");
  const iceland = "window.__dev.albums.find((a) => a.name === 'Iceland').items.length", was = await p.run(iceland);
  await p.run("[...document.querySelectorAll('.ph-to')].find((b) => b.textContent.includes('Iceland')).click()");
  await p.settles(`${toast("Added to Iceland")} && ${iceland} === ${was + 2}`, "both are in it");
  await p.press("Undo");
  await p.settles(`${iceland} === ${was}`, "and out of it again");
  // one that fails is said, and nothing is claimed
  await p.click(...await spot(p, 0, 16, 16));
  await p.run("window.__dev.fail = 'hide'");
  await p.press("Hide");
  await p.settles("document.querySelector('.c-toast.error')", "a failure is said");
  hold(!await p.run(toast("photos hidden")), "and not called done");
  // what another part of Photos adds (acts.js): under More, off when there are too many, and told the photos
  await p.run(`import("./screens/photos/acts.js").then(({ addAct }) => {
    addAct({ title: "Collage", icon: "grid", most: 2, does: ({ ids, view }) => { window.__did = [ids.length, view]; } });
    addAct({ title: (of) => "Look at " + of.length, icon: "photos", bar: true, views: ["timeline"], least: 2, does: () => false });
  })`);
  await go(p, "photos", { view: "timeline" });
  await p.until("document.querySelectorAll('.ph-tile canvas').length > 3", "the grid again");
  const inBar = "[...document.querySelectorAll('.ph-many-acts > *')].find((b) => /^Look at/.test(b.label))";
  const inMore = "[...document.querySelectorAll('[role=menu] button')].find((b) => b.textContent.trim() === 'Collage')";
  const more = () => p.run("[...document.querySelectorAll('.ph-many-acts button')].find((b) => b.ariaLabel === 'More').click()");
  await p.click(...await spot(p, 0, 16, 16));
  hold(await p.run(`${inBar}.disabled`), "one that takes two is off with one");
  for (const n of [1, 2]) await p.click(...await spot(p, n));
  hold(await p.run(`${inBar}.label === "Look at 3" && !${inBar}.disabled`), "and on with three, in words of its own");
  await more();
  await p.settles(`${inMore}?.disabled`, "one that takes two at most is off with three");
  await p.picture("many-more");
  await p.key("Escape");
  await p.click(...await spot(p, 2));
  await more();
  await p.settles(`${inMore} && !${inMore}.disabled`, "and on with two");
  await p.run(`${inMore}.click()`);
  await p.settles("window.__did?.join() === '2,timeline' && document.querySelector('.ph-many').hidden", "it is told them, and selecting ends");
  await p.close();
  // Trash offers Restore alone
  const t = await photos(WIDE, { photos: 800 }, "trash");
  await t.click(...await spot(t, 0, 16, 16));
  await t.settles(said(1), "one in Trash");
  await t.picture("many-in-trash");
  hold(await t.run("[...document.querySelectorAll('.ph-many-acts > *')].map((b) => b.label).join()") === "Restore", "Trash offers Restore alone");
  const gone = await count(t, "trashed");
  await t.press("Restore");
  await t.settles(`window.__dev.all.filter((e) => e.trashed).length === ${gone - 1}`, "it is restored");
  await t.close();
  // a phone: a held finger, the acts at the foot
  const q = await photos(PHONE, { photos: 300, years: 1 });
  const touch = (type, at) => q.send("Input.dispatchTouchEvent", { type, touchPoints: at ? [{ x: at[0], y: at[1] }] : [] });
  await touch("touchStart", await spot(q, 1));
  await q.settles(said(1), "a held finger takes its photo");
  const to = await spot(q, 4);
  await touch("touchMove", to);
  await q.settles(said(4), "and goes on painting");
  await touch("touchEnd");
  await q.tap(...await spot(q, 7));
  await q.settles(said(5), "a tap takes one more");
  await q.picture("many-phone");
  hold(await q.run("(() => { const r = document.querySelector('.ph-many-acts').getBoundingClientRect(); return r.bottom === innerHeight && r.left === 0 && r.right === innerWidth && [...document.querySelectorAll('.ph-many-acts > *')].every((b) => b.getBoundingClientRect().right <= innerWidth); })()"), "the acts are at the foot, all on the screen");
  // other parts' acts among them, on the narrowest phone too: Hide is under More
  await q.close();
  for (const width of [PHONE.width, 360]) {
    const n = await photos({ ...PHONE, width }, { photos: 60, years: 1 });
    await n.run(`import("./screens/photos/acts.js").then(({ addAct }) => { addAct({ title: "Collage", icon: "grid", does: () => {} }); addAct({ title: "Archive", icon: "box", bar: true, does: () => {} }); })`);
    await n.press("Select");
    await n.tap(...await spot(n, 2));
    await n.settles(said(1), "one taken");
    hold(await n.run("(() => { const all = [...document.querySelectorAll('.ph-many-acts > *')].map((b) => b.getBoundingClientRect()); return all.length === 5 && all.every((r, i) => r.left >= 0 && r.right <= innerWidth && (!i || r.left >= all[i - 1].right)); })()"), `every act is on a screen of ${width}, none over another`);
    await n.press("More");
    await n.settles("document.querySelector('.c-menu button')", "More opens");
    hold(/^Hide,(.+,)?Collage,Archive$/.test(await n.run("[...document.querySelectorAll('.c-menu button')].map((b) => b.textContent.trim()).join()")), "with Hide and what others add, each part's own before the two added here");
    await n.picture(`many-more-${width}`);
    await n.run("document.querySelector('.c-menu button').click()");
    await n.settles("window.__dev.all.filter((e) => e.hidden).length === 1", "and it hides");
    await n.close();
  }
};
// what other parts add to the screen for one photo (one.js): rows of the
// details, buttons and lines under More, and the photo drawn again
parts.one = async () => {
  const p = await photos(WIDE, { photos: 60, years: 1 });
  await p.run(`Promise.all([import("./screens/photos/one.js"), import("./screens/photos/acts.js")]).then(([one, { addAct }]) => {
    window.__one = one; window.__told = []; window.__n = 0;
    one.onShown((o) => window.__told.push(o && window.__dev.all.findIndex((e) => e.id === o.id)));
    one.addFact({ name: "People", at: 50, shows: (d, o) => "Ann, photo " + window.__n, act: { title: "Change", about: "Change who it is", does: (o) => { window.__changed = o.id; } } });
    one.addFact({ name: "Broken", at: 15, shows: () => { throw new Error("no"); } });
    one.addFact({ name: "Nothing", at: 16, shows: () => "" });
    one.addFact({ name: "Size", at: 30, shows: () => "another's words" });
    one.addFact({ name: "Slow", at: 25, late: true, shows: () => Promise.resolve("late") });
    one.addViewAct({ title: "Play the moment", icon: "play", fits: (o) => o.entry.id === window.__dev.all[1].id, does: ({ ids }) => { window.__played = ids; } });
    addAct({ title: (of) => (of[0]?.flags & 1 ? "Loved" : "Put away"), icon: "box", bar: true, one: true, key: "z", on: (o) => Boolean(o.entry.flags & 1), does: ({ ids, one: o }) => (o ? o.away("hide", true) : undefined) });
    addAct({ title: "Collage", icon: "grid", does: () => {} });
  })`);
  const names = "[...document.querySelectorAll('.ph-fact > span:first-child')].map((x) => x.textContent).join()";
  const at = async (n, what) => p.settles(`window.__told.at(-1) === ${n}`, what);
  await p.run("document.querySelector('.ph-tile').click()");
  await at(0, "told which photo is shown");
  await p.settles(`${names}.includes('People')`, "its details");
  await p.key("i");
  await p.settles(`${names} === 'Taken,Camera,Lens,Exposure,Slow,Size,Place,People,File' || ${names} === 'Taken,Camera,Lens,Exposure,Slow,Size,People,File'`, "each row in its place, the late ones too, a broken one left out");
  hold(await p.run("document.querySelector('.ph-facts').textContent.includes(\"another's words\") && !document.querySelector('.ph-facts').textContent.includes('megapixels')"), "a row said again is the later one");
  await p.picture("one-facts");
  await p.press("Change");
  hold(await p.run("window.__changed === window.__dev.all[0].id"), "the row's button is told the photo");
  await p.run("window.__n = 1; window.__one.drawAgain(window.__dev.all[5].id)");
  await p.rest();
  hold(await p.run("document.querySelector('.ph-facts').textContent.includes('photo 0')"), "another photo's change does not draw it");
  await p.run("document.querySelector('.ph-caption textarea').focus()");
  await p.run("document.execCommand('insertText', false, 'on the hill'); window.__one.drawAgain(window.__dev.all[0].id)");
  await p.settles("document.querySelector('.ph-facts').textContent.includes('photo 1')", "drawn again once asked");
  await p.settles("window.__dev.all[0].caption === 'on the hill' && document.querySelector('.ph-caption textarea').value === 'on the hill'", "and words being written are kept");
  const seen = (label) => p.run(`[...document.querySelectorAll('.ph-bar .ph-act')].some((b) => b.ariaLabel === ${JSON.stringify(label)} && b.offsetParent)`);
  hold(await seen("Put away") && !await seen("More"), "one for both lists has its button, and More is not there for nothing");
  await p.run("document.querySelector('.ph-viewer').scrollTop = 0; document.activeElement?.blur()");
  await p.key("ArrowRight");
  await at(1, "the next photo");
  hold(await seen("More"), "More is there for a photo that has something in it");
  await p.press("More");
  await p.settles("document.querySelector('.c-menu button')", "More opens");
  hold(await p.run("[...document.querySelectorAll('.c-menu button')].map((b) => b.textContent.trim()).join()") === "Play the moment", "with what is for this photo, and not what is for many alone");
  await p.picture("one-more");
  await p.run("document.querySelector('.c-menu button').click()");
  hold(await p.run("window.__played?.join() === window.__dev.all[1].id"), "and it is told the photo");
  await p.key("z");
  await at(2, "what takes it away goes on to the next");
  hold(await p.run("window.__dev.all[1].hidden"), "and it is done");
  // one that stands for several: another of them in its place, and all of
  // them gone at once, with one Undo
  await p.run("import('./screens/photos/one.js').then((m) => m.onShown((o) => { window.__it = o ?? window.__it; })).then(() => 0)");
  await p.run("window.__it.swap(window.__dev.all[9])");
  await at(9, "another photo in its place");
  await p.key("ArrowRight");
  await at(3, "and the next is the one that was next before");
  await p.key("ArrowLeft");
  await at(9, "and back to it");
  await p.run("window.__it.away('hide', true, [window.__dev.all[2].id, window.__dev.all[9].id]).then(() => 0)");
  await at(3, "all of them gone, the next is shown");
  hold(await p.run("window.__dev.all[2].hidden && window.__dev.all[9].hidden"), "and all are hidden");
  await p.run("[...document.querySelectorAll('button')].filter((b) => b.textContent.trim() === 'Undo').at(-1).click()"); // the one before has its own still
  await p.settles("!window.__dev.all[2].hidden && !window.__dev.all[9].hidden", "one Undo for them");
  await p.key("Escape");
  await p.settles("window.__told.at(-1) === null", "told when the viewer is left");
  await p.close();
  // all its buttons are on a phone's screen, More among them
  const q = await photos(PHONE, { photos: 60, years: 1 });
  await q.run(`import("./screens/photos/one.js").then((m) => m.addViewAct({ title: "Play the moment", icon: "play", bar: true, does: () => {} }))`);
  await q.run("document.querySelector('.ph-tile').click()");
  await q.settles("[...document.querySelectorAll('.ph-bar .ph-act')].some((b) => b.ariaLabel === 'More' && b.offsetParent)", "on a phone it is under More");
  hold(await q.run("[...document.querySelectorAll('.ph-bar .ph-act')].every((b) => !b.offsetParent || (b.getBoundingClientRect().right <= innerWidth && b.getBoundingClientRect().width >= 40))"), "every button is on the screen and large enough");
  await q.picture("one-phone");
  // opened from an album, what others add is told which
  await q.run(`Promise.all([import("./app.js"), import("./screens/photos/one.js")]).then(([m, one]) => { window.__of = []; one.onShown((o) => window.__of.push(o?.album)); const a = window.__dev.albums[0]; m.go("photo", { view: "timeline", id: a.items[0], from: { album: a.id } }); return 0; })`);
  await q.settles("window.__of.at(-1) === window.__dev.albums[0].id", "the album it was opened from");
  // from another app it is only looked at
  await q.run(`import("./app.js").then((m) => { m.go("photo", { id: window.__dev.all[3].id, readOnly: true, among: [], from: {} }); return 0; })`);
  await q.settles("document.querySelector('.ph-fact')", "from Files");
  hold(await q.run("![...document.querySelectorAll('.ph-bar .ph-act')].some((b) => b.ariaLabel === 'More') && !document.querySelector('.ph-fact c-button')"), "nothing there changes it");
  await q.close();
};

// out of the timeline at one press, and back with one Undo: the page does not
// wait for the device, which is made slow here
parts.archive = async () => {
  const toast = (t) => `[...document.querySelectorAll('.c-toast')].at(-1)?.textContent.includes(${JSON.stringify(t)})`;
  const archived = "window.__dev.all.filter((e) => e.archived).length", empty = "document.querySelector('.ph-scroll .empty')";
  // the one to do it, not the page of that name at the side
  const archive = (p) => p.run("[...document.querySelectorAll('.ph-main button, .ph-viewer button')].findLast((x) => x.ariaLabel === 'Archive' && x.offsetParent).click()");
  // from the press until the frame that shows it is drawn
  const timed = (p, label, then) => p.run(`(async () => {
    const b = [...document.querySelectorAll('button')].findLast((x) => (x.ariaLabel || x.textContent.trim()) === ${JSON.stringify(label)} && x.offsetParent), from = performance.now();
    b.click();
    while (!(${then})) { if (performance.now() - from > 5000) return 1e9; await new Promise(requestAnimationFrame); }
    await new Promise((r) => requestAnimationFrame(() => setTimeout(r)));
    return Math.round(performance.now() - from);
  })()`);
  for (const size of [WIDE, PHONE]) {
    const p = await photos(size, { photos: 1011, years: 2 });
    const n = await p.run("window.__dev.all.filter((e) => !e.trashed).length");
    hold(n >= 1000, `a thousand photos and more: ${n}`);
    await p.press("Select");
    await p.press("Select all");
    await p.settles(`document.querySelector('.ph-many h2').textContent === '${n.toLocaleString("en-US")} selected'`, "all are selected");
    await p.picture("archive-selected");
    hold(await p.run("[...document.querySelectorAll('.ph-many-acts > *')].every((b) => b.getBoundingClientRect().right <= innerWidth)"), "all that can be done is on the screen");
    await p.run("window.__dev.slow = 300");
    // on a phone it is under More
    if (size === PHONE) { await p.press("More"); await p.until("[...document.querySelectorAll('.c-menu button')].some((b) => b.textContent.trim() === 'Archive')", "the menu"); await p.picture("archive-more"); }
    const there = await timed(p, "Archive", empty);
    await p.settles(toast(`${n.toLocaleString("en-US")} photos archived`), "it is said once the device has them all");
    hold(await p.run(archived) === n, "every one is archived");
    const back = await timed(p, "Undo", `!${empty} && document.querySelectorAll('.ph-tile').length > 3`);
    await p.settles(`${archived} === 0`, "and back on the device");
    console.log(`${n} photos at ${size.width} px: gone ${there} ms after the press, back ${back} ms after Undo`);
    hold(there <= 100 && back <= 100, "each shown within a tenth of a second");
    await p.run("window.__dev.slow = 0");
    await p.close();
  }
  // its page, and back from there; the place in time is its own again
  const p = await photos(WIDE, { photos: 60, years: 1 });
  const first = await p.run("document.querySelector('.ph-tile').dataset.id");
  await p.run("document.querySelector('.ph-tile').click()");
  await p.until("document.querySelector('.ph-viewer .ph-pic')", "a photo");
  await archive(p);
  await p.settles(`${toast("Archived")} && ${archived} === 1`, "archived from the open photo");
  await p.picture("archive-viewer");
  await go(p, "photos", { view: "archive" });
  await p.settles(`document.querySelectorAll('.ph-tile').length === 1 && document.querySelector('.ph-tile').dataset.id === '${first}'`, "it is on the page Archive");
  await p.until("document.querySelector('.ph-tile canvas')", "its picture");
  await p.picture("archive-page");
  await p.press("Select");
  await p.press("Select all");
  await p.press("Put back in the timeline");
  await p.settles(`${empty}?.textContent === 'Nothing archived' && ${archived} === 0`, "put back from there");
  await go(p, "photos", { view: "timeline" });
  await p.settles(`document.querySelector('.ph-tile')?.dataset.id === '${first}'`, "where it was in time");
  // what the device does not do is said, and the photos stand there again
  await p.press("Select");
  await p.press("Select all");
  await p.run("window.__dev.fail = 'archive'");
  await archive(p);
  await p.settles(`document.querySelector('.c-toast.error') && document.querySelectorAll('.ph-tile').length > 3`, "a failure is said, and the grid is as the device has it");
  await p.run("window.__dev.fail = null");
  // in an album it stays, and says what it is
  const album = await p.run("window.__dev.albums[0].id");
  await go(p, "photoAlbum", { album });
  await p.until("document.querySelectorAll('.ph-sq').length > 3", "an album");
  const many = await p.run("document.querySelectorAll('.ph-sq').length");
  await p.run("document.querySelector('.ph-sq').click()");
  await p.until("document.querySelector('.ph-viewer .ph-pic')", "a photo of it");
  await archive(p);
  await p.settles(`${toast("Archived")} && [...document.querySelectorAll('.ph-viewer button')].some((b) => b.ariaLabel === 'Put back in the timeline')`, "archived from an album, it stays in view");
  await p.key("Escape");
  await p.settles(`document.querySelectorAll('.ph-sq').length === ${many}`, "and in the album");
  await p.close();
};

const only = process.env.ONLY?.split(",") ?? Object.keys(parts);
for (const name of only) { await parts[name](); console.log(`${name}: looked at`); }
await b.close();
await site.close();
if (failed.length) { console.error(`${failed.length} not so`); process.exit(1); }
console.log("Photos every day: as it should be");
