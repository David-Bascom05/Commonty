// The app's own page over a device made up here: what is done in Files shows
// at once, and stays what the device made of it. What it finds goes back as
// `results`
"use strict";
const now = Math.floor(Date.now() / 1000);
const bad = [];
const said = {};
const check = (what, ok, but) => { if (!ok) bad.push(but === undefined ? what : `${what}: ${JSON.stringify(but)}`); };
const all = (q) => [...document.querySelectorAll(q)];
const frame = () => new Promise((d) => setTimeout(d, 20));
async function until(what, ready) {
  for (const end = performance.now() + 20_000; !ready();) {
    if (performance.now() > end) throw new Error(`never: ${what}`);
    await frame();
  }
}

// the device: names as app/device/src/files.rs makes them
const device = { things: [], folders: [], held: null, asked: [], left: [], more: {} };
const has = (n, name) => (name.endsWith("/") ? n.startsWith(name) : n === name);
const taken = (n) => device.things.some((t) => t.name === n || t.name.startsWith(`${n}/`)) || device.folders.some((f) => f.startsWith(`${n}/`));
const named = (path) => {
  const bare = path.replace(/\/$/, ""), end = path.endsWith("/") ? "/" : "";
  const at = bare.lastIndexOf("/") + 1, dot = end ? -1 : bare.slice(at).lastIndexOf(".");
  const cut = dot > 0 ? at + dot : bare.length;
  let to = bare;
  for (let n = 2; taken(to); n++) to = `${bare.slice(0, cut)} (${n})${bare.slice(cut)}`;
  return to + end;
};
function relocate(pairs) {
  const names = pairs.map(([from, wanted]) => {
    if (from === wanted) return from;
    const to = named(wanted), moved = (n) => (has(n, from) ? to + n.slice(from.length) : n);
    if (!device.things.some((t) => has(t.name, from)) && !device.folders.some((f) => has(f, from))) throw `${from}: no such file`;
    device.things = device.things.map((t) => ({ ...t, name: moved(t.name) }));
    device.folders = device.folders.map(moved);
    return to;
  });
  return { names, undo: { do: "moveBack", names: names.map((n, i) => [n, pairs[i][0]]) } };
}
const last = (n) => n.replace(/\/$/, "").split("/").pop() + (n.endsWith("/") ? "/" : "");
const doing = {
  list: () => ({ token: "t", things: device.things.map((t) => ({ ...t })), folders: [...device.folders], apps: [], stars: [] }),
  newFolder: ({ name }) => { const made = named(`${name}/`); device.folders.push(made); return { name: made }; },
  rename: ({ name, to }) => relocate([[name, name.endsWith("/") ? `${to}/` : to]]),
  move: ({ names, to }) => relocate(names.map((n) => [n, (to ? `${to}/` : "") + last(n)])),
  moveBack: ({ names }) => relocate(names),
  delete: ({ names }) => {
    const gone = new Set(names.filter((n) => !n.endsWith("/"))), dirs = names.filter((n) => n.endsWith("/"));
    const goes = (n) => gone.has(n) || dirs.some((d) => n.startsWith(d));
    const items = device.things.filter((t) => goes(t.name));
    device.things = device.things.filter((t) => !goes(t.name));
    device.folders = device.folders.filter((f) => !goes(f));
    return { undo: { do: "putBack", items, folders: dirs } };
  },
  putBack: ({ items, folders }) => { device.things.push(...items); device.folders.push(...folders); return { names: [] }; },
};
const answers = {
  status: () => ({ setUp: true, unlocked: true, organisations: true, username: "sam", mailDomain: "example.com", settings: {}, account: { username: "sam" } }),
  files: async ({ action }) => {
    if (action.do !== "list" && action.do !== "uploads") {
      device.asked.push(action);
      if (device.held) await device.held;
    }
    const f = device.more[action.do] ?? doing[action.do];
    if (!f) throw `no such action: ${action.do}`;
    return f(action);
  },
  org: ({ action }) => (action.do === "spaces" ? { current: null, spaces: [{ id: null, title: "sam", sections: ["files"] }, { id: "b1", title: "ourfamily", kind: "family", sections: ["files"], adds: true }] } : null),
  leave: (said) => { device.left.push(said); },
  lock: () => { device.left.push("locked"); },
};
window.__TAURI__ = { core: { invoke: async (command, args) => answers[command]?.(args) ?? null, convertFileSrc: (p, s) => `/${s}/` }, event: { listen: async () => () => {} } };
// the device answers nothing until it is let go
const hold = () => { let go; device.held = new Promise((d) => { go = d; }); return () => { device.held = null; go(); }; };
const waits = () => document.querySelector(".fs-foot:not([hidden])") !== null;

const row = (id) => document.querySelector(`.fs-body [data-id="${CSS.escape(id)}"]`);
const names = () => all(".fs-body [data-id]").map((r) => r.dataset.id);
const picked = () => all(".fs-body [data-id].on").map((r) => r.dataset.id);
const click = (id, more = {}) => row(id).dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, ...more }));
const key = (k, more = {}) => (document.activeElement?.closest(".fs") ? document.activeElement : document.querySelector(".fs-body")).dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true, ...more }));
const pointer = (at, kind, x, y, more = {}) => at.dispatchEvent(new PointerEvent(`pointer${kind}`, { bubbles: true, cancelable: true, button: 0, pointerId: 1, pointerType: "mouse", clientX: x, clientY: y, ...more }));
const mid = (e) => { const r = e.getBoundingClientRect(); return [r.left + Math.min(120, r.width / 2), r.top + r.height / 2]; };
async function rename(id, to) {
  click(id); key("F2");
  await until("the name's field", () => document.querySelector(".fs-name"));
  const f = document.querySelector(".fs-name");
  f.value = to;
  f.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
}
async function carry(id, into) {
  const [x, y] = mid(row(id)), [a, b] = mid(row(into));
  pointer(row(id), "down", x, y);
  pointer(window, "move", x + 20, y);
  pointer(window, "move", a, b);
  pointer(window, "up", a, b);
  await frame();
}
async function fresh(things, folders = []) {
  const { go } = await import("/app.js");
  device.things = things.map((name, i) => ({ name, size: 10 + i, time: now - i }));
  device.folders = folders;
  device.held = null; device.asked = []; device.left = []; device.more = {};
  go("home"); go("files");
  window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["files"] } }));
  const top = new Set([...things, ...folders].map((n) => n.split("/")[0]));
  await until("the files", () => names().length === top.size && names().every((n) => top.has(n)));
}

// files that come in one after the other beside ten thousand
async function comeIn(look) {
  const many = Array.from({ length: 10_000 }, (_, i) => `f${String(i).padStart(5, "0")}.txt`);
  await fresh(many);
  document.querySelector(`.fs-act[aria-label=${look}]`).click();
  let step = 0, big = 0;
  const size = 1000, coming = Array.from({ length: 300 }, (_, i) => `g${String(i).padStart(3, "0")}.txt`);
  // one large file all along, and small ones that are in at the next look
  const view = () => {
    step++; big = Math.min(size, big + 10);
    for (const n of coming.splice(0, 5)) { device.things.push({ name: n, size: 5, time: now }); view.done++; }
    const items = [{ id: 1, name: "f00005b.txt", size, sent: big, state: "sending" }, ...coming.map((name, i) => ({ id: 1000 - coming.length + i, name, size: 5, sent: 0, state: "waiting" }))];
    return { active: true, paused: view.paused, count: 301, done: view.done, total: size + 1500, sent: big, left: null, asks: 0, items };
  };
  view.done = 0; view.paused = false;
  Object.assign(device.more, { uploads: view, pick: view, pause: ({ on }) => { view.paused = on; return view(); } });
  await until("every row", () => all(".fs-body [data-id]").length === 10_000);
  const store = await import("/screens/files/store.js");
  const rows = [row("f00000.txt"), row("f05000.txt"), row("f09999.txt")];
  store.upload({ do: "pick", to: "", folders: false });
  await until("on its way", () => row("f00005b.txt")?.querySelector("[role=progressbar]"));
  // pressed, and three looks later let go: it is still what is clicked
  const mine = row("f00003.txt"), pause = () => document.querySelector(".fs-sending [aria-label=Pause]");
  const button = pause(), from = step;
  for (const at of [mine, button]) {
    const [x, y] = mid(at), begun = step;
    at.focus?.({ preventScroll: true });
    pointer(at, "down", x, y, { buttons: 1 });
    await until("looks", () => step >= begun + 3);
    check("what is pressed is still there", at.isConnected);
    pointer(at, "up", x, y); at.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
    await frame();
  }
  check("the click picked it", picked().join() === "f00003.txt", picked());
  await until("paused", () => view.paused);
  let worst = 0;
  for (let i = 0, last = performance.now(); i < 200; i++) { await new Promise((d) => setTimeout(d, 0)); const t = performance.now(); worst = Math.max(worst, t - last); last = t; if (step > from + 12) break; await frame(); last = performance.now(); }
  await until("more came in", () => device.things.length > 10_040 && step > from + 12);
  // the grid lays its cards out anew, in lines: the same cards
  if (look === "Grid") await until("every card is back", () => rows.every((r) => r.isConnected));
  check("no row is made again", rows.every((r, i) => r.isConnected && r === row(["f00000.txt", "f05000.txt", "f09999.txt"][i])), [all(".fs-body").length, all(".fs-body [data-id=\"f00000.txt\"]").length, all(".fs-body [data-id]").length]);
  const bar = () => Number(row("f00005b.txt").querySelector("[role=progressbar]").ariaValueNow);
  check("its line goes on", bar() > 5, bar());
  said[`a look at uploads over 10000 files, ${look}, ms`] = Math.round(worst);
  check(`the page is held no longer than 200 ms, ${look}: ${Math.round(worst)}`, worst < 200);
  check("leaving asks: more is to come in", store.holds() && device.left.at(-1)?.holds === true, device.left);
  device.more.uploads = () => ({ active: false, paused: false, count: 301, done: 301, total: 2500, sent: 2500, left: null, asks: 0, items: [] });
  await until("all in", () => !store.holds() && document.querySelector(".fs-sending").hidden);
  check("nothing is held then", device.left.at(-1).holds === false);
}

const tests = {
  async "a file renamed to a taken name is picked under the name it got"() {
    await fresh(["a.txt", "b.txt"]);
    const go = hold();
    await rename("b.txt", "a.txt");
    await frame();
    check("shown at once under its own name", names().join() === "a (2).txt,a.txt", names());
    check("and picked", picked().join() === "a (2).txt", picked());
    go(); await until("answered", () => device.things.some((t) => t.name === "a (2).txt")); await frame(); await frame();
    check("still picked", picked().join() === "a (2).txt", picked());
    key("Delete"); await until("deleted", () => device.things.length === 1);
    check("the file that stays is the other", device.things[0].name === "a.txt" && device.things[0].size === 10, device.things);
  },
  // another device made "a (2).txt" since the list was read
  async "what the device names otherwise is followed, in what waits too"() {
    await fresh(["a.txt", "b.txt"]);
    device.things.push({ name: "a (2).txt", size: 99, time: now });
    const go = hold();
    await rename("b.txt", "a.txt");
    await frame();
    key("Delete"); await frame();
    go(); await until("both done", () => device.asked.length === 2 && device.things.length === 2); await frame();
    check("the renamed one went, not the other device's", device.things.map((t) => t.size).sort().join() === "10,99", device.things);
    await fresh(["a.txt", "b.txt"]);
    device.things.push({ name: "a (2).txt", size: 99, time: now });
    await rename("b.txt", "a.txt");
    await until("the new name", () => names().includes("a (3).txt")); await frame();
    check("the pick is on the name it got", picked().join() === "a (3).txt", picked());
  },
  async "moved onto a taken name, no two rows share one"() {
    await fresh(["a.txt", "In/a.txt", "In/sub/x.txt", "sub/y.txt"]);
    const { go } = await import("/app.js");
    const let_go = hold();
    click("a.txt"); click("sub", { ctrlKey: true });
    await carry("a.txt", "In");
    go("files", { folder: "In" }); await frame();
    check("each under a name of its own", names().slice().sort().join() === "In/a (2).txt,In/a.txt,In/sub,In/sub (2)", names());
    let_go(); await until("moved", () => device.things.some((t) => t.name === "In/a (2).txt")); await frame(); await frame();
    check("as the device has it", names().slice().sort().join() === "In/a (2).txt,In/a.txt,In/sub,In/sub (2)", names());
  },
  async "a move has an Undo"() {
    for (const early of [true, false]) {
      await fresh(["a.txt", "b.txt", "In/a.txt", "sub/y.txt"]);
      const go = hold();
      click("a.txt"); click("sub", { ctrlKey: true });
      await carry("a.txt", "In");
      check("said, with Undo", /2 moved/.test(document.querySelector(".fs-foot")?.textContent) && waits(), document.querySelector(".fs-foot")?.textContent);
      if (!early) { go(); await until("moved", () => device.things.some((t) => t.name === "In/a (2).txt")); await frame(); }
      document.querySelector(".fs-foot button").click(); await frame();
      check("back at once", names().slice().sort().join() === "In,a.txt,b.txt,sub", names());
      if (early) go();
      await until("moved back", () => device.asked.length === 2 && device.things.some((t) => t.name === "a.txt")); await frame();
      check("all where it was", device.things.map((t) => t.name).sort().join() === "In/a.txt,a.txt,b.txt,sub/y.txt", device.things.map((t) => t.name));
      check("and its own bytes", device.things.find((t) => t.name === "a.txt").size === 10);
    }
  },
  async "leaving waits for what the device has not answered, then asks"() {
    await fresh(["a.txt", "b.txt"]);
    let go = hold();
    click("a.txt"); key("Delete"); await frame();
    check("the app is told that something is held", device.left.at(-1)?.holds === true, device.left);
    window.dispatchEvent(new CustomEvent("commonty-ending"));
    await frame();
    check("not handed over while it waits", !device.left.some((l) => l.go === "sent"), device.left);
    go(); await until("handed over", () => device.left.some((l) => l.go === "sent"));
    check("nothing is held then", device.left.find((l) => l.go === "sent").holds === false && device.things.length === 1, device.left);
    // the device does not answer: the person is asked
    go = hold();
    click("b.txt"); key("Delete"); await frame();
    window.dispatchEvent(new CustomEvent("commonty-leaving", { detail: "quit" }));
    await until("the question", () => document.querySelector(".c-popup"));
    check("it says what waits", /not done/.test(document.querySelector(".c-popup").textContent), document.querySelector(".c-popup").textContent);
    check("nothing left yet", !device.left.some((l) => l.go === "quit"));
    document.querySelector(".c-popup .x, .c-popup [aria-label=Close]")?.click();
    go(); await until("done", () => device.things.length === 0);
  },
  async "ten thousand picked are deleted and moved without a wait"() {
    const many = Array.from({ length: 10_000 }, (_, i) => `f${String(i).padStart(5, "0")}.txt`);
    await fresh(many, ["In/"]);
    const took = async (what, f) => {
      const t = performance.now(); f(); const ms = Math.round(performance.now() - t);
      said[`${what} 10000, ms`] = ms; check(`${what}: ${ms} ms`, ms < 700);
      await frame();
    };
    const go = hold();
    await took("deleting", () => { key("a", { ctrlKey: true }); key("Delete"); });
    check("all gone", names().length === 0, names().length);
    await took("undoing", () => document.querySelector(".fs-foot button").click());
    check("all back", names().length > 0);
    const store = await import("/screens/files/store.js");
    await took("moving", () => store.move(store.list().things, "In"));
    check("one folder left", names().join() === "In", names().length);
    go(); await until("done", () => device.asked.length === 3 && !store.holds());
  },
  async "ten thousand files stay as they are while others come in"() {
    for (const look of ["List", "Grid"]) await comeIn(look);
    document.querySelector(".fs-act[aria-label=List]").click();
  },
  async "a finger held on a row picks it, also while files come in, and another finger changes nothing"() {
    const many = Array.from({ length: 300 }, (_, i) => `f${String(i).padStart(3, "0")}.txt`);
    await fresh(["In/x.txt", ...many]);
    const store = await import("/screens/files/store.js");
    let n = 0;
    const view = () => { n++; device.things.push({ name: `g${n}.txt`, size: 5, time: now }); return { active: true, paused: false, count: 500, done: n, total: 2500, sent: n * 5, left: null, asks: 0, items: [{ id: n, name: `g${n + 1}.txt`, size: 5, sent: 0, state: "sending" }] }; };
    Object.assign(device.more, { uploads: view, pick: view });
    store.upload({ do: "pick", to: "", folders: false });
    const one = { pointerId: 11, pointerType: "touch", isPrimary: true, buttons: 1 }, two = { ...one, pointerId: 12, isPrimary: false };
    const at = row("f002.txt"), [x, y] = mid(at);
    pointer(at, "down", x, y, one);
    const begun = n;
    // the other comes and goes, and slides, on another row
    const other = row("f006.txt"), [a, b] = mid(other);
    pointer(other, "down", a, b, two); pointer(other, "move", a, b + 60, two); pointer(other, "up", a, b + 60, two);
    await until("held", () => picked().length);
    check("the held one alone", picked().join() === "f002.txt", picked());
    await until("files came in meanwhile", () => n > begun + 2);
    check("its row is still there", at.isConnected);
    // carried by the first; the other's moves and lifting do not count
    const [c, d] = mid(row("In"));
    pointer(at, "move", x, y - 30, one); pointer(at, "move", c, d, one);
    pointer(other, "down", a, b, two); pointer(other, "move", a, b, two);
    check("it is over the folder", row("In").classList.contains("into") && all(".fs-ghost").length === 1);
    pointer(other, "up", a, b, two);
    check("still carried", all(".fs-ghost").length === 1 && !device.asked.some((q) => q.do === "move"), device.asked);
    pointer(at, "up", c, d, one);
    await until("moved", () => device.asked.some((q) => q.do === "move"));
    check("that one, into the folder", JSON.stringify(device.asked.at(-1)) === '{"do":"move","names":["f002.txt"],"to":"In"}', device.asked.at(-1));
    device.more.uploads = () => ({ active: false, paused: false, count: n, done: n, total: 5, sent: 5, left: null, asks: 0, items: [] });
    await until("all in", () => !store.holds());
    await until("what came in", () => row(`g${n}.txt`));
    check("nothing is held back once no finger is down", picked().length === 0, picked());
  },
  async "sharing asks first, with who reads it"() {
    await fresh(["In/a.txt", "b.txt"]);
    let tell;
    device.more.readers = () => new Promise((d) => { tell = d; });
    device.more.share = () => ({ active: false, count: 0, done: 0, items: [] });
    const begin = async () => {
      device.asked = [];
      click("In"); click("b.txt", { ctrlKey: true });
      row("b.txt").dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 300, clientY: 200 }));
      [...document.querySelectorAll(".c-menu button")].find((b) => b.textContent === "Share with ourfamily").click();
      await until("the question", () => document.querySelector(".c-popup") && tell);
    };
    const yes = () => document.querySelector(".c-popup .c-btn.primary"), text = () => document.querySelector(".c-popup").textContent;
    await begin();
    yes().click(); await frame();
    check("nothing is given before it is known who reads it", yes().disabled && !device.asked.some((a) => a.do === "share"));
    tell({ to: [{ name: "In", readers: ["sam", "ann"] }, { name: "b.txt", readers: ["sam", "ann", "ravi"] }] });
    await until("the readers", () => !yes().disabled);
    check("the space, each name and who", ["ourfamily", "In can be read by sam, ann", "b.txt can be read by sam, ann, ravi"].every((s) => text().includes(s)), text());
    document.querySelector(".c-popup .c-btn.quiet").click(); await frame();
    check("not given when it is let be", !device.asked.some((a) => a.do === "share") && !document.querySelector(".c-popup"));
    tell = null;
    await begin(); tell({ to: [{ name: "In", readers: ["sam"] }] });
    await until("the readers", () => !yes().disabled); yes().click();
    await until("given", () => device.asked.some((a) => a.do === "share"));
    check("what was picked, to that space", JSON.stringify(device.asked.at(-1)) === '{"do":"share","names":["In/","b.txt"],"space":"b1"}', device.asked.at(-1));
    await until("closed", () => !document.querySelector(".c-popup"));
  },
  async "every file of a paste is for the space that was open"() {
    const { pickSpace } = await import("/space.js");
    await fresh(["a.txt"]);
    let first;
    device.more.paste = () => (first ? {} : new Promise((d) => { first = d; }));
    const store = await import("/screens/files/store.js");
    const done = store.paste([new File(["1"], "1.txt"), new File(["2"], "2.txt")], "");
    await until("the first", () => first);
    check("held until it is in", store.holds());
    await pickSpace("b1"); first({});
    await done;
    check("both for one's own", device.asked.filter((a) => a.do === "paste").map((a) => a.space).join() === ",", device.asked);
    store.add({ do: "pick", to: "", folders: false });
    await until("picked", () => device.asked.some((a) => a.do === "pick"));
    check("what is added there is for that one", device.asked.at(-1).space === "b1", device.asked.at(-1));
    await pickSpace(null);
  },
  async "small pictures are asked for where the list stands, not where it was scrolled past"() {
    performance.setResourceTimingBufferSize(20_000);
    performance.clearResourceTimings();
    await fresh(Array.from({ length: 10_000 }, (_, i) => `p${String(i).padStart(5, "0")}.jpg`));
    const box = document.querySelector(".fs-body");
    for (let i = 0; i < 40; i++) { box.scrollTop += 3000; await frame(); }
    const view = box.getBoundingClientRect();
    const seen = () => all(".fs-body [data-id]").filter((r) => { const q = r.getBoundingClientRect(); return q.bottom > view.top && q.top < view.bottom; });
    const t = performance.now();
    await until("those in view", () => seen().length > 5 && seen().every((r) => r.querySelector("img")?.naturalWidth));
    const ms = Math.round(performance.now() - t), asked = performance.getEntriesByType("resource").filter((r) => r.name.includes("/ft/")).length;
    said["small pictures after scrolling by 2700 rows, ms"] = ms; said["small pictures asked for"] = asked;
    check(`no more than what stood in view: ${asked}`, asked < 150);
    check(`there within 2.5 s: ${ms}`, ms < 2500);
    check("and back at the top", (box.scrollTop = 0, true));
    await until("the first ones", () => row("p00000.jpg")?.querySelector("img")?.naturalWidth && !row("p00000.jpg").querySelector(".thumb .icon"));
  },
};

async function run() {
  await until("the app", () => document.querySelector(".home-page, .apps"));
  for (const [name, test] of Object.entries(tests)) {
    const before = bad.length;
    try { await test(); } catch (e) { bad.push(String(e?.stack ?? e)); }
    for (let i = before; i < bad.length; i++) bad[i] = `${name}: ${bad[i]}`;
  }
  said["Files' tests"] = Object.keys(tests).length;
}
addEventListener("error", (e) => bad.push(`error: ${e.message}`));
addEventListener("unhandledrejection", (e) => bad.push(`rejected: ${e.reason?.stack ?? e.reason}`));
addEventListener("load", () => run().catch((e) => bad.push(String(e?.stack ?? e))).then(() => fetch("/results", { method: "POST", body: JSON.stringify({ bad, said }) })));
