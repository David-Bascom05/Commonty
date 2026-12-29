// Passwords with many entries, and its questions: a long list keeps its place, every section can be searched and left
// again on a phone, and every question has its way out.
//   node states/passwords-many.mjs <app/web> <chromium>
// Every entry is made up; nothing is asked of any network.
import assert from "node:assert/strict";
import { browser, page, serve } from "../corner.mjs";

const APP = `(() => {
  const entry = (id, name, more) => ({ id, type: 1, name, editable: true, favorite: false, folderId: null, notes: null, revisionDate: "2026-12-22T10:00:00.000Z", deletedDate: null, login: { username: "ana", password: "made-up", totp: null, uris: [] }, ...more });
  const items = [...Array(50)].map((_, i) => entry("i" + i, "Entry " + String(i + 1).padStart(2, "0")));
  items.push(entry("t", "Old forum", { deletedDate: "2026-12-22T10:00:00.000Z", goes: null }));
  window.__sent = [];
  const answers = {
    status: () => ({ on: true, open: !window.__closed, setUp: false, supported: true, signedIn: [], minutes: 60, icons: true }),
    items: () => ({ items, folders: [], shared: [], revision: 1 }), emergency: () => ({ available: false }), draftRead: () => ({ drafts: [] }),
    sends: () => ({ available: true, sends: ["Wifi for guests", "Door code"].map((name, i) => ({ id: "s" + i, type: 0, name, text: "made up", link: "https://links.example/#" + i, deletionDate: i ? null : "2027-01-02T10:00:00.000Z", accessCount: 0 })) }),
    turn: (a) => a.lose ? {} : { unsaved: 2 },
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, needsPin: true, username: "ann", account: { name: "ann" }, apps: ["passwords"], settings: {} });
    if (name !== "passwords") return Promise.resolve(null);
    window.__sent.push(args.action);
    return Promise.resolve(structuredClone(answers[args.action.do]?.(args.action) ?? null));
  } } };
})();`;
const TOOLS = `
  window.__rows = () => [...document.querySelectorAll("#pw-list c-listitem")];
  window.__press = (label, within = "#view, .locked.over") => { const b = [...document.querySelectorAll(within)].flatMap((x) => [...x.querySelectorAll("c-button button, .act")]).find((x) => x.checkVisibility() && x.textContent.trim() === label); if (!b) throw new Error("no button " + label); b.click(); };
  window.__section = (name) => [...document.querySelectorAll(".pw-side [role=tab]")].find((x) => x.textContent.startsWith(name)).click();
  window.__type = (sel, text) => { const i = document.querySelector(sel); i.value = text; i.dispatchEvent(new InputEvent("input", { bubbles: true })); };
`;
const [web, chromium] = process.argv.slice(2);
const site = await serve(web), b = await browser(chromium), failed = [];
const step = async (name, [width, height], does) => {
  const p = await page(b, { width, height, script: APP });
  try {
    await p.open(site.url);
    await p.until(`document.querySelector(".home-page")`, "Home");
    await p.run(TOOLS);
    await p.run(`import("./app.js").then((m) => { window.__app = m; m.go("passwords"); })`);
    await p.until(`window.__rows().length === 50`, "the entries");
    await does(p);
    console.log(`ok   ${name}`);
  } catch (e) { failed.push(name); console.error(`FAIL ${name}\n     ${e.message}`); } finally { await p.close(); }
};
const WIDE = [1280, 800], PHONE = [390, 844];
const chosen = `document.querySelector("#pw-list [aria-selected=true] .title")?.textContent`;
const inSight = `(() => { const r = document.querySelector("#pw-list [aria-selected=true]").getBoundingClientRect(), l = document.querySelector("#pw-list").getBoundingClientRect(); return r.top >= l.top - 1 && r.bottom <= l.bottom + 1; })()`;

await step("a long list stays where it was", WIDE, async (p) => {
  const top = await p.run(`(() => { __rows()[40].scrollIntoView(); const t = document.querySelector("#pw-list").scrollTop; __rows()[40].click(); return t; })()`);
  await p.until(`${chosen} === "Entry 41"`, "picked");
  assert.ok(top > 500);
  assert.ok(Math.abs(await p.run(`document.querySelector("#pw-list").scrollTop`) - top) < 2, "the list went elsewhere");
  for (let i = 42; i <= 48; i++) {
    await p.run(`document.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }))`);
    await p.until(`${chosen} === "Entry ${i}"`, `entry ${i}`);
    assert.ok(await p.run(inSight), `entry ${i} is out of sight`);
  }
  await p.run(`__press("Edit")`); await p.until(`document.querySelector(".pw-form")`, "the form");
  assert.equal(await p.run(chosen), "Entry 48", "the one being changed is marked");
  await p.run(`__press("Cancel"); __section("Logins")`);
  await p.until(`document.querySelector("#pw-list").scrollTop === 0`, "another section starts at its top");
});

await step("on a phone, a section's list comes into view and Back leads to its place", PHONE, async (p) => {
  await p.run(`__section("Logins")`);
  await p.until(`(() => { const r = __rows()[3]?.getBoundingClientRect(); return r.top > 0 && r.bottom < innerHeight; })()`, "the list");
  const top = await p.run(`(() => { __rows()[30].scrollIntoView(); const t = document.querySelector(".pw-page").scrollTop; __rows()[30].click(); return t; })()`);
  await p.until(`document.querySelector(".pw-it h1")?.checkVisibility()`, "the entry");
  await p.run(`__press("Back")`);
  await p.until(`__rows()[0].checkVisibility()`, "the list");
  assert.ok(top > 500 && Math.abs(await p.run(`document.querySelector(".pw-page").scrollTop`) - top) < 2, "Back leads elsewhere");
  await p.run(`__section("Shared links")`); await p.until(`__rows().length === 2`, "the links");
  await p.run(`__rows()[0].click()`);
  await p.until(`document.querySelector(".pw-it h1")?.checkVisibility() && !__rows()[0].checkVisibility()`, "the link");
  await p.run(`__press("Back")`);
  await p.until(`__rows()[0].checkVisibility()`, "the links again");
});

await step("shared links: searched, and called so", WIDE, async (p) => {
  await p.run(`__section("Shared links")`); await p.until(`__rows().length === 2`, "the links");
  assert.doesNotMatch(await p.run(`document.querySelector(".pw").innerText`), /\bSends?\b/);
  await p.run(`__type("#pw-search input", "door")`);
  await p.until(`__rows().length === 1 && __rows()[0].textContent.includes("Door code")`, "found");
  await p.run(`__type("#pw-search input", "zzz")`);
  await p.until(`document.querySelector("#pw-list c-empty")?.textContent.includes("Nothing matches")`, "none found");
  await p.run(`__press("Clear search")`); await p.until(`__rows().length === 2`, "all again");
  // the day it goes is on it; one without a day that can be read opens all the same
  for (const [i, says] of [[0, true], [1, false]]) {
    await p.run(`__rows()[${i}].click()`);
    await p.until(`document.querySelector(".pw-view .pw-ihead h1")?.textContent === ${JSON.stringify(["Wifi for guests", "Door code"][i])}`, "opened");
    assert.equal(await p.run(`document.querySelector(".pw-view .pw-card").textContent.includes("Deleted on")`), says);
  }
  // n is a new link here, as the button is
  await p.run(`document.activeElement?.blur(); document.dispatchEvent(new KeyboardEvent("keydown", { key: "n", bubbles: true }))`);
  await p.until(`document.querySelector(".pw-form")?.innerText.includes("Deleted after")`, "a new link");
  // the day it goes for good is said where it is chosen, and follows the choice
  const goes = `[...document.querySelectorAll(".pw-form .meta")].map((m) => m.textContent).find((x) => x.startsWith("Deleted on "))`;
  const first = await p.run(goes);
  assert.match(first, /^Deleted on .+, with its link$/);
  await p.run(`document.querySelector(".pw-form c-select").dispatchEvent(new CustomEvent("change", { detail: "30" }))`);
  assert.notEqual(await p.run(goes), first);
  assert.equal(await p.run(chosen), undefined, "no other link is marked");
  await p.run(`__type(".pw-name-input input", "Gate"); __press("Cancel")`);
  await p.until(`document.querySelector(".c-popup h2")?.textContent === "Save this shared link?"`, "asked");
  await p.run(`__press("Keep editing")`);
  await p.until(`!document.querySelector(".c-popup") && document.querySelector(".pw-name-input input").value === "Gate"`, "still there");
  await p.run(`__press("Cancel")`); await p.until(`document.querySelector(".c-popup")`, "asked again");
  await p.run(`__press("Discard")`); await p.until(`!document.querySelector(".pw-form")`, "gone");
  await p.run(`__section("Trash")`); await p.until(`__rows().length === 1`, "Trash");
  assert.equal(await p.run(`document.querySelector(".pw-top c-button")`), null, "nothing is made in Trash");
});

await step("every question has its way out", WIDE, async (p) => {
  await p.run(`__app.go("passwordsSettings")`); await p.until(`document.querySelector(".pw-set c-row")`, "the settings");
  await p.run(`__press("Turn off")`); await p.until(`document.querySelector(".act.danger")`, "asked"); await p.run(`document.querySelector(".act.danger").click()`);
  await p.until(`document.querySelector(".c-popup h2")?.textContent === "2 entries not saved yet"`, "said");
  assert.equal(await p.run(`document.activeElement.textContent.trim()`), "Open Passwords", "the safe answer has the focus");
  await p.run(`__press("Cancel")`); await p.until(`!document.querySelector(".c-popup")`, "gone");
  assert.equal(await p.run(`__sent.filter((a) => a.do === "turn").length`), 1);
  assert.ok(await p.run(`Boolean(document.querySelector(".pw-set"))`), "still in the settings");
  // the lock card: Cancel, and Esc
  for (const out of [`__press("Cancel")`, `document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }))`]) {
    await p.run(`window.__closed = true; __app.go("home"); __app.go("passwords")`); await p.until(`document.querySelector(".locked.over")`, "the lock card");
    assert.ok(await p.run(`Boolean(document.querySelector(".locked.over .i-padlock"))`), "Passwords' own lock, as on Home");
    await p.run(out);
    await p.until(`!document.querySelector(".locked.over") && document.querySelector(".home-page")`, "Home");
  }
});

await b.close();
site.close();
if (failed.length) { console.error(`${failed.length} steps failed`); process.exit(1); }
console.log("a long list keeps its place, and every question has its way out");
