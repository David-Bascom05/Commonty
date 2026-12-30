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
// in frames, and saying where it is, as lists-test.js does
async function until(what, ready) {
  for (let frames = 0; !ready(); frames++) {
    if (frames % 60 === 0) console.log(`AT ${what}, frame ${frames}`);
    if (frames === 1200) throw new Error(`never: ${what}`);
    await frame();
  }
}

// the device: names as app/device/src/files.rs makes them
const device = { things: [], folders: [], held: null, asked: [], left: [], more: {}, photos: [], films: [], songs: [], changed: [] };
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
  list: () => ({ token: "t", things: device.things.map((t) => ({ ...t })), folders: [...device.folders], arranges: true, apps: [], stars: [...(device.stars ?? [])] }),
  newFolder: ({ name }) => { const made = named(`${name}/`); device.folders.push(made); return { name: made }; },
  newSheet: ({ name }) => { const made = named(name); device.things.push({ name: made, size: 1500, time: 1 }); return { name: made, names: [made] }; },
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
  copy: ({ names, to }) => ({ names: names.flatMap((n) => {
    const made = named((to ? `${to}/` : "") + last(n));
    device.things.push(...device.things.filter((t) => has(t.name, n)).map((t) => ({ ...t, name: made + t.name.slice(n.length) })));
    return [made];
  }) }),
  search: () => ({ hits: [], more: false, left: 0 }),
  putBack: ({ items, folders }) => { device.things.push(...items); device.folders.push(...folders); return { names: [] }; },
};
const answers = {
  status: () => ({ setUp: true, unlocked: true, organisations: true, username: "sam", mailDomain: "example.com", settings: {}, account: { username: "sam" }, apps: ["dictation"] }),
  // the recorder's bar asks every second whether one is recorded (`level`): not what Files asked
  dictation: ({ action }) => {
    if (action.do !== "transcribe") return { recording: null };
    device.asked.push(action);
    return { name: `${action.path}.transcript.vtt` };
  },
  files: async ({ action }) => {
    if (action.do !== "list" && action.do !== "uploads") {
      device.asked.push(action);
      if (device.held) await device.held;
    }
    const f = device.more[action.do] ?? doing[action.do];
    if (!f) throw `no such action: ${action.do}`;
    return f(action);
  },
  org: ({ action }) => (action.do === "spaces" ? { current: null, spaces: [{ id: null, title: "sam", sections: ["files"] }, { id: "b1", title: "ourfamily", kind: "family", sections: ["files"], adds: true }, { id: "b2", title: "acme", kind: "work", sections: ["files"], adds: false }] } : null),
  set_setting: ({ name, value }) => ({ [name]: value }),
  here: ({ action: a }) => {
    const is = (t) => a.things.some((x) => x.id === t.id);
    if (a.do === "keep") device.kept = [...(device.kept ?? []).filter((t) => !is(t)), ...a.things.map((t) => ({ ...t, files: 1, bytes: 5, have: 5, gone: false }))];
    if (a.do === "letGo") device.kept = device.kept.filter((t) => !is(t));
    return { things: device.kept ?? [], lately: 0, waits: { why: "nothing" }, busy: false };
  },
  movies: ({ action }) => (action.do === "named" ? device.films : { ok: true }),
  music: ({ action }) => (action.do === "named" ? device.songs : { ok: true }),
  photos: ({ action }) => {
    if (action.do === "named") return device.photos;
    if (action.do === "session") return { token: "t" };
    if (action.do === "details") return { name: "lake.jpg", taken: now, width: 40, height: 30, caption: "At the lake" };
    device.changed.push(action.do);
    return {};
  },
  leave: (said) => { device.left.push(said); },
  lock: () => { device.left.push("locked"); },
};
window.__TAURI__ = { core: { invoke: async (command, args) => answers[command]?.(args) ?? null, convertFileSrc: (p, s) => `/${s}/` }, event: { listen: async () => () => {} } };
// the device answers nothing until it is let go
const hold = () => { let go; device.held = new Promise((d) => { go = d; }); return () => { device.held = null; go(); }; };
const waits = () => document.querySelector(".fs-foot:not([hidden])") !== null;

// a row in a shared space is known by its item's id and its name
const nameIn = (r) => r.dataset.id.replace(/^[0-9a-f]{64}\//, "");
const row = (id) => document.querySelector(`.fs-body [data-id="${CSS.escape(id)}"]`) ?? all(".fs-body [data-id]").find((r) => nameIn(r) === id);
const names = () => all(".fs-body [data-id]").map(nameIn);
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

const tests = {
  async "a file renamed while it is open has its new name in the bar, and no other file has"() {
    await fresh(["In/lease.pdf", "In/note.bin"]);
    const { go } = await import("/app.js"), bar = () => document.querySelector(".fv-bar .name").textContent;
    let asked = null;
    answers.open_pdf = () => 7;
    // as a save answers (app/tauri/src/pdf.rs)
    answers.pdf = ({ action }) => (action.do === "info" ? new Promise((d) => { asked = () => d({ locked: true, named: "Home/lease 2027.pdf" }); }) : null);
    const among = [{ name: "In/lease.pdf" }, { name: "In/note.bin" }];
    go("file", { name: "In/lease.pdf", among });
    await until("the PDF is asked for", () => asked);
    check("as it was opened", bar() === "lease.pdf", bar());
    asked();
    await until("the answer", () => document.querySelector(".pdfv-locked"));
    check("its new name", bar() === "lease 2027.pdf", bar());
    check("known by it from here on", among[0].name === "Home/lease 2027.pdf", among);
    // an answer that comes once another file is open
    asked = null;
    go("file", { name: "Home/lease 2027.pdf", among });
    await until("asked again", () => asked);
    document.querySelector(".fv-bar .next").click();
    asked();
    await frame(); await frame();
    check("the other file keeps its own", bar() === "note.bin", bar());
    delete answers.open_pdf; delete answers.pdf;
    go("files");
  },
  // before anything is done that Undo is offered for: it has the same place
  async "a file is found by what is in it, with the line, after those found by name"() {
    await fresh(["b.txt", "lake.txt", "a.txt"]);
    const { go } = await import("/app.js");
    const line = (name, line, more = {}) => ({ name, size: 1, time: now, line, number: 1, page: null, sheet: null, row: null, ...more });
    let left = 1;
    device.more.search = ({ query }) => ({ hits: query === "lake" ? [line("a.txt", "Out on the lake <b>today</b>", { page: 3 }), line("lake.txt", "The Lake")] : [], more: false, left });
    go("files", { view: "search", query: "lake" });
    await until("the line", () => names().length === 2);
    check("by name first", names().join() === "lake.txt,a.txt", names());
    check("the line and its page, as text", row("a.txt").querySelector(".found-line").textContent === "Page 3Out on the lake <b>today</b>" && row("a.txt").querySelectorAll(".found-line b").length === 1, row("a.txt").innerHTML);
    check("a row is as high as the list gives it", row("a.txt").offsetHeight >= 60, row("a.txt").offsetHeight);
    check("what is not read yet is said", document.querySelector(".fs-foot").textContent === "1 file not read yet", document.querySelector(".fs-foot").textContent);
    left = 0;
    await until("asked again, and all is read", () => document.querySelector(".fs-foot").hidden);
    // nothing of one search stays for the next
    const field = document.querySelector("c-header .search input"), type = (t) => { field.value = t; field.dispatchEvent(new Event("input", { bubbles: true })); };
    type("lakes");
    check("a line without the word goes at once", names().length === 0, names());
    await until("nothing", () => document.querySelector(".fs-none"));
    // a search the device gave up for a newer one is asked again
    let given = 0;
    device.more.search = () => (given++ ? { hits: [line("b.txt", "xyz")], more: false, left: 0 } : { old: true });
    type("xyz");
    await until("asked again", () => names().join() === "b.txt");
    go("files");
    await until("all of them", () => names().length === 3);
    check("no lines but in a search", !document.querySelector(".found-line"));
  },
  "where the device stores no folders or new names, none are offered, and files still come in and go": async () => {
    await fresh(["In/a.txt", "b.txt"]);
    const list = doing.list;
    doing.list = () => ({ ...list(), arranges: false });
    const menu = () => [...(all(".c-menu").pop()?.querySelectorAll("button") ?? [])].map((b) => b.textContent); // the newest
    try {
      window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["files"] } }));
      const store = await import("/screens/files/store.js");
      await until("the device's new list", () => store.list()?.arranges === false);
      await frame();
      click("b.txt"); key("F2");
      await until("the file is chosen", () => document.querySelector(".fs-top [aria-label=Delete]"));
      const there = [".fs-name", ".fs-top [aria-label=Move]", ".fs-top [aria-label=Delete]"].map((q) => Boolean(document.querySelector(q)));
      check("a name's field, Move and Delete", there.join() === "false,false,true", there);
      check("the top's words", !document.querySelector(".fs-top").textContent.includes("null"), document.querySelector(".fs-top").textContent);
      await carry("b.txt", "In");
      check("nothing is asked of the device", !device.asked.length, device.asked);
      row("b.txt").dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 300, clientY: 200 }));
      await until("the menu", () => menu().length);
      check("a file's menu", menu().join() === "Open,Keep on this device,Download,Star,Share with ourfamily,Make a copy,Delete", menu());
      document.querySelector(".fs c-sidebar c-button button").click();
      await until("the New menu", () => menu().includes("Upload files"));
      check("the New menu", menu().join() === "Spreadsheet,Upload files,Upload a folder", menu());
      window.dispatchEvent(new CustomEvent("commonty-drop", { detail: "dropped" }));
      await until("the drop", () => device.asked.some((a) => a.do === "dropped"));
    } finally { doing.list = list; }
  },
  async "a recording can be transcribed from its menu, and no other file"() {
    await fresh(["call.m4a", "notes.txt"]);
    const menu = () => all(".c-menu").pop()?.querySelectorAll("button") ?? [];
    const open = async (name) => {
      const before = all(".c-menu").pop();
      row(name).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 300, clientY: 200 }));
      await until("the menu", () => menu().length && all(".c-menu").pop() !== before);
      return [...menu()];
    };
    check("notes", !(await open("notes.txt")).some((b) => b.textContent === "Transcribe"));
    (await open("call.m4a")).find((b) => b.textContent === "Transcribe").click();
    await until("the asking", () => device.asked.length);
    check("what is asked", JSON.stringify(device.asked) === '[{"do":"transcribe","path":"call.m4a"}]', device.asked);
  },
  async "the side list stands still from one entry to the next, and New with it"() {
    await fresh(["a.txt"]);
    const { go } = await import("/app.js");
    const entry = (label) => all(".fs c-sidebar button").find((b) => b.textContent.trim() === label);
    const at = () => ["My files", "Recent", "Starred", "Trash"].map((l) => Math.round(entry(l).getBoundingClientRect().top)).join();
    const was = at();
    for (const view of ["starred", "recent", "trash", "mine"]) {
      go("files", { view });
      await until(view, () => entry(view === "mine" ? "My files" : view[0].toUpperCase() + view.slice(1)).matches("[aria-selected=true], [aria-current], .on"));
      check(`the list under ${view}`, at() === was && !document.querySelector(".fs c-sidebar c-button button").disabled, [was, at()]);
    }
  },
  async "Move here is clear of Monty, with his hat too"() {
    await fresh(["a.txt", "In/b.txt"]);
    const { files } = await import("/screens/files/files.js"), root = document.documentElement;
    const had = root.className;
    try {
      files.pick(["a.txt"]);
      document.querySelector(".fs-top [aria-label=Move]").click();
      await until("the panel", () => document.querySelector(".fs-dirs"));
      for (const [hat, room] of [[false, 84], [true, 104]]) {
        root.classList.add("monty-out"); root.classList.toggle("monty-hat", hat);
        const b = document.querySelector(".fs-pane > c-button:last-child").getBoundingClientRect();
        check(hat ? "with his hat" : "without it", b.height > 0 && innerHeight - b.bottom >= room, innerHeight - b.bottom);
      }
    } finally { root.className = had; document.querySelector(".fs-pane header [aria-label=Close]").click(); }
  },
  async "New opens its menu though the page is drawn again meanwhile"() {
    await fresh(["a.txt"]);
    const { files } = await import("/screens/files/files.js");
    document.querySelector(".fs c-sidebar c-button button").click();
    files.look({ details: false });
    await until("the menu", () => document.querySelector(".c-menu"));
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  },
  async "a file is saved from where it is open, and says how far it is and why it is not"() {
    const { go } = await import("/app.js");
    await fresh(["model.blend"]);
    let down = { active: false, count: 0, done: 0, sent: 0, total: 0, missing: 0, failed: [] };
    const view = () => ({ active: false, paused: false, count: 0, done: 0, total: 0, sent: 0, left: null, asks: 0, items: [], down });
    Object.assign(device.more, { uploads: view,
      download: () => { down = { ...down, active: true, count: 1, sent: 2, total: 5 }; return view(); },
      downloadStop: () => { down = { ...down, active: false, missing: 0, failed: [] }; return view(); } });
    const box = () => document.querySelector(".fv-save"), stop = () => [...(box()?.querySelectorAll("button") ?? [])].find((b) => b.textContent.trim() === "Stop");
    const save = () => document.querySelector(".fv-bar [aria-label=Save]");
    try {
      go("file", { name: "model.blend", size: 5 });
      await until("the button", save);
      check("nothing said of it yet", box().textContent === "" && box().offsetHeight === 0, box().outerHTML);
      save().click();
      await until("how far it is", () => /Saving, 2 B of 5 B/.test(box().textContent));
      check("that very file", JSON.stringify(device.asked.find((a) => a.do === "download")) === JSON.stringify({ do: "download", names: ["model.blend"] }), device.asked);
      down = { ...down, active: false, missing: 1, failed: [{ name: "model.blend", why: "the disk is full" }] };
      await until("why it is not saved", () => box().textContent.includes("Not saved: the disk is full"));
      save().click();
      await until("tried again", stop);
      stop().click();
      await until("stopped", () => !stop() && !box().textContent.includes("Not saved"));
      go("files", {});
      await until("the list", () => row("model.blend"));
      (await import("/screens/files/files.js")).files.pick(["model.blend"]);
      const top = document.querySelector(".fs-top [aria-label=Download]");
      check("and from the list", Boolean(top));
      top.click();
      await until("the line", () => document.querySelector(".fs-line.out b")?.textContent === "0 of 1");
      down = { ...down, active: false, missing: 1, failed: [{ name: "model.blend", why: "the disk is full" }] };
      await until("told", () => document.querySelector(".fs-line .bad")?.textContent === "model.blend: the disk is full");
    } finally { device.more = {}; }
  },
  async "a star shows at once, and what has one is under Starred"() {
    await fresh(["a.txt", "b.txt", "In/c.txt"]);
    const { files } = await import("/screens/files/files.js"), { go } = await import("/app.js");
    device.more.star = ({ names }) => ({ names });
    const pick = async (id, label) => {
      files.pick([id]);
      row(id).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 300, clientY: 300 }));
      const b = () => all(".c-menu button").find((x) => x.textContent.trim() === label);
      await until(label, b); b().click();
    };
    try {
      const go_ = hold();
      await pick("a.txt", "Star");
      check("shown before the device answers", Boolean(row("a.txt").querySelector(".star")) && !row("b.txt").querySelector(".star"));
      device.stars = ["a.txt", "In/"];
      go_(); await until("done", () => device.asked.length === 1 && !waits());
      check("asked once", JSON.stringify(device.asked[0]) === JSON.stringify({ do: "star", names: ["a.txt"], on: true }), device.asked);
      window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["files"] } }));
      await until("another device's too", () => row("In").querySelector(".star"));
      go("files", { view: "starred" });
      await until("both under Starred", () => names().join() === "In,a.txt");
      await pick("a.txt", "Unstar");
      device.stars = ["In/"];
      await until("gone from there", () => names().join() === "In");
    } finally { device.more = {}; delete device.stars; }
  },
  async "a spreadsheet is made under the name typed, and opened"() {
    await fresh(["New spreadsheet.xlsx", "In/b.txt"]);
    const menu = () => all(".c-menu button"), field = () => document.querySelector(".fs-name");
    const asks = async () => {
      document.querySelector(".fs c-sidebar c-button button").click();
      await until("the New menu", () => menu().some((b) => b.textContent === "Spreadsheet"));
      menu().find((b) => b.textContent === "Spreadsheet").click();
      await until("its name", field);
      await frame();
    };
    const press = (k) => field().dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true }));
    await asks();
    check("a name nothing has, its ending not picked", field().value === "New spreadsheet (2).xlsx" && field().value.slice(field().selectionStart, field().selectionEnd) === "New spreadsheet (2)", field().value);
    press("Escape");
    await until("given up", () => !field());
    check("nothing is made", !device.asked.length && names().length === 2, device.asked);
    // left without Enter it is made, and the list stays
    await asks(); field().value = "Plan"; field().blur();
    await until("made", () => device.asked.length === 1 && !waits());
    await frame();
    check("under that name, with its ending", JSON.stringify(device.asked[0]) === JSON.stringify({ do: "newSheet", name: "Plan.xlsx" }) && names().includes("Plan.xlsx") && picked().join() === "Plan.xlsx", [device.asked, names()]);
    // another device had the name first
    await asks(); field().value = "Year.xlsx"; device.things.push({ name: "Year.xlsx", size: 1, time: 1 });
    press("Enter");
    await until("opened by the name it got", () => document.querySelector(".fv-bar")?.textContent.includes("Year (2).xlsx"));
  },
  async "a copy is there at once, beside what is there, and an earlier version is put back"() {
    await fresh(["a.txt", "In/b.txt"]);
    const { files } = await import("/screens/files/files.js");
    const key = (k) => document.querySelector(".fs-body").dispatchEvent(new KeyboardEvent("keydown", { key: k, ctrlKey: true, bubbles: true }));
    const go = hold();
    files.pick(["a.txt", "In"]);
    key("c"); key("v");
    check("shown before the device answers", names().slice().sort().join() === "In,In (2),a (2).txt,a.txt", names());
    go(); await until("done", () => device.asked.length === 1 && !waits());
    check("asked once", JSON.stringify(device.asked[0]) === JSON.stringify({ do: "copy", names: ["In/", "a.txt"], to: "" }) || JSON.stringify(device.asked[0]) === JSON.stringify({ do: "copy", names: ["a.txt", "In/"], to: "" }), device.asked);
    check("as the device has it", device.things.map((t) => t.name).sort().join() === "In (2)/b.txt,In/b.txt,a (2).txt,a.txt" && names().length === 4, names());
    Object.assign(device.more, { versions: () => [{ version: "1.9", size: 5, time: now, device: "laptop" }, { version: "1.2", size: 3, time: now - 9e4, device: "phone" }], restore: () => ({ names: ["a.txt"] }) });
    files.pick(["a.txt"]); files.look({ details: true });
    await until("the versions", () => all(".fs-past button").length === 1);
    all(".fs-past button")[0].click();
    await until("put back", () => device.asked.some((a) => a.do === "restore"));
    check("the one asked for", device.asked.find((a) => a.do === "restore").version === "1.2", device.asked);
    files.look({ details: false }); device.more = {};
  },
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
  async "Monty points at the header's search in Files, and a click on it is a click on the control"() {
    const { go } = await import("/app.js");
    const { findControl } = await import("/kit/monty.js");
    const box = () => findControl(document, "files.search");
    const clicked = [], hear = (e) => clicked.push(e.target.closest("[data-monty]")?.dataset.monty);
    await fresh(["a.txt"]);
    document.addEventListener("click", hear);
    try {
      for (const [screen, params] of [["files", {}], ["files", { folder: "Work" }], ["file", { name: "a.txt" }]]) {
        go(screen, params);
        const r = box()?.getBoundingClientRect();
        check(`${screen}: it is the header's box`, box()?.matches("c-header .search") && r.width > 100 && r.height > 20);
        for (const x of [r.left + 20, r.left + r.width / 2]) {
          const at = document.elementFromPoint(x, r.top + r.height / 2);
          clicked.length = 0;
          at.click();
          check(`${screen}: a click in it counts`, clicked.length > 0 && clicked.every((id) => id === "files.search"), clicked);
        }
      }
      for (const screen of ["home", "whatsNew", "locked"]) {
        go(screen);
        check(`${screen}: no mark`, box() === null);
        go("files");
        check(`back from ${screen}`, box() !== null);
      }
    } finally { document.removeEventListener("click", hear); }
  },
  async "search finds at each letter, on the same page, and Enter opens the first"() {
    const many = Array.from({ length: 10_000 }, (_, i) => `f${String(i).padStart(5, "0")}.txt`);
    await fresh(["Lake house/porch.txt", "Lake house/steps.bin", "lake.txt", ...many]);
    const { here } = await import("/app.js");
    const field = document.querySelector("c-header .search input"), page = document.querySelector(".fs");
    let worst = 0;
    const letter = (t) => { field.value = t; field.dispatchEvent(new Event("input", { bubbles: true })); };
    // until its list stands there, laid out
    const type = async (t) => { const at = performance.now(); letter(t); await drawnFor(t.trim()); document.body.getBoundingClientRect(); worst = Math.max(worst, performance.now() - at); };
    const same = () => document.querySelector(".fs") === page && document.activeElement === field && field.isConnected;
    field.focus();
    for (const t of ["f", "f0", "f00", "f000", "f0004", "f00042"]) await type(t);
    check("found", names().join() === "f00042.txt", names().slice(0, 5));
    for (const t of ["l", "la", "lak"]) await type(t);
    const kept = row("lake.txt");
    await type("lake");
    // a folder's name finds what is in it
    check("a folder's files too", names().slice().sort().join() === "Lake house/porch.txt,Lake house/steps.bin,lake.txt", names());
    check("what is found again stays", row("lake.txt") === kept);
    check("the field keeps its focus, on the same page", same());
    await type("nothing has this name");
    // once the device has looked inside the files too
    await until("that nothing is found", () => document.querySelector(".fs-none"));
    check("it says so", document.querySelector(".fs-none b")?.textContent === "Nothing found", document.querySelector(".fs-body").textContent.slice(0, 80));
    const enter = () => field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await type("");
    await until("emptied, all is back", () => names().length === 10_002);
    check("still the same page", same());
    letter("steps");
    enter(); // before the list has followed
    check("Enter opens the first", here() === "file" && document.querySelector(".fv-bar .name").textContent === "steps.bin", here());
    // one that cannot be shown says what it is and how large
    await until("it is open", () => document.querySelector(".fv-other"));
    check("what it is, and how large", /, 11 B$/.test(document.querySelector(".fv-other > b + span").textContent), document.querySelector(".fv-stage").innerHTML.slice(0, 600));
    document.querySelector(".fv-bar [aria-label=Back]").click();
    check("back to what was found", names().join() === "Lake house/steps.bin" && document.querySelector("c-header .search input").value === "steps", names());
    // from an open file too, letter by letter, in the field as it then is
    const { go } = await import("/app.js");
    const now = () => document.querySelector("c-header .search input");
    go("file", { name: "lake.txt" });
    now().focus();
    for (const c of "steps ") { const f = now(); f.setRangeText(c, f.value.length, f.value.length, "end"); f.dispatchEvent(new Event("input", { bubbles: true })); check(`"${c}" typed over an open file`, here() === "files" && document.activeElement === now() && now().selectionStart === now().value.length, now().value); }
    await drawnFor("steps");
    check("found from an open file", now().value === "steps " && names().join() === "Lake house/steps.bin", names());
    // with something in it not saved, a letter asks first and takes nothing
    go("file", { name: "lake.txt" });
    const { file } = await import("/screens/files/view.js"), had = now();
    file.unsaved = () => true;
    had.focus(); had.value = "steps"; had.dispatchEvent(new Event("input", { bubbles: true }));
    await until("the question", () => document.querySelector(".c-popup"));
    check("the file stays open while it is asked", here() === "file" && now() === had && had.value === "steps" && document.querySelector(".c-popup h2").textContent === "Discard your changes?", here());
    [...document.querySelectorAll(".c-popup-foot button")].find((b) => b.textContent === "Discard").click();
    await until("found once they are let go", () => here() === "files" && names().join() === "Lake house/steps.bin");
    go("file", { name: "lake.txt" }); go("home");
    now().value = "x"; now().dispatchEvent(new Event("input", { bubbles: true }));
    check("a file that was left hears no more", here() === "home", here());
    said["a letter typed over 10000 files, ms"] = Math.round(worst);
    check(`the page hangs at a letter: ${Math.round(worst)} ms`, worst < 2000); // this is for a hang alone
  },
  async "a file of any kind can be read once it is open, or says what it is"() {
    const { go } = await import("/app.js");
    const { kindOf } = await import("/shared/file/kinds.js");
    const kinds = ["model.blend", "letter.eml", "paper.pdf", "lake.jpg", "swim.mp4", "song.mp3", "plan.md", "run.py", "notes.txt"];
    const rgb = (c) => { const [r, g, b, a = 1] = c.match(/[\d.]+/g).map(Number); return { a, l: [r, g, b].map((v) => (v /= 255) <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4).reduce((t, v, i) => t + v * [.2126, .7152, .0722][i], 0) }; };
    const ground = (e) => { for (; e; e = e.parentElement) { const c = rgb(getComputedStyle(e).backgroundColor); if (c.a === 1) return c.l; } return 1; };
    answers.open_thing = ({ name }) => ({ name, size: 5, text: /\.(md|py|txt)$/.test(name) ? "words" : null });
    await fresh(kinds);
    for (const t of device.things) t.size = 5;
    // the first was asked for and not saved: that is read there too
    device.more.uploads = () => ({ active: false, paused: false, count: 0, done: 0, total: 0, sent: 0, left: null, asks: 0, items: [], down: { active: false, count: 1, done: 0, sent: 0, total: 5, missing: 1, failed: [{ name: "model.blend", why: "the disk is full" }] } });
    window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["files"] } }));
    await until("their sizes", () => all(".fs-body [data-id]").every((r) => r.textContent.includes("5 B")));
    try {
      for (const name of kinds) {
        go("file", { name }); // as from the search over every app, which says no size
        const words = () => all(".fv-stage *").filter((e) => [...e.childNodes].some((n) => n.nodeType === 3 && n.data.trim()) && e.getClientRects().length);
        if (name === "model.blend") await until("why it is not saved", () => document.querySelector(".fv-save .bad"));
        await until(`${name} open`, () => words().length || document.querySelector(".fv-stage :is(img, video, audio)"));
        for (const e of words()) {
          const [a, b] = [rgb(getComputedStyle(e).color).l, ground(e)].sort((x, y) => y - x), contrast = (a + .05) / (b + .05);
          check(`${name}: "${e.textContent.slice(0, 20)}" can be read`, contrast >= 4.5, contrast.toFixed(1));
        }
        // the bytes here are no sound: that is what it is and its size, not the page's own words for it
        if (name === "song.mp3") await until("the sound that cannot play", () => document.querySelector(".fv-other"));
        if (document.querySelector(".fv-other")) check(`${name}: its size`, /, 5 B$/.test(document.querySelector(".fv-other > b + span").textContent), document.querySelector(".fv-other").textContent);
        check(`${name}: the stage is the viewer's own dark`, ground(document.querySelector(".fv-stage")) < .05, kindOf(name));
      }
    } finally { delete answers.open_thing; device.more = {}; }
  },
  async "ten thousand files stay as they are while others come in"() {
    const many = Array.from({ length: 10_000 }, (_, i) => `f${String(i).padStart(5, "0")}.txt`);
    await fresh(many);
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
    const button = pause(), from = step, had = device.things.length;
    // rows made from here on: what a look costs, on any machine
    let made = 0;
    const making = new MutationObserver((l) => { for (const m of l) for (const n of m.addedNodes) if (n.nodeType === 1) made += n.matches("[data-id]") ? 1 : n.querySelectorAll("[data-id]").length; });
    making.observe(document.querySelector(".fs-body"), { childList: true, subtree: true });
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
    check("no row is made again", rows.every((r, i) => r.isConnected && r === row(["f00000.txt", "f05000.txt", "f09999.txt"][i])), [all(".fs-body").length, all(".fs-body [data-id=\"f00000.txt\"]").length, all(".fs-body [data-id]").length]);
    const bar = () => Number(row("f00005b.txt").querySelector("[role=progressbar]").ariaValueNow);
    check("its line goes on", bar() > 5, bar());
    said["a look at uploads over 10000 files, ms"] = Math.round(worst);
    making.disconnect();
    const came = device.things.length - had;
    said["rows made for the files that came in"] = `${made} for ${came}`;
    check(`a look makes the rows of what came in, not the list: ${made} for ${came}`, made > 0 && made <= 300 + 2 * came);
    check(`the page hangs at a look: ${Math.round(worst)} ms`, worst < 2000); // the count above is the limit; this is for a hang alone
    check("leaving asks: more is to come in", store.holds() && device.left.at(-1)?.holds === true, device.left);
    device.more.uploads = () => ({ active: false, paused: false, count: 301, done: 301, total: 2500, sent: 2500, left: null, asks: 0, items: [] });
    await until("all in", () => !store.holds() && document.querySelector(".fs-sending").hidden);
    check("nothing is held then", device.left.at(-1).holds === false);
    // no room: said once, in the line, with Resume; then what stayed out
    const line = document.querySelector(".fs-sending"), text = () => line.querySelector("b")?.textContent;
    const view2 = { active: true, paused: true, full: { of: "disk", name: "Films/film.mkv", need: 100e9, free: 20e9 }, count: 3, done: 1, total: 3, sent: 1, left: null, asks: 0, items: [] };
    device.more.uploads = () => view2;
    device.more.pause = ({ on }) => Object.assign(view2, { paused: on, full: null });
    await store.look();
    await until("it says so", () => /^Paused: film\.mkv is .+, this computer has .+ left$/.test(text()));
    check("Stop is there too", line.querySelector("[aria-label=Stop]"));
    line.querySelector("[aria-label=Resume]").click();
    await until("it goes on", () => text() === "1 of 3" && line.querySelector("[aria-label=Pause]"));
    // at its end, what stayed out is named until it was seen
    let out = { count: 103, names: [{ name: "In/trip/latest", what: "link" }, { name: "In/trip/empty", what: "empty" }, { name: "In/trip/pipe", what: "other" }] };
    device.more.uploads = () => ({ active: false, paused: false, count: 9, done: 9, total: 9, sent: 9, left: null, asks: 0, items: [], out });
    device.more.seen = () => { out = null; return device.more.uploads(); };
    await store.look();
    await until("what stayed out", () => text() === "103 not uploaded");
    const names = line.querySelector(".grow");
    check("by name, and why", names.textContent === "latest (link), empty (empty folder), pipe (not a file), and 100 more" && names.title.startsWith("In/trip/latest (link)\n"), [names.textContent, names.title]);
    line.querySelector("[aria-label=Close]").click();
    await until("closed", () => line.hidden);
  },
  async "small pictures are asked for where the list stands, not where it was scrolled past"() {
    performance.setResourceTimingBufferSize(20_000);
    performance.clearResourceTimings();
    await fresh(Array.from({ length: 10_000 }, (_, i) => `p${String(i).padStart(5, "0")}.jpg`));
    const box = document.querySelector(".fs-body");
    // (five frames at each place, as on a slow computer: time enough to ask for some)
    for (let i = 0; i < 40; i++) { box.scrollTop += 3000; for (let f = 0; f < 5; f++) await new Promise(requestAnimationFrame); }
    const view = box.getBoundingClientRect();
    // (by the parts in view: asking where each of the 10,000 rows is lays them all out, which was most of this wait)
    const inView = (l) => l.filter((r) => { const q = r.getBoundingClientRect(); return q.bottom > view.top && q.top < view.bottom; });
    const seen = () => inView(inView(all(".fs-body .rows-block")).flatMap((b) => [...b.querySelectorAll("[data-id]")]));
    const t = performance.now();
    await until("those in view", () => seen().length > 5 && seen().every((r) => r.querySelector("img")?.naturalWidth));
    const ms = Math.round(performance.now() - t), asked = performance.getEntriesByType("resource").filter((r) => r.name.includes("/ft/")).length;
    said["small pictures after scrolling by 2700 rows, ms"] = ms; said["small pictures asked for"] = asked;
    check(`no more than what stood in view: ${asked}`, asked < 120); // of 2700 rows scrolled past
    check("and back at the top", (box.scrollTop = 0, true));
    await until("the first ones", () => row("p00000.jpg")?.querySelector("img")?.naturalWidth && !row("p00000.jpg").querySelector(".thumb .icon"));
  },
};

// made-up photos, by the names the device gives them
tests["names stand in one order, also where no language is set"] = async () => {
  const { inOrder } = await import("/shared/file/kinds.js");
  const all = ["b.txt", "File 10", "a.txt", "File 9", "C.txt", "Éa.txt"], sorted = (c) => [...all].sort(c.compare).join();
  // as ICU has it for C.UTF-8: by the letters' numbers
  class Plain { constructor(l, o) { return l ? new Intl.Collator(l, o) : this; } compare(a, b) { return a < b ? -1 : a > b ? 1 : 0; } }
  check("capitals are among the small letters", sorted(inOrder(Plain)) === "a.txt,b.txt,C.txt,Éa.txt,File 9,File 10", sorted(inOrder(Plain)));
  // a language that is set stays
  let asked = "none";
  class Swedish { constructor(l) { asked = l; } compare(a, b) { return new Intl.Collator("sv").compare(a, b); } }
  inOrder(Swedish);
  check("the person's own language stays", asked === undefined, asked);
};

tests["photos are shown by their names, opened, and changed nowhere here"] = async () => {
  const { go, status } = await import("/app.js");
  const id = (n) => String(n).repeat(64), dir = "Photos/2026/12 December";
  device.photos = ["lake.jpg", "lake (2).jpg"].map((n, i) => ({ id: id(i + 1), name: `${dir}/${n}`, size: 9, time: now, media: 0, w: 40, h: 30 }));
  const list = doing.list;
  doing.list = () => ({ ...list(), apps: [{ app: "photos", name: `photos/o/${id("a")}`, size: 5, time: now }, { app: "git", name: "git/tips", size: 5, time: now }] });
  const shown = () => all(".fs-body .t").map((t) => t.textContent);
  try {
    // off: they are nowhere, and Photos is not asked
    await fresh([`${dir}/lake.jpg`, "b.txt"]);
    go("files", { view: "search", query: "lake" }); await until("the search", () => names().length === 1);
    status.settings.filesApps = true;
    go("files", { view: "apps" }); await until("the apps' folders", () => shown().join() === "Git,Photos" && !document.querySelector(".fs-body .of"));
    go("files", { view: "apps", folder: "git" }); await until("an app's folder, by the app's name", () => document.querySelector(".fs nav.path").textContent === "Apps' folders/Git");
    go("files", { view: "apps", folder: dir }); await until("the photos", () => shown().join() === "lake (2).jpg,lake.jpg");
    // asked for as Photos has it, not by a name of Files
    const pictures = () => performance.getEntriesByType("resource").map((e) => e.name).filter((n) => n.includes("/t/g/"));
    await until("their small pictures", () => pictures().length >= 2);
    check("each its own", [1, 2].every((n) => pictures().some((u) => u.endsWith(id(n)))), pictures());
    check("no letters", !document.querySelector(".fs").textContent.includes("aaaa"));
    // one of the person's own is called the same: Delete is for theirs alone
    go("files", { view: "search", query: "lake" }); await until("both kinds", () => names().length === 3);
    click(id(1)); key("Delete"); key("F2"); await frame();
    check("a photo is not deleted or renamed", device.asked.every((a) => a.do === "search") && !document.querySelector(".fs-name") && device.things.length === 2, device.asked);
    go("files", { view: "apps", folder: dir }); await until("the photos again", () => names().length === 2);
    row(id(1)).dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    await until("the viewer", () => document.querySelector(".ph-viewer .ph-fact"));
    check("only looked at", all(".ph-bar button").map((b) => b.ariaLabel).join() === "Back,Details" && !document.querySelector(".ph-viewer textarea"), all(".ph-bar button").map((b) => b.ariaLabel));
    check("nothing of Photos changed", !device.changed.some((d) => ["trash", "hide", "edit", "caption", "favourite"].includes(d)), device.changed);
    document.querySelector(".ph-bar button").click();
    await until("back at it", () => picked().join() === id(1));
  } finally { doing.list = list; device.photos = []; status.settings.filesApps = false; go("files"); }
};

// films and songs stand in Files by the names Movies and Music give them
tests["films and songs are shown by their names, with folders' sizes, and changed nowhere here"] = async () => {
  const { go, status } = await import("/app.js");
  const letters = "c".repeat(32), list = doing.list;
  device.films = [{ id: "v1", title: "t1", name: "Movies/Arrival (2016)/arrival.mkv", size: 999_960, time: now }];
  device.songs = [{ id: "s1", album: "a1", name: "Music/Low Tide/Harbour/01 Slack water.flac", size: 2_000_000, time: now }];
  doing.list = () => ({ ...list(), apps: [{ app: "movies", name: `movies/v/${letters}`, size: 5, time: now }, { app: "music", name: `music/t/${letters}`, size: 5, time: now }] });
  const said = (c) => all(`.fs-row .${c}`).map((t) => t.textContent).join();
  try {
    status.settings.filesApps = true;
    await fresh(["b.txt"]);
    go("files", { view: "apps" }); await until("both apps' folders", () => said("t") === "Movies,Music");
    check("each folder's size", said("sz") === "1.0 MB,2.0 MB", said("sz"));
    document.querySelector(".fs-head .by-size").click(); await until("the largest first", () => said("t") === "Music,Movies");
    document.querySelector(".fs-head .by-name").click();
    go("files", { view: "apps", folder: "Music/Low Tide/Harbour" }); await until("the song", () => said("t") === "01 Slack water.flac");
    check("when it was added, by the hour today", /\d:\d\d/.test(said("when")), said("when"));
    click("s1"); key("Delete"); key("F2"); await frame();
    check("not deleted or renamed", !device.asked.length && !document.querySelector(".fs-name"), device.asked);
    go("files", { view: "search", query: "arrival" }); await until("found by name", () => names().join() === "v1");
    check("no letters", !document.querySelector(".fs").textContent.includes("cccc"));
  } finally { doing.list = list; device.films = []; device.songs = []; status.settings.filesApps = false; go("files"); }
};

// a person who put pictures in Photos looks for one in Files
tests["a search that finds nothing offers the apps' folders, and New is on every list"] = async () => {
  const { go, status } = await import("/app.js");
  const list = doing.list;
  device.photos = [{ id: "1".repeat(64), name: "Photos/2026/12 December/lake.jpg", size: 9, time: now, media: 0, w: 40, h: 30 }];
  doing.list = () => ({ ...list(), apps: [{ app: "photos", name: `photos/o/${"a".repeat(64)}`, size: 5, time: now }] });
  try {
    await fresh(["b.txt"]);
    for (const view of ["recent", "trash", "mine"]) { go("files", { view }); await until(`New in ${view}`, () => document.querySelector(".fs c-sidebar c-button")?.textContent === "New"); }
    go("files", { view: "search", query: "lake" }); await until("nothing yet", () => document.querySelector(".fs-none c-button button"));
    check("New in a search", document.querySelector(".fs c-sidebar c-button")?.textContent === "New");
    document.querySelector(".fs-none c-button button").click();
    await until("the photo", () => names().join() === "1".repeat(64));
    check("nothing of theirs changed", device.asked.every((a) => ["trash", "search"].includes(a.do)) && device.things.length === 1, device.asked);
    go("files", { view: "search", query: "zzz" }); await until("nothing at all", () => document.querySelector(".fs-none b")?.textContent === "Nothing found");
    check("nothing more to offer", !document.querySelector(".fs-none c-button"));
  } finally { doing.list = list; device.photos = []; status.settings.filesApps = false; go("files"); }
};

tests["sharing asks first, with who reads it"] = async () => {
  await fresh(["In/a.txt", "b.txt"]);
  let tell;
  device.more.readers = () => new Promise((d) => { tell = d; });
  device.more.share = () => ({ active: false, count: 0, done: 0, items: [] });
  const begin = async () => {
    device.asked = [];
    click("In"); click("b.txt", { ctrlKey: true });
    row("b.txt").dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 300, clientY: 200 }));
    const entry = () => [...document.querySelectorAll(".c-menu button")].find((b) => b.textContent === "Share with ourfamily");
    await until("the menu", entry); entry().click();
    await until("the question", () => document.querySelector(".c-popup") && tell);
  };
  const yes = () => document.querySelector(".c-popup .c-btn.primary"), text = () => document.querySelector(".c-popup").textContent;
  await begin();
  yes().click(); await frame();
  check("nothing is given before it is known who reads it", yes().disabled && !device.asked.some((a) => a.do === "share"));
  tell({ to: [{ name: "In", readers: ["sam", "ann"], change: ["sam", "ann"] }, { name: "b.txt", readers: ["sam", "ann", "ravi"], change: ["sam"] }] });
  await until("the readers", () => !yes().disabled);
  check("the space, each name, who, and what they may do", text().includes("ourfamily") && all(".c-popup .fs-who").map((w) => w.textContent).join("|") === "In|Can open and change: sam, ann|b.txt|Can open and change: sam|Can only open: ann, ravi|It can be deleted there again. Who opened it may keep a copy.", text());
  document.querySelector(".c-popup .c-btn.quiet").click(); await frame();
  check("not given when it is let be", !device.asked.some((a) => a.do === "share") && !document.querySelector(".c-popup"));
  tell = null;
  await begin(); tell({ to: [{ name: "In", readers: ["sam"], change: ["sam"] }] });
  await until("the readers", () => !yes().disabled); yes().click();
  await until("given", () => device.asked.some((a) => a.do === "share"));
  check("what was picked, to that space", JSON.stringify(device.asked.at(-1)) === '{"do":"share","names":["In/","b.txt"],"space":"b1"}', device.asked.at(-1));
  await until("closed", () => !document.querySelector(".c-popup"));
};

tests["a space's file and folder are kept on this device, each by its own id"] = async () => {
  const { pickSpace } = await import("/space.js"), { go } = await import("/app.js"), here = await import("/here.js");
  await fresh(["mine.txt"]);
  const list = doing.list, thing = "7".repeat(64);
  const f = (name, more = {}) => ({ namespace: thing, name, size: 5, time: now, ...more });
  doing.list = () => ({ things: [f("lake/a.txt"), f("plan.txt"), f("large.bin", { size: 17 * 1024 * 1024 }), f("new.txt", { unsent: true })], folders: [], renames: true });
  const labels = () => all(".c-menu button").map((b) => b.textContent);
  const menu = async (id) => {
    document.querySelector(".c-menu")?.remove();
    row(id).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 300, clientY: 200 }));
    await until("a menu", () => labels().includes("Open"));
  };
  const KEEP = "Keep on this device";
  try {
    await pickSpace("b1"); go("files"); await until("the space's files", () => names().includes("plan.txt"));
    for (const id of ["large.bin", "new.txt"]) { await menu(id); check(`${id}: none to keep`, !labels().includes(KEEP), labels()); }
    for (const id of ["plan.txt", "lake"]) {
      await menu(id);
      all(".c-menu button").find((b) => b.textContent === KEEP).click();
      await until(`${id} is marked`, () => row(id).querySelector(".c-here"));
    }
    const ids = here.kept().things.map((t) => t.id).join();
    check("by the space, the item and the name", ids === `//b1/${thing}/plan.txt,//b1//lake/`, ids);
    go("files", { folder: "lake" }); await until("in the folder", () => names().join() === "lake/a.txt");
    check("what is in it is marked too", row("lake/a.txt").querySelector(".c-here"));
  } finally { doing.list = list; document.querySelector(".c-menu")?.remove(); await pickSpace(null); }
};

tests["a space's file says who has it"] = async () => {
  const { pickSpace } = await import("/space.js"), { go } = await import("/app.js"), { files } = await import("/screens/files/files.js");
  await fresh(["mine.txt"]);
  const list = doing.list, thing = "7".repeat(64);
  let there = [{ namespace: thing, name: "lake/a.txt", size: 5, time: now }, { namespace: thing, name: "lake/b.txt", size: 6, time: now }, { namespace: thing, name: "plan.txt", size: 7, time: now }];
  doing.list = () => ({ things: there, folders: [] });
  device.more.who = () => ({ people: [{ name: "sam", change: true }, { name: "ravi", change: false }], all: true });
  const press = async (id, label) => {
    row(id).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 300, clientY: 200 }));
    const entry = () => all(".c-menu button").find((b) => b.textContent === label);
    await until(label, entry); entry().click();
  };
  try {
    await pickSpace("b1"); go("files"); await until("the space's files", () => names().join() === "lake,plan.txt");
    click("lake"); await press("lake", "Who has it");
    await until("who has it", () => document.querySelector(".fs-pane")?.textContent.includes("ravi"));
    check("asked by the shared item's own id", JSON.stringify(device.asked.findLast((a) => a.do === "who").items) === JSON.stringify([{ thing, name: "lake/" }]), device.asked);
    // the page is drawn again before the answer came
    const who = device.more.who; let let_go; const hold = new Promise((r) => { let_go = r; });
    device.more.who = async () => { await hold; return who(); };
    device.asked = []; click("plan.txt"); await until("asked", () => device.asked.some((a) => a.do === "who"));
    there = [...there, { namespace: thing, name: "more.txt", size: 1, time: now }];
    window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["files"] } })); await until("drawn", () => names().includes("more.txt"));
    let_go(); await until("shown all the same", () => document.querySelector(".fs-pane").textContent.includes("ravi"));
    device.more.who = who; there = there.slice(0, -1);
    window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["files"] } })); await until("as it was", () => !names().includes("more.txt"));
    click("lake"); await until("the folder's", () => document.querySelector(".fs-pane h2")?.textContent === "lake" && document.querySelector(".fs-pane").textContent.includes("ravi"));
    const said = all(".fs-pane .fs-past .fact").map((f) => f.textContent).join("|");
    check("each with what they may do", said === "samCan open and change|raviCan only open", said);
    files.look({ details: false });
  } finally { doing.list = list; delete device.more.who; await pickSpace(null); go("files"); }
};

tests["a space's file is renamed and moved by its item's id, within the folder that is shared"] = async () => {
  const { pickSpace } = await import("/space.js"), { go } = await import("/app.js"), { files } = await import("/screens/files/files.js");
  await fresh(["mine.txt"]);
  const list = doing.list, a = "7".repeat(64), b = "8".repeat(64);
  const t = (namespace, name, more) => ({ namespace, name, size: 5, time: now, ...more });
  let there = [t(a, "trip/a.txt"), t(a, "trip/day/b.txt"), t(b, "plan.txt"), t(a, "plan.txt"), t(null, "trip/new.txt", { unsent: true })], renames = true, hold = null;
  doing.list = () => ({ things: there, folders: [], renames });
  device.more.name = async ({ names: l }) => {
    if (hold) await hold;
    const got = l.map((n) => (n.to === "trip/taken.txt" ? "trip/taken (2).txt" : n.to));
    l.forEach((n, i) => { there = there.map((x) => ((x.namespace === n.thing || (!x.namespace && n.from.endsWith("/"))) && (x.name === n.from || (n.from.endsWith("/") && x.name.startsWith(n.from))) ? { ...x, name: got[i] + x.name.slice(n.from.length), unsent: true } : x)); });
    return { names: got };
  };
  const asked = () => device.asked.filter((x) => x.do === "name").map(({ space, names: l }) => [space, ...l.map((n) => [n.thing, n.from, n.to])]);
  const menu = () => all(".c-menu button");
  const press = async (id, label) => {
    row(id).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 300, clientY: 200 }));
    await until(label, () => menu().some((x) => x.textContent === label)); menu().find((x) => x.textContent === label).click();
  };
  const type = async (to) => { await until("the field", () => document.querySelector(".fs-name")); const f = document.querySelector(".fs-name"); f.value = to; f.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })); };
  const same = (x, y) => JSON.stringify(x) === JSON.stringify(y);
  try {
    await pickSpace("b1"); go("files"); await until("the space's files", () => names().length === 3);
    // of two of one name the one that is meant, shown before the device answered
    let let_go; hold = new Promise((r) => { let_go = r; });
    device.asked = []; click(`${b}/plan.txt`); await press(`${b}/plan.txt`, "Rename"); await type("route.txt");
    await until("shown at once", () => all(".fs-body [data-id]").map((r) => r.dataset.id).sort().join() === [`${a}/plan.txt`, `${b}/route.txt`, "trip"].sort().join());
    check("still picked", picked().join() === `${b}/route.txt`, picked());
    let_go(); hold = null;
    await until("asked", () => asked().length === 1);
    check("exactly that one", same(asked(), [["b1", [b, "plan.txt", "route.txt"]]]), asked());
    await until("marked until it is sent", () => row(`${b}/route.txt`).textContent.includes("Not sent yet"));
    // at the top of the space each is shared by itself
    click(`${b}/route.txt`); row(`${b}/route.txt`).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 300, clientY: 200 }));
    await until("the menu", () => menu().length > 2);
    check("no move, and no delete where the device has no Trash for it", !menu().some((x) => x.textContent === "Move" || x.textContent === "Delete"), menu().map((x) => x.textContent));
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); document.querySelector(".c-menu")?.remove();
    key("Delete"); await frame();
    check("nothing deleted", !device.asked.some((x) => ["delete", "bin"].includes(x.do)), device.asked);
    // a folder, with what was saved in it with a name alone
    device.asked = []; click("trip"); await press("trip", "Rename"); await type("tour");
    await until("renamed", () => asked().length === 1 && names().includes("tour"));
    check("the folder of its item", same(asked(), [["b1", [a, "trip/", "tour/"]]]), asked());
    there = there.map((x) => ({ ...x, name: x.name.replace("tour/", "trip/") })); go("files", { folder: "trip" });
    window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["files"] } }));
    await until("inside", () => names().join() === "trip/day,trip/a.txt,trip/new.txt");
    // moved within it, and back; the space's top is no place for it
    device.asked = []; click(`${a}/trip/a.txt`); await press(`${a}/trip/a.txt`, "Move");
    await until("where to", () => document.querySelector(".fs-dirs"));
    check("not out of the shared folder", all(".fs-dir").map((d) => d.textContent).join() === "day", all(".fs-dir").map((d) => d.textContent));
    document.querySelector(".fs-dir").click(); await frame(); document.querySelector(".fs-pane c-button button").click();
    await until("moved", () => names().join() === "trip/day,trip/new.txt" && asked().length === 1);
    check("by its item", same(asked(), [["b1", [a, "trip/a.txt", "trip/day/a.txt"]]]), asked());
    await until("undo", () => !document.querySelector(".fs-foot").hidden); key("z", { ctrlKey: true });
    await until("back", () => names().includes("trip/a.txt") && asked().length === 2);
    check("from where it is", same(asked()[1], ["b1", [a, "trip/day/a.txt", "trip/a.txt"]]), asked());
    // the device had to give it another name: still the one that is picked
    click(`${a}/trip/a.txt`); await press(`${a}/trip/a.txt`, "Rename"); await type("taken.txt");
    await until("its name", () => names().includes("trip/taken (2).txt"));
    check("picked by it", picked().join() === `${a}/trip/taken (2).txt`, picked());
    // refused by the space later on
    const store = await import("/screens/files/store.js");
    device.more.uploads = () => ({ active: false, count: 0, done: 0, items: [], unnamed: ["trip/a.txt"] });
    try { await store.look(); await until("said", () => document.body.textContent.includes("a.txt keeps its name: you may not change it there")); } finally { delete device.more.uploads; }
    // a device that does not know how, or a person who may only read
    renames = false; window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["files"] } })); await frame();
    await until("read again", () => { row(`${a}/trip/taken (2).txt`).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 300, clientY: 200 })); const l = menu().map((x) => x.textContent); document.querySelector(".c-menu")?.remove(); return l.length && !l.includes("Rename"); });
  } finally { doing.list = list; delete device.more.name; files.look({ details: false }); await pickSpace(null); go("files"); }
};

tests["what is deleted in a space is in that space's Trash, and comes back"] = async () => {
  const { pickSpace } = await import("/space.js"), { go } = await import("/app.js");
  await fresh(["mine.txt"]);
  const list = doing.list, trashed = doing.trash, a = "7".repeat(64), b = "8".repeat(64), at = `.commonty/trash/${now}/`;
  const t = (namespace, name) => ({ namespace, name, size: 5, time: now });
  let there = [t(a, "trip/a.txt"), t(b, "trip/b.txt"), t(b, "plan.txt"), t(a, "plan.txt")], bin = [], hold = null, own = false;
  doing.list = () => (own ? list() : { things: there, folders: [], renames: true, bins: true });
  doing.trash = () => (own ? [] : bin.map((x) => ({ name: x.name, size: 5, time: now, unsent: false, thing: x.namespace, bin: at + x.name, version: `${x.namespace}/${at}${x.name}` })));
  const of = (i, name) => (x) => x.namespace === i.thing && (x.name === name || (name.endsWith("/") && x.name.startsWith(name)));
  device.more.bin = async ({ space, items }) => {
    if (hold) await hold;
    for (const i of items) { const went = there.filter(of(i, i.name)); there = there.filter((x) => !went.includes(x)); bin = [...went, ...bin]; }
    return { undo: { do: "unbin", space, items: items.map((i) => ({ thing: i.thing, name: at + i.name })) } };
  };
  device.more.unbin = ({ items }) => {
    for (const i of items) { const back = bin.filter(of(i, i.name.slice(at.length))); bin = bin.filter((x) => !back.includes(x)); there = [...there, ...back]; }
    return { names: [] };
  };
  const asked = (what) => device.asked.filter((x) => x.do === what).map((x) => [x.space, ...x.items.map((i) => [i.thing, i.name])]);
  const ids = () => all(".fs-body [data-id]").map((r) => r.dataset.id).sort().join();
  const same = (x, y) => JSON.stringify(x) === JSON.stringify(y);
  const press = async (id, label) => {
    row(id).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 300, clientY: 200 }));
    const entry = () => all(".c-menu button").find((x) => x.textContent === label);
    await until(label, entry); entry().click();
  };
  try {
    await pickSpace("b1"); go("files"); await until("the space's files", () => ids() === [`${a}/plan.txt`, `${b}/plan.txt`, "trip"].sort().join());
    // of two of one name the one that is meant, gone before the device answered
    let let_go; hold = new Promise((r) => { let_go = r; });
    device.asked = []; click(`${b}/plan.txt`); await press(`${b}/plan.txt`, "Delete");
    await until("gone at once", () => ids() === [`${a}/plan.txt`, "trip"].sort().join());
    let_go(); hold = null;
    await until("asked", () => asked("bin").length === 1);
    check("exactly that one, and never for good", same(asked("bin"), [["b1", [b, "plan.txt"]]]) && !device.asked.some((x) => x.do === "delete"), device.asked);
    // a folder of two items, by the key, and Undo
    device.asked = []; click("trip"); key("Delete");
    await until("the folder gone", () => names().join() === "plan.txt" && asked("bin").length === 1);
    check("each item's part", same(asked("bin")[0].slice(1).sort(), [[a, "trip/"], [b, "trip/"]]), asked("bin"));
    await until("undo", () => !document.querySelector(".fs-foot").hidden); key("z", { ctrlKey: true });
    await until("back", () => names().includes("trip") && asked("unbin").length === 1);
    check("just what went", same(asked("unbin")[0].slice(1).sort(), [[a, `${at}trip/`], [b, `${at}trip/`]]), asked("unbin"));
    // the space's Trash is its own, and the person's is not in it
    all(".fs c-sidebar button").find((x) => x.textContent === "Trash").click(); await until("Trash", () => all(".fs-row .t").map((x) => x.textContent).join() === "plan.txt");
    device.asked = []; all(".fs-row button").find((x) => x.textContent === "Put back").click();
    await until("empty", () => document.querySelector(".fs-none b")?.textContent === "Trash is empty" && asked("unbin").length === 1);
    check("by its name in Trash", same(asked("unbin"), [["b1", [b, `${at}plan.txt`]]]), asked("unbin"));
    go("files"); await until("there again", () => ids() === [`${a}/plan.txt`, `${b}/plan.txt`, "trip"].sort().join());
  } finally { own = true; delete device.more.bin; delete device.more.unbin; await pickSpace(null); go("files"); doing.list = list; doing.trash = trashed; }
};

tests["a file moves to another space once it is asked"] = async () => {
  const { pickSpace, loadSpaces } = await import("/space.js"), { go } = await import("/app.js");
  await fresh(["mine.txt"]);
  const list = doing.list, a = "7".repeat(64), t = (name) => ({ namespace: a, name, size: 5, time: now }), org = answers.org;
  let there = [t("trip/a.txt"), t("plan.txt")], say;
  answers.org = (x) => { const r = org(x); return x.action.do === "spaces" ? { ...r, spaces: [...r.spaces, { id: "c1", title: "garden", kind: "family", sections: ["files"], adds: true }, { id: "c2", title: "looks", kind: "family", sections: ["files"], adds: false }] } : r; };
  doing.list = () => ({ things: there, folders: [], renames: true, bins: true });
  device.more.acrossReaders = () => new Promise((d) => { say = d; });
  device.more.across = ({ items }) => { there = there.filter((x) => !items.some((i) => x.name.startsWith(i.name))); return { undo: { do: "acrossBack", ids: ["f1"] } }; };
  device.more.acrossBack = () => { there = [t("trip/a.txt"), t("plan.txt")]; return {}; };
  const begin = async (id) => {
    say = null; device.asked = []; click(id);
    row(id).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 300, clientY: 200 }));
    const entry = () => all(".c-menu button").find((x) => x.textContent === "Move to garden");
    await until("the menu", entry);
    check("only where one may add, and not to itself", all(".c-menu button").filter((x) => x.textContent.startsWith("Move to ")).length === 1);
    entry().click(); await until("the question", () => document.querySelector(".c-popup") && say);
  };
  const yes = () => document.querySelector(".c-popup .c-btn.primary"), who = () => all(".c-popup .fs-who").map((w) => w.textContent).join("|");
  const did = (what) => device.asked.filter((x) => x.do === what);
  try {
    await loadSpaces(); await pickSpace("b1"); go("files"); await until("the space's files", () => names().join() === "trip,plan.txt");
    await begin("trip"); yes().click(); await frame();
    check("nothing goes before it is known who reads it", yes().disabled && !did("across").length);
    say({ to: [{ name: "trip", readers: ["sam", "ann"], change: ["sam"] }] }); await until("the readers", () => !yes().disabled);
    check("who", who() === "trip|Can open and change: sam|Can only open: ann|The original goes to Trash, once it is there.", who());
    yes().click(); await until("gone", () => names().join() === "plan.txt" && did("across").length === 1);
    check("by its item, from here to there", JSON.stringify(did("across")[0]) === JSON.stringify({ do: "across", space: "b1", items: [{ thing: a, name: "trip/" }], to: "c1" }), did("across"));
    await until("undo", () => !document.querySelector(".fs-foot").hidden); key("z", { ctrlKey: true });
    await until("back", () => names().join() === "trip,plan.txt" && did("acrossBack")[0]?.ids.join() === "f1");
    await begin(`${a}/plan.txt`); say({ to: [], unknown: true }); await until("no connection", () => !yes().disabled);
    check("not known is said", who() === "Whoever can open files in garden can open it. Who that is, is not known without a connection.|The original goes to Trash, once it is there.", who());
    document.querySelector(".c-popup .c-btn.quiet").click(); await frame();
    check("let be, nothing goes", !did("across").length);
  } finally { doing.list = list; answers.org = org; for (const x of ["acrossReaders", "across", "acrossBack"]) delete device.more[x]; await loadSpaces(); await pickSpace(null); go("files"); }
};

tests["a file moves to another shared folder once it is asked"] = async () => {
  const { pickSpace } = await import("/space.js"), { go } = await import("/app.js"), { files } = await import("/screens/files/files.js");
  await fresh(["mine.txt"]);
  const list = doing.list, a = "7".repeat(64), b = "8".repeat(64), t = (namespace, name) => ({ namespace, name, size: 5, time: now });
  let there = [t(a, "trip/a.txt"), t(b, "home/b.txt")];
  doing.list = () => ({ things: there, folders: [], renames: true, bins: true });
  device.more.acrossReaders = () => ({ to: [{ name: "home", readers: ["sam", "ann"], change: ["sam", "ann"] }] });
  device.more.across = () => { there = [t(b, "home/a.txt"), t(b, "home/b.txt")]; return { undo: { do: "acrossBack", ids: ["f1"] } }; };
  const did = (what) => device.asked.filter((x) => x.do === what), dirs = () => all(".fs-dir").map((d) => d.textContent).join();
  const yes = () => document.querySelector(".c-popup .c-btn.primary"), here = () => document.querySelector(".fs-pane c-button button");
  try {
    await pickSpace("b1"); go("files", { folder: "trip" }); await until("the folder", () => names().join() === "trip/a.txt");
    device.asked = []; click(`${a}/trip/a.txt`);
    row(`${a}/trip/a.txt`).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 300, clientY: 200 }));
    const entry = () => all(".c-menu button").find((x) => x.textContent === "Move");
    await until("the menu", entry); entry().click();
    await until("out of the folder", () => dirs() === "ourfamily" && here().disabled); all(".fs-dir")[0].click();
    await until("the top", () => dirs() === "home,trip" && !here().disabled); all(".fs-dir")[0].click();
    await until("inside", () => document.querySelector(".fs-dirs b").textContent === "home"); here().click();
    await until("asked first", () => document.querySelector(".c-popup") && !yes().disabled);
    check("into which, and who reads it", document.querySelector(".c-popup").textContent.includes("Move a.txt to home?") && document.querySelector(".c-popup").textContent.includes("Can open and change: sam, ann") && !did("across").length && !did("name").length);
    yes().click(); await until("gone", () => !names().length && did("across").length === 1);
    check("by its item, into that folder", JSON.stringify(did("across")[0]) === JSON.stringify({ do: "across", space: "b1", items: [{ thing: a, name: "trip/a.txt" }], to: "b1", into: "home" }), did("across"));
  } finally { doing.list = list; for (const x of ["acrossReaders", "across"]) delete device.more[x]; files.look({ details: false }); await pickSpace(null); go("files"); }
};

tests["a space with no room says so once, with what waits for it"] = async () => {
  const store = await import("/screens/files/store.js");
  await fresh(["a.txt"]);
  let fullSpaces = [{ space: "b1", name: "Trip/film.mp4", count: 1 }];
  device.more.uploads = () => ({ active: false, count: 0, done: 0, items: [], waits: [], fullSpaces });
  const lines = () => all(".fs-line b").map((b) => b.textContent).join("|");
  try {
    await store.look();
    await until("one", () => lines() === "ourfamily is full. film.mp4 waits here.");
    fullSpaces = [{ space: "b1", name: "Trip/film.mp4", count: 3 }]; await store.look();
    await until("more", () => lines() === "ourfamily is full. film.mp4 and 2 more wait here.");
    fullSpaces = undefined; await store.look();
    await until("room again", () => document.querySelector(".fs-sending").hidden);
  } finally { delete device.more.uploads; }
};

tests["a save whose file somebody deleted or renamed is shown, and goes where the person says"] = async () => {
  const store = await import("/screens/files/store.js"), { go } = await import("/app.js");
  await fresh(["a.txt"]);
  const idle = { active: false, count: 0, done: 0, items: [] };
  let waits = [{ id: "s1", space: "b1", name: "Trip/plan.txt", now: null }, { id: "s2", space: "b1", name: "Trip/list.txt", now: "Trip/packing.txt" }];
  device.more.uploads = () => ({ ...idle, waits });
  device.more.place = ({ id }) => { waits = waits.filter((w) => w.id !== id); return { ...idle, waits }; };
  const lines = () => all(".fs-line b").map((b) => b.textContent);
  const press = (text) => all(".c-popup button").find((b) => b.textContent === text).click();
  const choose = async (at) => { all(".fs-line .fs-small button")[at].click(); await until("the choice", () => document.querySelector(".c-popup")); };
  try {
    await store.look();
    const both = ["plan.txt was deleted in ourfamily. Your change waits.", "list.txt in ourfamily is now called packing.txt. Your change waits."];
    for (const view of ["mine", "recent", "trash"]) { go("files", { view }); await until(`shown in ${view}`, () => lines().join("|") === both.join("|")); }
    go("files");
    await until("shown", () => lines().length === 2);
    device.asked = []; await choose(0);
    const ways = () => all(".fs-ways button").map((b) => b.textContent).join("|");
    check("where a deleted one can go", ways() === "Save in ourfamily as plan.txt|Save in My files|Throw away", ways());
    document.querySelector(".c-popup-x").click(); await frame();
    check("closed without a choice it still waits", lines().length === 2 && !device.asked.some((a) => a.do === "place"), device.asked);
    await choose(1);
    check("where a renamed one can go", ways() === "Save to packing.txt|Save in ourfamily as list.txt|Save in My files|Throw away", ways());
    press("Save to packing.txt"); await until("gone from the lines", () => lines().length === 1);
    check("exactly that save, there", JSON.stringify(device.asked.find((a) => a.do === "place")) === '{"do":"place","id":"s2","to":"now"}', device.asked);
    device.asked = []; await choose(0); press("Throw away");
    await until("asked again", () => document.querySelector(".c-popup .c-btn.danger"));
    check("nothing is thrown away before that", !device.asked.some((a) => a.do === "place") && document.activeElement.textContent === "Cancel", device.asked);
    document.querySelector(".c-popup .c-btn.quiet").click(); await frame();
    check("let be, it waits", lines().length === 1);
    // a choice that fails leaves it waiting, and says so
    const place = device.more.place; device.more.place = () => { throw new Error("no room there"); };
    await choose(0); press("Save in My files");
    await until("why", () => document.body.textContent.includes("no room there"));
    check("still there", lines().length === 1);
    device.more.place = place;
    await choose(0); press("Save in ourfamily as plan.txt"); await until("none left", () => !lines().length);
    // found while Files is open: seen without opening it again
    waits = [{ id: "s3", space: "b1", name: "Trip/late.txt", now: null }];
    window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["files"] } }));
    await until("seen as it is found", () => lines().join() === "late.txt was deleted in ourfamily. Your change waits.");
    waits = Array.from({ length: 30 }, (_, i) => ({ id: `n${i}`, space: "b1", name: `Trip/${"a long name of a plan ".repeat(9)}${i}.txt`, now: null }));
    await store.look(); await until("many", () => lines().length === 30); await frame();
    const cut = all(".fs-line .t").find((t) => t.scrollWidth > t.clientWidth + 1 || t.scrollHeight > t.clientHeight + 1);
    check("each is read to its end", !cut, cut?.textContent);
    const h = (q) => document.querySelector(q).getBoundingClientRect().height;
    check("and the list keeps its room", h(".fs-sending") < innerHeight / 2 && all(".fs-row").some((r) => r.getBoundingClientRect().bottom < document.querySelector(".fs-sending").getBoundingClientRect().top), h(".fs-sending"));
  } finally { delete device.more.uploads; delete device.more.place; await store.look(); }
};

tests["a second version is shown by whose it is, never by its number"] = async () => {
  const { pickSpace } = await import("/space.js"), { go } = await import("/app.js");
  await fresh(["a.txt"]);
  const list = doing.list, thing = "7".repeat(64), id = "0f".repeat(32), said = "plan (ann's version, 26 Dec 16.20).txt";
  const long = `Trip/plan.txt.conflict-${id}`, bare = `Trip/list.txt.conflict-${id}`;
  doing.list = () => ({ things: [{ namespace: thing, name: "Trip/plan.txt", size: 5, time: now }, { namespace: thing, name: long, label: `Trip/${said}`, size: 6, time: now }, { namespace: thing, name: bare, size: 6, time: now }], folders: [] });
  try {
    await pickSpace("b1"); go("files", { folder: "Trip" }); await until("the files", () => names().length === 3);
    const text = () => all(".fs-row .t").map((t) => t.textContent);
    check("each by a name a person reads", text().includes(said) && text().includes("list (another version).txt") && !document.body.textContent.includes(id), text());
    check("and as the text it is", row(long).querySelector(".icon").className === row("Trip/plan.txt").querySelector(".icon").className);
    go("files", { view: "search", query: "ann's" }); await until("found by it", () => names().join() === long);
    row(long).dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    await until("its title", () => document.querySelector("#view")?.textContent.includes(said) && !document.querySelector(".fs"));
    check("no number there", !document.body.textContent.includes(id));
  } finally { doing.list = list; await pickSpace(null); go("files"); }
};

tests["what is added in a shared space names that space, and its rows are that space's"] = async () => {
  const { pickSpace } = await import("/space.js");
  const store = await import("/screens/files/store.js");
  await fresh(["a.txt"]);
  device.asked = []; device.more.pick = () => ({ active: false, count: 0, done: 0, items: [] });
  store.add({ do: "pick", to: "", folders: false });
  await until("picked", () => device.asked.some((a) => a.do === "pick"));
  check("one's own", device.asked.at(-1).space === null, device.asked.at(-1));
  await pickSpace("b1");
  store.add({ do: "pick", to: "", folders: false });
  await until("picked there", () => device.asked.filter((a) => a.do === "pick").length === 2);
  check("that space", device.asked.at(-1).space === "b1", device.asked.at(-1));
  await pickSpace(null);
};

// 10,000 files: sorting what was found held the window at each letter
tests["a search in a large library sorts nothing at a letter, and finds in the same order"] = async () => {
  const { files } = await import("/screens/files/files.js");
  const get = Object.getOwnPropertyDescriptor(Intl.Collator.prototype, "compare");
  let compared = 0;
  Object.defineProperty(Intl.Collator.prototype, "compare", { ...get, get() { compared++; return get.get.call(this); } });
  const field = () => document.querySelector("c-header .search input");
  const type = async (q) => { field().value = q; compared = 0; field().dispatchEvent(new Event("input", { bubbles: true })); await drawnFor(q); return compared; };
  try {
    await fresh(Array.from({ length: 10_000 }, (_, i) => `d${i % 100}/${["note", "Lake", "élan"][i % 3]} ${(i * 7919) % 10_000}.txt`));
    for (const how of [{ by: "name", down: false }, { by: "size", down: true }]) {
      files.look(how);
      for (const end = performance.now() + 20_000; await type("lake");) { await type(""); await frame(); if (performance.now() > end) throw new Error("never: ready"); }
      await until("all found", () => names().length === 3333);
      const by = new Intl.Collator(undefined, { numeric: true }).compare, last = (t) => t.name.split("/").pop();
      const want = device.things.filter((t) => t.name.includes("Lake")).sort((a, b) => (how.by === "size" ? b.size - a.size : by(last(a), last(b))) || by(a.name, b.name)).map((t) => t.name);
      check(`in the same order, by ${how.by}`, names().join() === want.join(), [names().slice(0, 5), want.slice(0, 5)]);
      await type("");
    }
    // changed meanwhile: what is new is found, and what went is not
    device.things = device.things.slice(1).concat({ name: "d1/lake new.txt", size: 1, time: now });
    window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["files"] } }));
    for (const end = performance.now() + 20_000; names().join() !== "d1/lake new.txt";) { await type(""); await type("lake new"); if (performance.now() > end) throw new Error("never: the change"); }
  } finally { Object.defineProperty(Intl.Collator.prototype, "compare", get); await type(""); files.look({ by: "name", down: false }); }
};

// in the grid there are no columns to press
tests["the grid is sorted from a menu"] = async () => {
  const { go } = await import("/app.js"), { files } = await import("/screens/files/files.js");
  await fresh(["a.txt", "b.txt"]);
  device.things.find((t) => t.name === "b.txt").size = 5_000_000;
  go("files"); await until("the list", () => names().length === 2);
  try {
    files.look({ grid: true }); await frame();
    const pick = async (label) => {
      document.querySelector(".fs-sort button").click();
      await until("the menu", () => document.querySelector(".c-menu"));
      [...document.querySelectorAll(".c-menu button")].find((b) => b.textContent.startsWith(label)).click(); await frame();
    };
    await pick("Size"); await until("the largest first", () => names().join() === "b.txt,a.txt");
    await pick("Size"); await until("the smallest first", () => names().join() === "a.txt,b.txt");
    await pick("Name"); await until("by name", () => names().join() === "a.txt,b.txt");
  } finally { files.look({ grid: false, by: "name", down: false }); }
};

// counted in rows, not in time: a letter waits for none of them to be seen, and
// the list then makes only those near the view at once
tests["a letter that changes thousands of rows is seen first, and makes only those near the view at once"] = async () => {
  await fresh(Array.from({ length: 4000 }, (_, i) => `${i % 4 ? "plan" : "plan a"} ${String(i).padStart(4, "0")}.txt`));
  const field = document.querySelector("c-header .search input"), here = () => all(".fs-list [data-id]");
  let changed = 0, made = 0, left = -1;
  const watch = new MutationObserver((l) => { changed++; if (left < 0) { left = here().length; made = l.reduce((n, m) => n + [...m.addedNodes].reduce((k, e) => k + (e.matches?.("[data-id]") ? 1 : e.querySelectorAll?.("[data-id]").length ?? 0), 0), 0); } });
  const type = async (q) => {
    watch.takeRecords(); changed = 0; left = -1;
    field.value = q; field.dispatchEvent(new Event("input", { bubbles: true }));
    check(`"${q}" typed: the list waits until the letter is seen`, !watch.takeRecords().length && !changed);
    await until("the list", () => left >= 0);
  };
  try {
    await until("all made", () => here().length === 4000);
    watch.observe(document.querySelector(".fs-body"), { childList: true, subtree: true });
    await type("plan a"); await until("the 1000 of them, all made", () => here().length === 1000);
    await type("plan");
    check(`one letter less made ${made} rows at once`, made < 400);
    await until("the rest in turns", () => here().length === 4000);
    await type("plan a");
    check("one letter more leaves the others' rows to the turns", left < 400, left);
    await until("the 1000 again", () => here().length === 1000);
    // Enter right after a letter opens what that letter finds, not what stood there
    field.value = "plan a 0004"; field.dispatchEvent(new Event("input", { bubbles: true }));
    const { files } = await import("/screens/files/files.js"), { go, here: at } = await import("/app.js");
    check("Enter is taken at once", files.first("plan a 0004") === true && at() === "file" && document.querySelector(".fv-bar").textContent.includes("plan a 0004.txt"), at());
    go("files");
  } finally { watch.disconnect(); }
};

// the list of a large library follows a letter by a frame
const drawnFor = (q) => until(`the list for "${q}"`, () => document.querySelector(".fs-top h1")?.textContent === (q ? `“${q}”` : "My files"));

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
