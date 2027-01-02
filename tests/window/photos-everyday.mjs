// Photos used as one uses it every day, in a real window: what is pressed and
// what then stands on the page and in the (made-up) library.
//   node photos-everyday.mjs <app/web> <chromium> [folder for pictures]
// The app's own pages with a made-up device (photos-device.mjs); nothing is
// asked of any network.
import { spawnSync } from "node:child_process";
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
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
  // the lines of the menu that is open (the header's own are on the page, closed)
  await p.run("window.__menu = () => [...document.querySelectorAll('.c-menu button')].filter((b) => b.offsetParent); 0");
  await go(p, "photos", { view });
  if (!device.empty) await p.until("document.querySelectorAll('.ph-tile canvas').length > 3", `${view}: its tiles`);
  p.picture = async (name) => { if (!pictures) return; await p.rest(); await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `${name}-${size.width}.png`), await p.shot()); };
  p.press = (label) => p.run(`[...document.querySelectorAll('button')].find((x) => (x.ariaLabel || x.textContent.trim()) === ${JSON.stringify(label)} && x.checkVisibility({ visibilityProperty: true }))?.click()`);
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
    hold(await p.run("window.__photos.count === 59"), "the count is of all the photos, those under another too");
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
  await p.press("More");
    await p.settles("window.__menu().some((b) => b.textContent.trim() === 'Hide')", "Hide is under More");
    await p.run("window.__menu().find((b) => b.textContent.trim() === 'Hide').click()");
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
const spot = (p, n, dx = .5, dy = .5) => p.run(`(() => { const r = document.querySelectorAll('.ph-tile')[${n}].getBoundingClientRect(); return [r.left + ${dx <= 1 ? `r.width * ${dx}` : dx}, r.top + ${dy <= 1 ? `r.height * ${dy}` : dy}]; })()`);
parts.many = async () => {
  const toast = (t) => `[...document.querySelectorAll('.c-toast')].at(-1)?.textContent.includes(${JSON.stringify(t)})`;
  const said = (n) => `document.querySelector('.ph-many:not([hidden]) h2')?.textContent === '${n} selected'`;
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
    addAct({ title: "Two", icon: "grid", most: 2, does: ({ ids, view }) => { window.__did = [ids.length, view]; } });
    addAct({ title: (of) => "Look at " + of.length, icon: "photos", bar: true, views: ["timeline"], least: 2, does: () => false });
  })`);
  await go(p, "photos", { view: "timeline" });
  await p.until("document.querySelectorAll('.ph-tile canvas').length > 3", "the grid again");
  const inBar = "[...document.querySelectorAll('.ph-many-acts > *')].find((b) => /^Look at/.test(b.label))";
  const inMore = "[...document.querySelectorAll('[role=menu] button')].find((b) => b.textContent.trim() === 'Two')";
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
  await t.run("document.querySelector('.ph-scroll').scrollTop = 900");
  await t.settles("/20\\d\\d$/.test(document.querySelector('.ph-count').textContent)", "scrolled, Trash says the month");
  await t.press("Empty Trash");
  await t.settles(`document.querySelector('.c-popup')?.textContent.includes(': ' + window.__photos.count.toLocaleString() + ' photos.')`, "and its question still says how many are deleted");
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
    const n = await photos({ ...PHONE, width }, { photos: 60, years: 1, org: true });
    await n.run(`import("./screens/photos/acts.js").then(({ addAct }) => { addAct({ title: "Archive", icon: "box", bar: true, does: () => {} }); })`);
    await n.press("Select");
    await n.tap(...await spot(n, 2));
    await n.settles(said(1), "one taken");
    hold(await n.run("(() => { const all = [...document.querySelectorAll('.ph-many-acts > *')].map((b) => b.getBoundingClientRect()); return all.length === 6 && all.every((r, i) => r.left >= 0 && r.right <= innerWidth && (!i || r.left >= all[i - 1].right)); })()"), `every act is on a screen of ${width}, none over another`);
    const gap = await n.run("document.querySelector('.ph-many-acts').getBoundingClientRect().top - document.querySelector('.ph-box').getBoundingClientRect().bottom");
    hold(gap >= 0 && gap <= 8, `the photos go down to the bar: ${gap}`);
    await n.press("More");
    await n.settles("window.__menu()[0]", "More opens");
    hold(((all) => all[0] === "Hide" && all.at(-1) === "Archive" && ["Change date", "Change place", "Collage"].every((t) => all.includes(t)))((await n.run("window.__menu().map((b) => b.textContent.trim()).join()")).split(",")), "with Hide and what others add, each part's own before the one added here");
    await n.picture(`many-more-${width}`);
    await n.run("window.__menu()[0].click()");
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
    one.addFact({ name: "People", at: 50, shows: (d, o) => "Ann, photo " + window.__n, act: { title: "Say who", about: "Change who it is", does: (o) => { window.__changed = o.id; } } });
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
  await p.settles(`/^Taken,(Albums,)?People,(Place,)?Camera,Lens,Slow,Size,File$/.test(${names})`, "each row in its column and its place there, the late ones too, a broken one left out");
  hold(await p.run("document.querySelector('.ph-facts').textContent.includes(\"another's words\") && !document.querySelector('.ph-facts').textContent.includes('megapixels')"), "a row said again is the later one");
  await p.picture("one-facts");
  await p.press("Say who");
  hold(await p.run("window.__changed === window.__dev.all[0].id"), "the row's button is told the photo");
  await p.run("window.__n = 1; window.__one.drawAgain(window.__dev.all[5].id)");
  await p.rest();
  hold(await p.run("document.querySelector('.ph-facts').textContent.includes('photo 0')"), "another photo's change does not draw it");
  await p.run("document.querySelector('.ph-caption textarea').focus()");
  await p.run("document.execCommand('insertText', false, 'on the hill'); window.__one.drawAgain(window.__dev.all[0].id)");
  await p.settles("document.querySelector('.ph-facts').textContent.includes('photo 1')", "drawn again once asked");
  await p.settles("window.__dev.all[0].caption === 'on the hill' && document.querySelector('.ph-caption textarea').value === 'on the hill'", "and words being written are kept");
  const seen = (label) => p.run(`[...document.querySelectorAll('.ph-bar .ph-act')].some((b) => b.ariaLabel === ${JSON.stringify(label)} && b.offsetParent)`);
  hold(await seen("Put away"), "one for both lists has its button");
  await p.run("document.querySelector('.ph-viewer').scrollTop = 0; document.activeElement?.blur()");
  await p.key("ArrowRight");
  await at(1, "the next photo");
    await p.press("More");
  await p.settles("window.__menu()[0]", "More opens");
  hold(await p.run("window.__menu().map((b) => b.textContent.trim()).join()") === "Add to album,Play the moment,Download,Keep on this device,Hide", "with what is for this photo, and not what is for many alone");
  await p.picture("one-more");
  await p.run("window.__menu().find((b) => b.textContent.includes('moment')).click()");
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
// photos whose day is not known stand under no day: after the days of their
// month, or under their year or decade, which has no day's heading
parts.unsure = async () => {
  for (const size of [WIDE, PHONE]) {
    const p = await photos(size, { photos: 120, years: 1, unsure: true });
    const sc = "document.querySelector('.ph-scroll')", head = "document.querySelector('.ph-head h1').textContent";
    const days = `[...document.querySelectorAll('.ph-date')].map((e) => e.querySelector('span').firstChild.textContent)`;
    const mine = (e) => `document.querySelector('.ph-tile[data-id="' + ${e}.id + '"]')`;
    const month = "window.__dev.all.find((e) => e.sure === 2)";
    await p.run(`window.__to = (e) => { const s = ${sc}; s.scrollTop = 0; return new Promise((ok) => { const on = () => { const t = ${mine("e")}; if (t) { t.scrollIntoView({ block: "center" }); ok(true); } else { s.scrollTop += s.clientHeight / 2; setTimeout(on, 30); } }; on(); }); }`);
    await p.run(`window.__to(${month})`);
    await p.rest();
    const label = await p.run(`(() => { const t = ${mine(month)}.getBoundingClientRect(); return [...document.querySelectorAll('.ph-date')].filter((e) => { const r = e.getBoundingClientRect(); return r.bottom <= t.top + 1 && t.top - r.bottom < 12 && Math.abs(r.left - t.left) < 2; }).map((e) => e.querySelector('span').firstChild.textContent).join(); })()`);
    hold(/^[A-Z][a-z]+ \d{4}$/.test(label), `a photo known by its month stands under the month, not a day: "${label}"`);
    await p.picture("unsure-month");
    // its ring takes those alone
    await p.run(`[...document.querySelectorAll('.ph-date')].find((e) => e.querySelector('span').firstChild.textContent === ${JSON.stringify(label)}).dispatchEvent(new PointerEvent("pointerover", { bubbles: true, pointerType: "mouse" }))`);
    await p.press(`Select ${label}`);
    await p.settles("document.querySelector('.ph-many h2')?.textContent === '2 selected' && [...document.querySelectorAll('.ph-day-ring')].filter((b) => b.ariaPressed === 'true').length === 1", "the ring beside it takes those two, and no day is pressed");
    await p.press("Done");
    await p.run(`${sc}.scrollTop = ${sc}.scrollHeight`);
    await p.settles(`[...document.querySelectorAll('.ph-month, .ph-sizer [role=heading]')].some((e) => e.textContent === '1974') && document.body.innerText.includes('1970s')`, "a year and a decade have headings of their own");
    hold(!await p.run(`${days}.some((t) => /1974|1970|Jan 1$/.test(t))`), "and no day under them");
    await p.picture("unsure-year");
    await p.close();
  }
};

// where one is in time: days, the month in the head, the years at the edge
parts.time = async () => {
  for (const size of [WIDE, PHONE]) {
    const p = await photos(size, { photos: 2000, years: 6 });
    // the grid stays where it is whatever the month is called
    const stands = "document.querySelector('.ph-box').getBoundingClientRect().top";
    for (const name of ["May 2024", "September 2024"]) { const was = await p.run(stands); hold(await p.run(`(() => { const h = document.querySelector('.ph-head h1'), t = h.textContent; h.textContent = '${name}'; const y = ${stands}; h.textContent = t; return y; })()`) === was, `"${name}" in the head moves nothing`); }
    const head = "document.querySelector('.ph-head h1').textContent", sc = "document.querySelector('.ph-scroll')";
    const name = (e) => `new Date((${e}.taken + (${e}.offset ?? 0) * 60) * 1000).toLocaleDateString(undefined, { month: 'long', year: 'numeric', timeZone: 'UTC' })`;
    const first = "window.__dev.all.find((e) => !e.trashed && !e.hidden)";
    hold(await p.run(`${head} === ${name(first)}`), "the head says the newest month");
    await p.settles("document.querySelector('.ph-date small')", "a day's town");
    // every day's heading stands over that day's own photos
    hold(await p.run(`[...document.querySelectorAll('.ph-dates')].every((d) => { const row = d.nextElementSibling; return !row?.classList.contains('ph-row') || [...d.children].every((h) => { const x = h.getBoundingClientRect().left, t = [...row.children].find((b) => Math.abs(b.getBoundingClientRect().left - x) < 2); return t && t.entry && h.querySelector('span').firstChild.textContent === new Date((t.entry.taken + (t.entry.offset ?? 0) * 60) * 1000).toLocaleDateString(undefined, { weekday: 'short', month: 'short', day: 'numeric', timeZone: 'UTC' }); }); })`), "each day's heading is over its own first photo");
    await p.run(`${sc}.scrollTop = ${sc}.scrollHeight / 2`);
    await p.settles(`document.querySelectorAll('.ph-tile canvas').length > 3 && ${head} !== ${name(first)}`, "further down, the head says another month");
    await p.picture("time-middle");
    // the hand taken down to the end: the month is said beside it
    const r = await p.run("(() => { const h = document.querySelector('.ph-hand').getBoundingClientRect(), b = document.querySelector('.ph-rail').getBoundingClientRect(); return { x: h.left + h.width / 2, y: h.top + h.height / 2, end: b.bottom - h.height / 2 + 4 }; })()");
    const says = "!document.querySelector('.ph-rail-says').hidden && document.querySelector('.ph-rail-says').textContent";
    if (size.coarse) {
      const touch = (type, y) => p.send("Input.dispatchTouchEvent", { type, touchPoints: y ? [{ x: r.x, y }] : [] });
      await touch("touchStart", r.y); await touch("touchMove", (r.y + r.end) / 2); await touch("touchMove", r.end);
      await p.settles(says, "the month is said beside the hand"); await p.picture("time-drag"); await touch("touchEnd");
    } else {
      const mouse = (type, y) => p.send("Input.dispatchMouseEvent", { type, x: r.x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1 });
      await mouse("mousePressed", r.y); await mouse("mouseMoved", (r.y + r.end) / 2); await mouse("mouseMoved", r.end);
      await p.settles(says, "the month is said beside the hand"); await p.picture("time-drag"); await mouse("mouseReleased", r.end);
    }
    await p.settles(`${sc}.scrollTop + ${sc}.clientHeight > ${sc}.scrollHeight - 5`, `the hand at the end is the end of the library (${await p.run(`[${sc}.scrollTop, ${sc}.clientHeight, ${sc}.scrollHeight].join()`)})`);
    if (size.coarse) { await p.close(); continue; }
    // a click on a year goes to it; the arrows go by months
    const y = await p.run("(() => { const e = [...document.querySelectorAll('.ph-years span')][2], r = e.getBoundingClientRect(); return { year: e.textContent, x: r.left + 4, y: r.top + r.height / 2 }; })()");
    await p.click(y.x, y.y);
    await p.settles(`${head}.includes(${JSON.stringify(y.year)})`, `a click on ${y.year} goes there`);
    const was = await p.run(head);
    await p.run("document.querySelector('.ph-rail').focus()");
    await p.key("ArrowDown");
    await p.settles(`${head} !== ${JSON.stringify(was)}`, "the down arrow goes on a month");
    await p.key("Home");
    await p.settles(`${head} === ${name(first)}`, "Home is the newest");
    // a day's ring takes the day, and again lets it go
    await p.until("document.querySelectorAll('.ph-tile canvas').length > 3", "the grid");
    const n = await p.run("(() => { const d = (e) => Math.floor((e.taken + (e.offset ?? 0) * 60) / 86400), all = window.__dev.all.filter((e) => !e.trashed && !e.hidden); return all.filter((e) => d(e) === d(all[0])).length; })()");
    const over = await p.run("(() => { const r = document.querySelector('.ph-date').getBoundingClientRect(); return [r.left + 10, r.top + r.height / 2]; })()");
    await p.click(...over);
    await p.settles(`document.querySelector('.ph-many:not([hidden]) h2')?.textContent === '${n} selected' && document.querySelector('.ph-day-ring').ariaPressed === 'true'`, "a day's ring takes its photos");
    await p.picture("time-day");
    await p.run("document.querySelector('.ph-day-ring').click()");
    await p.settles("document.querySelector('.ph-many h2').textContent === '0 selected' && document.querySelector('.ph-day-ring').ariaPressed === 'false'", "and lets them go");
    await p.close();
  }
};
// The photo has the whole window: its day, time and town at the top, and
// what lies over it goes at rest and comes back
parts.whole = async () => {
  // a wide photo and a tall one on a phone: in the middle of the screen, out to
  // two of its edges, and Edit a pencil
  {
    const SCREEN = { width: 412, height: 867, coarse: true };
    const p = await photos(SCREEN, { photos: 60, years: 1 });
    for (const [what, is] of [["wide", "e.w > e.h"], ["tall", "e.h > e.w"]]) {
      const e = JSON.parse(await p.run(`(() => { const e = window.__dev.all.find((e) => ${is} && !e.trashed && !e.hidden && !e.video); return JSON.stringify(e ? { id: e.id, month: e.month, shape: e.w / e.h } : null); })()`));
      if (!e) { hold(false, `a ${what} photo to open`); continue; }
      await go(p, "photo", { id: e.id, view: "timeline", month: e.month });
      await p.settles("document.querySelector('.ph-pic img')?.complete && document.querySelector('.ph-pic img').naturalWidth", `a ${what} photo is open`);
      await p.rest();
      const r = JSON.parse(await p.run("(() => { const r = document.querySelector('.ph-pic').getBoundingClientRect(); return JSON.stringify([r.left, r.top, r.width, r.height]); })()"));
      const w = Math.min(412, 867 * e.shape), h = w / e.shape, want = [(412 - w) / 2, (867 - h) / 2, w, h];
      hold(r.every((n, i) => Math.abs(n - want[i]) <= 1), `a ${what} photo is in the middle, as large as the screen: ${r.map(Math.round)} for ${want.map(Math.round)}`);
      hold(await p.run("document.querySelector('.ph-acts .ph-act[aria-label=Edit] .icon').classList.contains('i-pen')"), "Edit is a pencil");
      await p.picture(`whole-${what}`);
    }
    await p.close();
  }
  for (const size of [WIDE, PHONE]) {
    const p = await photos(size, { photos: 60, years: 1, org: true }), touch = size === PHONE;
    const over = "['.ph-bar', '.ph-zoom', '.ph-next'].map((q) => getComputedStyle(document.querySelector(q)).opacity === '1').join()", all = touch ? "true,true,false" : "true,true,true";
    const middle = [size.width / 2, size.height / 2];
    await p.run("document.querySelector('.ph-tile').click()");
    await p.settles("document.querySelector('.ph-fact') && document.querySelector('.ph-pic img')", "a photo is open");
    hold(await p.run("(() => { const r = document.querySelector('.ph-stage').getBoundingClientRect(); return !document.querySelector('c-header').offsetHeight && r.top === 0 && r.left === 0 && r.width === innerWidth && r.height === innerHeight; })()"), "the photo has the whole window");
    hold(await p.run("window.__dev.views.at(-1)") === `${size.width}x${size.height}`, "its picture is made for the whole window");
    await p.settles("/^[A-Z][a-z]{2}, [A-Z][a-z]{2} \\d+, \\d{4}, \\d+:\\d\\d/.test(document.querySelector('.ph-when b').textContent) && document.querySelector('.ph-when small').textContent", "its day and time, and where it was taken");
    hold(await p.run(`${over}`) === all, "what lies over it is there at first");
    hold(await p.run("[...document.querySelectorAll('.ph-acts .ph-act')].filter((b) => b.offsetParent).map((b) => b.ariaLabel).join()") === (touch ? "Share,Edit,Add to album,Move to Trash" : "Share,Favourite,Edit,Details,Archive,Move to Trash,More"), "the buttons, few");
    hold(await p.run("(() => { const all = [...document.querySelectorAll('.ph-bar .ph-act, .ph-when')].filter((b) => b.offsetParent).map((b) => b.getBoundingClientRect()); return all.every((r) => r.left >= 0 && r.right <= innerWidth && r.bottom <= innerHeight && r.height >= 34) && all.every((r, i) => all.every((q, j) => i >= j || r.right <= q.left || q.right <= r.left || r.bottom <= q.top || q.bottom <= r.top)); })()"), "each on the screen, none over another");
    await p.picture("whole");
    // at rest the photo alone
    await p.settles(`${over} === 'false,false,false'`, "gone after two seconds");
    await p.rest();
    await p.picture("whole-rest");
    const back = await p.run("(() => { const r = document.querySelector('.ph-bar [aria-label=Back]').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()");
    if (touch) {
      await p.tap(...back);
      await p.rest();
      hold(await p.run("Boolean(document.querySelector('.ph-viewer'))"), "a button that is not seen is not pressed");
      await p.settles(`${over} === ${JSON.stringify(all)}`, "a tap brings them");
      await new Promise((r) => setTimeout(r, 500)); // not a double tap
      await p.tap(...middle);
      await p.settles(`${over} === 'false,false,false'`, "and another takes them away");
    } else {
      await p.move(...middle);
      await p.settles(`${over} === ${JSON.stringify(all)}`, "the mouse brings them");
      await p.move(...back);
      await new Promise((r) => setTimeout(r, 2600));
      hold(await p.run(over) === all, "they stay while the mouse is on one");
      await p.move(...middle);
      await p.settles(`${over} === 'false,false,false'`, "and go once it rests on the photo");
      // a key, and what has the keyboard
      await p.key("Tab");
      await p.settles(`document.activeElement.closest('.ph-left button') && ${over} === ${JSON.stringify(all)}`, "the keyboard in them brings them");
      await new Promise((r) => setTimeout(r, 2600));
      hold(await p.run(over) === all, "and they stay as long as it is");
      await p.run("document.activeElement.blur()");
      await p.settles(`${over} === 'false,false,false'`, "then go");
      // one the mouse pressed is not the keyboard's, whatever key comes after
      const plus = await p.run("(() => { const r = document.querySelector('.ph-zoom [aria-label=\"Zoom in\"]').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()");
      await p.move(...plus);
      for (const type of ["mousePressed", "mouseReleased"]) await p.send("Input.dispatchMouseEvent", { type, x: plus[0], y: plus[1], button: "left", clickCount: 1 });
      await p.settles("document.querySelector('.ph-stage.zoomed')", "the mouse on + zooms");
      await p.key("0");
      await p.move(...middle);
      await p.settles(`${over} === 'false,false,false'`, "pressed by the mouse they go all the same");
    }
    // the header is there again in the grid
    await p.key("Escape");
    await p.settles("document.querySelector('.ph-tile') && document.querySelector('c-header').offsetHeight > 40 && document.querySelector('.ph-page').getBoundingClientRect().bottom <= innerHeight + 1", "back in the grid, with its header");
    await p.close();
  }
};

// A finger on the open photo: it follows, goes on or stays, closes into its
// own tile, brings the details, and zooms where it taps twice. Each by a key too
parts.hands = async () => {
  const p = await photos(PHONE, { photos: 60, years: 1 }), [W, H] = [PHONE.width, PHONE.height];
  const shown = await p.run("window.__dev.all.filter((e) => !e.trashed && !e.hidden).map((e) => window.__dev.all.indexOf(e))");
  const at = (n, why) => p.settles(`${AT} === ${shown[n]} && !document.querySelector('.ph-near') && Boolean(document.querySelector('.ph-pic img'))`, why);
  const where = "new DOMMatrix(getComputedStyle(document.querySelector('.ph-stage')).transform)";
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  await p.run("document.querySelectorAll('.ph-tile')[3].click()");
  await at(3, "the fourth photo");
  // held half way: both are seen, then let go back
  await p.finger([W * 0.8, 300], [W * 0.8 - 110, 306], { ms: 300, hold: true });
  await wait(150);
  const half = await p.run(`({ x: ${where}.e, near: document.querySelectorAll('.ph-near img').length, all: [...document.querySelectorAll('.ph-near')].some((n) => { const r = n.getBoundingClientRect(); return r.left < innerWidth && r.right > innerWidth; }) })`);
  hold(Math.abs(half.x + 110) < 2 && half.near === 2 && half.all, `it follows the finger, the next beside it: ${JSON.stringify(half)}`);
  await p.picture("hands-half");
  await p.lift();
  await wait(400);
  hold(await p.run(`${where}.isIdentity`), "let go half way it is back");
  await at(3, "and it is the one it was");
  // far enough, and thrown
  await p.finger([W * 0.8, 300], [W * 0.2, 310], { ms: 400 });
  await at(4, "drawn across: the next");
  await p.finger([W * 0.5, 300], [W * 0.5 + 60, 300], { ms: 60 });
  await at(3, "thrown a little way: the one before");
  // one after the other without waiting for them
  for (let i = 0; i < 3; i++) await p.finger([W * 0.8, 300], [W * 0.3, 300], { ms: 50 });
  await at(6, "three quickly after each other are three");
  // in the middle where the last one's picture was, the same is drawn
  hold(await p.run("(() => { const r = document.querySelector('.ph-pic').getBoundingClientRect(); return Math.abs(r.left + r.width / 2 - innerWidth / 2) < 1 && Math.abs(r.top + r.height / 2 - innerHeight / 2) < 1; })()"), "it stands in the middle");
  // up: the details, and down: the photo again, not closed
  await p.finger([W / 2, 500], [W / 2, 300], { ms: 200 });
  await p.settles("document.querySelector('.ph-viewer').scrollTop > 100 && document.querySelector('.ph-fact').getBoundingClientRect().top < innerHeight", "up brings the details");
  await wait(500);
  await p.picture("hands-details");
  // (from the photo: what is seen of it ends above the details)
  await p.finger([W / 2, 80], [W / 2, 300], { ms: 200 });
  await p.settles("document.querySelector('.ph-viewer')?.scrollTop === 0", "down brings the photo back");
  await p.key("i");
  await p.settles("document.querySelector('.ph-viewer').scrollTop > 100", "and a key does the same");
  await p.key("i");
  await p.settles("document.querySelector('.ph-viewer').scrollTop === 0", "both ways");
  // twice at a place: that place stays under the finger
  const spot = [W * 0.7, H * 0.45], under = `(() => { const r = document.querySelector('.ph-pic').getBoundingClientRect(); return [(${spot[0]} - r.left) / r.width, (${spot[1]} - r.top) / r.height]; })()`;
  const before = await p.run(under);
  await p.tap(...spot); await p.tap(...spot);
  await p.settles("document.querySelector('.ph-stage.zoomed')", "two taps zoom");
  const after = await p.run(under);
  hold(Math.hypot(before[0] - after[0], before[1] - after[1]) < 0.02, `where the finger was: ${before} to ${after}`);
  // zoomed, a finger moves the photo and nothing else
  const from = await p.run("document.querySelector('.ph-pic').getBoundingClientRect().left");
  await p.finger([W * 0.7, 300], [W * 0.5, 300], { ms: 150 });
  hold(Math.abs(await p.run("document.querySelector('.ph-pic').getBoundingClientRect().left") - from + W * 0.2) < 3, "zoomed, it moves with the finger");
  await at(6, "and is the same photo");
  await wait(400);
  await p.tap(...spot); await p.tap(...spot);
  await p.settles("!document.querySelector('.ph-stage.zoomed')", "two taps again: whole");
  // down, half way and back, then closed into its tile
  await p.finger([W / 2, 300], [W / 2 + 10, 420], { ms: 300, hold: true });
  await wait(150);
  hold(await p.run(`${where}.a < 0.95 && ${where}.f > 80`), "down it follows, smaller");
  await p.picture("hands-down");
  await p.finger([W / 2 + 10, 420], [W / 2 + 10, 330], { ms: 200, on: true });
  await wait(400);
  hold(await p.run(`Boolean(document.querySelector('.ph-viewer')) && ${where}.isIdentity`), "let go it is back");
  await p.run("window.__fly = []; new MutationObserver((all) => { for (const m of all) for (const n of m.addedNodes) if (n.className === 'ph-fly') window.__fly.push(n.getBoundingClientRect().width); }).observe(document.body, { childList: true }); 0");
  await p.finger([W / 2, 300], [W / 2, 560], { ms: 200 });
  await p.settles(`!document.querySelector('.ph-viewer') && !document.querySelector('.ph-fly') && window.__fly.length === 1 && [...document.querySelectorAll('.ph-tile')].some((t) => { const r = t.getBoundingClientRect(); return t.dataset.id === window.__dev.all[${shown[6]}].id && r.top >= 0 && r.bottom <= innerHeight; })`, "down closes, and its tile is there");
  // pressed, it grows out of its tile
  const tile = await p.run("(() => { const r = document.querySelectorAll('.ph-tile')[1].getBoundingClientRect(); const was = Element.prototype.animate; window.__grew = []; Element.prototype.animate = function (...a) { if (this.className === 'ph-pic') window.__grew.push(a[0][0].transform); return was.apply(this, a); }; return [r.left + r.width / 2, r.top + r.height / 2]; })()");
  await p.tap(...tile);
  await p.settles("document.querySelector('.ph-pic img') && window.__grew.length === 1 && /scale\\(0\\.[1-9]/.test(window.__grew[0])", "pressed, a photo grows out of its tile");
  await p.close();
  // less movement asked for: the same is done, and nothing slides
  const q = await photos(PHONE, { photos: 60, years: 1 });
  await q.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
  await q.run("document.querySelector('.ph-tile').click()");
  await q.settles("document.querySelector('.ph-pic img') && document.querySelector('.ph-fact')", "a photo is open");
  await q.finger([W * 0.8, 300], [W * 0.3, 300], { ms: 200, hold: true });
  hold(await q.run(`${where}.isIdentity && !document.querySelector('.ph-near')`), "less movement: it does not slide");
  await q.lift();
  await q.settles(`${AT} === ${shown[1]}`, "and goes on all the same");
  await q.finger([W / 2, 300], [W / 2, 560], { ms: 200 });
  await q.settles("!document.querySelector('.ph-viewer') && document.querySelector('.ph-tile') && !document.querySelector('.ph-fly')", "closed at once");
  await q.close();
};

// the one the strip is at, its details not read yet
const HERE = "window.__dev.all.findIndex((e) => e.id === document.querySelector('.ph-when b')?.dataset.id)";
// Two sizes of tile, and the photo under the hand stays under it
parts.sizes = async () => {
  for (const size of [WIDE, PHONE]) {
    const p = await photos(size, { photos: 4000, years: 2 }), x = Math.round(size.width * 0.6), y = 420;
    const across = "(() => { const r = [...document.querySelectorAll('.ph-row')].map((r) => r.children.length); return Math.max(...r); })()";
    const under = `document.elementFromPoint(${x}, ${y})?.closest('.ph-tile')?.dataset.id ?? null`;
    const [large, small] = size.coarse ? [2, 3] : [Math.floor((await p.run("document.querySelector('.ph-sizer').clientWidth")) / 180), Math.floor((await p.run("document.querySelector('.ph-sizer').clientWidth")) / 110)];
    await p.settles(`${across} === ${size.coarse ? small : large}`, `first as it suits the window (${size.width})`);
    // somewhere in the middle, with a photo under the hand
    await p.run(`(async () => { const s = document.querySelector('.ph-scroll'); s.scrollTop = 9000; for (let i = 0; i < 40; i++) { await new Promise((r) => setTimeout(r, 30)); if (${under}) break; s.scrollTop += 25; } })()`);
    const id = await p.run(under);
    hold(id, "a photo is under the hand");
    const turn = (by) => (size.coarse ? p.pinch([x, y], by > 0 ? 200 : 80, by > 0 ? 80 : 200)
      : p.send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: 0, deltaY: by, modifiers: 2 }));
    if (size.coarse) { await turn(-120); await p.settles(`${across} === ${large}`, "fingers apart: larger"); }
    else { await turn(120); await p.settles(`${across} === ${small}`, "Ctrl and the wheel: smaller"); }
    await p.settles(`(() => { const t = document.querySelector('.ph-tile[data-id="${id}"]')?.getBoundingClientRect(); return Boolean(t) && t.top <= ${y} + 1 && t.bottom >= ${y} - 1; })()`, "the photo under the hand is still at its height");
    await p.settles("[...document.querySelectorAll('.ph-tile')].filter((t) => { const r = t.getBoundingClientRect(); return r.bottom > 0 && r.top < innerHeight; }).every((t) => t.querySelector('canvas, img'))", "its pictures are there");
    await p.picture("sizes");
    hold(!await p.run("document.querySelector('.ph-viewer') || document.querySelector('.ph-tile.picked')"), "nothing opened, nothing taken");
    if (!size.coarse) {
      await new Promise((r) => setTimeout(r, 300));
      const at = await p.run("document.querySelector('.ph-scroll').scrollTop");
      await turn(120);
      hold(await p.run(`${across} === ${small} && document.querySelector('.ph-scroll').scrollTop === ${at}`), "there is none smaller");
      // the keys, and the photo with the focus keeps it
      await p.run(`document.querySelector('.ph-tile[data-id="${id}"]').focus()`);
      await p.key("+");
      await p.settles(`${across} === ${large} && document.activeElement?.dataset.id === "${id}"`, "+ is larger, and the focus stays");
      await p.key("-");
      await p.settles(`${across} === ${small}`, "- is smaller");
      // and it is kept for the next time
      await p.run("document.querySelectorAll('.ph-nav button')[2].click()");
      await p.settles(`document.querySelector('h1')?.textContent === 'Favourites' && ${across} === ${small}`, "the other views are as small");
    }
    await p.close();
  }
};

// The small photos along the foot of an open one: the one shown in the middle,
// a press goes to one, a drag and the wheel run along them, and none when the
// bars are gone
parts.strip = async () => {
  for (const size of [WIDE, PHONE]) {
    const p = await photos(size, { photos: 400, years: 1 }), wait = (ms) => new Promise((r) => setTimeout(r, ms));
    const shown = await p.run("window.__dev.all.filter((e) => !e.trashed && !e.hidden).map((e) => window.__dev.all.indexOf(e))");
    await p.run("document.querySelectorAll('.ph-tile')[4].click()");
    const at = (n, why) => p.settles(`${AT} === ${shown[n]}`, `${why} (${size.width})`);
    const middle = "(() => { const r = document.querySelector('.ph-small.on')?.getBoundingClientRect(); return Boolean(r) && Math.abs(r.left + r.width / 2 - innerWidth / 2) < 1; })()";
    await at(4, "a photo is open");
    await p.settles(`${middle} && document.querySelectorAll('.ph-small img').length > 6`, "its small one is in the middle, with pictures beside it");
    const y = await p.run("(() => { const r = document.querySelector('.ph-strip').getBoundingClientRect(); return r.top + r.height / 2; })()"), x = size.width / 2;
    await p.picture("strip");
    if (size.coarse) await p.tap(x + 88, y); else for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await p.send("Input.dispatchMouseEvent", { type, x: x + 88, y, button: type === "mouseMoved" ? "none" : "left", clickCount: 1 });
    await at(6, "a press goes to that one");
    await p.settles(middle, "which is in the middle now");
    if (size.coarse) {
      await p.finger([x + 100, y], [x - 120, y], { ms: 500, hold: true });
      await wait(150);
      hold(await p.run(HERE) === shown[11], "dragged past five: five on, while the finger is down");
      await wait(2600);
      hold(await p.run("getComputedStyle(document.querySelector('.ph-strip')).opacity === '1'"), "it is there as long as the finger is");
      await p.lift();
      await at(11, "and it stays there");
      await p.finger([x + 150, y], [x - 150, y], { ms: 80 });
      await p.settles(`${AT} > ${shown[20]}`, "thrown it runs on");
      await wait(1500);
      hold(await p.run(`${middle} && document.querySelector('.ph-strip-row').style.transform === ''`), "and comes to rest on one");
      // back to the first, as far as it goes; its bars are gone by now
      await p.settles("!document.querySelector('.ph-left.awake')", "at rest the bars go");
      await p.tap(x, 300);
      await p.settles("document.querySelector('.ph-left.awake')", "a tap brings the strip");
      for (let i = 0; i < 8; i++) { await p.finger([x - 150, y], [x + 150, y], { ms: 60 }); await wait(250); }
      await at(0, "thrown back it ends at the first");
    } else {
      await p.send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: 0, deltaY: 300 });
      await at(9, "the wheel over it runs along");
      hold(!await p.run("document.querySelector('.ph-stage.zoomed')"), "and zooms nothing");
      await p.key("ArrowRight");
      await at(10, "the arrow does the same");
    }
    await p.settles("document.querySelector('.ph-pic img, .ph-stage video, .ph-cannot') && document.querySelector('.ph-fact')", "what it stops at is shown, with its details");
    hold(await p.run("document.querySelector('.ph-strip').getAttribute('aria-hidden') === 'true' && !document.querySelector('.ph-strip button, .ph-strip [tabindex]')"), "a screen reader has the arrows instead");
    if (!size.coarse) await p.move(x, 300);
    await p.settles("getComputedStyle(document.querySelector('.ph-strip')).opacity === '0'", "it goes with the bars");
    await p.close();
  }
};

// The grid by the keyboard and as a screen reader has it, and the right click
parts.keys = async () => {
  const p = await photos(WIDE, { photos: 800, years: 2 });
  const tile = "document.activeElement?.closest('.ph-tile')", has = `window.__dev.all.findIndex((e) => e.id === ${tile}?.dataset.id)`;
  const shown = await p.run("window.__dev.all.filter((e) => !e.trashed && !e.hidden).map((e) => window.__dev.all.indexOf(e))");
  const at = (n, why) => p.settles(`${has} === ${shown.at(n)} && (() => { const r = ${tile}.getBoundingClientRect(), s = document.querySelector('.ph-scroll').getBoundingClientRect(); return r.top >= s.top && r.bottom <= s.bottom; })()`, why);
  // the first thing after the grid's head is a photo, and the next Tab leaves it
  hold(await p.run("document.querySelectorAll('.ph-scroll [tabindex=\"0\"], .ph-scroll button:not([tabindex=\"-1\"])').length") === 0, "one Tab stop, the grid");
  await p.run("document.body.focus()");
  await p.key("ArrowDown");
  await at(0, "a key with nothing chosen: the first photo");
  await p.picture("keys");
  await p.key("ArrowRight"); await p.key("ArrowRight");
  await at(2, "the arrow goes on");
  hold(await p.run("document.querySelector('.ph-scroll').tabIndex") === -1, "Shift and Tab goes past the grid");
  await p.key("ArrowRight");
  await at(3, "and on");
  const col = await p.run(`[...${tile}.parentNode.children].indexOf(${tile})`);
  await p.key("ArrowDown");
  await p.settles(`${has} > ${shown[3]} && [...${tile}.parentNode.children].indexOf(${tile}) === Math.min(${col}, ${tile}.parentNode.children.length - 1)`, "down keeps to its column");
  await p.key("End");
  await at(-1, "End: the last one, its month read and drawn");
  await p.key("PageUp");
  await p.settles(`${has} < ${shown.at(-1)} && ${has} > 0`, "a screen back");
  await p.key("Home");
  await at(0, "Home: the first");
  // up and down the page the rows stand in order
  for (const top of [3000, 1500, 200, 2600, 0]) { await p.run(`document.querySelector('.ph-scroll').scrollTop = ${top}`); await p.rest(); await p.rest(); }
  hold(await p.run("(() => { const t = [...document.querySelectorAll('.ph-sizer > *')].map((r) => parseFloat(r.style.top)); return t.length > 5 && t.every((x, i) => !i || x >= t[i - 1]); })()"), "the rows stand in the page as on the screen");
  // Space takes, Enter opens, Escape comes back to it
  await p.key("ArrowRight");
  await p.key(" ");
  await p.settles("/^1 selected/.test(document.querySelector('.ph-many h2').textContent)", "Space takes it");
  await p.key("Escape");
  // d takes its day, and lets it go again
  await p.key("d");
  const ofDay = `(() => { const e = ${tile}.entry, on = (x) => new Date((x.taken + (x.offset ?? 0) * 60) * 1000).toISOString().slice(0, 10); return window.__dev.all.filter((x) => !x.trashed && !x.hidden && on(x) === on(e)).length; })()`;
  await p.settles(`document.querySelector('.ph-many h2').textContent === ${ofDay} + ' selected'`, "d takes its day");
  await p.key("d");
  await p.settles("!/^[1-9]/.test(document.querySelector('.ph-many h2')?.textContent ?? '')", "and lets it go");
  await p.key("Escape");
  const was = await p.run(has);
  await p.run(`${tile}.click()`);
  await p.settles("document.querySelector('.ph-pic img')", "it opens");
  await p.key("ArrowRight");
  await p.settles(`${AT} !== ${was}`, "the next");
  const seen = await p.run(AT);
  await p.key("Escape");
  await p.settles("document.querySelector('.ph-tile canvas, .ph-tile img')", "the grid");
  await p.key("ArrowRight");
  await p.settles(`${has} === ${shown[shown.indexOf(seen) + 1]}`, "the keys go on from the one last looked at");
  // what a screen reader is told
  await p.settles("[...document.querySelectorAll('.ph-tile')].some((t) => /^Photo, [A-Z][a-z]{2} \\d+, \\d{4}, \\d+:\\d\\d.*, Lisbon/.test(t.ariaLabel))", "a photo is called by its day, time and town");
  const names = await p.run("[...document.querySelectorAll('.ph-tile')].map((t) => [t.ariaLabel, t.entry.media, t.entry.flags & 1])");
  hold(names.every(([n, m, f]) => n.startsWith(m === 1 ? "Video, " : "Photo, ") && /, favourite$/.test(n) === Boolean(f)) && names.some(([, , f]) => f), `a video is called one, and a favourite: ${names[0][0]}`);
  // the right click: what the bar offers, in words
  const lines = "window.__menu().map((b) => b.textContent.trim()).join()";
  const right = async (q, n) => { const [x, y] = await q.run(`(() => { const r = document.querySelectorAll(${JSON.stringify(n)})[0].getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`); for (const type of ["mousePressed", "mouseReleased"]) await q.send("Input.dispatchMouseEvent", { type, x, y, button: "right", clickCount: 1 }); };
  await right(p, ".ph-row .ph-tile");
  await p.settles(`/^Open,Add to album,(Favourite|Take out of Favourites),Download,Hide,(.+,)?Move to Trash$/.test(${lines})`, "a right click has the photo's own menu");
  await p.picture("keys-menu");
  const gone = await p.run("document.querySelector('.ph-row .ph-tile').dataset.id");
  await p.run("window.__menu().at(-1).click()");
  await p.settles(`window.__dev.all.find((e) => e.id === ${JSON.stringify(gone)}).trashed`, "and does it");
  await p.settles("document.querySelector('.ph-tile') && [...document.querySelectorAll('button')].some((b) => b.textContent.trim() === 'Undo')", "with its Undo");
  // on one of several that are taken it is for them all
  await p.settles(`document.querySelector('.ph-row .ph-tile').entry && document.querySelector('.ph-row .ph-tile').dataset.id !== ${JSON.stringify(gone)}`, "drawn again");
  await p.run("(() => { const t = document.querySelectorAll('.ph-tile'); t[0].focus(); })()"); await p.key(" ");
  await p.run("document.querySelectorAll('.ph-tile')[1].focus()"); await p.key(" ");
  await p.settles("/^2 selected/.test(document.querySelector('.ph-many h2').textContent)", "two taken");
  await right(p, ".ph-row .ph-tile");
  await p.settles(`${lines}.startsWith('Add to album,')`, "no Open for two");
  const trashed = await p.run("window.__dev.all.filter((e) => e.trashed).length");
  await p.run("window.__menu().at(-1).click()");
  await p.settles(`window.__dev.all.filter((e) => e.trashed).length === ${trashed + 2} && document.querySelector('.ph-many').hidden`, "both go, and selecting ends");
  // on the open photo
  await p.rest();
  await p.run("document.querySelector('.ph-row .ph-tile').click()");
  await p.settles("document.querySelector('.ph-pic img') && document.querySelector('.ph-fact')", "open");
  await right(p, ".ph-pic");
  await p.settles(`/^(.+,)?(Favourite|Take out of Favourites),Edit,Download,.*Hide,Move to Trash$/.test(${lines})`, "a right click on the open photo too");
  await p.close();
};

// The one bar of every video: a real one, made here, in the open photo's
// place. This browser plays no MP4, so the way to it from the grid is the
// walk's (VideoOpen)
parts.film = async () => {
  const file = join(tmpdir(), `film-${process.pid}.webm`), made = spawnSync("ffmpeg", ["-v", "error", "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=10:duration=12", "-f", "lavfi", "-i", "sine=frequency=300:duration=12", "-c:v", "libvpx", "-b:v", "200k", "-g", "10", "-c:a", "libvorbis", "-f", "webm", file]);
  if (made.status) throw new Error(`ffmpeg: ${made.error ?? made.stderr}`);
  const film = (await readFile(file)).toString("base64"); // (written to a file, it knows how long it is)
  await rm(file);
  for (const size of [WIDE, PHONE]) {
    const p = await photos(size, { photos: 60, years: 1 });
    await p.run("document.querySelector('.ph-tile').click()");
    await p.settles("document.querySelector('.ph-pic img') && document.querySelector('.ph-fact')", "a photo is open");
    await p.run(`(async () => {
      const { filmBar } = await import(new URL("./shared/photo/film.js", location.href).href);
      const v = Object.assign(document.createElement("video"), { className: "ph-video", playsInline: true, src: URL.createObjectURL(new Blob([Uint8Array.from(atob("${film}"), (c) => c.charCodeAt(0))], { type: "video/webm" })) });
      const stage = document.querySelector(".ph-stage"), bar = filmBar(v, document.querySelector(".ph-viewer"));
      stage.replaceChildren(v); stage.after(bar.el); document.querySelector('.ph-zoom').hidden = true; window.__v = v; window.__bar = bar;
    })()`);
    await p.key(" "); // a browser lets none play that nobody asked for
    await p.settles("window.__v.currentTime > 0.3 && !window.__v.controls", "it plays, without the window's own bar");
    if (!size.coarse) await p.move(size.width / 2, 300); else if (!await p.run("Boolean(document.querySelector('.ph-left.awake'))")) await p.tap(size.width / 2, 120);
    const bar = (label) => `document.querySelector('.ph-controls [aria-label="${label}"]')`;
    await p.settles("getComputedStyle(document.querySelector('.ph-controls')).opacity === '1'", "its bar is there with the others");
    hold(await p.run("(() => { const c = document.querySelector('.ph-controls').getBoundingClientRect(), all = ['.ph-strip', '.ph-acts'].map((q) => document.querySelector(q).getBoundingClientRect()), v = window.__v.getBoundingClientRect(); return c.left >= 0 && c.right <= innerWidth && v.bottom <= c.top + 1 && c.bottom <= innerHeight && all.every((r) => r.bottom <= c.top + 1 || r.top >= c.bottom - 1); })()"), `it lies over nothing (${size.width})`);
    await p.picture("film");
    await p.run(`${bar("Pause")}.click()`);
    await p.settles(`window.__v.paused && ${bar("Play")}`, "it stops");
    await p.run("(() => { const w = document.querySelector('.ph-seek'); w.value = 6; w.dispatchEvent(new Event('input')); })()");
    await p.settles("Math.abs(window.__v.currentTime - 6) < 0.2 && /^0:06 \\/ 0:1[12]$/.test(document.querySelector('.ph-time').textContent)", "the way through it");
    hold(await p.run("/^6 seconds of 1[12] seconds$/.test(document.querySelector('.ph-seek').getAttribute('aria-valuetext'))"), "said in words");
    await p.run("document.querySelector('.ph-seek').focus()");
    const was = await p.run(AT);
    await p.key("ArrowRight");
    await p.settles("Math.abs(window.__v.currentTime - 11) < 0.3", "an arrow on it: five seconds");
    hold(await p.run(AT) === was, "and not the next photo");
    await p.run("document.querySelector('.ph-seek').blur()");
    await p.key("m");
    await p.settles(`window.__v.muted && ${bar("Sound on")}`, "m takes the sound away");
    await p.key("m");
    await p.run("window.__v.currentTime = 1");
    await p.key(" ");
    await p.settles(`!window.__v.paused && !window.__v.muted && ${bar("Pause")}`, "Space plays it");
    if (!size.coarse) {
      for (const type of ["mousePressed", "mouseReleased"]) await p.send("Input.dispatchMouseEvent", { type, x: size.width / 2, y: 300, button: "left", clickCount: 1 });
      await p.settles("window.__v.paused", "and so does a press on the picture");
    }
    // the end, as a stream left open there says it: it waits for more
    await p.run("(async () => { const v = window.__v; window.__ends = 0; v.addEventListener('filmend', () => window.__ends++); v.currentTime = v.duration - 0.15; await new Promise((r) => v.addEventListener('seeked', r, { once: true })); v.pause(); })()");
    hold(await p.run("window.__ends === 0"), "stopped by hand near its end is no end");
    await p.key(" ");
    await p.settles("window.__v.currentTime < 3 && !window.__v.paused", "played again at its end it is from the start");
    await p.run("(async () => { const v = window.__v; v.currentTime = v.duration - 0.25; await new Promise((r) => v.addEventListener('seeked', r, { once: true })); v.dispatchEvent(new Event('waiting')); })()");
    await p.settles(`window.__ends >= 1 && window.__v.paused && ${bar("Play")}`, "its end is told, and the button says Play");
    await p.run("window.__bar.leave(); window.__v.pause()");
    await p.key(" ");
    hold(await p.run("window.__v.paused"), "gone, it hears no keys");
    await p.close();
  }
};

// Sharing one's own album: with whom, and what stays behind
parts.sharebox = async () => {
  for (const size of [WIDE, PHONE]) {
    const p = await photos(size, { photos: 300, years: 1, org: true });
    await p.run("import('./app.js').then((m) => m.go('photoAlbum', { album: window.__dev.albums[0].id }))");
    await p.settles("[...document.querySelectorAll('button')].some((b) => b.ariaLabel === 'Share' && b.checkVisibility())", "an album of one's own");
    await p.run("[...document.querySelectorAll('button')].find((b) => b.ariaLabel === 'Share' && b.checkVisibility()).click()");
    await p.settles("document.querySelector('.ph-share-box')?.textContent.includes('The album moves there. Its cover stays behind.') && document.querySelector('.ph-share-box').textContent.includes('Our family')", "said before anything happens");
    hold(await p.run("!window.__dev.asked.some((a) => a.do === 'sharedNew')"), "nothing yet");
    await p.picture("sharebox");
    await p.run("[...document.querySelectorAll('.ph-share-do button')][0].click()");
    await p.settles("window.__dev.asked.some((a) => a.do === 'sharedNew' && a.org === 'o1')", "shared");
    await p.close();
  }
};

// The map: photos on it, a group's under it, and all of them again in a window
// made narrow
parts.map = async () => {
  const p = await photos(WIDE, { photos: 400, years: 2 });
  await p.run("import('./app.js').then((m) => m.go('photoMap'))");
  const seen = "[...document.querySelectorAll('.ph-pin:not([hidden])')].filter((b) => { const r = b.getBoundingClientRect(), m = document.querySelector('.ph-map').getBoundingClientRect(); return r.left >= m.left && r.right <= m.right && r.top >= m.top && r.bottom <= m.bottom; })";
  await p.settles(`${seen}.length >= 3 && ${seen}.every((b) => b.querySelector('img, canvas'))`, "photos on the map");
  hold(await p.run(`${seen}.reduce((n, b) => n + Number(b.textContent || 1), 0) === window.__dev.all.filter((e) => e.town && !e.trashed && !e.hidden).length`), "as many as have a place");
  const pin = JSON.parse(await p.run(`JSON.stringify(${seen}.map((b) => { const r = b.getBoundingClientRect(); return { x: r.left + 20, y: r.top + 20, n: Number(b.textContent || 1) }; }).find((b) => b.n > 1))`));
  await p.picture("map");
  await p.click(pin.x, pin.y);
  await p.settles(`document.querySelector('.ph-group-head span')?.textContent === '${pin.n} photos' && document.querySelectorAll('.ph-group-tile :is(img, canvas)').length > 5`, "a press on a group: its photos under the map");
  await p.picture("map-group");
  const first = await p.run("window.__first = document.querySelector('.ph-group-tile').ariaLabel");
  await p.run("document.querySelector('.ph-group-tile').click()");
  await p.settles("document.querySelector('.ph-pic img')", "one of them opened");
  const town = `window.__dev.all[${HERE}].town`;
  const one = await p.run(town), id = await p.run(HERE);
  for (let i = 0; i < 12; i++) { const was = await p.run(HERE); await p.key("ArrowRight"); await p.settles(`${HERE} !== '${was}'`, "on"); hold(await p.run(town) === one, "through those of the group alone"); }
  hold(first && id, "the first");
  await p.key("Escape");
  await p.settles("document.querySelector('.ph-map canvas') && document.querySelectorAll('.ph-group-tile').length > 5", "back to the map, the group still there");
  await p.run("document.querySelector('.ph-group-head button').click()");
  await p.settles("!document.querySelector('.ph-group')", "closed");
  await p.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 1, mobile: false });
  await p.settles(`innerWidth === 390 && ${seen}.length >= 2 && ${seen}.every((b) => b.querySelector('img, canvas')) && ${seen}.reduce((n, b) => n + Number(b.textContent || 1), 0) === window.__dev.all.filter((e) => e.town && !e.trashed && !e.hidden).length`, "a narrow window has all of them again");
  await p.picture("map-narrow");
  // one edited elsewhere since the map read its places: it is not shown as it
  // was before, here or in the grid
  const now = await p.run(`import('./screens/photos/photos.js').then(({ noted, tileUrl }) => {
    const all = window.__dev.all.map((e) => e.id);
    noted(all.map((id) => ({ id, edit: 77 })));
    return new Promise((done) => { import('./screens/photos/map.js').then((m) => m.lookAt({ center: [-72.5, 41.5], zoom: 6 })); setTimeout(() => done(all.every((id) => tileUrl(id).endsWith('.77'))), 1500); });
  })`);
  hold(now, "a later edit stays noted");
  await p.close();
};

// The details: three columns, or one straight under the photo
parts.facts = async () => {
  for (const size of [WIDE, PHONE]) {
    const p = await photos(size, { photos: 300, years: 1 });
    await p.run(`(async () => { const d = window.__dev; d.albums.unshift({ id: "aa11", name: "On the hills", items: d.all.slice(0, 5).map((e) => e.id) }); d.byId.get(d.all[1].id).town ??= "Boston"; (await import("./app.js")).go("photo", { view: "timeline", month: d.all[1].month, id: d.all[1].id, entry: d.all[1], flags: 0 }); })()`);
    await p.settles("document.querySelector('.ph-pic img') && document.querySelector('.ph-fact')", "a photo is open");
    await new Promise((r) => setTimeout(r, 300));
    // half way up: the photo stands still, the details are at most at its foot
    const foot = () => p.run("JSON.stringify([document.querySelector('.ph-pic').getBoundingClientRect().bottom, document.querySelector('.ph-info').getBoundingClientRect().top, document.querySelector('.ph-pic').getBoundingClientRect().top])").then(JSON.parse);
    const [b0, , t0] = await foot();
    const under = size.height - b0;
    await p.run(`document.querySelector('.ph-viewer').scrollTop = ${Math.floor(under / 2)}`);
    if (under > 20) hold(Math.abs((await foot())[2] - t0) < 1, "the photo stands still as they come");
    await p.run("document.querySelector('.ph-viewer').scrollTop = 0");
    await p.key("i");
    await p.settles("document.querySelector('.ph-viewer').scrollTop > 100", "the details");
    await new Promise((r) => setTimeout(r, 700));
    const [b1, i1] = await foot();
    hold(Math.abs(b1 - i1) <= 2, `nothing between the photo and its details: ${b1} and ${i1}`);
    await p.settles("document.querySelector('.ph-facts').textContent.includes('NIKON Z 50, 35 mm, f/6.3, 1/125, ISO 400')", "the camera in one line");
    await p.settles("[...document.querySelectorAll('.ph-in button')].map((b) => b.textContent).includes('On the hills')", "the albums it is in");
    hold(await p.run("!/\\d\\.\\d{4}|Near /.test(document.querySelector('.ph-facts').textContent)"), "a place by its name");
    const cols = await p.run("new Set([...document.querySelectorAll('.ph-facts-part')].map((c) => Math.round(c.getBoundingClientRect().left))).size");
    hold(cols === (size.coarse ? 1 : 3), `${cols} columns`);
    hold(await p.run("document.querySelector('.ph-viewer').scrollWidth <= innerWidth"), "as wide as the window");
    await p.settles("document.querySelector('.ph-little[data-drawn] canvas')?.clientHeight > 100", "the small map has its room");
    await p.picture("facts");
    await p.run("[...document.querySelectorAll('.ph-in button')].find((b) => b.textContent === 'On the hills').click()");
    await p.settles("!document.querySelector('.ph-viewer')", "to the album");
    await p.close();
  }
};

// An open photo on a phone: black, back, its date, Favourite and More above,
// what is done along the foot in words, and the details a sheet over the
// lower part, by a tap on the date or a finger going up
parts.page = async () => {
  for (const [width, height] of [[412, 867], [360, 740]]) {
    const p = await photos({ width, height, coarse: true }, { photos: 60, years: 1, org: true }), at = `at ${width}`;
    const open = (is) => p.run(`(() => { const e = window.__dev.all.find((e) => ${is} && !e.trashed && !e.hidden && !e.video && e.town); return import("./app.js").then((m) => { m.go("photo", { id: e.id, view: "timeline", month: e.month }); }); })()`);
    const middle = (q) => p.run(`(() => { const r = document.querySelector(${JSON.stringify(q)}).getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
    const top = "document.querySelector('.ph-info').getBoundingClientRect().top", sheet = `Math.abs(${top} - innerHeight * 0.4) < 3`;
    await open("e.w > e.h");
    await p.settles("document.querySelector('.ph-pic img') && document.querySelector('.ph-when small').textContent", "a photo is open");
    hold(await p.run("getComputedStyle(document.querySelector('.ph-viewer')).backgroundColor") === "rgb(0, 0, 0)", "on black");
    hold(await p.run("[...document.querySelectorAll('.ph-bar > button')].map((b) => b.ariaLabel ?? b.className).join()") === "Back,ph-when,Favourite,More", "above it");
    hold(await p.run("[...document.querySelectorAll('.ph-acts button')].map((b) => b.innerText.trim()).join()") === "Share,Edit,Add to album,Trash", "at the foot, in words");
    hold(await p.run("[...document.querySelectorAll('.ph-acts button')].every((b) => b.scrollWidth <= b.clientWidth && b.clientHeight >= 48 && b.getBoundingClientRect().bottom <= innerHeight)"), `each word has its room ${at}`);
    await p.picture("page");
    await p.tap(width / 2, height / 2);
    await p.settles("getComputedStyle(document.querySelector('.ph-bar')).opacity === '0'", "a tap hides both");
    await new Promise((r) => setTimeout(r, 500)); // not a double tap
    await p.tap(width / 2, height / 2);
    await p.settles("getComputedStyle(document.querySelector('.ph-bar')).opacity === '1'", "and another brings them");
    await new Promise((r) => setTimeout(r, 500));
    await p.tap(...await middle(".ph-when"));
    await p.settles(sheet, `the date raises the details over the lower part ${at}`);
    hold(await p.run(`(() => { const r = document.querySelector('.ph-pic').getBoundingClientRect(); return r.top >= 0 && r.bottom <= ${top} + 1; })()`), `a wide photo is whole above them ${at}`);
    const rows = JSON.parse(await p.run("JSON.stringify(['.ph-fact[data-at=\"10\"]', '.ph-caption', '.ph-fact[data-at=\"40\"]', '.ph-fact[data-at=\"20\"]', '.ph-fact[data-at=\"90\"]'].map((q) => document.querySelector(q)?.getBoundingClientRect().top ?? null))"));
    hold(rows.every((y, i) => y !== null && (!i || y > rows[i - 1])), `date, caption, place, camera, file: ${rows}`);
    await p.settles("document.querySelector('.ph-little[data-drawn]')", "with its small map");
    await p.picture("page-sheet");
    await p.finger([width / 2, 120], [width / 2, 320], { ms: 200 });
    await p.settles("document.querySelector('.ph-viewer').scrollTop === 0", "a finger down puts them away");
    await open("e.h > e.w");
    await p.settles("document.querySelector('.ph-pic img')?.naturalHeight > document.querySelector('.ph-pic img')?.naturalWidth", "a tall one");
    await p.rest();
    await p.picture("page-tall");
    await p.finger([width / 2, height * 0.6], [width / 2, height * 0.35], { ms: 200 });
    await p.settles(sheet, `a finger going up raises them too ${at}`);
    hold(await p.run(`document.querySelector('.ph-pic').getBoundingClientRect().bottom > innerHeight * 0.25`), "the tall one is in sight");
    await p.picture("page-tall-sheet");
    await p.close();
  }
};

// A computer's window, however narrow, has the computer's pages: the menu, the
// buttons in the head, the photo's bar at the top, details under the photo.
// The phone's are for a narrow screen and a finger
parts.mouse = async () => {
  for (const width of [1280, 900, 760, 600]) {
    const p = await photos({ width, height: 800 }, { photos: 300, years: 1, org: true }), at = `with a mouse at ${width}`;
    hold(await p.run("[...document.querySelectorAll('.ph-nav button')].filter((b) => b.checkVisibility()).map((b) => b.querySelector('.label').textContent).join()") === "Photos,Albums,Favourites,People,Collages,Archive,Clean up,Map,Hidden,Trash,Import,Backup", `the menu ${at}`);
    hold(await p.run("document.querySelector('.ph-add .ph-btn').checkVisibility() && !document.querySelector('.ph-add c-iconbutton').checkVisibility()"), `Add photos in words ${at}`);
    hold(await p.run("Boolean(document.querySelector('#monty .m-btn')?.checkVisibility())"), `Monty in his corner ${at}`);
    await p.picture("mouse");
    await p.run("[...document.querySelectorAll('button, c-button')].find((b) => b.textContent.trim() === 'Select' && b.checkVisibility())?.click(); document.querySelector('.ph-tile').click()");
    await p.settles("document.querySelector('.ph-many:not([hidden])')", `selecting ${at}`);
    hold(await p.run("(() => { const bar = document.querySelector('.ph-many').getBoundingClientRect(), all = [...document.querySelectorAll('.ph-many button')].filter((b) => b.checkVisibility()).map((b) => b.getBoundingClientRect()); return bar.top < 200 && all.length > 5 && all.every((r) => r.left >= bar.left && r.right <= bar.right && r.top >= bar.top && r.bottom <= bar.bottom + 1); })()"), `what can be done is in the head, all of it ${at}`);
    await p.picture("mouse-many");
    const e = JSON.parse(await p.run("JSON.stringify(window.__dev.all.find((e) => e.w > e.h && !e.video && !e.trashed && !e.hidden))"));
    await go(p, "photo", { id: e.id, view: "timeline", month: e.month });
    await p.settles("document.querySelector('.ph-pic img') && document.querySelector('.ph-fact')", `a photo ${at}`);
    hold(await p.run("document.querySelector('.ph-acts').getBoundingClientRect().bottom < 100 && !document.querySelector('.ph-acts .words') && [...document.querySelectorAll('.ph-acts button')].filter((b) => b.offsetParent).map((b) => b.ariaLabel).join() === 'Share,Favourite,Edit,Details,Archive,Move to Trash,More' && [...document.querySelectorAll('.ph-acts button')].every((b) => b.getBoundingClientRect().right <= innerWidth)"), `its buttons are at the top ${at}`);
    hold(await p.run("getComputedStyle(document.querySelector('.ph-viewer')).backgroundColor !== 'rgb(0, 0, 0)' && getComputedStyle(document.querySelector('.ph-info')).borderTopLeftRadius === '0px'"), `no phone's ground nor sheet ${at}`);
    await p.close();
  }
};

// A phone on its side is the same phone
parts.side = async () => {
  const size = { width: 867, height: 412, coarse: true }, p = await photos(size, { photos: 300, years: 1, org: true });
  hold(await p.run("!document.querySelector('.ph-nav').checkVisibility() && Math.abs(document.querySelector('.ph-scroll').getBoundingClientRect().bottom - innerHeight) <= 1"), "on its side: no list beside the photos, which go down to the end");
  await p.picture("side");
  const e = JSON.parse(await p.run("JSON.stringify(window.__dev.all.find((e) => e.w > e.h && !e.video && !e.trashed && !e.hidden && e.town))"));
  await go(p, "photo", { id: e.id, view: "timeline", month: e.month });
  await p.settles("document.querySelector('.ph-pic img') && document.querySelector('.ph-when small').textContent && document.querySelector('.ph-fact')", "a photo on its side");
  hold(await p.run("[...document.querySelectorAll('.ph-bar > button')].map((b) => b.ariaLabel ?? b.className).join() === 'Back,ph-when,Favourite,More' && [...document.querySelectorAll('.ph-acts button')].every((b) => { const r = b.getBoundingClientRect(); return r.bottom <= innerHeight && r.top > innerHeight / 2; })"), "laid out as upright");
  hold(await p.run("(() => { const r = document.querySelector('.ph-pic').getBoundingClientRect(); return Math.abs(r.height - innerHeight) <= 1 && Math.abs(r.left + r.right - innerWidth) <= 2; })()"), "as high as the screen, in the middle");
  await p.picture("side-photo");
  await p.run("document.querySelector('.ph-when').click()");
  await p.settles("Math.abs(document.querySelector('.ph-info').getBoundingClientRect().top - innerHeight * 0.4) < 3", "its details rise");
  await p.picture("side-sheet");
  await p.close();
};

// What could not be read says so where it belongs, and can be tried again
parts.trouble = async () => {
  const p = await photos(WIDE, { photos: 800, years: 2 });
  await p.run("window.__dev.fail = 'month'; const s = document.querySelector('.ph-scroll'); s.scrollTop = s.scrollHeight / 2; 0");
  const inView = "[...document.querySelectorAll('.ph-trouble')].filter((t) => { const r = t.getBoundingClientRect(); return r.bottom > 0 && r.top < innerHeight; })";
  await p.settles(`${inView}.some((t) => t.firstChild.data === 'These photos could not be read' && t.querySelector('.c-again') && t.querySelector('.c-copy'))`, "a month that does not come says so");
  hold(await p.run("(() => { const m = [...document.querySelectorAll('.ph-trouble')].map((t) => t.parentNode.style.top); return new Set(m).size === m.length; })()"), "once for each");
  await p.picture("trouble");
  await p.run("window.__dev.fail = null");
  const n = await p.run("document.querySelectorAll('.ph-trouble').length");
  await p.run(`${inView}[0].querySelector('.c-again').click()`);
  await p.settles(`document.querySelectorAll('.ph-trouble').length < ${n} && document.querySelectorAll('.ph-tile canvas').length > 3`, "Try again reads it");
  // its photos are known and their pictures do not come: said too, and no wall
  // of empty tiles
  await p.run("window.__dev.fail = 'tiles'; document.querySelector('.ph-scroll').scrollTop = 1e7; 0");
  await p.settles(`${inView}.length > 0 && ![...document.querySelectorAll('.ph-row')].some((r) => r.querySelector('.ph-tile.none'))`, "a month without its pictures says so");
  await p.picture("trouble-tiles");
  await p.run("window.__dev.fail = null");
  await p.run(`${inView}[0].querySelector('.c-again').click()`);
  await p.settles(`document.querySelectorAll('.ph-tile canvas:not(.glance, .rough)').length > 3 && ${inView}.length === 0`, "and has them after Try again");
  // the library itself
  await p.run("window.__dev.fail = 'open'; dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['photos'] } }))");
  await p.settles("document.querySelector('.ph-note').firstChild?.data === 'Not up to date' && document.querySelector('.ph-note .c-again')", "what is shown is old: said, with Try again");
  await p.run("window.__dev.fail = null; document.querySelector('.ph-note .c-again').click()");
  await p.settles("document.querySelector('.ph-note').textContent === ''", "and it goes");
  await p.close();
  const small = await photos(PHONE, { photos: 800, years: 2 });
  await small.run("window.__dev.fail = 'open'; dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['photos'] } }))");
  await small.settles("document.querySelector('.ph-note .c-again')", "on a phone too");
  hold(await small.run("(() => { const r = document.createRange(); r.selectNodeContents(document.querySelector('.ph-note').firstChild); const a = r.getBoundingClientRect(), b = document.querySelector('.ph-note .c-again').getBoundingClientRect(); return r.getClientRects().length === 1 && a.right <= b.left && b.right <= innerWidth; })()"), "the words and Try again beside each other");
  await small.picture("trouble");
  await small.close();
};

// sending photos to others: one list for the photo shown and for many, with
// the ways other parts add
parts.share = async () => {
  for (const size of [WIDE, PHONE]) {
    const p = await photos(size, { photos: 60, years: 1, org: true });
    const rows = "[...document.querySelectorAll('.ph-choose > c-button')].map((b) => b.label).join()", names = "[...document.querySelectorAll('.ph-to .name')].map((x) => x.textContent).join()";
    await p.run(`import("./screens/photos/share.js").then((m) => { m.addWay({ title: "Copy link", icon: "link", fits: ({ ids }) => ids.length === 1, does: ({ ids }) => { window.__link = ids; } }); })`);
    await p.run("document.querySelector('.ph-tile').click()");
    await p.settles("document.querySelector('.ph-fact')", "a photo is open");
    await p.press("Share");
    await p.settles(`${rows} === 'Copy link,New album with Our family' && ${names}.includes('Lake house') && !${names}.includes('Iceland')`, "the ways out, a new album for each family, and only what others see");
    await p.picture("share-one");
    await p.run("[...document.querySelectorAll('.ph-choose > c-button')][0].querySelector('button').click()");
    await p.settles("window.__link?.join() === window.__dev.all[0].id && !document.querySelector('.c-popup')", "a way added by another part is told the photo");
    await p.key("s");
    await p.settles("document.querySelector('.ph-to')", "the key opens it too");
    await p.run("[...document.querySelectorAll('.ph-to')].find((b) => b.innerText.includes('Lake house')).click()");
    await p.settles("document.body.innerText.includes('Added to Lake house') && window.__dev.shared[0].entries.length === 1", "sent, and said");
    await p.press("Undo");
    await p.settles("window.__dev.shared[0].entries.length === 0", "and taken back");
    // one for an album of one's own
    if (size === PHONE) await p.press("Add to album"); // at its foot
    else {
      await p.press("More");
      await p.settles("window.__menu()[0]", "More opens");
      await p.run("window.__menu().find((b) => b.textContent.includes('Add to album')).click()");
    }
    await p.settles(`${names}.includes('Iceland')`, "Add to album has one's own");
    await p.key("Escape");
    await p.settles("!document.querySelector('.c-popup')", "closed");
    await p.key("Escape");
    // many, in a new album of the family's
    await p.settles("document.querySelector('.ph-tile') && !document.querySelector('.ph-viewer')", "back in the grid");
    await p.press("Select");
    await p.run("for (const t of [...document.querySelectorAll('.ph-tile')].slice(0, 3)) t.click()");
    await p.press("Share");
    await p.settles(`${rows} === 'New album with Our family'`, "a way for one is not offered for three");
    await p.run("(() => { const f = document.querySelector('.ph-choose-body input'); f.value = 'Ski trip'; f.dispatchEvent(new Event('input', { bubbles: true })); })()");
    await p.settles(`${rows} === 'Create “Ski trip” with Our family'`, "a name typed makes one of that name");
    await p.picture("share-many");
    await p.run("document.querySelector('.ph-choose > c-button button').click()");
    await p.settles("window.__dev.shared.at(-1).name === 'Ski trip' && window.__dev.shared.at(-1).entries.length === 3 && document.querySelector('.ph-many').hidden", "made, with the three in it, and selecting ends");
    await p.close();
  }
  // nobody to send to: no button for it
  const q = await photos(WIDE, { photos: 60, years: 1 });
  await q.run("document.querySelector('.ph-tile').click()");
  await q.settles("document.querySelector('.ph-fact')", "a photo is open");
  hold(await q.run("![...document.querySelectorAll('.ph-bar .ph-act')].some((b) => b.ariaLabel.startsWith('Share'))"), "no Share where there is nobody to share with");
  await q.close();
};

// getting photos in and out: an empty library, a phone's bar, the backup's state
parts.out = async () => {
  const shown = (p) => p.run("[...document.querySelectorAll('.ph-first c-button')].map((b) => b.label).join()");
  const here = async (p, sel, what) => p.settles(`document.querySelector(${JSON.stringify(sel)})?.offsetParent`, what);
  const p = await photos(WIDE, { empty: true });
  await here(p, ".ph-first", "an empty library offers ways in");
  hold(await shown(p) === "Add photos,Import from Google Photos,Back up a folder", "on a computer these three");
  hold(await p.run("![...document.querySelectorAll('.ph-main button')].some((b) => b.offsetParent && !b.closest('.ph-first')) && !document.querySelector('.ph-main').innerText.includes('0 photos')"), "and nothing else");
  await p.picture("out-empty");
  await p.press("Back up a folder");
  await p.settles("document.querySelector('.ph-head h1')?.textContent === 'Backup' && document.body.innerText.includes('Pictures')", "a folder picked, Backup shows it");
  await p.picture("out-backup");
  await p.close();
  const f = await photos(WIDE, { empty: true }, "favourites");
  await f.settles("document.querySelector('.ph-sizer').textContent === 'No favourites yet'", "no favourites is said so");
  await f.close();
  // while a backup runs the timeline says how far it is
  for (const size of [WIDE, PHONE]) {
    const r = await photos(size, { photos: 300, years: 1, phone: size === PHONE, backup: size === PHONE ? { phone: true, on: true, running: true, allowed: "all", folders: [], total: 1210, there: 840 } : { folders: [], running: true, done: 3, total: 40 } });
    await r.settles(`(() => { const g = document.querySelector('.ph-going'); return g?.offsetParent && g.innerText.includes(${JSON.stringify(size === PHONE ? "69%" : "3 of 40")}); })()`, "the timeline says how far the backup is");
    await r.picture("out-going");
    hold(await r.run("(() => { const h = document.querySelector('.ph-head'); return [...h.children].filter((e) => e.offsetParent).every((e) => e.getBoundingClientRect().right <= innerWidth && e.scrollWidth <= e.clientWidth + 1); })()"), "all of the head is on the screen");
    await r.run("window.__dev.backup.running = false");
    await r.settles("!document.querySelector('.ph-going').offsetParent", "and no more once it has ended");
    await r.close();
  }
  // a phone: no bar of sections, under the header or at the foot: the photos
  // begin high and go down to the window's end. The list is the kit's to open
  const q = await photos(PHONE, { photos: 300, years: 1, phone: true });
  hold(await q.run("![...document.querySelectorAll('.ph-nav, .ph-nav button')].some((b) => b.checkVisibility())"), "no bar of sections");
  hold(await q.run("(() => { const s = document.querySelector('.ph-scroll').getBoundingClientRect(), t = Math.min(...[...document.querySelectorAll('.ph-tile')].map((x) => x.getBoundingClientRect().top)); return Math.abs(s.bottom - innerHeight) <= 1 && t <= 145; })()"), "the photos go down to the window's end, and begin high");
  hold(await q.run("!document.querySelector('#monty .m-btn')?.checkVisibility()"), "Monty is not on the photos");
  await q.picture("out-phone");
  hold(await q.run("document.querySelector('.ph-nav').tabs.map((t) => t.label).join()") === "Photos,Albums,Favourites,People,Collages,Archive,Clean up,Map,Hidden,Trash,Import,Backup,Ask Monty", "the whole list, and Monty in it");
  // a line of it picked, as the list does it
  const line = (key) => q.run(`document.querySelector('.ph-nav [data-key="${key}"]').click()`);
  await q.run("document.querySelector('#monty .m-btn')?.addEventListener('click', () => { window.__asked = true; }, { once: true })");
  await line("monty");
  hold(await q.run("(!document.querySelector('#monty .m-btn') || window.__asked === true) && document.querySelector('.ph-nav').active === 'timeline'"), "Ask Monty asks him, and the photos stay");
  await line("trash");
  await q.settles("document.querySelector('.ph-head h1')?.textContent === 'Trash' && document.querySelectorAll('.ph-left-days').length", "Trash opens, with the days each photo has left");
  hold(await q.run("document.querySelector('.ph-left-days').textContent === '12 days'"), "twelve of them");
  await q.settles("document.querySelector('#trash-days select')?.value === '30'", "and how long it keeps them");
  await q.picture("out-trash");
  await q.run("(() => { const s = document.querySelector('#trash-days select'); s.value = '90'; s.dispatchEvent(new Event('change', { bubbles: true })); })()");
  await q.settles("window.__dev.keeps === 90", "which is chosen there");
  await q.run("window.__dev.backup = null");
  await go(q, "photoSettings", {});
  await q.settles("document.querySelector('.ph-head h1')?.textContent === 'Backup'", "Backup");
  await q.run("document.querySelector('.ph-phone c-toggle button').click()");
  await q.settles("document.querySelector('.ph-far b')?.textContent === '840 of 1,210 backed up'", "how far it is, first");
  await q.picture("out-backup");
  await q.close();
  const e = await photos(PHONE, { empty: true, phone: true });
  await here(e, ".ph-first", "a new phone");
  hold(await shown(e) === "Back up this phone,Import from Google Photos,Add photos", "a phone is offered its backup first");
  await e.picture("out-empty");
  await e.close();
  const w = await photos(WIDE, { photos: 800 }, "trash");
  await w.settles("document.querySelector('.ph-left-days')?.textContent === '12 days'", "Trash on a computer");
  await w.picture("out-trash");
  await w.close();
};

// out of the timeline at one press, and back with one Undo: the page does not
// wait for the device, which is made slow here
parts.archive = async () => {
  const toast = (t) => `[...document.querySelectorAll('.c-toast')].at(-1)?.textContent.includes(${JSON.stringify(t)})`;
  const archived = "window.__dev.all.filter((e) => e.archived).length", empty = "document.querySelector('.ph-scroll :is(.empty, .ph-first)')";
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

// one look on many photos (manylooks.js): chosen on small pictures, saved as
// copies, and one Undo takes all of them back
parts.looks = async () => {
  for (const size of [WIDE, PHONE]) {
    const p = await photos(size, { photos: 60, years: 1 });
    const there = "window.__dev.all.filter((e) => !e.trashed && !e.hidden).length", was = await p.run(there);
    await p.press("Select");
    for (const n of [0, 1, 2, 3, 4, 5]) if (size === PHONE) await p.tap(...await spot(p, n)); else await p.click(...await spot(p, n));
    await p.run("[...document.querySelectorAll('.ph-many-acts button')].find((b) => b.ariaLabel === 'More').click()");
    await p.settles("[...document.querySelectorAll('.c-menu button')].some((b) => b.textContent.trim() === 'Look')", "Look is under More");
    await p.run("[...document.querySelectorAll('.c-menu button')].find((b) => b.textContent.trim() === 'Look').click()");
    await p.settles("document.querySelectorAll('.c-popup .ph-look').length === 13", "the looks");
    const save = "[...document.querySelectorAll('.c-popup c-button')].find((b) => /^Save/.test(b.label))";
    hold(await p.run(`${save}.label === "Save 6 copies" && ${save}.disabled`), "nothing is saved before a look is picked");
    await p.run("document.querySelector('.c-popup .ph-look[aria-label=Film]').click()");
    await p.picture("many-look");
    await p.run(`${save}.querySelector('button').click()`);
    await p.settles(`!document.querySelector('.c-popup') && ${there} === ${was + 6} && document.querySelector('.c-toast')?.textContent.includes('6 copies saved')`, "six copies, and it is said");
    hold(await p.run("window.__dev.all.slice(-6).every((e) => e.look.name === 'Film' && e.look.strength === 100) && window.__dev.asked.filter((a) => a.many).length === 2"), "each with that look, a few at a time");
    await p.settles("document.querySelectorAll('.ph-tile canvas').length > 3 && document.querySelector('.ph-many').hidden", "back in the grid, nothing selected");
    await p.press("Undo");
    await p.settles(`${there} === ${was}`, "one Undo takes all six back");
    await p.close();
  }
};

// one photo's edit on others (manylike.js): copied from one, saved as copies,
// and one Undo takes all of them back
parts.like = async () => {
  for (const size of [WIDE, PHONE]) {
    const p = await photos(size, { photos: 60, years: 1 });
    const there = "window.__dev.all.filter((e) => !e.trashed && !e.hidden).length", was = await p.run(there), says = (t) => `document.querySelector('.c-toast')?.textContent.includes('${t}')`;
    const pick = async (...at) => { await p.press("Select"); for (const n of at) if (size === PHONE) await p.tap(...await spot(p, n)); else await p.click(...await spot(p, n)); };
    const more = async (title) => {
      await p.run("[...document.querySelectorAll('.ph-many-acts button')].find((b) => b.ariaLabel === 'More').click()");
      await p.settles("document.querySelector('.c-menu button')", "More opens");
      return p.run(`(() => { const b = [...document.querySelectorAll('.c-menu button')].find((b) => b.textContent.trim() === '${title}'); b?.click(); return Boolean(b); })()`);
    };
    await p.run("window.__dev.all.forEach((e) => { e.edit = 0; })");
    await pick(0);
    hold(await more("Paste edit"), "Paste edit is under More");
    await p.settles(says("Copy an edit first"), "nothing to paste before something is copied");
    hold(await more("Copy edit"), "Copy edit is under More");
    await p.settles(says("no light or colour edits"), "a photo without one says so");
    await p.run("window.__dev.all.forEach((e) => { e.edit = 5; })");
    hold(await more("Copy edit"), "and again");
    await p.settles(says("Edit copied"), "copied");
    await pick(0, 1, 2, 3, 4, 5);
    hold(await more("Paste edit"), "Paste edit is under More");
    await p.settles("document.querySelector('.c-popup c-button')", "asked");
    await p.picture("many-like");
    const save = "[...document.querySelectorAll('.c-popup c-button')].find((b) => /^Save/.test(b.label))", n = Number((await p.run(`${save}.label`)).match(/\d+/)[0]);
    hold(n === 6, `${n} to paste it on`);
    await p.run(`${save}.querySelector('button').click()`);
    await p.settles(`!document.querySelector('.c-popup') && ${there} === ${was + n} && ${says(`${n} copies saved`)}`, "a copy of each, and it is said");
    hold(await p.run(`window.__dev.all.slice(-${n}).every((e) => e.tools.exposure.amount === 1) && window.__dev.asked.filter((a) => a.do === 'like' && a.many).length === 2`), "each with that edit, a few at a time");
    await p.press("Undo");
    await p.settles(`${there} === ${was}`, "one Undo takes them all back");
    await p.close();
  }
};

const only = process.env.ONLY?.split(",") ?? Object.keys(parts);
for (const name of only) { await parts[name](); console.log(`${name}: looked at`); }
await b.close();
await site.close();
if (failed.length) { console.error(`${failed.length} not so`); process.exit(1); }
console.log("Photos every day: as it should be");
