// Passwords in a real window: what is changed in an entry, and what stays as
// it was.
//   node states/passwords.mjs <app/web> <chromium>
// The app's own page with made-up answers (corner.mjs); nothing is asked of
// any network.
import assert from "node:assert/strict";
import { createHmac } from "node:crypto";
import { writeFileSync } from "node:fs";
import { SETTLES, browser, page, serve } from "../corner.mjs";

// a vault of made-up entries; what the page sends is kept in window.__sent
// RFC 6238's own test value, and the same in base32
const TEN = "GEZDGNBVGY3TQOJQ", KEPT = TEN + TEN, KEY = Buffer.from("12345678901234567890");
// a name, what an entry keeps for its codes, and how they are made
const CODES = [
  ["Code plain", KEPT, "sha1", 6, 30],
  ["Code 256", `otpauth://totp/x?secret=${KEPT}&algorithm=SHA256`, "sha256", 6, 30],
  ["Code 512", `otpauth://totp/x?secret=${KEPT}&algorithm=SHA512&digits=8&period=60`, "sha512", 8, 60],
  ["Code eight", `otpauth://totp/x?secret=${KEPT}&digits=8&period=60`, "sha1", 8, 60],
];
const APP = `(() => {
  window.__codes = ${JSON.stringify(CODES.map((c) => c.slice(0, 2)))};
  const entry = (id, name, more = {}, login = {}) => ({ id, type: 1, name, editable: true, favorite: false, folderId: null, notes: null, revisionDate: "2026-12-22T10:00:00.000Z", deletedDate: null,
    login: { username: "ana", password: "correct horse battery", totp: null, uris: [], ...login }, ...more });
  window.__sent = [];
  window.__made = [];
  window.__items = [
    entry("a", "Bank", {}, { uris: [{ uri: "https://bank.example", match: 3, uriChecksum: "one" }, { uri: "https://pay.bank.example", match: 1, uriChecksum: "two" }, { uri: "androidapp://org.example.bank", match: null }] }),
    entry("b", "Cafe"),
    entry("c", "Old gym", { deletedDate: "2026-09-20T10:00:00.000Z", goes: new Date(2027, 0, 24, 12).getTime() }),
    entry("e", "Old club", { deletedDate: "2026-09-20T10:00:00.000Z", goes: null }),
    ...window.__codes.map(([name, totp], i) => entry("t" + i, name, {}, { totp })),
    entry("d", "Bank (conflict, phone, 2026-12-20)", { editable: false }, { password: "from the phone" }),
  ];
  const answers = {
    make: (a) => ({ password: "Made-up-words-of-" + a.words + "-words", words: true }),
    status: () => ({ on: true, open: true, setUp: true, signedIn: [], running: true }), items: () => ({ items: window.__items, folders: [], shared: [], revision: 1 }), sends: () => ({ available: true, sends: [] }), emergency: () => ({ available: false }), draftRead: () => ({ drafts: [] }), madeRead: () => ({ made: window.__made }),
    earlier: () => ({ versions: [{ version: "v1", at: 1766000000000 }] }), settle: (a) => { window.__items = window.__items.filter((r) => r.id !== "d"); return { id: "a" }; },
    compare: (a) => { const now = window.__items[0], other = { ...now, folderId: null, commontyAttachments: [], login: { ...now.login, username: "ana@new", password: "from the phone", fido2Credentials: [{ credentialId: "k", rpId: "bank.example" }] } };
      return { id: "a", version: a.version ?? "v2", device: a.version ? null : "phone", at: "2026-12-20T10:00:00.000Z", now, other, differs: ["login.password", "login.username"], passkeys: other.login.fido2Credentials, attachments: [{ id: "f1", fileName: "key.txt" }, { id: "f2", fileName: "old.txt" }] }; },
    madeKeep: (a) => { window.__made.unshift({ password: a.password, at: Date.now() }); }, madeClear: () => { window.__made = []; },
    save: (a) => { const at = window.__items.findIndex((r) => r.id === a.item.id); const r = { ...a.item, id: a.item.id ?? "new" + window.__items.length, editable: true, beside: window.__beside }; if (at < 0) window.__items.push(r); else window.__items[at] = r; return r; },
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["passwords"], settings: {} });
    if (name !== "passwords") return Promise.resolve(null);
    if (!["status", "items", "sends", "emergency", "draftRead", "sharedPlaces", "madeRead", "checks"].includes(args.action.do)) window.__sent.push(structuredClone(args.action));
    return Promise.resolve(structuredClone(answers[args.action.do]?.(args.action) ?? null));
  } } };
})();`;

const [web, chromium] = process.argv.slice(2);
const site = await serve(web), b = await browser(chromium);
const failed = [];
const START = `
  window.__button = (label, within = document) => [...within.querySelectorAll("c-button")].find((x) => x.checkVisibility() && x.textContent.trim() === label);
  window.__press = (label, within) => { const x = window.__button(label, within); if (!x) throw new Error("no button " + label); (x.querySelector("button") ?? x).click(); };
  window.__fields = (label) => [...document.querySelectorAll(".pw-form c-field")].filter((f) => f.label === label || f.getAttribute("label") === label || f.textContent.trim().startsWith(label));
  window.__type = (f, text) => { const i = f.querySelector("input, textarea"); i.value = text; i.dispatchEvent(new InputEvent("input", { bubbles: true })); };
`;
// one step, on a page of its own
const step = async (name, does) => {
  const p = await page(b, { width: 1280, height: 800, script: SETTLES + APP });
  try {
    await p.open(site.url);
    await p.until("document.querySelector('.home-page .app')", "Home");
    await p.run(START);
    await p.run(`window.__went = import("./app.js").then((m) => { m.go("passwords"); })`);
    await p.until("document.querySelectorAll('.pw c-listitem').length > 1", "the list");
    const pick = async (title) => { await p.until(`[...document.querySelectorAll(".pw c-listitem")].find((x) => x.textContent.includes(${JSON.stringify(title)}))`, `the row ${title}`); await p.run(`[...document.querySelectorAll(".pw c-listitem")].find((x) => x.textContent.includes(${JSON.stringify(title)})).click()`); await p.until(`document.querySelector(".pw-it h1")?.textContent === ${JSON.stringify(title)}`, title); };
    const sent = async (what) => { await p.until(`window.__sent.some((a) => a.do === "${what}")`, `${what} sent`); return p.run(`window.__sent.filter((a) => a.do === "${what}").pop()`); };
    await does(p, { pick, sent, press: async (l) => { await p.until(`window.__button(${JSON.stringify(l)})`, `the button ${l}`); await p.run(`window.__press(${JSON.stringify(l)})`); } });
    console.log(`ok   ${name}`);
  } catch (e) { failed.push(name); console.error(`FAIL ${name}: ${e.message}`); }
  await p.close();
};

// another app's look reaches in by a class name of the same word: every word is told from what is behind it
await step("what an entry says can be read", async (p, { pick }) => {
  await pick("Bank");
  const poor = await p.run(`(() => {
    const rgb = (c) => { const [r, g, b, a = 1] = c.match(/[\\d.]+/g).map(Number); return { r, g, b, a }; };
    const light = ({ r, g, b }) => { const [x, y, z] = [r, g, b].map((v) => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4); return 0.2126 * x + 0.7152 * y + 0.0722 * z; };
    const behind = (e) => { for (let at = e; at; at = at.parentElement) { const c = rgb(getComputedStyle(at).backgroundColor); if (c.a > 0.99) return c; } return { r: 255, g: 255, b: 255 }; };
    const said = [...document.querySelectorAll(".pw-page *")].filter((e) => e.checkVisibility() && [...e.childNodes].some((n) => n.nodeType === 3 && n.data.trim()));
    if (said.length < 10) return ["only " + said.length + " words"];
    return said.map((e) => { const a = light(rgb(getComputedStyle(e).color)), b = light(behind(e)); return [(Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05), e.textContent.trim().slice(0, 30), e.className]; }).filter(([c]) => c < 3).map((x) => x.join(" "));
  })()`);
  assert.deepEqual(poor, []);
});

await step("one website changed, the others as they were", async (p, { pick, sent, press }) => {
  await pick("Bank");
  await press("Edit");
  await p.run(`window.__type(window.__fields("Website")[0], "https://new.bank.example")`);
  await press("Save");
  assert.deepEqual((await sent("save")).item.login.uris, [{ uri: "https://new.bank.example", match: 3 }, { uri: "https://pay.bank.example", match: 1, uriChecksum: "two" }, { uri: "androidapp://org.example.bank", match: null }]);
});

await step("a website added, and one emptied goes", async (p, { pick, sent, press }) => {
  await pick("Bank");
  await press("Edit");
  assert.equal(await p.run(`window.__fields("Website").length`), 3);
  await press("Add a website");
  await p.run(`window.__type(window.__fields("Website")[3], "https://help.bank.example")`);
  await p.run(`window.__type(window.__fields("Website")[1], "")`);
  await press("Save");
  assert.deepEqual((await sent("save")).item.login.uris.map((u) => u.uri), ["https://bank.example", "androidapp://org.example.bank", "https://help.bank.example"]);
});

await step("the first website of an entry that had none", async (p, { pick, sent, press }) => {
  await pick("Cafe");
  await press("Edit");
  await p.run(`window.__type(window.__fields("Website")[0], "https://cafe.example")`);
  await press("Save");
  assert.deepEqual((await sent("save")).item.login.uris, [{ uri: "https://cafe.example", match: null }]);
});

// the keys go along what the search shows, and act on nothing else
await step("the keys go through the results of a search", async (p) => {
  await p.run(`window.__copied = []; Object.defineProperty(navigator, "clipboard", { value: { writeText: async (x) => { window.__copied.push(x); } } })`);
  const key = (k) => p.run(`document.dispatchEvent(new KeyboardEvent("keydown", { key: ${JSON.stringify(k)}, bubbles: true })); window.__settled()`);
  const search = async (text, rows) => {
    await p.until(`document.querySelector("#pw-search input")`, "the search");
    await p.run(`(() => { const i = document.querySelector("#pw-search input"); i.focus(); i.value = ${JSON.stringify(text)}; i.dispatchEvent(new InputEvent("input", { bubbles: true })); i.blur(); })()`);
    await p.until(`document.querySelectorAll(".pw c-listitem").length === ${rows}`, `${rows} found for ${text}`);
  };
  const shown = () => p.run(`document.querySelector(".pw-it h1")?.textContent`);
  await search("code", 4);
  // nothing chosen among the results yet: nothing to copy
  await key("c");
  assert.deepEqual(await p.run("window.__copied"), []);
  for (const name of ["Code 256", "Code 512", "Code eight", "Code plain", "Code plain"]) { await key("ArrowDown"); assert.equal(await shown(), name); }
  await key("ArrowUp"); assert.equal(await shown(), "Code eight");
  await search("cafe", 1);
  await key("Enter"); assert.equal(await shown(), "Cafe");
  await key("ArrowDown"); assert.equal(await shown(), "Cafe");
  await key("c");
  assert.deepEqual(await p.run("window.__copied"), ["correct horse battery"]);
  // read again (another device's change) before one is chosen: the first result, not the first of all
  await search("code", 4);
  await p.run(`import("./screens/passwords/passwords.js").then((m) => { m.passwords.changed(["passwords"]); return window.__settled(); })`);
  assert.equal(await shown(), "Code 256");
  await search("nothing like it", 0);
  await key("ArrowDown"); await key("c"); await key("u");
  assert.equal(await p.run("window.__copied.length"), 1);
});

// turned off: what is not saved is said, and lost only by a second answer
await step("Turn off loses no unfinished entry unasked", async (p) => {
  await p.run(`(() => { const old = window.__TAURI__.core.invoke; window.__turned = [];
    window.__TAURI__.core.invoke = (name, args) => { if (args?.action?.do === "status") return Promise.resolve({ on: true, open: true, setUp: false, signedIn: [] });
      if (name !== "passwords" || args.action.do !== "turn") return old(name, args); window.__turned.push(args.action); return Promise.resolve((args.action.lose ?? 0) < 2 ? { on: true, open: true, unsaved: 2 } : { on: false }); }; })()`);
  const off = async () => {
    await p.run(`import("./app.js").then((m) => m.go("passwordsSettings"))`);
    const row = `[...document.querySelectorAll("c-row")].find((x) => x.checkVisibility() && x.textContent.includes("Turn off on this device"))`;
    await p.until(row, "the row");
    await p.run(`${row}.querySelector("button").click()`);
    await p.until(`${row}?.querySelector("button.danger, .danger button")`, "asked in the row");
    await p.run(`${row}.querySelector("button.danger, .danger button").click()`);
    await p.until(`document.querySelector(".c-popup")?.textContent.includes("2 entries")`, "how many are not saved");
  };
  await off();
  assert.deepEqual(await p.run("window.__turned"), [{ do: "turn", on: false }]);
  // Enter takes the answer that loses nothing
  assert.equal(await p.run(`document.activeElement.closest("c-button")?.textContent.trim()`), "Open Passwords");
  await p.run(`window.__press("Open Passwords", document.querySelector(".c-popup"))`);
  await p.until("document.querySelector('.pw .pw-list')", "Passwords");
  assert.equal(await p.run("window.__turned.length"), 1);
  await off();
  await p.run(`window.__press("Turn off and lose 2 entries", document.querySelector(".c-popup"))`);
  await p.until("window.__turned.length === 3", "turned off");
  assert.deepEqual(await p.run("window.__turned[2]"), { do: "turn", on: false, lose: 2 });
});

// an import: what is left out is named, with why, before it and after it
await step("an import names what does not come in", async (p) => {
  await p.run(`(() => { const old = window.__TAURI__.core.invoke; const some = { format: "1Password 1PUX", count: 2, duplicates: 0, logins: 2, notes: 0, cards: 0, identities: 0, files: 0, passkeys: 0, folders: [], names: ["Shop", "Gym"], skipped: ["Shop: its passkey could not be read"], skippedCount: 1, token: "t" };
    window.__TAURI__.core.invoke = (name, args) => args?.action?.do === "importPreview" ? Promise.resolve(some) : args?.action?.do === "importRun" ? Promise.resolve({ added: 1, files: 0, failed: ["Gym: the disk is full"], failedCount: 1 }) : old(name, args); })()`);
  await p.run(`import("./app.js").then((m) => m.go("passwordsSettings"))`);
  const row = `[...document.querySelectorAll("c-row")].find((x) => x.checkVisibility() && x.textContent.includes("Import and export"))`;
  await p.until(row, "the row");
  await p.run(`${row}.querySelector("button").click()`);
  await p.until("document.querySelector('#import-file')", "the page");
  await p.run(`(() => { const d = new DataTransfer(); d.items.add(new File(["x"], "a.1pux")); document.querySelector("#import-file").files = d.files; window.__press("Show what would be added"); })()`);
  await p.until("document.querySelector('.import-result details')", "what is left out");
  assert.match(await p.run("document.querySelector('.import-result').textContent"), /1 could not be read.*its passkey could not be read/);
  await p.run(`window.__press("Add 2 items")`);
  await p.until("document.querySelector('.import-result').textContent.includes('Added 1 item')", "added");
  assert.match(await p.run("document.querySelector('.import-result').textContent"), /1 could not be added.*Gym: the disk is full/);
});

const trash = `[...document.querySelectorAll(".pw c-sidenav [role=option], .pw c-sidenav button, .pw c-sidenav a")].find((x) => x.checkVisibility() && x.textContent.includes("Trash"))`;
const act = (p, words) => p.run(`(() => { const x = [...document.querySelectorAll(".pw-item c-row button")].find((x) => x.checkVisibility() && x.textContent.trim() === ${JSON.stringify(words)}); if (!x) throw new Error("no " + ${JSON.stringify(words)}); x.click(); })()`);

await step("an entry in Trash is restored", async (p, { pick, sent }) => {
  await p.run(`${trash}.click()`);
  await pick("Old gym");
  assert.equal(await p.run(`Boolean(window.__button("Edit"))`), false);
  await act(p, "Restore");
  assert.deepEqual(await sent("trash"), { do: "trash", id: "c", on: false });
});

await step("Trash says when each entry goes", async (p, { pick }) => {
  await p.run(`${trash}.click()`);
  const day = await p.run("new Date(2027, 0, 24, 12).toLocaleDateString()");
  await pick("Old gym");
  assert.ok((await p.run(`[...document.querySelectorAll(".pw c-listitem")].find((x) => x.textContent.includes("Old gym")).textContent`)).includes(`Goes ${day}`));
  assert.ok((await p.run(`document.querySelector(".pw-item").innerText`)).includes(`Deleted for good on ${day}`));
  await pick("Old club");
  assert.ok((await p.run(`document.querySelector(".pw-item").innerText`)).includes("Stays until you delete it"));
});

await step("an entry in Trash is deleted for good, once that is said again", async (p, { pick, sent }) => {
  await p.run(`${trash}.click()`);
  await pick("Old gym");
  await act(p, "Delete forever");
  await p.settled();
  assert.equal(await p.run("window.__sent.length"), 0);
  await p.run(`[...document.querySelectorAll(".pw-item c-row .danger, .c-popup .danger")].filter((x) => x.checkVisibility()).pop().click()`);
  assert.deepEqual(await sent("purge"), { do: "purge", id: "c" });
});

await step("another device's version of an entry is deleted, the entry stays", async (p, { pick, sent }) => {
  await pick("Bank (conflict, phone, 2026-12-20)");
  await act(p, "Delete this version");
  await p.settled();
  assert.equal(await p.run("window.__sent.length"), 0);
  await p.run(`[...document.querySelectorAll(".pw-item c-row .danger, .c-popup .danger")].filter((x) => x.checkVisibility()).pop().click()`);
  assert.deepEqual(await sent("purge"), { do: "purge", id: "d" });
});

await step("of two devices' versions one is made: each part chosen, passkeys and attachments of both kept", async (p, { pick, sent, press }) => {
  await pick("Bank (conflict, phone, 2026-12-20)");
  await act(p, "Choose");
  const box = `document.querySelector(".pw-choose")`;
  await p.until(`${box}?.checkVisibility()`, "the question");
  const said = await p.run(`${box}.innerText`);
  for (const w of ["Password", "Username", "ana@new", "From phone", "bank.example", "As it is now", "Only from phone", "key.txt"]) assert.ok(said.includes(w), w);
  assert.ok(!said.includes("from the phone") && !said.includes("correct horse"), "a password is hidden until asked for");
  const tick = (words) => p.run(`[...document.querySelectorAll(".pw-choose c-check")].find((x) => x.textContent.includes(${JSON.stringify(words)})).querySelector("input").click()`);
  await tick("Show what is hidden");
  await p.until(`${box}.innerText.includes("from the phone")`, "shown");
  await p.run(`document.querySelector('.pw-choose section[aria-label="Username"] input[value="other"]').click()`);
  await tick("old.txt");
  await press("Save this entry");
  assert.deepEqual(await sent("settle"), { do: "settle", id: "d", take: ["login.username"], passkeys: ["k"], attachments: ["f1"] });
  await p.until(`!document.querySelector(".pw-choose")?.checkVisibility() && document.querySelector(".pw-it h1")?.textContent === "Bank"`, "the one entry");
});

await step("a save that landed beside another device's change opens the choice", async (p, { pick, press }) => {
  await pick("Cafe");
  await press("Edit");
  await p.run(`window.__beside = "d"; window.__waits = []; const later = window.setTimeout; window.setTimeout = (f, ms, ...x) => { window.__waits.push(ms); return later(f, ms, ...x); }`);
  await press("Save");
  await p.until(`document.querySelector(".pw-it h1")?.textContent.includes("conflict") && [...document.querySelectorAll(".pw-item c-row button")].some((x) => x.textContent.trim() === "Choose")`, "the two versions");
  // (the page does not wait for the message: its file is fetched the first time)
  await p.until(`[...document.querySelectorAll(".c-toast")].some((t) => t.textContent.includes("Another device changed this entry too"))`, "what is said of it");
  assert.ok(await p.run(`window.__waits.includes(15000)`), "it is gone before it can be read");
});

await step("an earlier version of an entry is compared and nothing is chosen on Cancel", async (p, { pick, press }) => {
  await pick("Cafe");
  await act(p, "Show");
  await p.until(`[...document.querySelectorAll("c-row button")].some((x) => x.checkVisibility() && x.textContent.trim() === "Compare")`, "the versions");
  await p.run(`[...document.querySelectorAll("c-row button")].find((x) => x.checkVisibility() && x.textContent.trim() === "Compare").click()`);
  await p.until(`document.querySelector(".pw-choose")?.checkVisibility()`, "the question");
  await press("Cancel");
  await p.until(`!document.querySelector(".pw-choose")?.checkVisibility()`, "closed");
  assert.ok(!(await p.run(`window.__sent.some((a) => a.do === "settle")`)));
});

await step("a password made and used is there again, though the entry was never saved", async (p, { pick, sent, press }) => {
  await pick("Cafe");
  await press("Edit");
  await press("Generate");
  await p.settled();
  assert.equal(await p.run(`Boolean(window.__button("Made before"))`), false, "none yet: nothing is said of it");
  await press("Use this");
  const { password } = await sent("madeKeep");
  assert.equal(await p.run(`window.__fields("Password")[0].value`), password);
  await press("Cancel");
  await p.until(`window.__button("Discard")`, "the question");
  await press("Discard");
  await p.until(`window.__button("Edit")`, "the entry");
  await press("Edit");
  await press("Generate");
  await p.until(`window.__button("Made before")`, "Made before");
  const hidden = `!document.querySelector(".pw-made .pw-card").checkVisibility()`;
  assert.ok(await p.run(hidden));
  await press("Made before");
  assert.equal(await p.run(`document.querySelectorAll(".pw-made c-copyfield").length`), 1);
  assert.ok(!(await p.run(`document.querySelector(".pw-made").innerText`)).includes(password), "covered until Show");
  await press("Clear");
  await sent("madeClear");
  await p.until(`!window.__button("Made before")`, "gone");
});

for (const [name, , hash, digits, period] of CODES) {
  await step(`a one-time code: ${name}`, async (p, { pick }) => {
    const made = (at) => { const t = Buffer.alloc(8); t.writeBigUInt64BE(BigInt(at)); const h = createHmac(hash, KEY).update(t).digest(), o = h.at(-1) & 15; return String((h.readUInt32BE(o) & 0x7fffffff) % 10 ** digits).padStart(digits, "0"); };
    await pick(name);
    await p.until(`/\\d/.test(document.querySelector(".pw-otp code, .pw-otp .mono, .pw-otp span")?.textContent)`, "a code");
    const now = Math.floor(Date.now() / 1000 / period), shown = await p.run(`document.querySelector(".pw-otp").firstElementChild.textContent.replace(/\\s/g, "")`);
    // the one before too: the time may turn between the two
    assert.ok([made(now), made(now - 1)].includes(shown), `${shown} is shown, ${made(now)} is right`);
  });
}

// the owner's words on the screen: what is picked is plain, nothing is blank, and no green link for the settings
await step("an empty section, and the settings", async (p) => {
  const section = async (label) => { await p.run(`document.querySelector(".pw-list").dataset.before = ""; [...document.querySelectorAll(".pw-side [role=tab]")].find((x) => x.querySelector(".label").textContent === "${label}").click()`); await p.until(`document.querySelector(".pw-side [aria-selected=true] .label").textContent === "${label}" && !document.querySelector(".pw-list").matches("[data-before]")`, label); };
  const picked = () => p.run(`(() => { const on = document.querySelector(".pw-side [aria-selected=true]"), off = document.querySelector(".pw-side [aria-selected=false]"); return [getComputedStyle(on).backgroundColor, getComputedStyle(off).backgroundColor]; })()`);
  for (const [label, line, action] of [["Cards", "No cards yet", "Add a card"], ["Identities", "No identities yet", "Add an identity"], ["Shared links", "No shared links yet", "Share a secret"]]) {
    await section(label);
    // (its words are a part that comes when it is first needed)
    await p.until(`document.querySelector(".pw-list c-empty")?.innerText.trim()`, `what ${label} says when it is empty`);
    const [on, off] = await picked();
    assert.notEqual(on, off, "the picked section stands out");
    const at = await p.run(`(() => { const e = document.querySelector(".pw-list c-empty"), r = e.getBoundingClientRect(), side = document.querySelector(".pw-side").getBoundingClientRect(); return { text: e.innerText, off: Math.abs(r.x + r.width / 2 - (side.right + innerWidth) / 2), view: document.querySelector(".pw-view").checkVisibility() }; })()`);
    assert.ok(at.text.includes(line) && at.text.includes(action), at.text);
    assert.ok(at.off < 12 && !at.view, `in the middle of the page, with nothing blank beside it: ${JSON.stringify(at)}`);
    if (process.env.SHOTS) writeFileSync(`${process.env.SHOTS}/${label}.png`, await p.shot());
  }
  // its action opens the form, in its place beside the list
  await section("Cards");
  await p.run(`window.__press("Add a card")`);
  await p.until(`document.querySelector(".pw-view").checkVisibility() && document.querySelector(".pw-form")`, "the form");
  await p.run(`window.__press("Cancel")`);
  await section("All");
  await p.until(`document.querySelector(".pw-it h1")`, "an entry again");
  // the settings are in the person menu, as every app's; none at the bottom of the sections
  assert.equal(await p.run(`document.querySelector(".pw-side").textContent.includes("ettings")`), false);
  await p.run(`document.querySelector("c-header .me").click()`);
  const item = `[...document.querySelectorAll("c-header [role=menuitem]")].find((x) => x.textContent.trim() === "Passwords settings")`;
  await p.until(item, "Passwords settings in the menu");
  await p.run(`${item}.click()`);
  await p.until(`document.querySelector("c-settings[data-app=passwords] .page-title")?.textContent === "Passwords settings"`, "the settings");
  // Import and export goes back to them, by Esc and by the arrow, and they go back to Passwords
  const at = (title) => p.until(`document.querySelector("c-settings[data-app=passwords] .page-title")?.textContent === "${title}"`, title);
  for (const back of [() => p.key("Escape", 27), () => p.run(`document.querySelector("c-settings .to button").click()`)]) {
    await p.until(`document.querySelector(".pw-set c-row")`, "the rows");
    await p.run(`[...document.querySelectorAll(".pw-set c-row")].find((r) => r.textContent.includes("Import and export")).querySelector("button").click()`);
    await at("Import and export");
    await back();
    await at("Passwords settings");
  }
  await p.key("Escape", 27);
  await p.until(`document.querySelector(".pw .pw-list")`, "Passwords again");
});

// the kinds that are not logins: made, shown and changed, each as the Bitwarden apps keep it
await step("a password of words comes from the app, and only the last asked for is shown", async (p, { pick, sent, press }) => {
  await pick("Cafe");
  await press("Edit");
  await press("Generate");
  const shown = () => p.run(`document.querySelector(".pw-gen").textContent`);
  assert.equal((await shown()).length, 20);
  await p.run(`document.querySelector(".pw-genpanel .pw-line").click()`);
  assert.deepEqual(await sent("make"), { do: "make", words: 5, digits: true });
  await p.until(`document.querySelector(".pw-gen").textContent === "Made-up-words-of-5-words"`, "the words");
  assert.deepEqual(await p.run(`["Length", "Symbols", "Words", "Capital and digit"].map((w) => [...document.querySelectorAll(".pw-genpanel > *")].some((x) => x.checkVisibility() && x.innerText.includes(w)))`), [false, false, true, true]);
  await press("Use this");
  assert.equal((await sent("madeKeep")).password, "Made-up-words-of-5-words");
});

await step("a card, an identity and a note", async (p, { sent, press }) => {
  const section = async (label) => { await p.run(`document.querySelector(".pw-list").dataset.before = ""; [...document.querySelectorAll(".pw-side [role=tab]")].find((x) => x.querySelector(".label").textContent === "${label}").click()`); await p.until(`document.querySelector(".pw-side [aria-selected=true] .label").textContent === "${label}" && !document.querySelector(".pw-list").matches("[data-before]")`, label); };
  const type = (label, text) => p.run(`(() => { const f = [document.querySelector(".pw-name-input"), ...document.querySelectorAll(".pw-form c-field")].find((x) => (x.label ?? x.getAttribute("label")) === ${JSON.stringify(label)}); if (!f) throw new Error("no field " + ${JSON.stringify(label)}); window.__type(f, ${JSON.stringify(text)}); })()`);
  const shot = async (name) => { if (process.env.SHOTS) writeFileSync(`${process.env.SHOTS}/${name}.png`, await p.shot()); };
  const item = async () => { const a = (await sent("save")).item; await p.run("window.__sent.length = 0"); return a; };
  const view = () => p.run(`document.querySelector(".pw-view").innerText`);
  await section("Cards");
  await press("Add a card");
  await p.until(`document.querySelector(".pw-form")`, "the form");
  assert.ok(!/Username|Password|Website/.test(await p.run(`document.querySelector(".pw-form").innerText`)), "a card's form, not a login's");
  await type("Name", "Blue card"); await type("Name on the card", "Ana Moreno"); await type("Number", "4111 1111 1111 1234"); await type("Expires, month", "03"); await type("Expires, year", "29"); await type("Security code", "987");
  await shot("card-form");
  await press("Save");
  const card = await item();
  assert.deepEqual(card, { type: 3, name: "Blue card", notes: null, card: { cardholderName: "Ana Moreno", number: "4111 1111 1111 1234", expMonth: "3", expYear: "2029", code: "987" } });
  await p.until(`document.querySelector(".pw-it h1")?.textContent === "Blue card"`, "the card");
  assert.match(await view(), /Ana Moreno[^]*3\/2029/);
  assert.ok(!/4111|987/.test(await view()), "its number and code covered until Show");
  assert.match(await p.run(`document.querySelector(".pw-list").innerText`), /•••• 1234/);
  await shot("card");
  // changed: only what was changed, and nothing of a login
  await press("Edit");
  await type("Security code", "111");
  await press("Save");
  const again = await item();
  assert.deepEqual([again.card, "login" in again], [{ ...card.card, code: "111" }, false]);
  await section("Identities");
  await press("Add an identity");
  await p.until(`document.querySelector(".pw-form")`, "the form");
  await type("Name", "Me"); await type("First name", "Ana"); await type("Last name", "Moreno"); await type("City", "Zug"); await type("Passport number", "X1234567");
  await press("Save");
  assert.deepEqual((await item()).identity, { firstName: "Ana", lastName: "Moreno", city: "Zug", passportNumber: "X1234567" });
  await p.until(`document.querySelector(".pw-it h1")?.textContent === "Me"`, "the identity");
  assert.match(await view(), /First name[^]*Ana[^]*City[^]*Zug/);
  assert.ok(!(await view()).includes("X1234567"));
  await shot("identity");
  await section("Notes");
  await press("Add a note");
  await p.until(`document.querySelector(".pw-form")`, "the form");
  await type("Name", "Alarm"); await type("Notes", "Up the stairs");
  await press("Save");
  assert.deepEqual(await item(), { type: 2, name: "Alarm", notes: "Up the stairs", secureNote: { type: 0 } });
  // another kind while it is typed: what was typed is there on going back
  await section("All");
  await press("New");
  await p.until(`document.querySelector(".pw-form c-select")`, "the kind");
  const kind = (v) => p.run(`(() => { const s = document.querySelector(".pw-form c-select select"); s.value = "${v}"; s.dispatchEvent(new Event("change", { bubbles: true })); })()`);
  await kind(3); await p.until(`document.querySelector(".pw-form").innerText.includes("Security code")`, "a card");
  assert.ok(await p.run(`document.querySelector(".pw-unsaved").hidden`), "nothing typed yet");
  await kind(1); await p.until(`document.querySelector(".pw-form").innerText.includes("Website")`, "a login");
  await type("Name", "Gym"); await type("Username", "bea");
  await kind(3); await p.until(`document.querySelector(".pw-form").innerText.includes("Security code")`, "a card");
  await type("Number", "42");
  await kind(1); await p.until(`document.querySelector(".pw-form").innerText.includes("Website")`, "a login again");
  await press("Save");
  const gym = await item();
  assert.deepEqual([gym.type, gym.name, gym.login.username, "card" in gym], [1, "Gym", "bea", false]);
});

await b.close();
site.close();
if (failed.length) { console.error(`${failed.length} of Passwords' steps failed`); process.exit(1); }
console.log("Passwords keeps what was not changed");
