// The Bitwarden apps' server and certificate are set up only on a yes, from the first screen and from
// the settings; and never a second time. And what an unlock says that made this device's keys anew.
//   node states/passwords-setup.mjs <app/web> <chromium>
// The app's own page with made-up answers; nothing is asked of any network.
import assert from "node:assert/strict";
import { browser, page, serve } from "../corner.mjs";

const APP = (already, closed = false, away = []) => `(() => {
  window.__did = 0; let up = ${already}, open = ${!closed};
  const answers = {
    unlock: () => { open = true; return { ...answers.status(), renewed: { unfinished: 2 } }; },
    status: () => ({ on: true, open, supported: true, setUp: up, running: up, signedIn: [], waiting: [], address: up ? "https://127.0.0.1:1/made-up" : null, stores: [], minutes: 10, icons: true }),
    items: () => ({ items: [], away: ${JSON.stringify(away)}, folders: [], shared: [], revision: 1 }), sends: () => ({ available: false }), emergency: () => ({ available: false }), draftRead: () => ({ drafts: [] }),
    importPreview: () => ({ token: "t", format: "CSV", count: 2, duplicates: 0, logins: 2, names: ["Bank", "Shop"], folders: [], skipped: [], skippedCount: 0 }),
    importRun: () => { if (!window.__tried) { window.__tried = true; throw new Error("The import could not be saved, and nothing was added: the disk is full"); } return { added: 2, files: 0, failedCount: 0 }; },
    setUp: () => { window.__did++; up = true; return answers.status(); },
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["passwords"], settings: {} });
    if (name !== "passwords") return Promise.resolve(null);
    try { return Promise.resolve(structuredClone(answers[args.action.do]?.(args.action) ?? null)); } catch (e) { return Promise.reject(e.message); }
  } } };
})();`;

const [web, chromium] = process.argv.slice(2);
const site = await serve(web), b = await browser(chromium);
const first = `[...document.querySelectorAll(".pw-act c-button")].find((x) => x.textContent.trim() === "Show me how")`;
const row = `[...document.querySelectorAll(".pw-set c-row")].find((x) => x.textContent.includes("Bitwarden apps"))?.querySelector(".act")`;
const answer = (words) => `[...document.querySelectorAll(".c-popup button")].find((x) => x.textContent.trim() === "${words}")`;
let failed = 0;
const test = async (name, already, run, closed, away) => {
  const p = await page(b, { width: 1280, height: 800, script: APP(already, closed, away) });
  const press = async (what, words) => { await p.until(what, words); await p.run(`(() => { const x = ${what}; (x.querySelector("button") ?? x).click(); })()`); };
  try {
    await p.open(site.url);
    await p.until("document.querySelector('.home-page .app')", "Home");
    await run(p, press);
    console.log(`ok   ${name}`);
  } catch (e) { failed++; console.error(`FAIL ${name}: ${e.message}`); }
  await p.close();
};
const wait = (p) => p.run("new Promise((r) => setTimeout(r, 300))");
for (const [from, to, button] of [["the first screen", "passwords", first], ["the settings", "passwordsSettings", row]]) {
  await test(`asked first, from ${from}`, false, async (p, press) => {
    await p.run(`import("./app.js").then((m) => { m.go("${to}"); })`);
    await press(button, "the button");
    await p.until(`document.querySelector(".c-popup")?.textContent.includes("certificate")`, "the question, with what will be done");
    await wait(p);
    assert.equal(await p.run("window.__did"), 0, "nothing before the answer");
    assert.equal(await p.run("document.activeElement.textContent.trim()"), "Cancel", "Enter held down is no yes");
    await press(answer("Cancel"), "Cancel"); await wait(p);
    assert.equal(await p.run("window.__did"), 0, "nothing after a no");
    await press(button, "the button again");
    await press(answer("Set up"), "Set up");
    await p.until("window.__did === 1", "set up after a yes");
  });
}
await test("set up already: shown, not made anew", true, async (p, press) => {
  await p.run(`import("./app.js").then((m) => { m.go("passwords"); })`);
  await press(first, "Show me how");
  await p.until(`document.querySelector(".pw-set")?.textContent.includes("Server address")`, "the address");
  assert.equal(await p.run("window.__did"), 0);
});
await test("opened anew: said, with what is gone", false, async (p, press) => {
  await p.run(`import("./app.js").then((m) => { m.go("passwords"); })`);
  await press(`document.querySelector(".locked.over .c-lock c-button, .locked.over c-button")`, "Unlock");
  await p.until(`document.querySelector("c-toast, .c-toast, .toast")?.textContent.includes("2 unfinished entries on this device could not be opened and are gone")`, "what is gone, said");
  assert.equal(await p.run(`!!document.querySelector(".locked.over")`), false);
}, true);
await test("what is not here yet is named, and is no empty vault", false, async (p) => {
  await p.run(`import("./app.js").then((m) => { m.go("passwords"); })`);
  await p.until(`document.querySelector(".pw-away")?.textContent.includes("not on this device yet: Bank")`, "it is named");
  assert.equal(await p.run(`!!document.querySelector(".pw-page.first")`), false);
}, false, [{ name: "Bank", folder: false, at: 1 }]);
await test("an import that failed says so until it is run again", false, async (p, press) => {
  await p.run(`import("./app.js").then((m) => { m.go("passwordsSettings", { page: "import" }); })`);
  await p.until(`document.querySelector("#import-file")`, "the page");
  await p.run(`(() => { const d = new DataTransfer(); d.items.add(new File(["name,password"], "made-up.csv")); const f = document.querySelector("#import-file"); f.files = d.files; f.dispatchEvent(new Event("change")); })()`);
  const button = (words) => `[...document.querySelectorAll(".pw-set c-button")].find((x) => x.textContent.trim() === "${words}")`;
  await press(button("Show what would be added"), "the file is shown");
  await press(button("Add 2 items"), "add");
  const said = `document.querySelector(".import-result c-notice")?.textContent.includes("nothing was added")`;
  await p.until(said, "it says what went wrong");
  await p.run("new Promise((r) => setTimeout(r, 7000))");
  assert.ok(await p.run(said), "and goes on saying it");
  await press(button("Add 2 items"), "again");
  await p.until(`document.querySelector(".import-result")?.textContent.includes("Added 2 items") && !document.querySelector(".import-result c-notice")`, "added");
});
await b.close();
await site.close();
console.log(failed ? `${failed} of 6 failed` : "6 of 6: set up only on a yes");
process.exit(failed ? 1 : 0);
