// The app's own page over made-up answers: Files with 10,000 files and Mail
// with 20,000 messages. What it finds goes back as `results`; counts, no clock
"use strict";
const FILES = 10_000, MAILS = 20_000;
const TODAY = 48; // mails of today, whatever the time: the second heading is the last of the first 50 rows
const now = Math.floor(Date.now() / 1000);
const pad = (n) => String(n).padStart(5, "0");
let files = Array.from({ length: FILES }, (_, i) => ({ namespace: null, name: `Work/Report ${pad(i)}.txt`, size: 1000 + i, time: now - i * 60 }));
let mails = Array.from({ length: MAILS }, (_, i) => ({ id: `m${pad(i)}`, from: `Person ${i % 700}`, fromAddress: `p${i % 700}@example.com`, to: "sam", subject: `Letter ${pad(i)}`,
  received: i < TODAY ? now : now - 2 * 86400 - i * 900, member: false, read: i % 10 !== 0, spam: false, labels: [], canReply: false, sent: false, spoofed: false, attachments: 0 }));
let paged = false;
const asked = [];
const mail = {
  // by pages once `paged`, as the app answers; a search finds only the oldest
  list: ({ filter: f }) => {
    asked.push(f);
    const from = paged && f.after ? Number(f.after) : 0, to = paged ? from + f.limit : mails.length;
    const page = mails.slice(from, to).filter((m) => !f.text || m === mails.at(-1));
    return { protectionWarning: null, entries: page.map((m) => ({ ...m })), unread: 1, addresses: ["sam"], labels: [], next: to < mails.length ? String(to) : null };
  },
  drafts: () => [{ id: "d1", to: "ann", subject: "Half a letter", at: 1_790_000_000, files: 0, versions: 1 }],
  open: ({ id, quietly }) => ({ entry: ((m) => ({ ...m, read: m.read || !quietly }))(mails.find((m) => m.id === id)), text: "Hello", html: null, links: [], parts: [{ text: "Hello" }], attachments: [], blocked: 0, note: null, noReply: null }),
  takeIn: () => ({ changed: false, warning: null }),
};
// one draft as the app keeps it: a save on another text than the newest is
// told so. A read holds what there was when it was asked, for as long as
// `slow`; a save is on the disk at once, and says so after `held`
const kept = { drafts: new Map(), n: 0, slow: null, out: 0, held: null, saving: 0 };
Object.assign(mail, {
  draftOpen: async ({ id }) => {
    const d = kept.drafts.get(id), answer = d ? { id, ...d, others: [], maybeSent: false } : null;
    kept.out++;
    await kept.slow;
    kept.out--;
    return answer;
  },
  draftSave: async ({ id, text, on }) => {
    const d = kept.drafts.get(id), stamp = `s${++kept.n}`, changed = Boolean(d) && d.stamp !== on;
    if (!changed) kept.drafts.set(id, { ...text, stamp });
    kept.saving++;
    await kept.held;
    kept.saving--;
    return changed ? { changed } : { stamp };
  },
});
const answers = {
  status: () => ({ setUp: true, unlocked: true, username: "sam", mailDomain: "example.com", settings: {}, account: { username: "sam" } }),
  files: ({ action }) => (action.do === "search" ? { hits: [], more: false, left: 0 } : { things: files, folders: [], apps: [] }),
  mail: ({ action }) => mail[action.do]?.(action) ?? { ok: true },
};
window.__TAURI__ = { core: { invoke: async (command, args) => answers[command]?.(args) ?? null }, event: { listen: async () => () => {} } };

const bad = [];
const said = {};
const check = (what, ok) => { if (!ok) bad.push(what); };
const all = (q) => [...document.querySelectorAll(q)];
const frame = () => new Promise((d) => requestAnimationFrame(() => setTimeout(d, 0)));
// waited for in frames, not by the clock: a busy machine draws fewer of them.
// It says where it is, and lists-test.sh gives up on a page that says no more
async function until(what, ready) {
  for (let frames = 0; !ready(); frames++) {
    if (frames % 60 === 0) console.log(`AT ${what}, frame ${frames}`);
    if (frames === 3600) throw new Error(`never: ${what}`);
    await frame();
  }
}
// how many rows a list was made with at once. Counted as it is made: the page
// adds the others from its next frame on, and may do so before `until` looks
function madeAtOnce(row, ready = () => true) {
  let made;
  const seen = new MutationObserver(() => {
    if (!all(row).length || !ready()) return;
    made = all(row).length;
    seen.disconnect();
  });
  seen.observe(document.body, { childList: true, subtree: true });
  return () => made;
}
const drawnNow = (e) => e.checkVisibility({ contentVisibilityAuto: true });
const inView = (e, box) => { const r = e.getBoundingClientRect(), b = box.getBoundingClientRect(); return r.top >= b.top - 1 && r.bottom <= b.bottom + 1; };
const changed = (service) => window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: [service] } }));

async function list(name, { row, scroller, count, open, last, change }) {
  const { phone } = await import("/app.js");
  name = phone.matches ? `${name} on a phone` : name;
  const made = madeAtOnce(row);
  open();
  await until(`${name}: its first rows`, made);
  said[`${name}, rows made before the first draw`] = made();
  check(`${name}: ${made()} rows made before the page drew any`, made() <= 200);
  const box = document.querySelector(scroller);
  const room = box.scrollHeight;
  await until(`${name}: every row`, () => all(row).length === count);
  await frame();
  check(`${name}: the scroll bar moved, ${room} to ${box.scrollHeight}`, Math.abs(box.scrollHeight - room) < room / 50);
  const laid = all(row).filter(drawnNow).length;
  said[`${name}, rows laid out of ${count}`] = laid;
  check(`${name}: ${laid} rows laid out`, laid > 0 && laid < 1000);

  // text far down is found, and its row can be brought into view (a browser
  // without a window does not scroll to what it finds by itself)
  getSelection().removeAllRanges();
  check(`${name}: "${last}" not found`, window.find(last));
  getSelection().anchorNode?.parentElement.scrollIntoView({ block: "center" });
  await frame(); await frame();
  const found = getSelection().anchorNode?.parentElement.closest(row);
  check(`${name}: what was found is not in view: "${getSelection()}" ${found?.dataset.id} at ${Math.round(found?.getBoundingClientRect().top)}, scrolled to ${box.scrollTop} of ${box.scrollHeight}`, found && inView(found, box));

  // a row far from view takes the focus as any does, and comes into view
  box.scrollTop = 0;
  await frame();
  const rows = all(row), far = rows[count / 2];
  far.focus();
  await frame(); await frame();
  check(`${name}: a far row does not take the focus`, document.activeElement === far && inView(far, box));
  check(`${name}: rows out of the keyboard's order`, rows.every((r) => r.tabIndex === 0 && !r.closest("[hidden], [inert], [aria-hidden=true]")));

  // the scroll bar dragged: each frame is somewhere else, and none is painted
  // empty. Looked at after the scroll is told, before its frame is painted
  const empty = [];
  for (let i = 1; i <= 12; i++) {
    box.scrollTop = (box.scrollHeight * ((i * 5) % 13)) / 13;
    await new Promise((d) => requestAnimationFrame(d));
    if (!all(row).some((r) => drawnNow(r) && inView(r, box))) empty.push(i);
  }
  check(`${name}: ${empty.length} of 12 frames empty while the scroll bar is dragged`, !empty.length);
  far.focus({ preventScroll: true });
  far.scrollIntoView({ block: "center" });
  await frame(); await frame();
  const still = all(row).filter(drawnNow).length;
  check(`${name}: ${still} rows laid out after the drag`, still < 1000);

  // changed elsewhere: drawn again where it was, the focus kept
  const at = box.scrollTop, focused = far.dataset.id;
  const place = (r) => r.getBoundingClientRect().top;
  const stood = place(far);
  const moved = () => Math.round(place(document.querySelector(`[data-id="${CSS.escape(focused)}"]`)) - stood);
  check(`${name}: not scrolled`, at > 1000);
  change();
  // its rows made again, or the new one put among those that are there
  await until(`${name}: drawn again`, () => !far.isConnected || all(row).length === count + 1);
  check(`${name}: the rows in view moved by ${moved()} at a change`, Math.abs(moved()) < 2);
  check(`${name}: nothing in view after a change`, all(row).some((r) => inView(r, box)));
  count++; // one came before them all
  await until(`${name}: every row again`, () => all(row).length === count);
  await frame();
  check(`${name}: the focus was lost by a change`, document.activeElement?.dataset.id === focused);
  check(`${name}: the rows in view moved by ${moved()} once all were there`, Math.abs(moved()) < 2);
  // and with the focus on a row that is scrolled out of view
  const before = document.activeElement;
  box.scrollTop = 0;
  await frame();
  change();
  await until(`${name}: drawn a third time`, () => all(row).length === count + 1);
  await frame();
  check(`${name}: the focus out of view was lost, or scrolled to`, document.activeElement?.dataset.id === focused && box.scrollTop === 0);
}

async function run() {
  const { go, phone } = await import("/app.js");
  await until("the app", () => document.body.className === "frame-app");
  await list("Files", { row: ".fs-row", scroller: ".fs-body", count: FILES, last: `Report ${pad(FILES - 1)}`, open: () => go("files", { folder: "Work" }),
    change: () => { files = [{ namespace: null, name: `Work/A new one ${files.length}.txt`, size: 5, time: now }, ...files]; changed("files"); } });
  // a line below every row, across the blocks they are in too
  const bare = all(".fs-row").filter((r) => getComputedStyle(r).borderBottomWidth !== "1px").length;
  check(`Files: ${bare} rows with no line below`, phone.matches || bare === 0);
  // searched, changed meanwhile: still searched
  go("files", { view: "search", query: "0999" });
  const hits = all(".fs-row").length;
  check(`Files: ${hits} rows for a search`, hits === 11);
  changed("files");
  await frame(); await frame();
  check("Files: the search was lost by a change", document.querySelector(".fs-top h1")?.textContent.includes("0999") && all(".fs-row").length === hits);
  files = [];
  changed("files");
  await until("Files: said to be empty", () => document.querySelector(".fs-none"));
  files = [{ namespace: null, name: "Work/0999.txt", size: 1, time: now }];
  changed("files");
  await until("Files: a first file", () => all(".fs-row").length === 1);

  await list("Mail", { row: ".msg", scroller: ".items", count: MAILS, last: `Letter ${pad(MAILS - 1)}`, open: () => go("mail"),
    change: () => { mails = [{ ...mails[1], id: `new${mails.length}`, subject: "New" }, ...mails]; changed("mail"); } });
  check("Mail: its days", all(".items .day").map((d) => d.textContent).join() === "Today,Earlier");
  // an unread message opened: its row alone changes, the list stands
  const row = document.querySelector(".msg.unread"), box = document.querySelector(".items"), at = box.scrollTop;
  row.click();
  await until("Mail: a message open", () => document.querySelector(".mail.reading .reader-in"));
  check("Mail: the list was drawn again to open a message", row.isConnected && box.scrollTop === at);
  check("Mail: the open row", row.classList.contains("on") && !row.classList.contains("unread") && all(".msg.on").length === 1);
  if (phone.matches) {
    // the list is not shown now: a change waits until it is
    changed("mail");
    for (let i = 0; i < 10; i++) await frame();
    check("Mail on a phone: a list not shown was drawn", row.isConnected);
    const made = madeAtOnce(".msg", () => !row.isConnected);
    document.getElementById("header").dispatchEvent(new CustomEvent("home"));
    await until("Mail on a phone: drawn again once shown", made);
    check(`Mail on a phone: ${made()} rows made at once when shown`, made() <= 400);
    check("Mail on a phone: nothing in view when shown", all(".msg").some((r) => inView(r, box)));
    // Drafts asked for while the inbox waits to be shown: the drafts alone stay
    document.querySelector(".msg").click();
    await until("Mail on a phone: a message open again", () => document.querySelector(".mail.reading .reader-in"));
    changed("mail");
    for (let i = 0; i < 10; i++) await frame();
    [...document.querySelectorAll(".mail .folder .name")].find((x) => x.textContent === "Drafts").closest("button").click();
    await until("Mail on a phone: the drafts", () => document.querySelector(".msg.draft"));
    for (let i = 0; i < 30; i++) await frame();
    check("Mail on a phone: the inbox was drawn over the drafts", all(".msg").length === 1 && document.querySelector(".msg.draft"));
    [...document.querySelectorAll(".mail .folder .name")].find((x) => x.textContent === "Inbox").closest("button").click();
    await until("Mail on a phone: the inbox again", () => document.querySelector(".msg:not(.draft)"));
    return;
  }
  changed("mail");
  await until("Mail: drawn again under an open message", () => !row.isConnected);
  check("Mail: a change closed the open message", document.querySelector(".mail.reading .reader-in") && document.querySelector(".msg.on")?.dataset.id === row.dataset.id);
}
// a draft read again, slowly, while someone types: what was typed stands, on
// the screen and in what is saved
async function typedWhileRead() {
  const { go } = await import("/app.js");
  const body = () => document.getElementById("compose-body");
  const type = (text) => { body().value = text; body().dispatchEvent(new Event("input", { bubbles: true })); };
  const bodies = () => [...kept.drafts.values()].map((d) => d.body);
  const old = { to: "ann", subject: "Half a letter", files: [] };
  const id = "d".repeat(32);
  const slowly = async (run) => {
    let answer;
    kept.slow = new Promise((done) => { answer = done; });
    await run();
    kept.slow = null;
    answer();
    await until("Mail: the slow answer", () => !kept.out);
    for (let i = 0; i < 10; i++) await frame();
  };
  const reading = (n) => until("Mail: a draft being read", () => kept.out === n);
  const saved = (text) => until(`Mail: "${text}" saved`, () => bodies().includes(text));

  // another device's change makes the open draft be read again
  kept.drafts.set(id, { ...old, body: "Dear Ann", stamp: "s0" });
  go("compose", { draft: id });
  await until("Mail: the draft open", () => body()?.value === "Dear Ann");
  await slowly(async () => {
    changed("mail");
    await reading(1);
    type("Dear Ann, hello");
    await saved("Dear Ann, hello");
  });
  check(`Mail: a slow read put "${body().value}" over what was typed`, body().value === "Dear Ann, hello");
  type(`${body().value}!`);
  await saved("Dear Ann, hello!");

  // removed elsewhere as it is asked, and typed on meanwhile: the text stays
  await slowly(async () => {
    const was = kept.drafts.get(id);
    kept.drafts.delete(id);
    changed("mail");
    await reading(1);
    kept.drafts.set(id, was);
    type("Dear Ann, one more thing");
    await saved("Dear Ann, one more thing");
  });
  check("Mail: a slow read closed a draft being typed", body()?.value === "Dear Ann, one more thing");

  // opened slowly, typed in before its text came: both texts are kept
  let release;
  go("mail");
  await until("Mail: the list again", () => document.querySelector(".items"));
  await slowly(async () => {
    go("compose", { draft: id });
    await until("Mail: the draft's screen", () => body() && kept.out === 1);
    // the answer comes while the first save is under way
    kept.held = new Promise((done) => { release = done; });
    type("New words");
    await until("Mail: a save under way", () => kept.saving === 1);
  });
  kept.held = null;
  release();
  await saved("New words");
  check(`Mail: opening put "${body().value}" over what was typed`, body().value === "New words");
  check("Mail: the draft's own text is gone", bodies().includes("Dear Ann, one more thing"));
}

// the app answers a page at a time: the next goes under the rows there are,
// which stay as they are, and a change draws as many as were there
async function pages() {
  const { go, phone } = await import("/app.js");
  const on = phone.matches ? " on a phone" : "";
  go("files", { folder: "Work" });
  await until("away from Mail", () => !document.querySelector(".items"));
  paged = true;
  go("mail");
  await until(`Mail${on}: a page`, () => all(".msg").length === 100);
  for (let i = 0; i < 5; i++) await frame();
  check(`Mail${on}: more than a page asked for before anyone scrolled`, all(".msg").length === 100);
  const box = document.querySelector(".items"), first = all(".msg")[0];
  for (const d of all(".rows-block > .day")) {
    const on = d.previousElementSibling?.getBoundingClientRect().bottom ?? -Infinity, under = d.nextElementSibling?.getBoundingClientRect().top ?? Infinity, r = d.getBoundingClientRect();
    check(`Mail${phone.matches ? " on a phone" : ""}: a heading lies over a row`, !r.height || (r.top >= on - 1 && r.bottom <= under + 1));
  }
  for (const n of [200, 300, 400]) {
    box.scrollTop = box.scrollHeight;
    // by the message at the top of the view and not the scroll's number: that
    // one changes with every guessed height above it that is put right
    const edge = box.getBoundingClientRect().top;
    const seen = all(".msg").find((r) => r.getBoundingClientRect().bottom > edge), at = seen.getBoundingClientRect().top;
    await until(`Mail${on}: ${n} rows`, () => all(".msg").length === n);
    for (const now of [0, 1, 2]) {
      const moved = seen.getBoundingClientRect().top - at;
      check(`Mail${on}: the next page moved the view by ${moved} at ${n} rows, frame ${now}`, seen.isConnected && Math.abs(moved) < 2);
      await frame();
    }
    check(`Mail${on}: the next page drew the rows above again`, first.isConnected);
  }
  const ids = all(".msg").map((r) => r.dataset.id);
  check(`Mail${on}: a row twice or out of its place`, ids.join() === mails.slice(0, 400).map((m) => m.id).join());
  check(`Mail${on}: its days`, all(".items .day").map((d) => d.textContent).join() === "Today,Earlier");
  // in the last page, changed elsewhere: as many rows, and the view stays
  await frame(); await frame();
  const top = all(".msg").find((r) => inView(r, box)), stood = top.getBoundingClientRect().top;
  changed("mail");
  await until(`Mail${on}: drawn again`, () => !top.isConnected);
  await until(`Mail${on}: as many rows as before`, () => all(".msg").length >= 400);
  const moved = Math.round(document.querySelector(`[data-id="${CSS.escape(top.dataset.id)}"]`).getBoundingClientRect().top - stood);
  check(`Mail${on}: the rows in view moved by ${moved} at a change`, Math.abs(moved) < 2);

  // a search goes on by itself through pages with nothing in them, and says
  // nothing before it has looked at all
  let early = false, looking = false;
  const seen = new MutationObserver(() => { early ||= !!document.querySelector(".items c-empty"); looking ||= !!document.querySelector(".items .looking"); });
  seen.observe(document.body, { childList: true, subtree: true });
  mails = mails.slice(-1000);
  asked.length = 0;
  go("mail", { query: "oldest" });
  await until(`Mail${on}: what a search finds last`, () => all(".msg").length === 1);
  check(`Mail${on}: the search asked ${asked.length} pages`, asked.filter((f) => f.text).length === 10);
  check(`Mail${on}: a search still looking said there is nothing`, !early);
  check(`Mail${on}: a search still looking did not say so`, looking);
  seen.disconnect();
  paged = false;
}

// a list drawn before its screen's styles came (a slow start): its rows are
// measured too low, then grow under someone who scrolled down. The row at the
// top of the view stays, whatever sees the new heights first: a frame, a
// scroll or the next rows being made; and with every row made, or few rows
const LATE = {
  "a frame first": {},
  "a scroll first": { meanwhile: (box) => { box.getBoundingClientRect(); box.dispatchEvent(new Event("scroll")); } },
  "a scroll some frames on": { meanwhile: async (box) => { await frame(); box.dispatchEvent(new Event("scroll")); } },
  "less than a pixel of a row above": { sliver: .5 },
  "every row made": { count: 1000, all: true },
  "one part of rows": { count: 80, all: true },
};
async function lateStyles() {
  const { go } = await import("/app.js");
  const every = mails;
  const place = (r) => r.getBoundingClientRect().top;
  let box;
  for (const [order, { meanwhile, sliver, count = MAILS, all: whole }] of Object.entries({ ...LATE, "a frame first, again": {} })) {
    go("files", { folder: "Work" });
    await until("away from Mail", () => !document.querySelector(".items"));
    const late = Object.assign(document.createElement("style"), {
      textContent: ".msg { height: 35px !important; min-height: 0 !important; padding-top: 0 !important; padding-bottom: 0 !important; overflow: hidden !important; }" });
    document.head.append(late);
    mails = every.slice(0, count);
    go("mail");
    await until("Mail: drawn with the early styles", () => all(".msg").length > 0);
    if (whole) { await until(`Mail: every row, ${order}`, () => all(".msg").length === count); await frame(); await frame(); }
    box = document.querySelector(".items");
    const short = all(".msg")[1].getBoundingClientRect().height;
    box.scrollTop = box.scrollHeight / 3;
    await frame(); await frame();
    const topmost = () => all(".msg").find((r) => r.getBoundingClientRect().bottom > place(box) + 1);
    if (sliver) { box.scrollTop += topmost().getBoundingClientRect().bottom - place(box) - sliver; await frame(); await frame(); }
    const pinned = topmost(), stood = place(pinned);
    late.remove();
    await meanwhile?.(box);
    await frame(); await frame();
    const moved = place(pinned) - stood;
    check(`Mail: the row at the top of the view moved by ${Math.round(moved)} when the styles came, ${order}`, pinned.isConnected && Math.abs(moved) < 2);
    const tall = all(".msg")[1].getBoundingClientRect().height;
    said["Mail, a row before and after its styles came"] = `${Math.round(short)} -> ${Math.round(tall)} px`;
    check(`Mail: the late styles did not change a row's height (${short} -> ${tall})`, tall > short + 10);
  }
  await until("Mail: every row after the styles came", () => all(".msg").length >= MAILS);
  const far = all(".msg")[Math.floor(MAILS / 2)];
  far.focus();
  await frame(); await frame();
  const id = far.dataset.id;
  mails = [{ ...mails[1], id: `late${mails.length}`, subject: "Late" }, ...mails];
  changed("mail");
  await until("Mail: drawn again after the styles came", () => !far.isConnected);
  const now = document.querySelector(`.msg[data-id="${CSS.escape(id)}"]`);
  check(`Mail: the focused row ${id} is not there in the frame the change is drawn in`, Boolean(now));
  check("Mail: no row in view in the frame the change is drawn in", all(".msg").some((r) => inView(r, box)));
  check("Mail: the focused row is out of view after the change", Boolean(now) && inView(now, box));
}
// The row a list goes by is taken off it, as one deleted is: it goes by another
// at once, and nothing tells of sizes frame after frame
async function measuredGone() {
  const { rows } = await import("/kit/rows.js");
  let told = 0;
  const loops = (e) => { if (/ResizeObserver/u.test(e.message)) told++; };
  addEventListener("error", loops);
  for (const [count, early] of [[30], [400], [400, true]]) { // early: gone before the first frame
    const host = document.createElement("div");
    const box = Object.assign(document.createElement("div"), { style: "position: fixed; inset: 0; overflow: auto; z-index: 99" });
    box.append(host);
    document.body.append(box);
    rows(host, Array.from({ length: count }, (_, i) => i), (i) => {
      const r = Object.assign(document.createElement("div"), { className: "row-x", textContent: `Row ${i}`, style: "height: 40px" });
      r.dataset.id = i;
      return r;
    });
    if (early) host.querySelector('[data-id="49"]').remove();
    await until(`${count} rows`, () => all(".row-x").length === count - (early ? 1 : 0));
    await frame(); await frame();
    // the last of the first part (rows.js)
    for (const id of early ? [] : [Math.min(count, 50) - 1, Math.min(count, 50) - 2]) {
      told = 0;
      host.querySelector(`[data-id="${id}"]`).remove();
      for (let i = 0; i < 6; i++) await frame();
      check(`a list of ${count}: ${told} messages about sizes once row ${id} went`, told === 0);
    }
    if (count === 400) {
      const parts = all(".rows-block"), far = parts.at(-1), room = () => parseFloat(far.style.containIntrinsicBlockSize.replace("auto", ""));
      const was = room();
      for (const r of all(".row-x")) r.style.height = "60px";
      for (let i = 0; i < 6; i++) await frame();
      check(`a list of ${count}${early ? ", its row gone at once" : ""}: the parts out of sight still take ${was} px after the rows grew (${room()})`, room() > was * 1.3);
    }
    box.remove();
  }
  removeEventListener("error", loops);
}

// A list drawn while the page is telling sizes (an answer that came is taken up
// between two watchers' calls) begins to watch its row in the next frame: begun
// at once, the browser cannot tell that size any more in this one, and says so
// as an error of the page. And it still sees its rows grow
async function whileSizesAreTold() {
  const { rows } = await import("/kit/rows.js");
  const wrong = [];
  const note = (e) => { if (String(e.message).includes("ResizeObserver")) wrong.push(e.message); };
  addEventListener("error", note);
  const row = (i) => Object.assign(document.createElement("button"), { textContent: `Row ${i}`, style: "display: block; height: 40px" });
  for (const count of [3, 300]) {
    const host = Object.assign(document.createElement("div"), { style: "position: fixed; inset: 0 auto auto 0; width: 200px; height: 300px; overflow-y: auto; z-index: 99" });
    const beside = Object.assign(document.createElement("div"), { style: "width: 10px; height: 10px" });
    // (as deep in the page as a row: a deeper one can still be told in the same frame)
    const deep = Array.from({ length: 5 }, () => document.createElement("div"));
    deep.reduce((a, b) => { a.append(b); return b; }).append(beside);
    document.body.append(host, deep[0]);
    const items = Array.from({ length: count }, (_, i) => i);
    const make = (i) => { const r = row(i); r.dataset.id = `r${i}`; return r; };
    let told = 0;
    const watcher = new ResizeObserver(() => { told++; Promise.resolve().then(() => rows(host, items, make)); });
    watcher.observe(beside);
    await until(`a list of ${count} drawn while sizes are told`, () => told && host.querySelectorAll("[data-id]").length === count);
    await frame(); await frame(); await frame();
    watcher.disconnect();
    check(`a list of ${count} drawn while sizes are told: ${wrong.length} errors of the page (${wrong[0]})`, !wrong.length);
    wrong.length = 0;
    // its rows grow in view, and nobody scrolls: the watched row tells it
    host.scrollTop = 80;
    await frame(); await frame();
    const first = host.querySelector('[data-id="r2"]'), stood = first.getBoundingClientRect().top;
    host.querySelectorAll("[data-id]").forEach((r) => { r.style.height = "60px"; });
    await frame(); await frame();
    if (count > 100) check(`a list of ${count} drawn while sizes are told: its top row moved by ${first.getBoundingClientRect().top - stood} when the rows grew`, Math.abs(first.getBoundingClientRect().top - stood) < 2);
    host.remove(); deep[0].remove();
  }
  await frame(); await frame();
  removeEventListener("error", note);
}
// On a slow machine a frame costs many times what the rows of one turn do: the
// rows grow with it, or a long list brings one part a frame and takes minutes.
// And how high a row is, is not asked for every part, which lays out the page
// By a clock of its own, so that it says the same on any machine
async function slowFrames() {
  const { rows } = await import("/kit/rows.js");
  const host = document.createElement("div"), PARTS = 80;
  host.style.cssText = "position: fixed; inset: 0; overflow: auto";
  document.body.append(host);
  let at = performance.now(), turns = 0, asked = 0;
  performance.now = () => at;
  const make = (i) => {
    at += .2; // a part takes 10 ms, more than a short turn
    const r = Object.assign(document.createElement("div"), { textContent: i });
    r.dataset.id = i;
    r.style.height = "20px";
    return r;
  };
  const items = Array.from({ length: PARTS * 50 }, (_, i) => i);
  rows(host, items, make);
  new MutationObserver(() => { turns++; at += 120; }).observe(host, { childList: true, subtree: true });
  for (const r of host.querySelectorAll("[data-id]")) r.getBoundingClientRect = function () { asked++; return Element.prototype.getBoundingClientRect.call(this); };
  await until("a slow page: every row", () => host.querySelectorAll("[data-id]").length === items.length);
  delete performance.now;
  check(`a slow page: ${turns} turns for ${PARTS} parts of a list`, turns < PARTS / 2);
  check(`a slow page: the first rows measured ${asked} times in ${turns} turns`, asked > 0 && asked <= turns + 3);
  host.remove();
  await frame();
}
addEventListener("load", () => run().then(typedWhileRead).then(measuredGone).then(slowFrames).then(lateStyles).then(pages).then(whileSizesAreTold).catch((e) => bad.push(String(e?.stack ?? e))).then(() => fetch("/results", { method: "POST", body: JSON.stringify({ bad, said }) })));
