// The Bitwarden apps' server and certificate are set up only on a yes, from the first screen and from
// the settings; and never a second time. And what an unlock says that made this device's keys anew.
//   node states/passwords-setup.mjs <app/web> <chromium>
// The app's own page with made-up answers; nothing is asked of any network.
import assert from "node:assert/strict";
import { SETTLES, browser, page, serve } from "../corner.mjs";

const APP = (already, closed = false, away = []) => `(() => {
  window.__did = 0; let up = ${already}, open = ${!closed};
  const answers = {
    unlock: ({ pin, earlier, without }) => {
      window.__asked = [...(window.__asked ?? []), { pin, earlier, without }];
      if (earlier === "111111") throw new Error("that is not the PIN they were kept under");
      if (!earlier && !without) return { ...answers.status(), asks: { unfinished: window.__uncounted ? null : 2, made: true, earlier: !window.__nothingOpens } };
      open = true;
      return { ...answers.status(), ...(without && { renewed: { unfinished: 2, made: true } }) };
    },
    status: () => ({ on: true, open, supported: true, setUp: up, running: up, signedIn: [], waiting: [], address: up ? "https://127.0.0.1:1/made-up" : null, stores: [], minutes: 10, icons: true }),
    items: () => ({ items: [], away: ${JSON.stringify(away)}, folders: [], shared: [], revision: 1 }), sends: () => ({ available: false }), emergency: () => ({ available: false }), draftRead: () => ({ drafts: [] }),
    importPreview: () => ({ token: "t", format: "CSV", count: 2, duplicates: 0, logins: 2, names: ["Bank", "Shop"], folders: [], skipped: [], skippedCount: 0 }),
    importRun: () => { if (!window.__tried) { window.__tried = true; throw new Error("The import could not be saved, and nothing was added: the disk is full"); } return { added: 2, files: 0, failedCount: 0 }; },
    setUp: () => { window.__did++; up = true; return answers.status(); },
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ needsPin: true, setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["passwords"], settings: {} });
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
  const p = await page(b, { width: 1280, height: 800, script: SETTLES + APP(already, closed, away) });
  const press = async (what, words) => { await p.until(what, words); await p.run(`(() => { const x = ${what}; (x.querySelector("button") ?? x).click(); })()`); };
  try {
    await p.open(site.url);
    await p.until("document.querySelector('.home-page .app')", "Home");
    await run(p, press);
    console.log(`ok   ${name}`);
  } catch (e) { failed++; console.error(`FAIL ${name}: ${e.message}`); }
  await p.close();
};
const wait = (p) => p.settled();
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
const over = `document.querySelector(".locked.over")`, go = `${over}?.querySelector("form c-button")`, second = (words) => `[...(${over}?.querySelectorAll("c-button") ?? [])].find((x) => x.textContent.trim() === "${words}")`;
const type = (p, pin) => p.run(`(() => { const i = ${over}.querySelector("c-pin input"); i.value = "${pin}"; i.dispatchEvent(new Event("input", { bubbles: true })); })()`);
const ask = async (p, press, before = "") => {
  await p.run(before);
  await p.run(`import("./app.js").then((m) => { m.go("passwords"); })`);
  await p.until(go, "the card"); await type(p, "123456"); await press(go, "Unlock");
};
await test("the PIN before keeps what is on this device", false, async (p, press) => {
  await ask(p, press);
  await p.until(`${over}?.textContent.includes("Enter the PIN you had before to keep 2 unfinished entries and the passwords you made lately on this device.")`, "asked, with what it is about");
  assert.equal(await p.run(`${over}.querySelector("c-pin input").value`), "", "an empty field");
  await type(p, "111111"); await press(go, "Keep them");
  await p.until(`${over}?.querySelector("c-notice:not([hidden])")?.textContent.includes("not the PIN they were kept under")`, "a wrong one, said there");
  await type(p, "000000"); await press(go, "Keep them");
  await p.until(`!${over}`, "open");
  assert.deepEqual(await p.run("window.__asked"), [{ pin: "123456" }, { pin: "123456", earlier: "111111" }, { pin: "123456", earlier: "000000" }]);
  assert.ok(!await p.run(`document.body.textContent.includes("opened anew")`));
}, true);
await test("open without what is kept: only as chosen, and said", false, async (p, press) => {
  await ask(p, press, "window.__uncounted = true");
  await p.until(`${over}?.textContent.includes("to keep your unfinished entries and the passwords you made lately")`, "asked, where they cannot be counted");
  await press(second("Open without them"), "Open without them");
  const said = `!!document.querySelector(".c-toasts")?.textContent.includes("2 unfinished entries and the passwords you made lately on this device are gone.")`;
  await p.until(said, "what is gone, said");
  await new Promise((r) => setTimeout(r, 5000));
  assert.ok(await p.run(said), "long enough to be read");
  assert.equal(await p.run(`!!${over}`), false);
}, true);
await test("what nothing opens is said before it goes, and Cancel leaves it", false, async (p, press) => {
  await ask(p, press, "window.__nothingOpens = true");
  await p.until(`${over}?.textContent.includes("cannot be opened any more. Every saved entry is still there.")`, "said");
  assert.equal(await p.run(`!!${over}.querySelector("c-pin")`), false);
  await wait(p);
  assert.equal(await p.run("document.activeElement.textContent.trim()"), "Cancel", "Enter held down is no yes");
  await press(second("Cancel"), "Cancel");
  await p.until(`!${over} && document.querySelector(".home-page .app")`, "Home");
  assert.equal(await p.run("window.__asked.length"), 1, "and nothing was done");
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
console.log(failed ? `${failed} of 8 failed` : "8 of 8: set up only on a yes, and nothing goes unasked");
process.exit(failed ? 1 : 0);
