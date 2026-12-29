// Every error the app shows has Copy details, and nothing a person wrote is
// in what is copied. Every command fails (engine.js) with a text naming
// MARK; each screen is opened, its fields filled with MARK, and each of its
// buttons pressed. The verdict is on <html>, a line each
import { go, invoke, toast } from "./app.js";
import { forget, recent } from "./kit/failure.js";
import { popup } from "./kit/popup.js";

const { MARK, status } = window.engine;
const SAYS = `could not open ${MARK}`;
const SCREENS = [["home"], ["search", { query: MARK }], ["mail"], ["compose"], ["mailSettings"], ["files"], ["file", { name: `${MARK}.pdf` }], ["buckets"],
  ...["account", "apps", "movies", "pages", "admin", "storage", "hardware", "monty", "device", "network", "passwords", "programs", "orgs", "developer", "music", "projects"].map((tab) => ["settings", { tab }]),
  ["addDevice"], ["addPasskey"], ["addKey"], ["password"], ["changePin"], ["addBox"], ["closeAccount"], ["bugReport"],
  ...["/", "/new", "/notifications", "/ann", "/ann/plans", "/search?q=x"].map((to) => ["git", { to }]),
  ["games"], ["computers"], ...["new", "access", "allowance"].map((tab) => ["computersSettings", { tab }]), ["computerSettings", { id: "0123456789abcdef" }], ["pages"], ["movies"], ["photos"], ["passwords"], ["passwordsSettings"], ["music"], ["projects"], ["typeCode"], ["login"], ["recovery"], ["join"]];
const bad = new Set(), copied = [];
let shown = 0, mine = false;
Object.defineProperty(navigator, "clipboard", { value: {
  writeText: async (t) => { if (mine) copied.push(t); },
  write: async ([item]) => { if (mine) copied.push(await (await item.getType("text/plain")).text()); },
} });
addEventListener("unhandledrejection", (e) => { if (!recent().some((f) => f.text === String(e.reason?.message ?? e.reason))) bad.add(`${at}: not among the recent errors: ${e.reason}`); });
const settle = () => new Promise((f) => { setTimeout(f, 12); });
let at = "";

// each place the error's words are: a copy button beside them, pressed. A
// notice asks for its button's module first, so one is given a moment
async function look(again = 5) {
  const texts = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  while (texts.nextNode()) {
    if (!texts.currentNode.data.includes(SAYS)) continue;
    const p = texts.currentNode.parentElement;
    if (!p.checkVisibility()) continue;
    shown++;
    const button = p.closest(".c-failures li, .c-toast, c-notice, c-empty, c-field")?.querySelector(".c-copy") ?? p.querySelector(":scope > .c-copy") ?? p.parentElement.querySelector(":scope > .c-copy");
    if (button) { mine = true; button.click(); mine = false; }
    else if (again) { await settle(); return look(again - 1); }
    else bad.add(`${at}: no Copy details in ${p.parentElement.localName} > ${p.localName}.${p.className}`);
  }
}
const buttons = () => [...document.querySelectorAll("#view button, .c-popup button")].filter((b) => !b.disabled && b.checkVisibility() && !b.closest(".c-copy, .c-toast"));
async function open([name, params]) {
  for (const x of document.querySelectorAll(".c-veil, .c-toast")) x.remove();
  go(name, { ...params });
  await settle();
  for (const i of document.querySelectorAll("#view input, #view textarea")) if (!["checkbox", "radio", "file", "range"].includes(i.type)) { i.value = MARK; i.dispatchEvent(new Event("input", { bubbles: true })); }
}

// nobody answers: one plain line on every screen, what the app said of it only
// in the copy, and Try again does the same once more
async function nobody() {
  // all that was asked of Mail by this name: a draft left open earlier may save itself meanwhile
  const asked = (what) => (window.engine.asked ?? []).filter((q) => q.name === "mail" && q.args.action.do === what).map((q) => q.args.action);
  const raw = `the box of ${MARK} did not answer`, body = () => document.body.innerText;
  window.engine.away = true;
  let lines = 0;
  for (const screen of SCREENS) {
    at = `nobody answers, ${screen[0]} ${screen[1]?.tab ?? screen[1]?.to ?? ""}`;
    await open(screen);
    await settle();
    if (body().includes("did not answer") || body().includes("\u2063")) bad.add(`${at}: what the app said is shown`);
    if (body().includes("No connection")) lines++;
  }
  if (lines < 10) bad.add(`No connection is on ${lines} screens`);
  // the same thing again, of what was picked then
  await open(["home"]);
  document.querySelector(".c-toasts").replaceChildren();
  const b = document.createElement("button");
  document.getElementById("view").append(b);
  let picked = "one";
  b.onclick = () => invoke("mail", { action: { do: "delete", id: picked } }).catch((e) => toast(`Not deleted: ${e}`, "error"));
  const retry = () => document.querySelector(".c-toast:last-child .c-again");
  b.click(); await settle();
  if (document.querySelector(".c-toast .words")?.textContent !== "No connection") bad.add(`said: ${document.querySelector(".c-toast .words")?.textContent}`);
  picked = "two"; window.engine.asked = [];
  retry()?.click(); await settle();
  if (asked("delete").map((a) => a.id).join() !== "one") bad.add(`tried again: ${JSON.stringify(window.engine.asked)}`);
  // with something typed: it stays, and is read as it is now
  const i = document.createElement("input");
  document.getElementById("view").append(i);
  i.value = "typed";
  b.onclick = () => invoke("mail", { action: { do: "send", text: i.value } }).catch((e) => toast(e, "error"));
  b.click(); await settle();
  i.value = "typed more";
  retry()?.click(); await settle();
  if (asked("send").map((a) => a.text).join() !== "typed,typed more" || !i.isConnected) bad.add(`tried again with what is typed: ${JSON.stringify(window.engine.asked)}`);
  // what nobody pressed is not tried again from a toast
  await invoke("mail", { action: { do: "list" } }).catch((e) => toast(e, "error"));
  if (retry()) bad.add("Try again for what nobody asked");
  const f = recent()[0], n = copied.length;
  const press = document.querySelector(".c-toast:last-child .c-copy");
  mine = true; press.click(); mine = false;
  // its tick is there once it is copied
  for (let k = 0; k < 100 && !press.classList.contains("done"); k++) await settle();
  if (f.kind !== "connection" || f.raw !== raw || !copied[n]?.startsWith("the box of … did not answer")) bad.add(`copied when nobody answered: ${copied[n]}`);
  copied.length = n;
  window.engine.away = false;
  forget();
}

async function run() {
  await settle();
  for (const screen of SCREENS) {
    at = [screen[0], screen[1]?.tab ?? screen[1]?.to].filter(Boolean).join(" ");
    Object.assign(status, { unlocked: true });
    await open(screen);
    await look();
    const n = Math.min(buttons().length, 40);
    for (let i = 0; i < n; i++) {
      await open(screen);
      const b = buttons()[i];
      if (!b) break;
      at = `${screen[0]} ${screen[1]?.tab ?? screen[1]?.to ?? ""} "${b.textContent.trim().slice(0, 30) || b.ariaLabel}"`;
      b.click();
      await settle();
      await look();
    }
  }
  // an upload that failed says why in its own row, in the list and the grid
  const { files } = await import("./screens/files/files.js");
  window.engine.answers = { "files list": { things: [], folders: [], apps: [], stars: [] }, "files uploads": { active: false, paused: false, count: 1, done: 0, total: 9, sent: 0, left: null, asks: 1,
    items: [{ id: 1, name: `${MARK}.pdf`, size: 9, sent: 0, state: "failed", why: SAYS }] } };
  for (const grid of [false, true]) {
    at = `files, an upload that failed, ${grid ? "grid" : "list"}`;
    const before = shown;
    await open(["files"]);
    files.look({ grid });
    for (let i = 0; i < 50 && !document.querySelector(".fs-ask .bad"); i++) await settle();
    await look();
    if (shown === before) bad.add(`${at}: not shown`);
  }
  files.look({ grid: false });
  // a download that was not saved, under the list and where the file is open
  window.engine.answers["files uploads"] = { active: false, paused: false, count: 0, done: 0, total: 0, sent: 0, left: null, asks: 0, items: [],
    down: { active: false, count: 1, done: 0, sent: 0, total: 9, missing: 1, failed: [{ name: `${MARK}.blend`, why: SAYS }] } };
  for (const [screen, where] of [[["files"], ".fs-line .bad"], [["file", { name: `${MARK}.blend`, size: 9 }], ".fv-save .bad"]]) {
    at = `${screen[0]}, a download that was not saved`;
    const before = shown;
    await open(screen);
    for (let i = 0; i < 50 && !document.querySelector(where); i++) await settle();
    await look();
    if (shown === before) bad.add(`${at}: not shown`);
  }
  window.engine.answers = {};
  at = "";
  await settle();
  await nobody();
  for (const t of copied) {
    if (t.includes(MARK)) bad.add(`copied: ${t}`);
    if (!t.includes("could not open …") || !t.includes("Raised at: app/device/src/files.rs:12") || !/^App: 0\.14\.0 abc1234$/m.test(t) || !t.includes("System: NixOS")) bad.add(`copied without what it is: ${t}`);
  }
  if (!copied.some((t) => /^Action: \w+/m.test(t)) || !copied.some((t) => /^Page:\n {2}.*\.js:\d+/m.test(t))) bad.add(`no action or no stack: ${copied[0]}`);
  // one said in more words is one error; one no screen shows is there too
  forget();
  const e = await invoke("mail", { action: { do: "list" } }).catch((x) => x);
  if (recent()[0] !== e || e.times !== 1) bad.add("an error no screen shows is not among the recent ones");
  await toast(`Not sent: ${e}`, "error");
  if (recent().length !== 1 || recent()[0].id !== e.id || recent()[0].action.name !== "mail list") bad.add(`said in more words: ${JSON.stringify(recent())}`);
  await invoke("mail", { action: { do: "list" } }).catch(() => 0);
  if (recent().length !== 2) bad.add("another one after it is not there");
  // opened again from the person's menu, and gone once the app is not open:
  // also one asked before and answered after
  const ended = { "the lock": { unlocked: false }, "the sign-out": { setUp: false, unlocked: false }, "the account was gone": { setUp: false },
    "the screen lock was gone": { needsLock: true } };
  for (const [what, now] of Object.entries(ended)) {
    const was = structuredClone(status);
    await open(["home"]);
    await toast(SAYS, "error");
    document.querySelector("c-header .me").click();
    [...document.querySelectorAll("c-header [role=menuitem]")].find((b) => b.textContent === "Recent errors" && !b.hidden)?.click();
    if (!document.querySelector(".c-popup .c-failures")?.textContent.includes(SAYS)) bad.add("Recent errors does not show it");
    let late;
    const slow = invoke("mail", { action: { do: "late", when: new Promise((f) => { late = f; }) } }).catch((x) => toast(x, "error"));
    const before = await invoke("mail", { action: { do: "list" } }).catch((x) => x);
    Object.assign(status, now);
    dispatchEvent(new CustomEvent("commonty-account"));
    await settle(); await settle();
    if (document.querySelector("#monty")) bad.add(`Monty is still there after ${what}`);
    // the status read again, as the screen that waits for a screen lock does
    // each second: what it asks now fails too
    dispatchEvent(new CustomEvent("commonty-account"));
    await settle();
    late();
    await slow;
    // and one asked by what goes on behind the page, a draft saved again
    await invoke("mail", { action: { do: "list" } }).catch(() => 0);
    // what a screen that is gone still says: an error it had before, one in
    // more words, a word after something done, and a dialog
    await toast(before, "error");
    await toast(`Not sent: ${SAYS}`, "error");
    await toast(`Moved ${SAYS}`);
    popup({ title: "Rename", body: SAYS });
    await settle();
    // a notice hands its error over a moment after it is shown (kit/notice.js):
    // one from just before is handed over only now
    const notice = Object.assign(document.createElement("c-notice"), { failure: `This draft is not saved yet (${SAYS})` });
    document.body.append(notice);
    await settle(); await settle();
    notice.remove();
    if (document.body.textContent.includes(SAYS)) bad.add(`still said after ${what}`);
    if (recent().length) bad.add(`still kept after ${what}: ${recent()}`);
    Object.assign(status, was);
    if (!("needsLock" in was)) delete status.needsLock;
    dispatchEvent(new CustomEvent("commonty-account"));
    await settle(); await settle();
  }
  await late(ended);
}
// what is said at the last moment the app is open, its words kept by a part
// that is asked for: the order is made here, no clock decides it
async function late(ended) {
  const until = async (is) => { for (let i = 0; i < 400 && !is(); i++) await settle(); return is(); };
  const core = window.__TAURI__.core, ask = core.invoke;
  for (const [what, now] of Object.entries(ended)) {
    const was = structuredClone(status);
    // any notice, just before all is forgotten
    addEventListener("commonty-locked", () => {
      const n = document.createElement("c-notice");
      n.failure = SAYS;
      document.body.append(n);
      n.remove();
    }, { once: true });
    // a draft whose save fails while the app asks how it stands: the answer
    // comes as soon as the notice is up
    await open(["compose"]);
    if (!await until(() => document.querySelector(".mail-unsaved"))) bad.add("a draft that is not saved is not said");
    let saves = 0, held = true;
    core.invoke = async (name, args) => {
      if (args?.action?.do === "draftSave") saves++;
      if (name === "status" && held) {
        held = false;
        document.querySelector(".mail-unsaved")?.remove();
        await new Promise((f) => { new MutationObserver((_, o) => { if (document.querySelector(".mail-unsaved")) { o.disconnect(); f(); } }).observe(document.body, { childList: true }); });
      }
      return ask(name, args);
    };
    Object.assign(status, now);
    dispatchEvent(new CustomEvent("commonty-account"));
    if (!await until(() => !held && !document.querySelector(".compose"))) bad.add(`the draft's page stays after ${what}`);
    await settle(); await settle();
    if (document.body.textContent.includes(SAYS)) bad.add(`a draft is still said after ${what}`);
    if (recent().length) bad.add(`a draft is still kept after ${what}: ${recent()}`);
    // let in again: words not saved are the person's after a lock, and gone
    // with who signed out
    Object.assign(status, was);
    if (!("needsLock" in was)) delete status.needsLock;
    dispatchEvent(new CustomEvent("commonty-account"));
    await until(() => document.querySelector("c-header")?.checkVisibility());
    saves = 0;
    const again = await until(() => saves > 0);
    if (again && now.setUp === false) bad.add(`a draft is saved again after ${what}`);
    if (!again && now.setUp !== false) bad.add(`a draft not saved is lost after ${what}`);
    core.invoke = ask;
    await stopDraft();
  }
}
// the draft held by this test let go: a save that is answered ends its trying
async function stopDraft() {
  window.engine.answers["mail draftSave"] = { stamp: "s" };
  for (let i = 0; i < 200; i++) await settle();
  delete window.engine.answers["mail draftSave"];
}
run().catch((e) => bad.add(String(e.stack))).finally(() => {
  document.documentElement.dataset.done = bad.size ? `ERRORS FAILED\n${[...bad].join("\n")}` : `ERRORS OK: ${shown} shown, ${copied.length} copied`;
});
