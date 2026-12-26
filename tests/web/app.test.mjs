// The page's own rules in app/web/app.js, cut from it and run on stand-ins:
// which screen the device's state puts the person on, and a status read
// against settings writes, in orders chosen here and not by a machine's speed.
//   node --test tests/web/app.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";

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
const settle = new Function("status", "current", "go", "photosScreens", "moviesScreens", "musicScreens", "projectsScreens", "passwordsScreens", "games", "window", "clear", "forgetErrors",
  "opened", "clearOver", `${settleCode}; settle(); return opened;`);
// every app whose page keeps what it read, forgotten at a lock
const APPS = ["photos", "movies", "music", "projects", "passwords", "games"];
// what the page said of what went wrong goes too, once for each time the app was open
const SAID = ["toasts", "errors"];
// counts the events it is told (Pages forgets on "commonty-locked")
const told = [];
const page = { dispatchEvent: (e) => told.push(e.type) };

// a new thing Projects' pages hold is cleared at a lock, or named here: how a
// list is laid out, and what is the page's own
test("a lock empties all that Projects' pages keep", () => {
  const STAYS = ["shapes", "keysOn", "cardTemplate", "rev", "made", "ctx", "x", "waiting"];
  const dir = new URL("../../app/web/screens/", import.meta.url);
  let seen = 0;
  for (const f of readdirSync(new URL("projects/", dir)).filter((n) => n.endsWith(".js")).map((n) => `projects/${n}`)) {
    const code = readFileSync(new URL(f, dir), "utf8");
    const forget = [...code.matchAll(/^export function forget\w*\(\) \{(?:.*\}\n|[^]*?\n\}\n)/gm)].map((m) => m[0]).join("");
    for (const [, name] of code.matchAll(/^(?:export )?(?:let|const(?= \w+ = new (?:Weak)?(?:Map|Set)\())\s+(\w+)/gm)) {
      if (STAYS.includes(name)) continue;
      seen++;
      assert.match(forget, new RegExp(`\\b${name}(\\.clear\\(\\)| = )`), `${f}: a lock leaves ${name}`);
    }
  }
  assert.ok(seen > 25, `${seen} found`);
});

test("no state leaves what the app holds on a locked screen", () => {
  const flags = ["needsLock", "setUp", "unlocked", "joining", "holding", "canScan", "closed"];
  for (let bits = 0; bits < 1 << flags.length; bits++) {
    const has = Object.fromEntries(flags.map((f, i) => [f, Boolean(bits & (1 << i))]));
    const status = { ...has, holding: has.holding ? { name: "ann" } : null, account: { closed: has.closed } };
    for (const [name, frame] of [[null, null], ...Object.entries(FRAMES)]) {
      for (const again of [false, true]) {
        const forgot = [], over = [];
        told.length = 0;
        let now = name && { name, screen: { frame }, params: { again } };
        const current = new Proxy({}, { get: (_, k) => now?.[k] });
        const go = (to, params = {}) => {
          assert.ok(FRAMES[to], `a screen this test knows: ${to}`);
          now = { name: to, screen: { frame: FRAMES[to] }, params };
        };
        const session = (app) => ({ forgetSession: () => forgot.push(app) });
        settle(status, name ? current : undefined, go, ...APPS.map(session), page, ...SAID.map((x) => () => forgot.push(x)), true, () => over.push(now?.name));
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
          // the lock screen, come to now: no dialog from before is over it
          if (now.name === "locked" && name !== "locked") assert.deepEqual(over, ["locked"], what);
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
    () => said.push("toasts"), () => said.push("errors"), opened, () => 0);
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

// the app covers the window at a lock until the page says its lock screen is drawn
const coveredCode = cut("let locked = 0, drawn = 0;", "// the account read otherwise than before");
function coveredPage(read) {
  let heard;
  const did = [], page = { shows: "home", late: false };
  const window = { addEventListener: (_, f) => { heard = f; } };
  const open = new Function("window", "invoke", "page", "read", "did", `let status = { unlocked: true, setUp: true }, current = { name: "home" }, writeGen = 0;
    const isOpen = () => status.unlocked && status.setUp, passwordsScreens = { drop: () => did.push("drop") }, syncMonty = () => {}, location = { reload: () => did.push("reload") };
    const go = (name) => { current = { name }; page.shows = name; page.late = false; };
    const clearOver = () => { page.over = false; };
    const settle = () => { if (!isOpen()) { if (current.name !== "locked") go("locked"); } else if (current.name === "locked") go("home"); };
    const refresh = async () => { status = await read(); settle(); };
    ${coveredCode}; return isOpen;`)(window, (_, { lock }) => did.push(`drawn ${lock}: ${page.shows}${page.late || page.over ? " and more" : ""}`), page, read, did);
  return { tell: (lock) => heard({ detail: lock }), did, page, open };
}

test("at a lock the page is closed before it waits, and shows the lock screen alone", async () => {
  let answer;
  const p = coveredPage(() => new Promise((ok) => { answer = ok; }));
  const told = p.tell(1);
  assert.equal(p.open(), false);
  assert.equal(p.page.shows, "locked");
  // told again meanwhile, and something comes late
  p.tell(1);
  p.page.late = p.page.over = true;
  assert.deepEqual(p.did, ["drop"]);
  answer({ unlocked: false, setUp: true });
  await told;
  assert.deepEqual(p.did, ["drop", "drawn 1: locked"]);
});

test("an unlock while the page waits at a lock wins, and a second lock starts again", async () => {
  const answers = [];
  const p = coveredPage(() => new Promise((ok) => answers.push(ok)));
  const first = p.tell(1);
  answers.shift()({ unlocked: true, setUp: true });
  await first;
  assert.deepEqual(p.did, ["drop", "drawn 1: home"]);
  const second = p.tell(2), third = p.tell(3);
  answers.shift()({ unlocked: true, setUp: true });
  await second;
  assert.equal(p.did.filter((d) => d.startsWith("drawn 2")).length, 0);
  answers.shift()({ unlocked: false, setUp: true });
  await third;
  assert.equal(p.did.at(-1), "drawn 3: locked");
});
