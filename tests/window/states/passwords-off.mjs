// Turning Passwords off asks about an entry being typed first, as closing it does.
//   node states/passwords-off.mjs <app/web> <chromium>
// The app's own page with made-up answers; nothing is asked of any network.
import assert from "node:assert/strict";
import { browser, page, serve } from "../corner.mjs";

const APP = `(() => {
  window.__sent = [];
  window.__items = [{ id: "a", type: 1, name: "Bank", editable: true, favorite: false, folderId: null, notes: null, revisionDate: "2026-12-22T10:00:00.000Z", deletedDate: null, login: { username: "ana", password: "made-up-1", totp: null, uris: [] } }];
  const answers = {
    status: () => ({ on: true, open: true, setUp: false, signedIn: [] }), items: () => ({ items: window.__items, folders: [], shared: [], revision: 1 }), sends: () => ({ available: false }), emergency: () => ({ available: false }), draftRead: () => ({ drafts: [] }),
    save: (a) => { window.__items = [a.item]; return a.item; }, turn: () => ({ on: false }),
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["passwords"], settings: {} });
    if (name !== "passwords") return Promise.resolve(null);
    if (["save", "turn"].includes(args.action.do)) window.__sent.push(args.action.do);
    return Promise.resolve(structuredClone(answers[args.action.do]?.(args.action) ?? null));
  } } };
})();`;

const [web, chromium] = process.argv.slice(2);
const site = await serve(web), b = await browser(chromium);
let failed = 0;
for (const [answer, sent] of [["Keep editing", []], ["Save", ["save", "turn"]], ["Discard", ["turn"]]]) {
  const p = await page(b, { width: 1280, height: 800, script: APP });
  const button = (label, within) => `[...document.querySelectorAll("${within} c-button")].find((x) => x.checkVisibility() && x.textContent.trim() === "${label}")`;
  const press = async (what, name) => { await p.until(what, name); await p.run(`(() => { const x = ${what}; (x.querySelector("button") ?? x).click(); })()`); };
  try {
    await p.open(site.url);
    await p.until("document.querySelector('.home-page .app')", "Home");
    await p.run(`import("./app.js").then((m) => { m.go("passwords"); })`);
    await press(button("Edit", ".pw"), "Edit");
    await p.until("document.querySelector('.pw-name-input')", "the form");
    await p.run(`(() => { const i = document.querySelector(".pw-name-input"); i.value = "Bank 2"; i.dispatchEvent(new InputEvent("input", { bubbles: true })); })()`);
    await p.run(`import("./app.js").then((m) => { m.go("passwordsSettings"); })`);
    const row = `[...document.querySelectorAll(".pw-set c-row")].find((x) => x.textContent.includes("Turn off on this device"))?.querySelector(".act`;
    await press(`${row}")`, "Turn off");
    await press(`${row}.danger")`, "Turn off, said again");
    await p.until(`document.querySelector(".c-popup h2")?.textContent === "Save this entry?"`, "the question");
    assert.deepEqual(await p.run("window.__sent"), [], "nothing is turned off before the answer");
    await press(button(answer, ".c-popup"), answer);
    if (sent.length) await p.until(`window.__sent.includes("turn")`, "turned off");
    else await p.run("new Promise((r) => setTimeout(r, 300))");
    assert.deepEqual(await p.run("window.__sent"), sent);
    if (sent[0] === "save") assert.equal(await p.run("window.__items[0].name"), "Bank 2");
    console.log(`ok   ${answer}`);
  } catch (e) { failed++; console.error(`FAIL ${answer}: ${e.message}`); }
  await p.close();
}
await b.close();
await site.close();
console.log(failed ? `${failed} of the answers failed` : "Turning Passwords off asks first");
process.exit(failed ? 1 : 0);
