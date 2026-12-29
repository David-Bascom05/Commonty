// Music's page: an answer that comes for a song or a panel no longer there
// draws nothing; lyrics without a player's status stand from the start;
// the player's bar keeps its buttons while a song plays
//   node --test tests/web/music.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { spawnSync } from "node:child_process";

const text = readFileSync(new URL("../../app/web/screens/music/music.js", import.meta.url), "utf8");
function cut(from) {
  const a = text.indexOf(from);
  const b = text.indexOf("\n}\n", a) + 3;
  assert.ok(a > 0 && b > a, `${from} is where this test looks`);
  return text.slice(a, b);
}

// a page of stand-ins: what is appended is connected until removed
function node(tag, props = {}) {
  const n = { tag, ...props, children: [], parent: null, isConnected: false };
  // words between elements are a text node, as in a page
  // as a page's own does, which writes "null" for a null
  n.append = (...cs) => { for (const c of cs.map((c) => (c === null || c === undefined ? String(c) : c)).filter(Boolean).map((c) => (typeof c === "string" ? node("#text", { text: c }) : c))) { c.parent = n; c.isConnected = n.isConnected; n.children.push(c); } };
  n.remove = () => { if (n.parent) n.parent.children = n.parent.children.filter((c) => c !== n); n.parent = null; n.isConnected = false; };
  n.replaceChildren = (...cs) => { for (const c of [...n.children]) c.remove(); n.append(...cs); };
  n.querySelectorAll = (sel) => {
    const all = (x) => x.children.flatMap((c) => [c, ...all(c)]);
    return all(n).filter((c) => (sel === "p" ? c.tag === "p" : sel.startsWith(".") && (c.className ?? "").split(" ").includes(sel.slice(1))));
  };
  n.querySelector = (sel) => n.querySelectorAll(sel)[0] ?? null;
  n.contains = (x) => n === x || n.children.some((c) => c.contains(x));
  n.insertBefore = (c, at) => { c.remove(); c.parent = n; c.isConnected = n.isConnected; n.children.splice(at ? n.children.indexOf(at) : n.children.length, 0, c); };
  n.addEventListener = () => {};
  Object.defineProperty(n, "firstChild", { get: () => n.children[0] ?? null });
  n.style = { setProperty: (k, v) => { n.style[k] = v; } };
  n.classList = { toggle: (c, on) => { n.className = [...(n.className ?? "").split(" ").filter((x) => x && x !== c), ...(on ? [c] : [])].join(" "); } };
  return n;
}
const el = (tag, props = {}, ...children) => { const n = node(tag, props); n.append(...children.filter(Boolean)); return n; };

function music() {
  const page = node("div");
  page.isConnected = true;
  let answer;
  let told = () => {};
  const ask = () => { told(); return new Promise((ok) => { answer = ok; }); };
  const m = new Function("el", "page", "ask", "songs", "play", `let status = null, panel = null, lib = {}, queued = {};
    const icon = () => el("i"), cover = () => el("i"), round = () => el("i"), dragging = false;
    ${cut("function fill(")}
    ${cut("function mover(")}
    ${cut("function queueRow(")}
    ${cut("function drawPanel() {")}
    return { drawPanel, set: (s, p) => { status = s; panel = p; } };`)(el, page, ask, () => new Map(), () => {});
  return { ...m, page, lyrics: (l) => answer(l), names: (q) => answer(q), again: (f) => { told = f; } };
}
const settled = () => new Promise((ok) => setImmediate(ok));
const LYRICS = { synced: [[0, "one"], [5000, "two"]] };

// the search as it runs, with the sources a stand-in: what each is asked
function searching(own) {
  const asked = [];
  const page = node("div");
  page.isConnected = true;
  const body = node("div");
  body.append(node("div"), node("div"));
  Object.defineProperty(body, "lastChild", { get: () => body.children.at(-1) });
  body.children[1].classList.add = body.children[1].classList.remove = () => {};
  const ask = (a) => { asked.push(a); return Promise.resolve(a.do === "catalogueSuggest" ? { genres: [{ source: "made" }] } : { items: [] }); };
  const m = new Function("el", "page", "ask", "whole", "fillOwn", "fillFound", "ownOnly", `const search = { turn: 0, sources: null, names: [], items: [] }, view = { kind: "search" }, query = "rope", lib = {};
    ${cut("function fillSearch(")}
    return fillSearch;`)(el, page, ask, (l) => l, () => () => true, () => true, () => own);
  m(body);
  return asked;
}
// the other tests take pieces of the page: a name declared twice would pass them, and no page would come
test("each of Music's scripts is read whole, as the window reads it", () => {
  const at = new URL("../../app/web/screens/music/", import.meta.url);
  for (const f of readdirSync(at).filter((f) => f.endsWith(".js"))) {
    const r = spawnSync(process.execPath, ["--input-type=module", "--check"], { input: readFileSync(new URL(f, at)), encoding: "utf8" });
    assert.equal(r.status, 0, `${f}: ${r.stderr}`);
  }
});

test("a search of one's own music alone asks no catalogue, and one of everything does", async () => {
  const own = searching(true), all = searching(false);
  await settled(); await settled();
  assert.deepEqual(own.filter((a) => a.do === "catalogueSearch"), []);
  assert.equal(all.filter((a) => a.do === "catalogueSearch" && a.words === "rope").length, 2);
});

test("an album or artist of the library that a catalogue has too stands once in a search, as the person's own", () => {
  const line = (from) => text.slice(text.indexOf(from), text.indexOf("\n", text.indexOf(from)));
  const lib = { songs: [], albums: [{ id: "a1", title: "Café Röd", artist: "Ann & Bo", tracks: ["s"] }], artists: [{ id: "r1", name: "Ann & Bo", tracks: ["s"] }],
    saved: [{ source: "made", id: "2", title: "Ann Live", by: "Ann Other" }] };
  const items = [{ source: "made", id: "1", title: "Cafe Rod", by: "ann bo" }, { source: "made", id: "2", title: "Ann Live", by: "Ann Other" }, { source: "made", id: "3", title: "Ann Sings", by: "Choir" }];
  const found = (ownOnly, query = "ann") => {
    const filled = [];
    const body = { lastChild: { querySelector: () => null, replaceChildren() {} } };
    const fill = (_, p) => { filled.push(p); };
    const m = new Function("fill", "ownOnly", "query", "search", `const el = () => {}, markNow = () => {}, artOf = () => null, plural = (n, w) => n + " " + w, show = () => {}, albumItem = (a) => a;
      const listCard = (key) => ({ name: key }), recordCard = (r) => ({ name: r.source + "/" + r.id }), card = listCard, shelfPart = (title, cards) => cards.length > 0 && { name: title, cards };
      ${line("const typedIn = ")}
      ${line("const ownOf = (list")}
      ${line("const plain = ")}
      ${cut("function fillFound(")}
      return fillFound;`)(fill, () => ownOnly, query, { names: [], items });
    if (!m(body, lib)) return null;
    filled[0].find((p) => p.name === "cards").again({});
    return { albums: filled[1].map((c) => c.name), artists: filled[0].find((p) => p.name === "Artists").cards.map((c) => c.name) };
  };
  assert.deepEqual(found(false).albums, ["a1", "made/2", "made/3"]);
  assert.deepEqual(found(false).artists, ["r1", "maker:made/annother"]);
  assert.deepEqual(found(true).albums, ["a1", "made/2"], "one's own music alone: nothing a catalogue answered");
  assert.equal(found(true, "zzz"), null);
});

test("the queue never shows a song it has no name of, and draws each name as it comes", async () => {
  const m = music();
  m.set({ track: "a", at: 0, ms: 0, playing: true, queue: ["a", "b", "c"], order: [0, 1, 2] }, "queue");
  m.drawPanel();
  const words = () => { const all = (n) => [n.text, ...n.children.flatMap(all)]; return all(m.page).filter(Boolean).join("|"); };
  assert.ok(!words().includes("null"), words());
  m.names({ a: { title: "Relay", show: "Juno Static" }, b: { title: "Fence Line", show: "Copper Fields" } });
  await settled();
  assert.equal(words(), "Queue|Relay|Juno Static|Fence Line|Copper Fields", "one without a name holds back none of the others");
  // and it is not asked for over and over
  let asked = 0;
  m.again(() => { asked++; });
  for (let i = 0; i < 5; i++) { m.names({ a: { title: "Relay", show: "Juno Static" }, b: { title: "Fence Line", show: "Copper Fields" } }); await settled(); }
  assert.equal(asked, 0);
});

test("lyrics that come once the player has stopped draw nothing and throw nothing", async () => {
  const m = music();
  m.set({ track: "t1", ms: 6000, order: [], queue: [], at: 0 }, "lyrics");
  m.drawPanel();
  m.set(null, "lyrics");
  m.lyrics(LYRICS);
  await settled();
  const box = m.page.querySelector(".mu-panel-over");
  assert.ok(!box || !box.children.some((c) => c.text === "one"), "nothing drawn for a song no longer there");
});

test("lyrics for a song that is no longer the one playing draw nothing", async () => {
  const m = music();
  m.set({ track: "t1", ms: 6000, order: [], queue: [], at: 0 }, "lyrics");
  m.drawPanel();
  m.set({ track: "t2", ms: 0, order: [], queue: [], at: 0 }, "lyrics");
  m.lyrics(LYRICS);
  await settled();
  assert.ok(!m.page.querySelector(".mu-panel-over").children.some((c) => c.text === "one"));
});

test("lyrics for the song playing are drawn, the lines already sung marked", async () => {
  const m = music();
  m.set({ track: "t1", ms: 6000, order: [], queue: [], at: 0 }, "lyrics");
  m.drawPanel();
  m.lyrics(LYRICS);
  await settled();
  const lines = m.page.querySelector(".mu-panel-over").children.filter((c) => c.tag === "p");
  assert.deepEqual(lines.map((l) => [l.text, l.className]), [["one", "past"], ["two", "past"]]);
});

function bar(castTo = "") {
  const page = node("div");
  page.isConnected = true;
  page.append(el("div", { className: "mu-bar" }));
  const asked = [];
  const ask = (a) => new Promise((ok, no) => { asked.push({ ...a, ok, no }); });
  const m = new Function("el", "page", "ask", "icon", "songs", "failed", "castTo", `let status = null, panel = null, outputError = "", presses = 0, barShape = "", barBits = null, open = false, seeking = false, jumpTo = null, newest = 0, starting = 0, settled = null, begun = Promise.resolve(), waiting = 0, controlling = 0, told = 0, pressing = false;
    const document = { activeElement: null, fullscreenElement: null }, markNow = () => {}, play = () => {}, speakerMenu = () => {}, openPlayer = () => {}, togglePanel = () => {}, cover = () => null, carry = () => {}, clock = (ms) => String(ms), fail = (e) => failed.push(e);
    const noJump = () => {}, names = () => ({}), fromOf = () => null, around = { show() {}, tick() {} }, show = () => {}, lead = (x, className) => el("button", { className, text: x.name });
    const round = (label, name, onclick, className = "", disabled = false) => el("c-iconbutton", { label, icon: name, className: "round " + className, disabled, onclick });
    const loud = () => null, fullScreen = () => {}, dragging = false, sleepName = () => "Sleep timer", sleepMenu = () => {};
    ${cut("function sym(")}
    ${cut("function drawBar() {")}
    ${cut("function press(")}
    ${cut("function control(")}
    ${cut("function toggle(")}
    ${cut("function drawPanel() {")}
    let poll = 0, castWas = "", ticks = 0, second = null;
    const stopPolling = () => {}, setInterval = (f) => { second = f; return 1; }, followOn = () => {}, warmNext = () => {};
    ${cut("function startPolling(")}
    startPolling();
    return { drawBar, control, press, poll: () => second(), set: (s) => { status = s; }, get: () => status, hold: (on) => { pressing = on; } };`);
  const failed = [];
  const songs = () => new Map([["t1", { title: "One", artist: "A", lyrics: true }], ["t2", { title: "Two", artist: "B" }]]);
  const b = m(el, page, ask, (name) => el("span", { name }), songs, failed, castTo);
  const big = () => page.querySelector(".big");
  return { ...b, page, asked, failed, big, sign: () => [big().ariaLabel, big().children.at(-1).name] };
}
const playing = (more = {}) => ({ track: "t1", ms: 1000, length: 10000, playing: true, order: [0, 1], queue: ["t1", "t2"], at: 0, ...more });

test("the songs that follow are asked for ahead, and again when others follow", () => {
  const asked = [];
  const warmNext = new Function("ask", `let nextAsked = ""; ${cut("function warmNext(")} return warmNext;`)((a) => { asked.push(a); return Promise.resolve(); });
  const radio = (queue, at = 0) => ({ playing: true, ms: 40, podcast: { record: {} }, queue, order: queue.map((_, i) => i), at });
  warmNext({ ...radio(["a", "b"]), ms: 0 }); // its own start comes first
  warmNext(radio(["a"])); // a radio that has not found its next song yet
  assert.equal(asked.length, 0);
  warmNext(radio(["a", "b"])); warmNext(radio(["a", "b"]));
  assert.equal(asked.length, 1);
  warmNext(radio(["a", "b", "c", "d", "e"])); warmNext(radio(["a", "b", "c", "d", "e"]));
  assert.equal(asked.length, 2);
  warmNext(radio(["a", "b", "c", "d", "e"], 1));
  assert.deepEqual(asked, Array(3).fill({ do: "catalogueWarm", next: true }));
});

test("a second played moves the place and leaves every button the same one, so a press over it counts", () => {
  const b = bar();
  b.set(playing()); b.drawBar();
  const buttons = () => [b.big(), ...b.page.querySelectorAll(".round")];
  const [was, seek] = [buttons(), b.page.querySelector(".mu-seek")];
  assert.equal(seek.value, "100");
  b.set(playing({ ms: 2000 })); b.drawBar();
  assert.equal(seek.value, "200");
  // the person's while they hold it
  seek.onpointerdown();
  b.set(playing({ ms: 3000 })); b.drawBar();
  assert.equal(seek.value, "200");
  assert.ok(buttons().every((x, i) => x === was[i]) && was.length > 5);
  b.set(playing({ track: "t2", at: 1 })); b.drawBar();
  assert.notEqual(b.page.querySelector(".mu-seek"), seek);
});

test("a button held down stays while a radio finds more songs or another song begins, so the press counts", () => {
  const b = bar(), next = () => b.page.querySelectorAll(".round").find((x) => x.label === "Next") ?? b.page.querySelectorAll(".round")[2];
  b.set(playing()); b.drawBar();
  const was = next();
  b.set(playing({ queue: ["t1", "t2", "t3"], order: [0, 1, 2] })); b.drawBar();
  assert.equal(next(), was);
  b.hold(true);
  b.set(playing({ track: "t2", at: 1 })); b.drawBar();
  assert.equal(next(), was);
  b.hold(false); b.drawBar();
  assert.notEqual(next(), was);
});

test("Pause shows at the press, before the player has answered; two quick presses end where the last one says", async () => {
  const b = bar();
  b.set(playing()); b.drawBar();
  assert.deepEqual(b.sign(), ["Pause", "pause"]);
  b.big().onclick();
  assert.deepEqual(b.sign(), ["Play", "play"]);
  b.big().onclick();
  assert.deepEqual(b.sign(), ["Pause", "pause"]);
  assert.deepEqual(b.asked.map((a) => a.op), ["pause", "play"]);
  b.asked[0].ok(playing({ playing: false }));
  await settled();
  assert.deepEqual(b.sign(), ["Pause", "pause"], "the first press's answer is old");
  b.asked[1].ok(playing({ ms: 1500 }));
  await settled();
  assert.equal(b.get().ms, 1500);
});

test("Pause pressed while a song starts is sent once it has begun, and holds; for a song pressed since it is not sent", async () => {
  const b = bar();
  b.press({ track: "t1" }, { do: "play" });
  b.set({ ...playing(), ...b.get() }); b.drawBar();
  b.big().onclick();
  assert.deepEqual([b.sign(), b.asked.map((a) => a.do)], [["Play", "play"], ["play"]]);
  b.asked[0].ok(playing({ ms: 0 }));
  await settled();
  assert.deepEqual([b.sign(), b.asked[1].do, b.asked[1].op], [["Play", "play"], "control", "pause"]);
  b.asked[1].ok(playing({ ms: 40, playing: false }));
  await settled();
  assert.deepEqual(b.sign(), ["Play", "play"]);
  b.press({ track: "t1" }, { do: "play" });
  b.big().onclick();
  b.press({ track: "t2" }, { do: "play" });
  b.asked[2].ok(playing());
  b.asked[3].ok(playing({ track: "t2", at: 1 }));
  await settled();
  assert.deepEqual([b.sign(), b.asked.slice(4).map((a) => a.do)], [["Pause", "pause"], ["status"]]);
});

test("what the player said before it had the pause never puts Pause's sign back", async () => {
  const b = bar();
  // Pause right after the song was pressed, and the look of every second between the two
  b.press({ track: "t1" }, { do: "play" });
  b.set({ ...playing(), ...b.get() }); b.drawBar();
  b.big().onclick();
  b.poll();
  b.asked[0].ok(playing({ ms: 0 }));
  await settled();
  assert.deepEqual(b.asked.map((a) => a.op ?? a.do), ["play", "status", "pause"]);
  b.asked[1].ok(playing({ ms: 20 }));
  await settled();
  assert.deepEqual(b.sign(), ["Play", "play"], "asked before the pause was sent");
  b.poll();
  b.asked[2].ok(playing({ ms: 40, playing: false }));
  await settled();
  b.asked[3].ok(playing({ ms: 30 }));
  await settled();
  assert.deepEqual(b.sign(), ["Play", "play"], "asked before the pause was answered");
  // one asked for since says what is so
  b.poll();
  b.asked[4].ok(playing({ ms: 50 }));
  await settled();
  assert.deepEqual(b.sign(), ["Pause", "pause"]);
  // a pause the player refuses holds nothing up
  b.big().onclick();
  b.asked[5].no("gone");
  await settled();
  b.asked[6].ok(playing({ ms: 60 }));
  await settled();
  b.poll();
  b.asked[7].ok(playing({ ms: 70 }));
  await settled();
  assert.equal(b.get().ms, 70);
});

test("a press the player refuses is said, and the sign goes back to what the player does", async () => {
  const b = bar();
  b.set(playing()); b.drawBar();
  b.big().onclick();
  b.asked[0].no("no");
  await settled();
  b.asked[1].ok(playing());
  await settled();
  assert.deepEqual([b.failed, b.sign()], [["no"], ["Pause", "pause"]]);
});

test("Pause pauses the speaker that is played to, and Play plays it", () => {
  const b = bar("Kitchen");
  b.set(playing()); b.drawBar();
  b.big().onclick();
  b.big().onclick();
  assert.deepEqual(b.asked.map((a) => [a.do, a.op]), [["castDo", "pause"], ["castDo", "play"]]);
});

test("a song's menu takes it out of the music, in a playlist too", () => {
  const all = readFileSync(new URL("../../app/web/screens/music/playlists.js", import.meta.url), "utf8");
  const code = all.replace(/^import .*$/gm, "").replace("export function playlists(", "function playlists(");
  let items, gone;
  const lists = new Function("el", "popup", "confirmPopup", "toast", "here", `${code}\nreturn playlists;`)(el, () => {}, () => {}, () => {}, { item: ([t]) => ({ label: `Keep ${t.app} ${t.id} ${t.title}` }) })(
    { library: () => ({ playlists: [], folders: [], songs: [{ id: "s2", title: "Lights" }] }), change: () => {}, show: () => {}, menu: (_, list) => { items = list.filter(Boolean); }, trash: (id) => { gone = id; }, trashes: (id) => id !== "s3" && !id.includes("/"), keeps: (id) => id !== "s3" && !id.includes("/"), queueing: () => [] });
  for (const p of [undefined, { id: "p1", tracks: ["s2"] }]) {
    gone = null;
    lists.ofSong(null, "s2", p, 0);
    items.find((i) => i.label === "Move to Trash")?.onpick();
    assert.equal(gone, "s2");
    assert.ok(items.some((i) => i.label === "Keep music t/s2 Lights"));
  }
  // one of a family's library the person only reads: nor is that kept
  lists.ofSong(null, "s3", undefined, 0);
  assert.ok(items.length && !items.some((i) => /^Keep|Trash/.test(i.label)));
  // a catalogue's song is not in storage: neither kept nor thrown away
  lists.ofSong(null, "archive/r/1", undefined, 0);
  assert.ok(!items.some((i) => /^Keep|Trash/.test(i.label)));
});

test("the first screen waits for one answer, and what is behind it for the window to show it", async () => {
  const run = (frames, spaceId = () => null) => {
    const asked = [], later = [], due = [];
    const code = `let lib = null, base = "", status = null, starting = 0, volume = 100, podcasts = [], servers = [], lookups = null, view = { kind: "home" };
      const page = { isConnected: true, __t0: 0, querySelector: () => null }, scheme = "", sugs = { ready() {} };
      const drawSide = () => {}, drawMain = () => {}, drawBar = () => {}, drawHome = () => {}, followLookup = () => {}, followImport = () => {}, says = () => {}, whole = (l) => l, reread = () => ask({ do: "open" });
      const ask = (a) => { asked.push(a.do); const r = Promise.resolve({ token: "t", player: null }); r.then(() => { window.__music.answered++; }); return r; };
      ${cut("function load() {")}
      ${cut("function shown(")}
      ${cut("function behind() {")}
      ${cut("function refresh(")}
      ${cut("function draw(")}
      return load;`;
    const win = { __music: { first: -1, before: -1, answered: 0 } };
    const load = new Function("spaceId", "window", "asked", "requestAnimationFrame", "setTimeout", "clearTimeout", "performance", code)(
      spaceId, win, asked, (f) => { if (frames) later.push(f); }, (f, ms = 0) => due.push([f, ms]), () => {}, { now: () => 5 });
    load();
    return { asked, later, due, timing: win.__music };
  };
  const seen = run(true);
  await settled();
  assert.deepEqual([seen.asked, seen.timing.before], [["open"], 1]);
  seen.later.splice(0).forEach((f) => f());
  seen.due.filter(([, ms]) => ms === 0).forEach(([f]) => f());
  await settled();
  assert.deepEqual(seen.asked, ["open", "podcasts", "servers", "prefs", "lookup", "refresh", "open"]);
  // drawn again before the window showed the first: still the first's
  assert.equal(seen.timing.before, 1);
  // another space was picked before the answer: the library of the one left is not drawn
  let space = null;
  const left = run(true, () => space);
  space = "b2";
  await settled();
  assert.deepEqual([left.asked, left.timing.before, left.later.length], [["open"], -1, 0]);
  // a window that shows nothing is not waited for
  const hidden = run(false);
  await settled();
  hidden.due.forEach(([f]) => f());
  await settled();
  assert.equal(hidden.asked.length, 7);
  assert.equal(hidden.timing.before, 1);
});

test("a record whose source did not answer is asked for again by the page itself, until it is there or the page is left", async () => {
  const run = (answers) => {
    const due = [], drawn = [], said = [];
    const m = new Function("ask", "setTimeout", `let view = {}; const page = { isConnected: true };
      ${cut("function kept(")}
      return { kept, leave: () => { view = {}; } };`)(
      ({ kept }) => (kept ? Promise.resolve({ old: true }) : answers.length > 1 ? Promise.reject(answers.shift()) : Promise.resolve(answers[0])),
      (f, ms) => due.push([f, ms]));
    m.kept({}, (r) => { if (!r.found) return false; drawn.push(r.found); return true; }, (e) => said.push(e));
    return { due, drawn, said, leave: m.leave, next: async () => { due.shift()[0](); await settled(); } };
  };
  const AWAY = "that could not be opened just now", there = { found: "One" };
  const a = run([AWAY, AWAY, there]);
  await settled();
  assert.deepEqual([a.said, a.drawn, a.due.map((d) => d[1])], [[AWAY], [], [1500]]);
  await a.next();
  assert.deepEqual([a.drawn, a.due.map((d) => d[1])], [[], [3000]]);
  await a.next();
  assert.deepEqual([a.said, a.drawn, a.due.length], [[AWAY], ["One"], 0], "it came, and nothing asks any more");
  const left = run([AWAY, there]);
  await settled();
  left.leave();
  await left.next();
  assert.deepEqual([left.drawn, left.due.length], [[], 0]);
  const gone = run(["that is not there any more", there]);
  await settled();
  assert.equal(gone.due.length, 0, "what is gone is not asked for again");
});

test("the large play button pauses what plays from its page, goes on with it, and starts it anew once it has ended", () => {
  const page = node("div"), did = [];
  const line = (from) => text.slice(text.indexOf(from), text.indexOf("\n", text.indexOf(from)));
  const m = new Function("el", "icon", "page", "did", `let status = null, starting = 0; const CSS = { escape: String }, toggle = () => { did.push("toggle"); };
    ${line("const ofList =")}
    ${line("const goesOn =")}
    ${cut("function bigPlay(")}
    ${text.slice(text.indexOf("const nowId ="), text.indexOf("function markNow("))}
    return { bigPlay, ofList, set: (s) => { status = s; } };`)(el, (name) => el("span", { name }), page, did);
  const to = { kind: "album", id: "a1" };
  const b = m.bigPlay(m.ofList(["s1", "s2"], to), () => did.push("start"));
  const at = (s) => { m.set(s); b.__mark(); did.length = 0; b.onclick(); return [b.ariaLabel, b.className.includes("playing"), did.join()]; };
  const s = { track: "s1", ms: 900, playing: true, at: 0, order: [0, 1], from: { name: "Night Ferry", to } };
  assert.deepEqual(at(null), ["Play", false, "start"]);
  assert.deepEqual(at(s), ["Pause", true, "toggle"]);
  assert.deepEqual(at({ ...s, playing: false }), ["Play", false, "toggle"]);
  assert.deepEqual(at({ ...s, track: "s9" }), ["Play", false, "start"], "another song");
  assert.deepEqual(at({ ...s, from: { name: "Sunday", to: { kind: "playlist", id: "p1" } } }), ["Play", false, "start"], "the same song, from a playlist");
  assert.deepEqual(at({ ...s, from: null }), ["Pause", true, "toggle"], "nobody knows from where");
  assert.deepEqual(at({ ...s, track: "s2", at: 1, ms: 0, playing: false }), ["Play", false, "start"], "played to its end");
});

// a podcast's heart: on at the press, before anything answered; refused, it goes back and says why
test("a podcast is followed at the press, and the heart goes back when it is refused", async () => {
  const asked = [], said = [];
  let refuse = false, drawn = 0;
  const ask = (a) => { asked.push(a.do); return a.do !== "podcasts" && refuse ? Promise.reject("no room") : Promise.resolve({ feeds: [] }); };
  const heart = new Function("ask", "fail", "side", `let podcasts = [], lib = {}; const page = { isConnected: true }, whole = (l) => l, drawSide = side;
    const sym = (label, icon, c, off, onclick, pressed) => ({ pressed, press: onclick });
    ${cut("function followButton(")}
    return followButton({ feed: "f", followed: false });`)(ask, (e) => said.push(e), () => { drawn++; });
  heart.press();
  assert.equal(heart.pressed, true, "at the press");
  await settled();
  assert.deepEqual([asked, drawn], [["podcastFollow", "podcasts"], 1]);
  refuse = true;
  heart.press();
  assert.equal(heart.pressed, false);
  await settled();
  assert.deepEqual([heart.pressed, said], [true, ["no room"]]);
});

// where the names in the player lead, for what streams from a server or the Archive
test("the player leads to a server's album and maker, and to an item of the Archive", () => {
  const names = new Function(`const servers = [{ id: "v1" }]; ${cut("function names(")} return names;`)();
  const album = { name: "Low Water", to: { kind: "serveralbum", id: "v1", album: "a" } };
  assert.deepEqual(names({ podcast: { key: "v1\n2", show: "The Estuary" }, from: album }), { of: album, by: { name: "The Estuary", to: { kind: "server", id: "v1", query: "The Estuary" } } });
  // the server was removed meanwhile: its maker leads nowhere
  assert.equal(names({ podcast: { key: "v9\n2", show: "The Estuary" }, from: null }).by, null);
  const item = { name: "Old reel", to: { kind: "archiveitem", id: "i1" } };
  assert.deepEqual(names({ podcast: { key: "archive\ni1\nt.mp3", show: "Radio" }, from: item }), { of: item, by: { name: "Radio", to: { kind: "archive", words: "Radio" } } });
  assert.equal(names({ podcast: { key: "archive\ni1\nt.mp3", show: "Old reel" }, from: item }).by, null, "an item without a maker is not named twice");
});

test("the sleep timer says how long is left, and what ends it", () => {
  const code = readFileSync(new URL("../../app/web/screens/music/music.js", import.meta.url), "utf8");
  const from = code.indexOf("const sleepName ="), name = new Function("status", `${code.slice(from, code.indexOf("\n};", from) + 3)}\nreturn sleepName();`);
  assert.deepEqual([null, { sleep: null }, { sleep: { left: 29.2 * 60000 } }, { sleep: { left: 4000 } }, { sleep: { at: "album" } }].map((s) => name(s)),
    ["Sleep timer", "Sleep timer", "Sleep timer: 30 minutes left", "Sleep timer: 1 minute left", "Sleep timer: end of the album"]);
});

test("the equalizer's presets are told from a curve of the person's own", () => {
  const code = readFileSync(new URL("../../app/web/screens/music/settings.js", import.meta.url), "utf8");
  const from = code.indexOf("const PRESETS ="), to = code.indexOf("\n", code.indexOf("const presetOf"));
  const { PRESETS, presetOf } = new Function(`${code.slice(from, to).replace("export ", "")}\nreturn { PRESETS, presetOf };`)();
  for (const [name, bands] of PRESETS) {
    assert.equal(presetOf(bands), name);
    assert.ok(bands.length === 10 && bands.every((b) => Math.abs(b) <= 120));
  }
  assert.equal(presetOf([0, 0, 0, 0, 45, 0, 0, 0, 0, 0]), "Your own");
});
