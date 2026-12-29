// The page's own rules in app/web/app.js, cut from it and run on stand-ins:
// which screen the device's state puts the person on, and a status read
// against settings writes, in orders chosen here and not by a machine's speed.
//   node --test tests/web/app.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { execFileSync } from "node:child_process";

const text = readFileSync(new URL("../../app/web/app.js", import.meta.url), "utf8");
function cut(from, to) {
  const a = text.indexOf(from);
  const b = text.indexOf("\n}\n", text.indexOf(to, a)) + 3;
  assert.ok(a > 0 && b > a, `${from} is where this test looks`);
  return text.slice(a, b).replace(/^export /gm, "");
}

const FRAMES = { locked: "locked", welcome: "gate", login: "gate", approve: "gate", pickName: "gate", screenLock: "gate", typeCode: "gate",
  home: "app", mail: "app", files: "app", settings: "app", closedAccount: "app" };

const settleCode = cut("function settle() {", "function settle() {");
// the page is told of a lock (Pages hands over what it holds): a window that takes the event
const settle = new Function("status", "current", "go", "photosScreens", "moviesScreens", "musicScreens", "projectsScreens", "passwordsScreens", "games", "aiScreens", "computerScreens", "backupScreens", "window", "clear", "forgetErrors",
  "opened", `${settleCode}; settle(); return opened;`);
// every app whose page keeps what it read, forgotten at a lock
const APPS = ["photos", "movies", "music", "projects", "passwords", "games", "ai", "computers", "backups"];
// what the page said of what went wrong goes too, once for each time the app was open
const SAID = ["toasts", "errors"];
// counts the events it is told (Pages forgets on "commonty-locked")
const told = [];
const page = { dispatchEvent: (e) => told.push(e.type) };

// a new thing these pages hold is cleared at a lock, or named here: how a list
// is laid out, and what is the page's own
for (const [app, least, STAYS] of [
  ["projects", 25, ["shapes", "keysOn", "cardTemplate", "rev", "made", "ctx", "x", "waiting"]],
  ["computers", 7, ["sitting"]],
  // the timer is stopped, not emptied
  ["backups", 3, ["sitting", "searchTimer"]],
]) test(`a lock empties all that the pages of ${app} keep`, () => {
  const dir = new URL("../../app/web/screens/", import.meta.url);
  let seen = 0;
  for (const f of readdirSync(new URL(`${app}/`, dir)).filter((n) => n.endsWith(".js")).map((n) => `${app}/${n}`)) {
    const code = readFileSync(new URL(f, dir), "utf8");
    const forget = [...code.matchAll(/^export function forget\w*\(\) \{(?:.*\}\n|[^]*?\n\}\n)/gm)].map((m) => m[0]).join("");
    for (const [, name] of code.matchAll(/^(?:export )?(?:let|const(?= \w+ = new (?:Weak)?(?:Map|Set)\())\s+(\w+)/gm)) {
      if (STAYS.includes(name)) continue;
      seen++;
      assert.match(forget, new RegExp(`\\b${name}(\\.clear\\(\\)| = )`), `${f}: a lock leaves ${name}`);
    }
  }
  assert.ok(seen >= least, `${seen} found`);
});

test("Backups' answers are for the sitting they were asked in", async () => {
  const code = readFileSync(new URL("../../app/web/screens/backups/backups.js", import.meta.url), "utf8");
  const part = code.slice(code.indexOf("let sitting = 0;"), code.indexOf("// what the app last said"));
  const answers = [];
  const p = new Function("invoke", `${part}; return { ask, lock: () => sitting++ };`)(() => new Promise((ok, no) => answers.push({ ok, no })));
  const heard = [];
  const asked = () => p.ask({ do: "view" }).then((v) => heard.push(v), (e) => heard.push(e));
  asked(); asked(); asked();
  answers.shift().ok("before");
  await new Promise((ok) => setImmediate(ok));
  p.lock();
  answers.shift().ok("late"); answers.shift().no("late too");
  await new Promise((ok) => setImmediate(ok));
  asked();
  answers.shift().no("failed");
  await new Promise((ok) => setImmediate(ok));
  assert.deepEqual(heard, ["before", "failed"]);
});

test("Computers' answers are for the sitting they were asked in", async () => {
  const code = readFileSync(new URL("../../app/web/screens/computers/computers.js", import.meta.url), "utf8");
  const part = code.slice(code.indexOf("let sitting = 0;"), code.indexOf("const WORDS = {")).replace(/^const withMenu[^]*?^\};\n/m, "").replace(/^export /gm, "");
  const rest = code.slice(code.indexOf("let listError = null;"), code.indexOf("function card(c)")).replace(/^export /gm, "");
  const answers = [];
  const invoke = () => new Promise((ok, no) => answers.push({ ok, no }));
  const p = new Function("invoke", `${part}; const doing = new Map(), failed = new Map(); const settle = () => {};
    ${rest}; return { load, look, forgetSession, holds: () => ({ known, room, images: images.length, nows: nows.size, listError }) };`)(invoke);
  const empty = { known: null, room: null, images: 1, nows: 0, listError: null };
  const list = { computers: [{ id: "a", name: "dev" }], room: { any: {} }, images: [{ id: "x" }, { id: "y" }], error: "late" };
  const turn = () => new Promise((ok) => setImmediate(ok));
  assert.deepEqual(p.holds(), empty);
  p.load(); p.look({ id: "a" });
  answers.shift().ok(list); answers.shift().ok({ cpu: 0.5 });
  await turn();
  assert.deepEqual(p.holds(), { known: list.computers, room: list.room, images: 2, nows: 1, listError: "late" });
  p.load(); p.look({ id: "a" }); p.load();
  p.forgetSession();
  assert.deepEqual(p.holds(), empty);
  answers.shift().ok(list); answers.shift().ok({ cpu: 0.5 }); answers.shift().no("dev is away");
  await turn();
  assert.deepEqual(p.holds(), empty);
  // the next sitting's own answers are taken
  p.load();
  answers.shift().ok(list);
  await turn();
  assert.deepEqual(p.holds().known, list.computers);
});

// what counts as use is the person's own, and said soon enough for the
// shortest time to a lock
test("the page says when the person does something", () => {
  const code = cut("let lastActivity = 0;", "function used(e) {") + text.slice(text.indexOf("for (const kind of [\"pointerdown\""), text.indexOf("// F11: the whole window"));
  let now = 1e9;
  const on = {}, said = [];
  const window = { addEventListener: (kind, f, how) => { assert.ok(how.capture, kind); on[kind] = f; } };
  new Function("status", "window", "invoke", "Date", code)({ unlocked: true }, window, (c) => said.push(c), { now: () => now });
  for (const kind of ["pointerdown", "keydown", "wheel", "touchstart", "click", "input", "drop"]) {
    now += 10000;
    said.length = 0;
    on[kind]({ isTrusted: false });
    assert.deepEqual(said, [], `${kind} by a script`);
    on[kind]({ isTrusted: true });
    on[kind]({ isTrusted: true });
    assert.deepEqual(said, ["activity"], kind);
  }
});

test("no state leaves what the app holds on a locked screen", () => {
  const flags = ["needsLock", "setUp", "unlocked", "joining", "holding", "canScan", "closed"];
  for (let bits = 0; bits < 1 << flags.length; bits++) {
    const has = Object.fromEntries(flags.map((f, i) => [f, Boolean(bits & (1 << i))]));
    const status = { ...has, holding: has.holding ? { name: "ann" } : null, account: { closed: has.closed } };
    for (const [name, frame] of [[null, null], ...Object.entries(FRAMES)]) {
      for (const again of [false, true]) {
        const forgot = [];
        told.length = 0;
        let now = name && { name, screen: { frame }, params: { again } };
        const current = new Proxy({}, { get: (_, k) => now?.[k] });
        const go = (to, params = {}) => {
          assert.ok(FRAMES[to], `a screen this test knows: ${to}`);
          now = { name: to, screen: { frame: FRAMES[to] }, params };
        };
        const session = (app) => ({ forgetSession: () => forgot.push(app) });
        settle(status, name ? current : undefined, go, ...APPS.map(session), page, ...SAID.map((x) => () => forgot.push(x)), true);
        const what = `${JSON.stringify(has)} on ${name}${again ? " again" : ""}: ${now?.name}`;
        if (has.needsLock) {
          assert.equal(now.name, "screenLock", what);
          assert.deepEqual(forgot.sort(), [...APPS, ...SAID].sort(), what);
          assert.deepEqual(told, ["commonty-locked"], what);
        } else if (!has.setUp) {
          // no account here: every page starts empty
          assert.equal(now.screen.frame, "gate", what);
          assert.deepEqual(forgot.sort(), [...APPS, ...SAID].sort(), what);
          assert.deepEqual(told, ["commonty-locked"], what);
        }
        else if (!has.unlocked) {
          assert.notEqual(now.screen.frame, "app", what);
          // signing in once more, and approving a join, are left where they are
          if (!(frame === "gate" && (again || (has.joining && name === "approve")))) {
            assert.deepEqual(forgot.sort(), [...APPS, ...SAID].sort(), what);
            assert.deepEqual(told, ["commonty-locked"], what);
          }
        } else if (has.closed) assert.equal(now.name, "closedAccount", what);
        else assert.ok(now.screen.frame === "app" && now.name !== "closedAccount", what);
      }
    }
  }
});

test("what the lock screen says itself stands through the next status", () => {
  const said = [];
  const run = (status, opened) => settle(status, { name: "locked", screen: { frame: "locked" } }, () => 0, ...APPS.map(() => ({ forgetSession: () => 0 })), page,
    () => said.push("toasts"), () => said.push("errors"), opened);
  const lock = { setUp: true, unlocked: false };
  assert.equal(run(lock, true), false);
  assert.deepEqual(said, SAID);
  assert.equal(run(lock, false), false);
  assert.deepEqual(said, SAID);
  assert.equal(run({ setUp: true, unlocked: true, account: {} }, false), true);
});

const writeCode = cut("let writeGen = 0;", "async function readStatus()");
const writes = new Function("invoke", `${writeCode}; return { settingsWrite, readStatus };`);
// every promise step that can run has run
const settled = () => new Promise((ok) => setImmediate(ok));

test("settings are written one at a time in order, and a status read carries them all", async () => {
  let seed = 1;
  const under = (n) => (seed = (seed * 48271) % 2147483647) % n;
  for (let round = 0; round < 500; round++) {
    // the app's side: what was written, and the calls it has not answered
    const applied = [];
    const open = [];
    const page = writes((command) => new Promise((ok, no) => open.push({ command, ok, no, seen: null })));
    const made = [];
    const reads = [];
    const why = (more) => `round ${round}: ${more}`;
    const answer = async () => {
      const call = open.splice(under(open.length), 1)[0];
      if (call.command === "status") call.ok(call.seen ?? [...applied]);
      else if (under(8) === 0) call.no(new Error("refused"));
      else { applied.push(Number(call.command)); call.ok(); }
      await settled();
    };
    for (let step = 0; step < 40; step++) {
      const choice = under(5);
      if (choice === 0) {
        const id = made.push(made.length) - 1;
        page.settingsWrite(() => { const p = new Promise((ok, no) => open.push({ command: String(id), ok, no })); return p; }).catch(() => {});
      } else if (choice === 1) {
        const read = {};
        reads.push(read);
        page.readStatus().then((got) => { read.got = got; read.then = [...applied]; });
      } else if (choice === 2) {
        // a status read answered from the state as it is now, told later
        const call = open.find((c) => c.command === "status" && !c.seen);
        if (call) call.seen = [...applied];
      } else if (open.length) await answer();
      await settled();
      assert.ok(open.filter((c) => c.command !== "status").length <= 1, why("two writes under way at once"));
    }
    while (open.length) await answer();
    assert.deepEqual(applied, [...applied].sort((a, b) => a - b), why("writes landed out of order"));
    for (const read of reads) assert.deepEqual(read.got, read.then, why("a status read from before a write"));
  }
});

// the page told of another device's change (`commonty-changed`)
const changedCode = text.slice(text.indexOf('window.addEventListener("commonty-changed"'), text.indexOf('window.addEventListener("commonty-reach"'));
function hear(screen, services, focus = null) {
  const did = { drawn: 0, own: null, bell: 0 };
  let heard;
  const window = { addEventListener: (_, f) => { heard = f; }, dispatchEvent: () => did.bell++ };
  const view = { scrollTop: 40 };
  const current = screen && { name: "x", params: {}, screen: { frame: "app", ...screen, ...(screen.own ? { changed: (s) => { did.own = s; } } : {}) } };
  const go = () => { did.drawn++; view.scrollTop = 0; };
  new Function("window", "CustomEvent", "current", "document", "$", "go", changedCode)(
    window, class {}, current, { activeElement: focus }, () => view, go);
  heard({ detail: { services } });
  return { ...did, at: view.scrollTop };
}

// Android's WebView knows popovers from 114 on: before, the cover lay over the
// whole app and took every tap, and each status threw
test("nothing shows for a lock only while it is covered, and no popover is asked for", () => {
  const css = readFileSync(new URL("../../app/web/app.css", import.meta.url), "utf8");
  assert.match(css, /^body\.covered \* \{ visibility: hidden !important; \}$/m);
  assert.doesNotMatch(css, /^#cover/m);
  const code = text.slice(text.indexOf("const cover = "), text.indexOf('window.addEventListener("commonty-locked"'));
  const on = new Set();
  const document = { body: { classList: { toggle: (n, is) => (is ? on.add(n) : on.delete(n)) } } };
  const cover = new Function("document", `${code}; return cover;`)(document);
  cover(false);
  assert.equal(on.has("covered"), false);
  cover(true); cover(true);
  assert.equal(on.has("covered"), true);
  cover(false);
  assert.equal(on.has("covered"), false);
});

test("another device's change redraws the screen that shows it, where it was, and no other", () => {
  assert.deepEqual(hear({ service: "Pages" }, ["pages"]), { drawn: 1, own: null, bell: 0, at: 40 });
  assert.equal(hear({ service: "Commonty" }, ["home"]).drawn, 1);
  assert.equal(hear({ service: "Settings" }, ["pages"]).drawn, 0);
  assert.equal(hear({ service: "Files" }, ["mail", "bell"]).drawn, 0);
  assert.equal(hear({ service: "Files" }, ["mail", "bell"]).bell, 1);
  // not under the person's typing
  const typing = { matches: (s) => s.includes("contenteditable") };
  assert.equal(hear({ service: "Pages" }, ["pages"], typing).drawn, 0);
  // a screen with its own `changed` decides for itself
  assert.deepEqual(hear({ service: "Passwords", own: true }, ["passwords"]), { drawn: 0, own: ["passwords"], bell: 0, at: 40 });
  assert.equal(hear(null, ["files"]).drawn, 0);
});

// Android's own back: the topmost popup's, then the screen's, else the phone's
test("the phone's back closes a menu, then a popup, then goes the screen's way, then is the phone's", () => {
  const did = [];
  const run = (popups, screen, menu = null) => new Function("document", "current", "window", "KeyboardEvent", `${cut("function phoneBack() {", "function phoneBack() {")}; return phoneBack();`)(
    { querySelector: (s) => s === ".c-layer" ? menu : null, querySelectorAll: () => popups }, screen && { screen }, { dispatchEvent: (e) => did.push(e.key) }, class { constructor(_, { key }) { this.key = key; } });
  const popup = (n) => ({ click: () => did.push(n) });
  const editor = { back: () => { did.push("back"); return true; } };
  assert.equal(run([popup("under"), popup("top")], editor, {}), true);
  assert.deepEqual(did.splice(0), ["Escape"], "a menu, as Esc closes it");
  assert.equal(run([popup("under"), popup("top")], editor), true);
  assert.equal(run([], editor), true);
  assert.deepEqual(did, ["top", "back"], "one thing for one press");
  assert.equal(run([], { back: () => false }), false, "at the top of a screen's own ways");
  assert.equal(run([], {}), false);
  assert.equal(run([], null), false);
});

// one name declared twice leaves the whole app without a page, and a test
// that cuts out a function does not see it (2026-12-27)
test("every page script can be read", () => {
  const web = fileURLToPath(new URL("../../app/web/", import.meta.url));
  const files = readdirSync(web, { recursive: true }).filter((f) => /\.m?js$/.test(f)).map((f) => web + f);
  assert.ok(files.length > 50, `${files.length} scripts found`);
  const read = `const { readFileSync } = require("node:fs"), vm = require("node:vm"); for (const f of process.argv.slice(1)) { const t = readFileSync(f, "utf8"); try { new vm.SourceTextModule(t); } catch (e) { try { new vm.Script(t); } catch { console.log(f + ": " + e.message); } } }`;
  assert.equal(execFileSync(process.execPath, ["--no-warnings", "--experimental-vm-modules", "-e", read, ...files], { encoding: "utf8" }), "");
});
