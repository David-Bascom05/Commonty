// Folders shared in a family, in a real window: offered when the app says one can be made, made, what is
// in one, who sees it, and an entry put into it.
//   node states/passwords-shared.mjs <app/web> <chromium>
// The app's own page with made-up answers (corner.mjs); nothing is asked of any network.
import assert from "node:assert/strict";
import { browser, page, serve } from "../corner.mjs";

const APP = `(() => {
  const entry = (id, name, more = {}) => ({ id, type: 1, name, editable: true, favorite: false, folderId: null, notes: null, revisionDate: "2026-12-22T10:00:00.000Z", deletedDate: null,
    login: { username: "ana", password: "correct horse battery", totp: null, uris: [] }, ...more });
  window.__sent = [];
  window.__places = [];
  window.__pin = true;
  window.__data = { items: [entry("a", "Bank"), entry("b", "Cafe")], folders: [], revision: 1, shared: [
    { id: "f-view", name: "Aunt", account: "k2", accountName: "oaks", write: false, items: [entry("v", "Alarm")] },
    { id: "f-ours", name: "Ours", account: "k1", accountName: "family", write: true, unread: 2, items: [entry("o", "Heating"), entry("t", "Old gate", { deletedDate: "2026-12-23T10:00:00.000Z" })] } ] };
  const people = { me: "ann", canManage: true, members: [{ key: "k-ann", username: "ann", me: true, rung: "write", invited: false }, { key: "k-ravi", username: "ravi", rung: "read", invited: true, canRemove: true }], others: [{ key: "k-mia", username: "mia" }] };
  const answers = {
    status: () => ({ on: true, open: true, setUp: true, signedIn: [], running: true }), items: () => window.__data, sends: () => ({ available: false, sends: [] }),
    draftRead: () => { const said = window.__said; window.__said = undefined; return { drafts: window.__drafts ?? [], said }; }, checks: () => ({ weak: window.__weak ?? [], reused: [] }), sharedPlaces: () => window.__places,
    sharedNew: (a) => { window.__data.shared.push({ id: "f-new", name: a.name, account: a.org, accountName: "family", write: true, items: [] }); return { id: "f-new", name: a.name }; },
    sharedSave: (a) => { if (window.__beside) { const r = { ...a.item, id: "beside", name: a.item.name + " (changed at the same time)" }; window.__data.shared.find((x) => x.id === a.folder).items.push(r); return r; } const f = window.__data.shared.find((x) => x.id === a.folder); const r = { ...a.item, id: a.item.id ?? "n1" }; f.items.push(r); return r; },
    sharedMove: (a) => { const i = window.__data.items.findIndex((r) => r.id === a.id); window.__data.shared.find((x) => x.id === a.folder).items.push(...window.__data.items.splice(i, 1)); return {}; },
    sharedPeople: () => people, sharedInvite: () => window.__unkept ? { unkept: "no answer in time" } : ({ ...people, members: [...people.members, { key: "k-mia", username: "mia", rung: "write", invited: true, canRemove: true }], others: [] }),
    sharedTrash: (a) => { const r = window.__data.shared.find((x) => x.id === a.folder).items.find((x) => x.id === a.id); r.deletedDate = a.on ? "2026-12-24T10:00:00.000Z" : null; return r; },
    sharedDelete: (a) => { const f = window.__data.shared.find((x) => x.id === a.folder); f.items = f.items.filter((x) => x.id !== a.id); return null; },
    sharedUninvite: () => window.__unkept ? { unkept: "no answer in time" } : ({ ...people, members: people.members.slice(0, 1) }),
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, needsPin: window.__pin, username: "ann", account: { name: "ann" }, apps: ["passwords"], settings: {} });
    if (name !== "passwords") return Promise.resolve(null);
    window.__sent.push(structuredClone(args.action));
    return Promise.resolve(structuredClone(answers[args.action.do]?.(args.action) ?? null));
  } } };
})();`;
const [web, chromium] = process.argv.slice(2);
const site = await serve(web), b = await browser(chromium);
const failed = [];
const START = `
  window.__button = (label) => [...document.querySelectorAll("c-button")].filter((x) => x.checkVisibility() && x.textContent.trim() === label).pop();
  window.__type = (f, text) => { const i = f.querySelector("input, textarea"); i.value = text; i.dispatchEvent(new InputEvent("input", { bubbles: true })); };
`;
const step = async (name, places, does, size = { width: 1280, height: 800 }) => {
  const p = await page(b, { ...size, script: APP });
  const until = (cond, what) => p.until(cond, what);
  const press = async (l) => { await until(`window.__button(${JSON.stringify(l)})`, `the button ${l}`); await p.run(`(() => { const x = window.__button(${JSON.stringify(l)}); (x.querySelector("button") ?? x).click(); })()`); };
  const sent = async (what) => { await until(`window.__sent.some((a) => a.do === "${what}")`, `${what} sent`); return p.run(`window.__sent.filter((a) => a.do === "${what}").pop()`); };
  const section = async (l) => { const at = `[...document.querySelectorAll(".pw-side c-sidenav button")].find((x) => x.textContent.includes(${JSON.stringify(l)}))`; await until(at, `the section ${l}`); await p.run(`${at}.click()`); };
  try {
    await p.open(site.url);
    await until("document.querySelector('.home-page .app')", "Home");
    await p.run(START);
    await p.run(`window.__places = ${JSON.stringify(places)}`);
    await p.run(`import("./app.js").then((m) => { m.go("passwords"); })`);
    await until("document.querySelectorAll('.pw c-listitem').length > 1", "the list");
    await until(`window.__sent.some((a) => a.do === "sharedPlaces")`, "asked where one can be made");
    await does(p, { press, sent, section, until });
    console.log(`ok   ${name}`);
  } catch (e) { failed.push(name); console.error(`FAIL ${name}: ${e.message}`); }
  await p.close();
};
const FAMILY = [{ id: "k1", title: "family" }];

await step("none can be made yet: no button for it", [], async (p) => {
  await new Promise((r) => setTimeout(r, 300));
  assert.equal(await p.run(`Boolean(window.__button("New shared folder"))`), false);
});
await step("a new one, and an entry made in it", FAMILY, async (p, { press, sent, until }) => {
  await press("New shared folder");
  await until("document.querySelector('.c-popup c-field input')", "the name");
  await press("Create"); // without a name: said, nothing sent
  assert.equal(await p.run(`window.__sent.some((a) => a.do === "sharedNew")`), false);
  await p.run(`window.__type(document.querySelector(".c-popup c-field"), "House")`);
  await press("Create");
  assert.deepEqual(await sent("sharedNew"), { do: "sharedNew", org: "k1", name: "House" });
  await until(`!document.querySelector(".c-popup") && document.querySelector(".pw-side [aria-selected=true]")?.textContent.includes("House")`, "the folder open");
  await press("New");
  await until("document.querySelector('.pw-name-input')", "the form");
  await p.run(`window.__type(document.querySelector(".pw-name-input"), "Broadband")`);
  await press("Save");
  const s = await sent("sharedSave");
  assert.deepEqual([s.folder, s.item.name, "_shared" in s.item], ["f-new", "Broadband", false]);
});
await step("one to view only: nothing to change it with", FAMILY, async (p, { section, until }) => {
  await section("Aunt");
  await until(`document.querySelector(".pw-it h1")?.textContent === "Alarm"`, "its entry");
  assert.deepEqual(await p.run(`["New", "Edit", "Share"].filter((l) => window.__button(l))`), []);
  assert.match(await p.run(`document.querySelector(".pw-sub").textContent`), /Shared by oaks · view only/);
});
await step("who sees it, somebody added with the PIN, somebody taken off", FAMILY, async (p, { section, press, sent, until }) => {
  await section("Aunt");
  await press("People");
  await until(`document.querySelectorAll(".c-popup c-row").length === 2`, "the people");
  assert.match(await p.run(`document.querySelector(".c-popup").textContent`), /ravi.*Can view · added to this folder/s);
  await p.run(`document.getElementById("folder-pin").value = "123456"`);
  await press("Add");
  const add = await sent("sharedInvite");
  assert.deepEqual([add.folder, add.person, add.rung, add.pin], ["f-view", "k-mia", "read", "123456"]);
  await until(`document.querySelectorAll(".c-popup c-row").length === 3`, "the third");
  await p.run(`[...document.querySelectorAll(".c-popup c-row")][1].querySelector("button").click()`);
  await until(`document.getElementById("folder-pin-off")`, "its PIN");
  assert.equal(await p.run(`window.__sent.some((a) => a.do === "sharedUninvite")`), false);
  await p.run(`document.getElementById("folder-pin-off").value = "654321"`);
  await press("Remove ravi");
  const off = await sent("sharedUninvite");
  assert.deepEqual([off.person, off.pin], ["k-ravi", "654321"]);
  // whoever was taken off may have kept what they saw: which, and what to do
  await until(`document.querySelector(".c-popup .pw-off")`, "what they could see");
  assert.match(await p.run(`document.querySelector(".c-popup .pw-off").textContent`), /ravi could see this entry.*Change the passwords where they are used.*Alarm/s);
});
await step("somebody added and taken off where the people cannot be read again: shown as made, why is under Recent errors alone", FAMILY, async (p, { section, press, until }) => {
  await section("Aunt");
  await press("People");
  await until(`document.querySelectorAll(".c-popup c-row").length === 2`, "the people");
  await p.run(`window.__unkept = true`);
  await press("Add");
  await until(`document.querySelectorAll(".c-popup c-row").length === 3`, "the third");
  assert.match(await p.run(`document.querySelector(".c-popup").textContent`), /mia.*Can view · added to this folder/s);
  await p.run(`[...document.querySelectorAll(".c-popup c-row")][1].querySelector("button").click()`);
  await press("Remove ravi");
  await until(`document.querySelector(".c-popup .pw-off") && document.querySelectorAll(".c-popup .pw-sharing > c-row").length === 2`, "taken off");
  assert.equal(await p.run(`document.body.textContent.includes("no answer in time")`), false);
  assert.deepEqual(await p.run(`import("./kit/failure.js").then((m) => m.recent().map((f) => f.raw ?? f.text))`), ["no answer in time"]);
});
await step("a change its folder refused: said once, and what was typed is there", FAMILY, async (p, { section, until }) => {
  await p.run(`window.__drafts = [{ name: "refused-1", item: { type: 1, name: "Gate", login: { username: "ana", password: "typed here", uris: [] }, _shared: { folder: "f-ours" }, _why: "this folder is full" } }]; window.__said = ["this folder is full"]; window.dispatchEvent(new Event("commonty-passwords-shared"))`);
  await until(`[...document.querySelectorAll(".pw c-listitem")].some((x) => x.textContent.includes("Gate") && x.textContent.includes("Unfinished"))`, "the unfinished entry");
  // kit/toast.js comes with the first thing said, so it may be there after the row
  await until(`[...document.querySelectorAll(".c-toast")].filter((x) => x.textContent.includes("this folder is full")).length === 1`, "why, said once");
  await p.run(`[...document.querySelectorAll(".pw c-listitem")].find((x) => x.textContent.includes("Gate")).click()`);
  await until(`document.querySelector(".pw-note")?.textContent === "Not saved: this folder is full"`, "why, in the form");
  assert.equal(await p.run(`document.querySelector(".pw-name-input").value`), "Gate");
});
await step("what is left out is said, a change made on an older version is said to stand beside", FAMILY, async (p, { section, press, sent, until }) => {
  await section("Ours");
  await until(`document.querySelector(".pw-it h1")?.textContent === "Heating"`, "its entry");
  assert.match(await p.run(`document.querySelector(".pw-unread").textContent`), /2 entries in this folder are left out/);
  await p.run(`window.__beside = true`);
  await press("Edit");
  await until("document.querySelector('.pw-name-input')", "the form");
  await p.run(`window.__type(document.querySelector(".pw-name-input"), "Heating 2")`);
  await press("Save");
  const s = await sent("sharedSave");
  assert.deepEqual([s.item.id, s.revisionDate], ["o", "2026-12-22T10:00:00.000Z"]);
  await until(`document.body.textContent.includes("Somebody else changed it meanwhile: yours is kept beside it")`, "said");
});
await step("a shared entry goes to Trash first, comes back, and is deleted for good only there", FAMILY, async (p, { section, press, sent, until }) => {
  const row = (l) => `[...document.querySelectorAll(".pw-item c-row button")].find((x) => x.textContent.trim() === ${JSON.stringify(l)})`;
  const act = async (l) => { await until(row(l), l); await p.run(`${row(l)}.click()`); };
  await section("Trash");
  await until(`document.querySelector(".pw-it h1")?.textContent === "Old gate"`, "what is in Trash");
  assert.match(await p.run(`document.querySelector(".pw-item").textContent`), /In Trash · Ours.*Stays until somebody deletes it/s);
  await act("Restore");
  const back = await sent("sharedTrash");
  assert.deepEqual(back, { do: "sharedTrash", folder: "f-ours", id: "t", on: false, revisionDate: "2026-12-22T10:00:00.000Z" });
  await section("Ours");
  await p.run(`[...document.querySelectorAll(".pw c-listitem")].find((x) => x.textContent.includes("Old gate")).click()`);
  await press("Edit");
  const form = `[...document.querySelectorAll(".pw c-row button")].find((x) => x.textContent.trim() === "Move to Trash")`;
  await until(form, "Move to Trash");
  await p.run(`${form}.click()`);
  assert.equal(await p.run(`window.__sent.filter((a) => a.do === "sharedTrash").length`), 1, "asked first");
  await until(`document.querySelector(".pw").textContent.includes("Move to Trash for everyone in the folder?")`, "the question");
  await p.run(`${form}.click()`);
  await until(`window.__sent.filter((a) => a.do === "sharedTrash").pop().on === true`, "moved");
  assert.equal(await p.run(`window.__sent.some((a) => a.do === "sharedDelete")`), false);
});
await step("one's own entry put into a shared folder", FAMILY, async (p, { press, sent, until }) => {
  await p.run(`window.__data.shared = window.__data.shared.filter((f) => f.id !== "f-ours")`);
  await press("New shared folder");
  await p.run(`window.__type(document.querySelector(".c-popup c-field"), "House")`);
  await press("Create");
  await until(`window.__sent.some((a) => a.do === "sharedNew") && !document.querySelector(".c-popup")`, "made");
  await p.run(`[...document.querySelectorAll(".pw-side c-sidenav button")].find((x) => x.textContent.includes("Logins")).click()`);
  await until(`document.querySelector(".pw-it h1")?.textContent === "Alarm" || document.querySelector(".pw-it h1")`, "an entry");
  await p.run(`[...document.querySelectorAll(".pw c-listitem")].find((x) => x.textContent.includes("Bank")).click()`);
  await press("Share");
  assert.match(await p.run(`document.querySelector(".c-popup").textContent`), /Everyone in the folder sees it, with its password/);
  await press("Move it there");
  assert.deepEqual(await sent("sharedMove"), { do: "sharedMove", id: "a", folder: "f-new" });
  await until(`document.querySelector(".pw-side [aria-selected=true]")?.textContent.includes("House") && document.querySelector(".pw-it h1")?.textContent === "Bank"`, "it there");
});
await step("a folder taken away while it is open: the list of all", FAMILY, async (p, { section, until }) => {
  await section("Aunt");
  await until(`document.querySelector(".pw-it h1")?.textContent === "Alarm"`, "its entry");
  await p.run(`window.__data.shared = []; window.dispatchEvent(new CustomEvent("commonty-passwords-shared"))`);
  await until(`document.querySelector(".pw-side [aria-selected=true]")?.textContent.includes("All") && !document.querySelector(".pw").textContent.includes("Alarm")`, "gone");
});
// other people choose the ids of theirs: one may be that of an entry of the person's own
const TWIN = `window.__twin = (drafts) => {
  window.__data.shared[1].items.push({ ...structuredClone(window.__data.items[0]), name: "Bank of all", login: { username: "all", password: "everybody's", totp: null, uris: [] } });
  window.__drafts = drafts; window.__sent.length = 0;
  window.dispatchEvent(new CustomEvent("commonty-passwords-shared"));
}`;
const twins = async (p, { until }, drafts = []) => {
  await p.run(TWIN); await p.run(`window.__twin(${JSON.stringify(drafts)})`);
  await until(`document.querySelectorAll(".pw c-listitem").length === ${5 + drafts.length}`, "both in the list");
};
const pick = (p, name) => p.run(`[...document.querySelectorAll(".pw c-listitem")].find((x) => x.querySelector(".title").textContent === ${JSON.stringify(name)}).click()`);
const FORM = `document.querySelector(".pw-name-input")?.querySelector("input")?.value ?? document.querySelector(".pw-name-input")?.value`;
for (const [mine, other, name, folder] of [["own", "shared", "Bank", null], ["shared", "own", "Bank of all", "f-ours"]]) {
  await step(`one's own and a shared entry of the same id: the ${mine} one picked is the one shown, marked, edited, kept and saved`, FAMILY, async (p, t) => {
    await twins(p, t);
    await pick(p, name);
    await t.until(`document.querySelector(".pw-it h1")?.textContent === ${JSON.stringify(name)}`, "the one picked");
    assert.equal(await p.run(`[...document.querySelectorAll(".pw c-listitem")].filter((x) => x.ariaSelected === "true").length`), 1, "one is marked");
    await t.press("Edit");
    await t.until("document.querySelector('.pw-name-input')", "the form");
    assert.equal(await p.run(FORM), name);
    assert.equal(await p.run(`[...document.querySelectorAll(".pw c-listitem")].filter((x) => x.ariaSelected === "true").length`), 1, "one is marked while it is edited");
    await p.run(`window.__type(document.querySelector(".pw-name-input"), "Typed")`);
    const kept = await t.sent("draftKeep");
    assert.deepEqual([kept.name, kept.item._shared?.folder ?? null], [folder ? `${folder}-a` : "a", folder], "kept under a name of its own");
    await t.press("Save");
    const s = await t.sent(folder ? "sharedSave" : "save");
    assert.deepEqual([s.item.id, s.item.name, s.folder ?? null], ["a", "Typed", folder]);
    assert.equal(await p.run(`window.__sent.some((a) => a.do === "${folder ? "save" : "sharedSave"}")`), false, "the other is not written");
  });
  await step(`the ${other} one is unfinished: Edit on the ${mine} one opens the ${mine} one`, FAMILY, async (p, t) => {
    const typed = { id: "a", type: 1, name: "Unfinished one", login: { username: "x", password: "made-up", uris: [] }, ...(folder ? {} : { _shared: { folder: "f-ours" } }) };
    await twins(p, t, [{ name: folder ? "a" : "f-ours-a", item: typed }]);
    await pick(p, name);
    await t.press("Edit");
    await t.until("document.querySelector('.pw-name-input')", "the form");
    assert.equal(await p.run(FORM), name);
    await p.run(`window.__type(document.querySelector(".pw-name-input"), "Typed")`);
    await t.press("Save");
    const s = await t.sent(folder ? "sharedSave" : "save");
    assert.deepEqual([s.item.id, s.item.name], ["a", "Typed"]);
    assert.equal(await p.run(`window.__sent.some((a) => a.do === "draftDrop" && a.name === ${JSON.stringify(folder ? "a" : "f-ours-a")})`), false, "the other's stays kept");
  });
}
await step("a warning stands at the entry it is for, not at another of the same id", FAMILY, async (p, t) => {
  await p.run(`window.__weak = ["f-ours-a"]`);
  await twins(p, t);
  await pick(p, "Bank of all");
  await t.until(`document.querySelector(".pw-item c-notice")?.textContent.includes("easy to guess")`, "said there");
  await pick(p, "Bank");
  await t.until(`document.querySelector(".pw-it h1")?.textContent === "Bank"`, "one's own");
  assert.equal(await p.run(`document.querySelector(".pw-item").textContent.includes("easy to guess")`), false);
});
b.close?.(); site.close?.();
if (failed.length) { console.error(`${failed.length} failed`); process.exit(1); }
process.exit(0);
