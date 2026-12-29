// Mail in a real window (tests/window/look.mjs): the list, a message, writing
// and the addresses.
//   node states/mail.mjs <app/web> <chromium> [folder for pictures]
import { readFileSync, writeFileSync } from "node:fs";
import { look } from "../look.mjs";

// the one script of a message's frame, as the app has it
const RUST = readFileSync(process.env.MESSAGE_RS ?? new URL("../../../app/core/src/message.rs", import.meta.url), "utf8");
const FRAME_SCRIPT = /pub const FRAME_SCRIPT: &str = r#"(.*?)"#;/.exec(RUST)[1], FRAME_SCRIPT_HASH = /pub const FRAME_SCRIPT_HASH: &str = "(.*?)";/.exec(RUST)[1];

const APP = `(() => {
  const now = Math.floor(Date.now() / 1000), full = () => window.__mode === "full", some = (l) => (full() ? l : []);
  const one = (id, more) => ({ id, received: now - 3600 * Number(id), from: "", fromAddress: "somebody.with.a.long.address@mail.example.com", to: "ann", subject: "About the boiler", read: true, spam: false, sent: false, member: false, spoofed: false, labels: [], attachments: 0, label: "outside", canReply: false, ...more });
  // the first is the newest of three
  const talk = ["41", "40", "1"], bob = { member: true, from: "bob", canReply: true };
  const older = [one("41", { sent: true, member: true, from: "ann", to: "bob" }), one("40", { ...bob, subject: "Re: About the boiler", read: false })];
  const all = [one("1", { ...bob, read: false, conversation: talk, start: "It is loud again. <b>Could</b> you look at it on Tuesday, before the heating is due to go on" }), one("2", { from: "Your bank with a rather long display name", spoofed: true, label: "unverified", attachments: 2, labels: ["a-label-with-a-long-name", "house"], subject: "A subject that goes on for longer than the list is wide, and then some more of it" }), one("3", { sent: true, from: "ann", to: "bob", subject: "What Ann wrote" }), one("30", { subject: "", label: "verified" }), one("31", { fromAddress: "", label: "unchecked", subject: "From a new device" }), one("32", { from: "bob", fromAddress: "", label: "removed", canReply: true, subject: "From an old phone" })];
  const files = ["plan.pdf", "roof.png", "a-file-with-a-very-long-name-that-has-no-space-in-it-at-all-and-goes-on-for-ever.tar.gz"].map((name, index) => ({ name, index, size: 1.2e6, ext: name.split(".").pop(), mime: "application/octet-stream" }));
  const DOT = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
  const answers = {
    status: () => ({ canScan: Boolean(window.__phone), setUp: true, unlocked: !window.__locked, username: "ann", mailDomain: "example.com", apps: ["mail"], settings: {}, account: { username: "ann" } }),
    apps: () => ({ apps: {}, running: {} }), org: () => [],
    emoji: (a) => (a.do === "list" ? { emoji: [{ id: "c1", name: "cat", by: "ann" }, { id: "c2", name: "dog", by: "ann" }] } : { pictures: Object.fromEntries((a.ids ?? []).map((i) => [i, DOT])) }),
    mail: (a) => ({ list: { entries: some(all).filter((e) => e.labels.includes(" trash") === Boolean(a.filter?.trash) && (a.filter?.trash || e.labels.includes(" archived") === Boolean(a.filter?.archived))), unread: full() ? 1234 : 0, addresses: some(["shopping.ab2c", "a-long-name-for-one-address.x7yz"]), protectionWarning: full() ? "Best effort: one box holds this mail" : null, notOpened: some(["ab12: 4096 bytes, key 3: Crypto", "cd34: 7 bytes: Malformed"]) },
      people: some(["carol", "bob", "jacob"]), takeIn: { changed: false }, drafts: some([{ id: "d1", to: "bob", subject: "Half a letter", at: now - 60, files: 1, versions: 2, maybeSent: !window.__waits && !window.__sends, waits: window.__waits, sends: window.__sends ?? null }, { problem: "a draft cannot be read now" }]), aliases: some([{ name: "shopping.ab2c", on: true }, { name: "a-long-name-for-one-address.x7yz", on: false }]),
      attachPasted: a.do === "attachPasted" && [...a.files, ...a.pasted.map((f) => ({ name: f.name, mime: "image/png", size: f.base64.length, hash: "" }))],
      attachShared: a.do === "attachShared" && [...a.files, { id: "s1", name: "IMG_2041.jpg", mime: "image/jpeg", size: 4.1e6, hash: "" }],
      attach: a.do === "attach" && [...a.files, { id: "p" + a.files.length, name: a.camera ? "Photo 2026-12-29 14.02.11.jpg" : a.photos ? "from the gallery.jpg" : "a file.pdf", mime: "image/jpeg", size: a.size === "medium" ? 9e5 : 3.2e6, hash: "" }],
      photoSizes: a.do === "photoSizes" && (window.__phone ? { small: 3.1e5, medium: 9e5, full: 3.2e6, now: a.files.at(-1).size === 9e5 ? "medium" : "full", fullFits: true } : null),
      photoSize: a.do === "photoSize" && a.files.map((f, i) => (i === a.files.length - 1 ? { ...f, id: f.id + a.size, size: 9e5 } : f)),
      attachDropped: a.do === "attachDropped" && [...a.files, { id: "f" + a.files.length, name: "dropped " + a.files.length + ".txt", mime: "text/plain", size: 12, hash: "" }],
      // mail to people outside is on once the check says so
      outside: window.__outside ?? { on: false, stopped: null, most: 5, known: false, mails: [] },
      openedSize: { size: full() ? 48.3e6 : 0 },
      rules: some(window.__rules ??= [{ id: "r1", from: "@a-shop-with-a-long-name.example.org", to: "shopping.ab2c", subject: null, words: "order", file: true, folder: "Work/Clients with a rather long name", label: "garden", archive: false, read: true, notSpam: true, trash: false }]),
      ruleSave: a.do === "ruleSave" && (window.__rules = [...window.__rules.filter((r) => r.id !== a.id), { id: a.id ?? "r2", ...a.rule }], { id: a.id ?? "r2" }),
      groups: a.do === "groups" && (window.__groups ??= full() ? [{ id: "g1", name: "Book club", people: ["bob", "carol", "dan"] }, { id: "g2", name: "A group whose name is as long as one may be, sixty of them", people: Array.from({ length: 50 }, (_, i) => "person" + i + "@elsewhere.example") }] : []),
      groupSave: a.do === "groupSave" && (window.__groups = [...window.__groups.filter((g) => g.id !== a.id), { id: a.id ?? "g9", name: a.name, people: a.people }], { ok: true }),
      groupDelete: a.do === "groupDelete" && (window.__groups = window.__groups.filter((g) => g.id !== a.id), { ok: true }),
      ruleRemove: a.do === "ruleRemove" && (window.__rules = window.__rules.filter((r) => r.id !== a.id), { ok: true }),
      ruleLook: a.do === "ruleLook" && { count: a.rule.from === "bob" ? 1234 : 0, unsure: a.rule.words ? 3 : 0, entries: a.rule.from === "bob" ? all.slice(0, 5) : [] },
      ruleRun: { count: 1234, run: 7 },
      ruleUndo: { count: 1234 },
      oldState: window.__old ?? { running: false, noRoom: false, percent: 0, new: 0, had: 0, leftOut: 0, notRead: 0, stopped: false, error: full() ? "All mail Including Spam and Trash.mbox is not an mbox file" : null },
      bringOld: a.do === "bringOld" && (window.__old = { running: true, noRoom: false, percent: 12, new: 3400, had: 0, leftOut: 12, notRead: 0, stopped: false, error: null }),
      // the first word of its password is what comes of it
      bringFrom: a.do === "bringFrom" && (window.__old = { running: false, noRoom: false, percent: 0, new: 0, had: 0, leftOut: 0, notRead: 0, stopped: false, connecting: false, from: a.address, error: null, ...(a.password === "wrong" ? { error: "imap.old.example did not take this address and password (Invalid credentials)" } : { running: true, connecting: true }) }),
      stopOld: a.do === "stopOld" && (window.__old = { ...window.__old, running: false, stopped: true }, { ok: true }),
      pictures: a.do === "pictures" && { html: window.__html.replace("Words", "Drawn"), blocked: 1, came: window.__came ?? 2 },
      open: a.do === "open" && { entry: [...all, ...older].find((e) => e.id === a.id), html: (a.id === "30" && window.__html) || null, conversation: a.id === "1" && window.__long ? Array.from({ length: window.__long }, (_, i) => ({ entry: { ...older[0], id: "9" + i, read: i !== 5 || Boolean(window.__seen) }, start: "Words" })) : talk.includes(a.id) ? [older[0], older[1], all[0]].filter((e) => e.id !== a.id).map((entry) => ({ entry, start: "The first words of " + entry.id + ", which go on for longer than there is room for on any line of it" })) : [], links: ["https://example.com/a/long/way/to/somewhere?with=a&lot=of&words=in-it-that-never-end-and-never-break"], parts: [{ text: "Hello Ann, " }, { link: 0 }, { text: " and more.\\n\\nBob" + (a.id === "1" ? "\\n\\nOn Dec 1, 2026, 9:00 AM, ann wrote:\\n> The boiler is loud\\n>\\n> Ann\\n" : "") }], text: "Hello Ann, and more.\\n\\nBob", unsubscribe: 0,
        token: "tok", attachments: a.id === "2" ? files : [], blocked: a.id === "2" ? 2 : a.id === "30" ? window.__pictures ?? 0 : 0, pictures: a.id === "30" ? window.__pictures ?? 0 : 0, note: null, noReply: a.id === "31" ? "Sender not checked yet" : "Mail from outside cannot be answered",
        // the first went to several
        people: a.id === "1" ? { to: ["ann", "carol"], cc: ["jacob"], bcc: [] } : { to: [], cc: [], bcc: [] },
        answer: { to: ["bob"], cc: [], bcc: [] }, answerAll: a.id === "1" ? { to: ["bob", "carol"], cc: ["jacob"], bcc: [] } : null },
      send: a.do === "send" && ((window.__waits = Boolean(window.__away)) ? { ok: true, waits: true } : { ok: true }),
      sendLater: a.do === "sendLater" && ((window.__sends = a.when), { ok: true }),
      sendWaiting: a.do === "sendWaiting" && (a.but.includes("d1") ? { sent: 0, waiting: 1, problems: [] } : { sent: window.__waits && !window.__away ? 1 : 0, waiting: 0, problems: [], done: (window.__waits = Boolean(window.__waits && window.__away)) }),
      forward: a.do === "forward" && files.map((f) => ({ ...f, hash: "" })) })[a.do],
  };
  // the picture's bytes by its address: a dot, thirty of its bytes at a time
  const bytes = Uint8Array.from(atob(DOT), (c) => c.charCodeAt(0)), was = window.fetch;
  window.__parts = [];
  window.fetch = async (url, how) => {
    if (!String(url).includes("tok/ev/mail/")) return was(url, how);
    const at = Number(/\\d+/.exec(how.headers.Range)[0]), end = Math.min(at + 30, bytes.length);
    window.__parts.push([String(url).split("/").pop(), at].join(" "));
    return new Response(bytes.slice(at, end), { status: 206, headers: { "content-range": "bytes " + at + "-" + (end - 1) + "/" + bytes.length } });
  };
  // what is written to is remembered: the labels, and what was asked for
  window.__mail = [];
  // the person's folders, by whole name
  let folders = full() ? ["Work", "Work/Clients with a rather long name", "Trips"].sort() : [];
  const filed = (e) => folders.find((f) => e.labels.includes(f));
  answers.mail = ((was) => (a) => {
    if (a.do === "list") {
      const l = was({ ...a, filter: { ...a.filter, archived: a.filter.archived || Boolean(a.filter.folder) } });
      // a search finds what is out of the inbox too
      if (a.filter.text && !a.filter.archived && !a.filter.folder && !a.filter.spam && !a.filter.trash) l.entries = [...l.entries, ...was({ ...a, filter: { ...a.filter, archived: true } }).entries.filter((e) => !l.entries.some((x) => x.id === e.id))];
      window.__listed = true;
      // on a row, a star is its whole conversation's
      const lit = (e) => [e, ...older.filter((o) => e.conversation?.includes(o.id))].some((x) => x.starred);
      if (a.filter.label === " starred") return { ...l, folders: [], entries: some(all).filter(lit).map((e) => ({ ...e, starred: true })) };
      l.entries = l.entries.map((e) => ({ ...e, starred: lit(e) }));
      // a mailbox longer than the first page
      if (window.__mailbox && !a.filter.text) {
        const from = Number(a.filter.after ?? 0), to = a.filter.limit ? from + a.filter.limit : window.__mailbox;
        const many = Array.from({ length: window.__mailbox }, (_, i) => ({ ...one("2", { read: window.__allRead ?? false }), id: "long-" + i, received: now - 60 * i })).slice(from, to);
        return { ...l, folders: [], entries: many, next: to < window.__mailbox ? String(to) : null };
      }
      // put off, and come back since
      const clock = Date.now() / 1000, plain = !(a.filter.spam || a.filter.sent || a.filter.archived || a.filter.trash || a.filter.folder || a.filter.label || a.filter.to || a.filter.text);
      if (plain && all.some((e) => e.snoozed)) {
        l.entries = l.entries.map((e) => (e.snoozed && e.snoozed <= clock ? { ...e, snoozed: undefined, back: Math.floor(e.snoozed) } : e)).filter((e) => Boolean(e.snoozed) === Boolean(a.filter.snoozed)).sort((x, y) => (y.back ?? y.received) - (x.back ?? x.received));
        l.wakes = Math.min(...all.map((e) => (e.snoozed > clock ? e.snoozed : Infinity)));
        if (l.wakes === Infinity) l.wakes = null;
      } else if (a.filter.snoozed) l.entries = [];
      return { ...l, ...(window.__labels ? { labels: window.__labels, colours: { ...window.__colours } } : {}), folders: folders.map((name) => ({ name, unread: name === "Work" ? 1234 : 0 })), entries: l.entries.filter((e) => (a.filter.folder || a.filter.archived ? (a.filter.folder ?? undefined) === filed(e) : true)) };
    }
    if (a.do === "move") return { was: a.moves.flatMap((m) => all.filter((e) => m.ids.includes(e.id) && !e.sent).map((e) => {
      const from = filed(e) ?? (e.labels.includes(" archived") ? " archived" : "");
      e.labels = [...e.labels.filter((l) => l !== " archived" && !folders.includes(l)), ...(m.to ? [" archived"] : []), ...(folders.includes(m.to) ? [m.to] : [])];
      return { ids: [e.id], to: from };
    })) };
    if (a.do === "snooze") return { was: a.emails.flatMap((s) => all.filter((e) => s.ids.includes(e.id)).map((e) => {
      const was = e.snoozed ?? null;
      if (s.until) e.snoozed = s.until; else delete e.snoozed;
      return { ids: [e.id], until: was };
    })) };
    if (a.do === "signature") return window.__signed ?? { text: full() ? "Ann Bell\\nGarden 4" : "", copies: full() ? [{ at: now - 3600, text: "A. Bell, who has a long signature that goes on for longer than a narrow window is wide" }] : [] };
    if (a.do === "signatureSave") { const s = answers.mail({ do: "signature" }); window.__mail.push(a); window.__signed = { text: a.text, copies: s.copies.flatMap((c) => (c.text !== a.text ? [c] : s.text ? [{ at: now, text: s.text }] : [])) }; return { ok: true }; }
    if (a.do === "signatureDrop") { const s = answers.mail({ do: "signature" }); window.__signed = { ...s, copies: s.copies.filter((c) => c.text !== a.text) }; return { ok: true }; }
    if (a.do === "labelColour") { window.__mail.push(a); window.__colours = { ...window.__colours, [a.label]: a.colour ?? undefined }; return { ok: true }; }
    if (a.do === "labelPut") { window.__mail.push(a); const o = window.__labels.filter((l) => l !== a.label); o.splice(a.before ? o.indexOf(a.before) : o.length, 0, a.label); window.__labels = o; return { ok: true }; }
    if (a.do === "folderMake") { const folder = a.within ? a.within + "/" + a.name : a.name; folders = [...folders, folder].sort(); return { folder }; }
    if (a.do === "folderRemove") {
      const gone = folders.filter((f) => f === a.folder || f.startsWith(a.folder + "/")), out = all.filter((e) => gone.includes(filed(e))).map((e) => ({ ids: [e.id], to: filed(e) }));
      for (const e of all.filter((x) => gone.includes(filed(x)))) e.labels = e.labels.filter((l) => l !== " archived" && !gone.includes(l));
      folders = folders.filter((f) => !gone.includes(f));
      return { folders: gone, was: out };
    }
    if (a.do === "folderRename") { const folder = a.name; folders = folders.map((f) => (f === a.folder ? folder : f)).sort(); for (const e of all) e.labels = e.labels.map((l) => (l === a.folder ? folder : l)); return { folder }; }
    if (a.do === "markAll" && a.archived !== undefined) for (const e of all.filter((x) => a.ids.includes(x.id))) e.labels = [...e.labels.filter((l) => l !== " archived"), ...(a.archived ? [" archived"] : [])];
    if (a.do === "markAll" && a.trashed !== undefined) for (const e of all.filter((x) => a.ids.includes(x.id))) e.labels = [...e.labels.filter((l) => l !== " trash"), ...(a.trashed ? [" trash"] : [])];
    if (a.do === "markAll" && a.read !== undefined) for (const e of all.filter((x) => a.ids.includes(x.id))) e.read = a.read;
    if (a.do === "saveAll") return { files: 2 };
    if (a.do === "star") { for (const e of [...all, ...older].filter((x) => a.ids.includes(x.id))) e.starred = a.on; return { ok: true }; }
    if (a.do === "label") { for (const e of all.filter((x) => a.ids.includes(x.id))) e.labels = [...e.labels.filter((l) => l !== a.label), ...(a.on ? [a.label] : [])]; }
    return a.do === "draftSave" ? { stamp: "1" } : a.do === "draftOpen" ? window.__mail.findLast((x) => x.do === "draftSave" && x.id === a.id)?.text && { ...window.__mail.findLast((x) => x.do === "draftSave" && x.id === a.id).text, stamp: "1", others: [], sends: window.__sends, goes: Boolean(window.__sends) } : was(a) ?? { ok: true };
  })(answers.mail);
  // notices pressed on the phone, each there until the page has done it
  window.__notes = [];
  const pressed = (done) => { if (done && !window.__locked) window.__notes = window.__notes.filter((n) => n.id !== done.id || n.act !== done.act); 
    const first = structuredClone(window.__notes[0] ?? null);
    // the app locks as the phone gives it, and the answer comes after the lock
    if (first && window.__lockNow) { window.__locked = true; return new Promise((r) => { window.__give = () => r(first); }); }
    return window.__locked ? Promise.reject("locked") : Promise.resolve(first);
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "opened_note") return pressed(args.done);
    // what another app gave, once
    if (name === "mail" && args.action.do === "shared") { const given = window.__share ?? null; window.__share = null; return Promise.resolve(given); }
    if (name === "mail") {
      window.__mail.push(args.action);
      // one act that fails, or that is answered only when the check says so
      if (window.__fails === args.action.do) return Promise.reject(window.__why);
      if (window.__held === args.action.do) return new Promise((answer, refuse) => { window.__answer = (why) => (why ? refuse(why) : answer(structuredClone(answers.mail(args.action)))); });
      if (window.__mode === "refused") return Promise.reject("the disk does not answer").finally(() => { if (args.action.do === "list") window.__asked = (window.__asked ?? 0) + 1; });
      if (window.__mode === "waiting") return new Promise(() => {});
    }
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;

const why = "the disk does not answer";
const PRESS = (name) => `[...document.querySelectorAll(".folder, .phone-tabs button")].find((b) => b.checkVisibility() && b.textContent.trim().startsWith("${name}")).click()`;
// the letters as large as Android's settings make them, and nothing else
const LETTERS = (k) => `(() => { const seen = window.__letters ??= new Map(), walk = (rules) => { for (const r of rules) {
  if (r.cssRules?.length) walk(r.cssRules);
  const st = r.style;
  if (!st || seen.get(r) === st.cssText) continue;
  st.cssText = st.cssText.replace(/(^|[;\\s])(--t(?:-[a-z]+)?|font-size|font)(\\s*:\\s*)([^;]*)/g, (_, a, n, c, v) => a + n + c + v.replace(n === "font" ? /([\\d.]+)px/ : /([\\d.]+)px/g, (_, x) => x * ${k} + "px"));
  seen.set(r, st.cssText);
} }; for (const s of [...document.styleSheets, ...document.adoptedStyleSheets]) { let rules; try { rules = s.cssRules; } catch { continue; } walk(rules); } })()`;
// a tablet, upright and on its side, and large letters on both and on a phone
async function sizes(p, width) {
  const found = [];
  if (width !== 390) return found;
  await p.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
  const wait = (what, words) => p.until(what).catch(() => { found.push(words); });
  const show = async (name) => { await p.settled(); if (process.argv[4]) writeFileSync(`${process.argv[4]}/sizes-${name}.png`, await p.shot()); };
  const go = (s) => p.run(`import("./app.js").then((m) => { m.go("${s}"); })`);
  for (const [w, h, k] of [[800, 1280, 1], [1280, 800, 1], [800, 1280, 1.5], [390, 844, 1.5], [390, 844, 2]]) {
    const at = `${w}x${h}, letters x${k}`, letters = async () => { if (k > 1) { await p.run(LETTERS(k)); await p.settled(); await p.run(LETTERS(k)); await p.settled(); } };
    if (k === 1.5 && w === 390) { await p.run("window.__letters = new Map(); location.reload()"); await p.until("document.querySelector('.home-page .app')"); }
    if (k === 2) { await p.run("location.reload()"); await p.until("!window.__letters && document.querySelector('.home-page .app')"); }
    await p.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 1, mobile: true });
    await go("mail");
    await wait("document.querySelector('.mail .msg')", `${at}: no list`);
    await letters();
    await show(`${w}-${k}-list`);
    if (w > 720) {
      const small = await p.run(`[...document.querySelectorAll(".cmdbar .cmd, .folder")].filter((b) => b.checkVisibility() && b.getBoundingClientRect().height < 44).map((b) => (b.ariaLabel || b.textContent).trim())`);
      if (small.length) found.push(`${at}: too small for a finger: ${small.join(", ")}`);
      if (await p.run(`(() => { const h = document.querySelector(".list-head h1"); return h.scrollWidth > h.clientWidth; })()`)) found.push(`${at}: the folder's name is cut`);
    } else if (await p.run(`document.querySelector(".list").getBoundingClientRect().width < innerWidth`)) found.push(`${at}: the list is not as wide as the phone`);
    await p.run(`document.querySelector('.msg[data-id="1"]').click()`);
    await wait(`document.querySelector(".turn-head")`, `${at}: no conversation`);
    await letters();
    await show(`${w}-${k}-message`);
    const over = await p.run(`(() => { const r = document.querySelector(".reader-in"); return r.scrollWidth - r.clientWidth; })()`);
    if (over > 0) found.push(`${at}: a conversation is ${over} px too wide`);
    if (await p.run(`(() => { const a = document.querySelector(".sender .route").getBoundingClientRect(), s = document.querySelector(".sender").getBoundingClientRect(); return innerWidth <= 1000 && a.width < s.width - 1; })()`)) found.push(`${at}: to whom a mail went has not the whole width`);
    await go("compose");
    await wait(`document.querySelector(".compose-form textarea")`, `${at}: nothing to write in`);
    await letters();
    if (await p.run(`(() => { const h = document.querySelector(".compose-bar h1"), b = document.querySelector(".compose-bar").getBoundingClientRect(), r = h.getBoundingClientRect(); return h.scrollWidth > h.clientWidth || r.top < b.top || r.bottom > b.bottom; })()`)) found.push(`${at}: "New email" is cut`);
    await p.run(`[...document.querySelectorAll(".compose-bar button")].find((b) => b.textContent.includes("Send later")).click()`);
    await wait(`document.querySelector(".c-menu .hint")`, `${at}: no times to send at`);
    await letters();
    await show(`${w}-${k}-later`);
    if (await p.run(`[...document.querySelectorAll(".c-menu .words")].some((e) => e.scrollWidth > e.clientWidth)`)) found.push(`${at}: a time to send at is cut`);
    await p.run(`document.querySelector(".c-menu button").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }))`);
    // the keyboard up
    await p.send("Emulation.setDeviceMetricsOverride", { width: w, height: h / 2, deviceScaleFactor: 1, mobile: true });
    await p.run(`document.querySelector(".compose-form textarea").focus()`);
    await show(`${w}-${k}-keyboard`);
    const room = await p.run(`(() => { const f = document.querySelector(".compose-form").getBoundingClientRect(), t = document.querySelector(".compose-form textarea").getBoundingClientRect(); return Math.round(Math.min(f.bottom, t.bottom) - Math.max(f.top, t.top)); })()`);
    if (room < 100) found.push(`${at}: with the keyboard up ${room} px are left to write in`);
    await go("home");
  }
  return found;
}
await look({
  app: APP,
  alone: { full: [sizes] },
  views: [
    ["list", "mail", {}, "", { full: [["About the boiler", true]], empty: [["Inbox is empty", true]], refused: [["Inbox is empty", false], [why, true], ["Try again", true]], waiting: [["Inbox is empty", false]] }],
    ["message", "mail", { open: "2" }],
    ["compose", "compose", { to: "bob", subject: "Re: About the boiler" }],
    ["addresses", "mailSettings", {}, "", { full: [["shopping.ab2c@example.com", true]], refused: [[why, true]] }],
    ["settings", "mailSettings", {}, "", { full: [["48.3 MB, to read without a connection", true], ["Mark read, Never in Spam", true], ["is not an mbox file", true]], empty: [["None on this device", true], ["From Google Takeout, or any .mbox file", true], ["No filters yet", true]], refused: [[why, true]] }],
    ["drafts", "mail", {}, PRESS("Drafts"), { full: [["Half a letter", true], ["a draft cannot be read now", true]], empty: [["No drafts", true]], refused: [["No drafts", false], [why, true], ["Try again", true]], waiting: [["No drafts", false]] }],
  ],
  script: FRAME_SCRIPT_HASH,
  also: async (p, mode, width) => {
    // what must come is waited for, up to 10 s: a slow machine shows it later
    const items = () => p.run("document.querySelector('.items')?.innerText ?? ''"), found = [];
    const until = async (is) => { let said = await items(); for (const end = Date.now() + 10000; Date.now() < end && !is(said);) { await p.run("new Promise(requestAnimationFrame)"); said = await items(); } return is(said) ? null : said; };
    const expect = async (is, words) => { const said = await until(is); if (said !== null) found.push(`${words}: ${JSON.stringify(said.slice(0, 60))}`); return said === null; };
    const press = (name) => p.run(PRESS(name));
    const mail = async () => { await p.run(`import("./app.js").then((m) => { m.go("mail"); })`); await press("Inbox"); };
    const list = (said) => said.includes("About the boiler");
    if (mode === "refused") {
      await mail();
      if (await expect((said) => said.includes("Try again"), "a refused list has no Try again")) {
        await p.run(`window.__mode = "full"; document.querySelector(".items c-empty c-button button")?.click()`);
        await expect(list, "Try again did not show the messages");
      }
    }
    if (mode === "full") {
      if (width === 390) {
        // the phone's keyboard is up: room to write, and what is typed is seen
        await p.run(`import("./app.js").then((m) => m.go("compose"))`);
        await p.until(`document.querySelector(".compose-form textarea")`);
        await p.resize(390, 380);
        const room = () => p.run(`(() => { const f = document.querySelector(".compose-form"), t = f.querySelector("textarea"), a = f.getBoundingClientRect(), b = t.getBoundingClientRect(); return Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top); })()`);
        await p.run(`(() => { const t = document.querySelector(".compose-form textarea"); t.focus(); t.setSelectionRange(0, 0); })()`);
        if (await room() < 110) found.push(`with the keyboard up ${await room()} px are left to write in`);
        await p.send("Input.insertText", { text: Array.from({ length: 14 }, (_, i) => `Line ${i}`).join("\n") });
        await p.settled();
        if (await room() < 180) found.push(`with the keyboard up ${await room()} px of a longer mail are seen`);
        if (process.argv[4]) writeFileSync(`${process.argv[4]}/keyboard.png`, await p.shot());
        if (await p.run(`(() => { const b = document.querySelector("#monty .m-btn"); return b && b.checkVisibility({ visibilityProperty: true }); })()`)) found.push("Monty's button is on the words while the keyboard is up");
        if (await p.run(`[...document.querySelectorAll("#compose-to, #compose-cc, #compose-bcc")].some((i) => i.inputMode !== "email" || i.autocapitalize !== "none")`)) found.push("the keyboard is not told that names are typed");
        await p.resize(390, 844);
        // a photo and words given by another app: a new mail with them, kept as
        // a draft at once
        const seen = (name) => process.argv[4] && p.shot().then((s) => writeFileSync(`${process.argv[4]}/${name}.png`, s));
        await p.run(`[...document.querySelectorAll(".compose-bar c-button")].find((b) => b.label === "Discard").querySelector("button").click()`);
        await p.until(`!document.querySelector(".compose-form")`);
        await p.run(`window.__phone = true; window.__mail.length = 0; window.__share = { to: "bob", cc: "carol", bcc: "", subject: "The roof", text: "Look at this", files: 1, refused: 2 }; import("./app.js").then((m) => m.refresh())`);
        const has = (what, words) => p.until(what).catch(() => { found.push(words); });
        await has(`document.querySelector("#compose-to")?.value === "bob" && document.querySelector("#compose-cc").checkVisibility() && document.querySelector("#compose-subject").value === "The roof" && document.querySelector("#compose-body").value.startsWith("Look at this\\n\\nAnn Bell")`, "what another app shared is not in a new mail");
        await has(`document.querySelector(".compose .attached")?.textContent.includes("IMG_2041.jpg") && document.querySelector(".compose").textContent.includes("2 of the files cannot be read here")`, "a shared photo is not attached, or one refused is not said");
        await has(`window.__mail.some((a) => a.do === "draftSave" && a.text.subject === "The roof" && a.text.files.length === 1)`, "a shared mail is not kept as a draft");
        await p.settled();
        await seen("shared");
        await p.run(`import("./app.js").then((m) => m.refresh())`);
        await p.settled();
        if (await p.run(`window.__mail.filter((a) => a.do === "attachShared").length`) !== 1 || !await p.run(`document.querySelector("#compose-body").value.startsWith("Look at this")`)) found.push("a share is taken twice");
        // Attach asks where from
        await p.run(`[...document.querySelectorAll(".compose-bar c-button")].find((b) => b.label === "Attach").querySelector("button").click()`);
        await has(`[...document.querySelectorAll(".c-menu button")].some((b) => b.textContent.includes("Photos"))`, "Attach on a phone does not offer the photos");
        await p.settled();
        await seen("attach-from");
        await p.run(`[...document.querySelectorAll(".c-menu button")].find((b) => b.textContent.includes("Photos"))?.click()`);
        await has(`document.querySelector(".compose .attached")?.textContent.includes("from the gallery.jpg")`, "a photo picked is not attached");
        // a large photo can go smaller; the choice stays for the next one
        await has(`[...document.querySelectorAll(".photo-size option")].map((o) => o.textContent).join("|") === "Small (310.0 KB)|Medium (900.0 KB)|As it is (3.2 MB)" && document.querySelector(".photo-size select").value === "full"`, "a large photo's sizes are not offered");
        await p.settled();
        await seen("photo-size");
        await p.run(`(() => { const s = document.querySelector(".photo-size select"); s.value = "medium"; s.dispatchEvent(new Event("change", { bubbles: true })); })()`);
        await has(`document.querySelector(".compose .attached").textContent.includes("from the gallery.jpg (900.0 KB)") && document.querySelector(".compose .attached").textContent.includes("IMG_2041.jpg") && document.querySelector(".photo-size select").value === "medium"`, "a photo is not made smaller");
        await has(`window.__mail.some((a) => a.do === "draftSave" && a.text.files.at(-1).size === 9e5)`, "a photo made smaller is not kept in the draft");
        await p.run(`[...document.querySelectorAll(".compose-bar c-button")].find((b) => b.label === "Attach").querySelector("button").click()`);
        await has(`[...document.querySelectorAll(".c-menu button")].some((b) => b.textContent.includes("Camera"))`, "Attach on a phone does not offer the camera");
        await p.run(`[...document.querySelectorAll(".c-menu button")].find((b) => b.textContent.includes("Camera"))?.click()`);
        await has(`document.querySelector(".compose .attached")?.textContent.includes("Photo 2026-12-29 14.02.11.jpg (900.0 KB)") && window.__mail.some((a) => a.do === "attach" && a.camera && a.size === "medium")`, "a photo taken is not attached in the size chosen last");
        await p.run(`localStorage.removeItem("mail.photos"); window.__phone = false; import("./app.js").then((m) => m.refresh())`);
        await p.run(`[...document.querySelectorAll(".compose-bar c-button")].find((b) => b.label === "Discard").querySelector("button").click()`);
        await p.until(`!document.querySelector(".compose-form")`);
        // the list pulled down from its top looks for new mail; a little pull,
        // or one of a list scrolled down, does not
        await mail();
        await p.until(`document.querySelector(".items .msg")`);
        await p.settled();
        const looks = () => p.run(`window.__mail.filter((a) => a.do === "takeIn").length`), touch = (type, y) => p.send("Input.dispatchTouchEvent", { type, touchPoints: y === null ? [] : [{ x: 180, y }] });
        const pull = async (far, seenAs) => {
          await touch("touchStart", 400);
          for (let i = 1; i <= 8; i++) await touch("touchMove", 400 + (far * i) / 8);
          if (seenAs) await seen(seenAs);
          await touch("touchEnd", null);
        };
        let was = await looks();
        await pull(60);
        await p.settled();
        if (await looks() !== was) found.push("a small pull looks for new mail");
        await pull(200, "pulled");
        await p.until(`window.__mail.filter((a) => a.do === "takeIn").length === ${was + 1}`).catch(() => { found.push("the list pulled down does not look for new mail"); });
        await p.until(`document.querySelector(".pulled").hidden`).catch(() => { found.push("the ring over the list stays"); });
        // a finger that pulls slowly holds no row: none is picked, held still it is
        const picked = `document.querySelectorAll(".msg.picked").length`, slow = async (by) => {
          await touch("touchStart", 400);
          if (by) await touch("touchMove", 400 + by);
          await p.run("new Promise((r) => { setTimeout(r, 700); })");
          await touch("touchEnd", null);
          await p.settled();
          return await p.run(picked);
        };
        if (await slow(40)) { found.push("a slow pull picks a message"); await p.run(`document.querySelector(".pick-bar c-iconbutton button").click()`); }
        if (await slow(0) !== 1) found.push("a message held is not picked");
        await p.run(`document.querySelector(".pick-bar c-iconbutton button").click()`);
        await p.until(`${picked} === 0`).catch(() => { found.push("a picked message is not let go"); });
        // so does one the browser does not let the page hold, as after a busy moment
        was = await looks();
        await p.run(`(() => { const box = document.querySelector(".items"), send = (type, y) => box.dispatchEvent(new TouchEvent(type, { bubbles: true, cancelable: false, touches: y === null ? [] : [new Touch({ identifier: 1, target: box, clientX: 180, clientY: y })] })); send("touchstart", 400); for (const y of [425, 500, 600]) send("touchmove", y); send("touchend", null); })()`);
        await p.until(`window.__mail.filter((a) => a.do === "takeIn").length === ${was + 1}`).catch(() => { found.push("a pull that cannot be held does not look for new mail"); });
        await p.until(`document.querySelector(".pulled").hidden`).catch(() => { found.push("the ring over the list stays"); });
        await p.run(`document.querySelector(".items").scrollTop = 200`);
        was = await looks();
        await pull(200);
        await p.settled();
        if (await looks() !== was) found.push("a list scrolled down is pulled");
        await p.run(`document.querySelector(".items").scrollTop = 0`);
        await p.run(`document.querySelectorAll(".c-toast").forEach((t) => t.remove()); window.__mail.length = 0;`);
        // the same for a reply, which stands low in the message it answers
        await mail();
        await p.until(`document.querySelector(".items .msg")`);
        await p.run(`document.querySelector(".items .msg").click()`);
        await p.until(`document.querySelector(".phone-acts")`);
        await p.run(`[...document.querySelectorAll(".phone-acts button")].find((b) => b.textContent.trim() === "Reply").click()`);
        await p.until(`document.activeElement?.closest(".reply")`);
        await p.settled();
        await p.resize(390, 380);
        await p.settled();
        const inSight = await p.run(`(() => { const r = document.querySelector(".reply textarea").getBoundingClientRect(); return Math.min(innerHeight, r.bottom) - Math.max(56, r.top); })()`);
        if (inSight < 110) found.push(`with the keyboard up ${inSight} px of a reply are seen`);
        if (process.argv[4]) writeFileSync(`${process.argv[4]}/keyboard-reply.png`, await p.shot());
        await p.resize(390, 844);
        await p.run(`[...document.querySelectorAll(".reply c-button")].find((b) => b.label === "Discard").querySelector("button").click()`);
        await p.until(`!document.querySelector(".reply")`);
        await mail();
        await p.run(`document.querySelectorAll(".c-toast").forEach((t) => t.remove()); window.__mail.length = 0;`);
      }
      const see = async (is, words) => { for (const end = Date.now() + 5000; Date.now() < end; await p.run("new Promise(requestAnimationFrame)")) if (await p.run(is)) return; found.push(words); };
      const pause = () => p.settled();
      const cmd = (name) => p.run(`[...document.querySelectorAll(".cmdbar .cmd button")].find((b) => b.textContent.trim() === "${name}").click()`);
      const row = (id) => p.run(`document.querySelector('.msg[data-id="${id}"]').click()`);
      const shows = (subject, id) => `document.querySelector(".reader h2")?.textContent.startsWith(${JSON.stringify(subject)}) && document.querySelector(".msg.on")?.dataset.id === "${id}"`;
      await mail();
      if (!await expect(list, "the list is not there")) return found;
      await row("3");
      await see(shows("What Ann wrote", "3"), "a sent message does not open");
      if (await p.run(`[...document.querySelectorAll(".cmdbar .cmd button")].some((b) => b.textContent.trim() === "Spam" && !b.disabled)`)) found.push("Spam is offered for a message the person sent");
      // an act on one message, answered once another is open, leaves that one open
      for (const [act, name] of [["markAll", "Spam"], ["label", null]]) {
        await row("1");
        await see(shows("About the boiler", "1"), "the first message does not open");
        await pause();
        await p.run(`window.__held = "${act}"`);
        if (name) await cmd(name);
        else await p.run(`(() => { [...document.querySelectorAll(".cmdbar .cmd button")].find((b) => b.textContent.trim() === "Label").click(); const i = document.querySelector(".label-field input"); i.value = "work"; i.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })); })()`);
        await p.run("window.__held = null");
        await row("2");
        await see(shows("A subject that", "2"), "the second message does not open");
        await p.run("window.__answer()");
        await pause();
        if (!await p.run(shows("A subject that", "2"))) found.push(`${act}, answered late, closes the message opened since`);
        if (await p.run(`[...document.querySelectorAll(".tags > *")].some((t) => t.textContent.trim() === "work")`)) found.push("a label is shown on another message than its own");
      }
      const tells = (words) => `[...document.querySelectorAll(".c-toast")].find((t) => t.textContent.trim().startsWith("${words}"))`;
      const picksIn = (name) => p.run(`[...document.querySelectorAll(".c-menu button")].find((b) => b.querySelector(".words").textContent.trim() === "${name}")?.click()`);
      const there = (id) => `Boolean(document.querySelector('.msg[data-id="${id}"]'))`;
      // a conversation: one row with its count; the others stand around the
      // message, unread ones open, and an archive takes all of it
      await mail();
      await see(there("1"), "the first message is not listed");
      if (!await p.run(`document.querySelector('.msg[data-id="1"] .many')?.textContent === "3"`)) found.push("a row does not say how many messages it stands for");
      // under it the message's first words, as text and on one line; no line where they are not known
      const start = (id) => `document.querySelector('.msg[data-id="${id}"] .start')`;
      if (!await p.run(`((s) => s?.textContent.startsWith("It is loud again. <b>Could") && s.checkVisibility() && s.offsetHeight < 24 && s.getBoundingClientRect().right <= s.closest(".msg").getBoundingClientRect().right)(${start("1")})`)) found.push("a row does not show the message's first words on a line");
      if (await p.run(`Boolean(${start("30")})`)) found.push("a row has a line for words it does not know");
      await row("1");
      const heads = `[...document.querySelectorAll(".turn-head")].map((h) => h.querySelector("b").textContent + h.ariaExpanded).join()`;
      await see(`${heads} === "Youfalse,bobtrue" && document.querySelector(".turn .text-body")?.checkVisibility()`, "the conversation is not around its message, the unread one open");
      await see(`window.__mail.some((a) => a.do === "mark" && a.id === "40" && a.read)`, "an unread message shown open is not marked read");
      await p.run(`document.querySelector(".turn-head").click()`);
      await see(`${heads} === "Youtrue,bobtrue"`, "a message of the conversation does not open");
      await p.run(`document.querySelector(".turn .link").click()`);
      await see(`document.querySelector(".ask-open .host")?.textContent === "example.com"`, "a link in an earlier message does not ask");
      // a long one: its middle is behind one line, an unread one stands
      await p.run("window.__long = 12");
      await mail();
      await row("30");
      // a mailing from a sender that was checked is left by the link it names, asked for as any
      const leave = `[...document.querySelectorAll(".sender c-button")].find((b) => b.label === "Unsubscribe")`;
      await see(`Boolean(${leave})`, "a mailing has no Unsubscribe");
      await p.run(`${leave}.click()`);
      await see(`document.querySelector(".ask-open .host")?.textContent === "example.com"`, "Unsubscribe does not ask first");
      await p.run(`document.querySelector(".ask-open .go").click()`);
      await see(`window.__mail.some((a) => a.do === "openLink" && a.id === "30" && a.index === 0)`, "Unsubscribe does not open the link");
      await row("2");
      await see(`document.querySelector(".sender .route")?.textContent.includes("somebody.with")`, "the unverified message is not open");
      if (await p.run(`Boolean(${leave})`)) found.push("a sender nobody vouches for is offered Unsubscribe");
      // on paper, by the menu and by its key: the message that is open, and it alone
      const printed = (n) => `((all) => all.length === ${n} && all.every((a) => a.id === "2" && /\\d/.test(a.when)))(window.__mail.filter((a) => a.do === "print"))`;
      if (await p.run(`document.querySelector(".sender .about")?.checkVisibility() ?? false`)) await p.run(`document.querySelector(".sender .about button").click()`);
      else await p.run(`document.querySelector(".phone-acts c-iconbutton button").click()`);
      await see(`[...document.querySelectorAll(".c-menu button")].some((b) => b.textContent.trim() === "Print")`, "a message cannot be printed");
      await picksIn("Print");
      await see(printed(1), "Print does not print the open message");
      await see(`!document.querySelector(".c-menu")`, "the menu stays after Print");
      if (await p.run(`(() => { const ev = new KeyboardEvent("keydown", { key: "p", ctrlKey: true, bubbles: true, cancelable: true }); document.body.dispatchEvent(ev); return !ev.defaultPrevented; })()`)) found.push("Ctrl + P prints the window");
      await see(printed(2), "Ctrl + P does not print the open message");
      // exactly that address goes to the Trash from now on, and Undo or the same menu ends it
      const sender = async (item) => {
        if (await p.run(`document.querySelector(".sender .about")?.checkVisibility() ?? false`)) await p.run(`document.querySelector(".sender .about button").click()`);
        else { await p.run(`document.querySelector(".phone-acts c-iconbutton button").click()`); await see(`document.querySelector(".c-menu")`, "More does not open"); await picksIn("The sender"); }
        await see(`[...document.querySelectorAll(".c-menu button")].some((b) => b.textContent.trim() === ${JSON.stringify(item)})`, `the sender's menu has no ${item}`);
        await picksIn(item);
      };
      const rules = await p.run("window.__rules.length"), blocked = (n) => `window.__rules.length === ${rules} + ${n}`;
      await sender("Block sender");
      await see(`${blocked(1)} && ((r) => r.from === "somebody.with.a.long.address@mail.example.com" && r.trash && !r.to && !r.words)(window.__rules.at(-1))`, "a blocked sender has no filter of exactly its address");
      await sender("Unblock sender");
      await see(blocked(0), "a sender does not come off the block");
      // a member by the whole address, that nobody outside has
      await row("1");
      await see(`document.querySelector(".sender .route")?.textContent.startsWith("bob")`, "the member's message is not open");
      await sender("Block sender");
      await see(`${blocked(1)} && window.__rules.at(-1).from === "bob@example.com"`, "a member is not blocked by the whole address");
      await sender("Unblock sender");
      await see(blocked(0), "a member does not come off the block");
      await row("30"); await pause(); await row("1");
      const lines = `document.querySelectorAll(".turn").length`;
      await see(`${lines} === 3 && document.querySelector(".earlier")?.label === "9 earlier messages"`, "a long conversation's middle is not behind one line");
      await p.run(`document.querySelector(".earlier button").click()`);
      await see(`${lines} === 12 && !document.querySelector(".earlier")`, "the earlier messages do not show");
      await p.run("window.__long = 0");
      if (width === 1280) {
        // a small window gives its room to the message, until the folders are asked for
        const folders = `document.querySelector(".folders").checkVisibility()`;
        if (!await p.run(folders)) found.push("no folders in a large window");
        await p.resize(800, 600);
        await see(`!${folders}`, "a small window has the folders beside a narrow message");
        await p.run(`document.querySelector('.cmdbar button[aria-label="Show or hide folders"]').click()`);
        await see(folders, "the folders do not come when asked for");
        await p.run(`document.querySelector('.cmdbar button[aria-label="Show or hide folders"]').click()`);
        if (await p.run(folders)) found.push("the folders do not go when asked to");
        await p.run(`document.querySelector('.cmdbar button[aria-label="Show or hide folders"]').click()`);
        await p.resize(1280, 720);
        // and at the size the app opens at, a search's heading is whole
        await p.resize(960, 680);
        for (const w of [960, 800, 721]) {
          await p.resize(w, 680);
          await see(`(() => { const b = document.querySelector(".cmdbar"); return b.scrollWidth <= b.clientWidth && [...b.querySelectorAll('.cmd')].filter((c) => c.checkVisibility() && c.clientWidth > 30).length >= 9; })()`, `the buttons over the mail have no room at ${w}`);
        }
        await p.resize(960, 680);
        if (!await p.run(`(() => { const b = [...document.querySelectorAll(".cmdbar .cmd")].find((c) => c.textContent === "Archive"); b.dispatchEvent(new PointerEvent("pointerover", { bubbles: true })); return b.dataset.tip === "Archive"; })()`)) found.push("a button that is an icon alone does not say what it does");
        await p.run(`document.querySelector("c-header").dispatchEvent(new CustomEvent("search", { detail: "boiler" }))`);
        await see(`(() => { const h = document.querySelector(".list-head h1"); return h.textContent === "Results" && h.scrollWidth <= h.clientWidth; })()`, "a search's heading is cut off in a window as it opens");
        // a day in a search is sent as the moment it began here; one there is not stays as typed
        await p.run(`document.querySelector("c-header").dispatchEvent(new CustomEvent("search", { detail: "loud after:2026-03-09 before:2026 before:2026-1 after:2026-13" }))`);
        await see(`window.__mail.some((a) => a.do === "list" && a.filter.text === "loud after:" + new Date(2026, 2, 9) / 1000 + " before:" + new Date(2026, 0, 1) / 1000 + " before:" + new Date(2026, 0, 1) / 1000 + " after:2026-13")`, "a day in a search does not reach the app as a moment");
        await p.run(`document.querySelector('.list-head [aria-label="Clear search"]').click()`);
        await p.resize(1280, 720);
        await see(there("1"), "the list does not come back after a search");
        await row("1");
      }
      // files dropped on the window go into the answer being written
      const drops = (d) => p.run(`window.dispatchEvent(new CustomEvent("commonty-drop", { detail: ${d} }))`);
      const dropped = `window.__mail.filter((a) => a.do === "attachDropped").length`;
      await drops(`"dropped"`);
      if (await p.run(dropped)) found.push("files dropped with nothing being written are taken");
      await p.run(`[...document.querySelectorAll(".cmdbar .cmd button, .phone-acts button")].find((b) => b.checkVisibility() && b.textContent.trim() === "Reply").click()`);
      await see(`document.querySelector(".reply textarea")`, "no answer to drop files into");
      await drops("true");
      if (!await p.run(`document.querySelector(".reply").matches(".over")`)) found.push("files held over an answer do not show where they go");
      await drops(`"dropped"`);
      await see(`!document.querySelector(".reply").matches(".over") && document.querySelector(".reply .attached").textContent.includes("dropped 0.txt")`, "a dropped file is not in the answer");
      await drops(`"dropped"`);
      await see(`document.querySelectorAll(".reply .attached button").length === 2`, "a second drop does not add to the first");
      await p.run(`[...document.querySelectorAll(".reply button")].find((b) => b.textContent.trim() === "Discard").click()`);
      // a file with a viewer is looked at over the mail; one without is only saved
      await row("2");
      const views = `[...document.querySelectorAll(".file-chip c-button")].map((b) => b.label).filter((l) => l !== "Save").join()`;
      await see(`${views} === "View,View"`, "the PDF and the picture, and only they, do not offer View");
      // both at once, by one press; it says how many there were
      await p.run(`document.querySelector(".files .save-all button").click()`);
      await see(`window.__mail.filter((a) => a.do === "saveAll" && a.id === "2").length === 1 && document.querySelector(".c-toasts, .c-toast")?.textContent.includes("Saved 2 files")`, "Save all does not save the message's files");
      const over = `Boolean(document.querySelector(".file-over"))`, bar = (l) => `document.querySelector('.fv-bar [aria-label="${l}"]')`;
      const view = (name) => p.run(`[...document.querySelectorAll(".file-chip")].find((c) => c.textContent.includes("${name}")).querySelector("c-button button").click()`);
      await view("roof.png");
      await see(`document.querySelector(".file-over c-preview")?.dataset.state === "done" && document.querySelector(".fv-bar .name").textContent === "roof.png" && document.querySelector(".fv-bar .count").textContent === "2 of 2"`, "an attached picture is not shown");
      if (await p.run(`window.__parts.splice(0).join()`) !== ["0", "30", "60"].map((at) => `322031 ${at}`).join()) found.push("a file is not read in its parts, by its message and place");
      if (!await p.run(`${bar("Next")}.disabled && !${bar("Previous")}.disabled`)) found.push("the last file offers a next one, or no way to the one before");
      await p.run(`${bar("Save")}.click()`);
      await see(`window.__mail.some((a) => a.do === "save" && a.id === "2" && a.index === 1)`, "Save over a file does not save that one");
      await p.run(`${bar("Back")}.click()`);
      if (!await p.run(`!${over} && ${shows("A subject that", "2")}`)) found.push("Back does not close the file and leave the message");
      // Back of the phone and of the header too, and another screen
      await view("roof.png");
      await p.run(`import("./app.js").then(async (m) => { window.__took = (await import("./screens/mail/mail.js")).mail.back(); })`);
      await see(`window.__took === true && !${over} && ${shows("A subject that", "2")}`, "the device's Back does not close the file alone");
      // a PDF covers the mail: no key acts on what is behind it, Esc closes it
      if (width >= 1000) {
        await p.run(`(() => { const T = window.__TAURI__.core, was = T.invoke; T.convertFileSrc = () => "data:,"; T.invoke = async (c, a) => c === "open_mail_pdf" ? "s1" : c === "pdf" && a.action.do === "close" ? void (window.__shutPdf = (window.__shutPdf ?? 0) + 1) : c === "pdf" ? window.__lockedPdf && a.action.do === "info" ? { locked: true } : a.action.do === "unlock" ? { open: false } : { title: "plan", pages: [{ w: 612, h: 792 }], links: [], lines: [], form: false, contents: null } : was(c, a); })()`);
        await view("plan.pdf");
        await see(over, "a PDF does not open over the mail");
        const press = (k) => p.run(`(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key: "${k}", bubbles: true, cancelable: true }))`);
        const acts = `window.__mail.filter((a) => !["list", "takeIn", "sendWaiting"].includes(a.do)).length`;
        const had = await p.run(acts);
        for (const k of ["e", "j", "u", "!", "r", "x"]) { await press(k); await pause(); }
        if (!await p.run(`${over} && ${shows("A subject that", "2")}`) || await p.run(acts) !== had) found.push("a key acts on the mail behind a PDF");
        if (await p.run(over)) {
          await press("Escape");
          await see(`!${over} && ${shows("A subject that", "2")}`, "Esc does not close the PDF and leave the message");
        }
        // one with a password asks for it over the mail, and can be closed without it
        await p.run(`window.__lockedPdf = true`);
        await view("plan.pdf");
        const tools = `[...document.querySelectorAll(".pdfv-tools button")].filter((b) => b.checkVisibility()).map((b) => b.ariaLabel).join()`;
        await see(`Boolean(document.querySelector(".pdfv-locked input")) && !${tools}`, "a PDF with a password does not ask for it over the mail");
        await p.run(`(() => { const f = document.querySelector(".pdfv-locked c-field"); f.value = "tulip-42"; document.querySelector(".pdfv-locked c-button button").click(); })()`);
        await see(`document.querySelector(".pdfv-locked .wrong")?.textContent.includes("not the password") && !document.querySelector(".pdfv-locked input").value`, "a wrong password is not said, or stays in the field");
        await p.run(`${bar("Back")}.click()`);
        await see(`!${over} && window.__shutPdf >= 2`, "a PDF with a password does not close");
      }
      // the labels: a colour given to one is on its rows and in its message, and they stand as they are put
      {
        const again = () => p.run(`window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["mail"] } }))`);
        const inMenu = async (name) => { await see(`[...document.querySelectorAll(".c-menu button")].some((b) => b.textContent.trim() === "${name}")`, `no ${name} in the menu`); await p.run(`[...document.querySelectorAll(".c-menu button")].find((b) => b.textContent.trim() === "${name}")?.click()`); await see(`!document.querySelector(".c-menu")`, `${name} leaves the menu open`); };
        const RED = "rgb(192, 57, 43)", asked = (a) => `JSON.stringify(window.__mail.findLast((x) => x.do.startsWith("label"))) === ${JSON.stringify(JSON.stringify(a))}`;
        await p.run(`window.__labels = ["house", "tax", "trips"]; window.__colours = { tax: "a colour of later" }; window.__listed = false`);
        await mail();
        await see("window.__listed", "the list is not asked for");
        await pause();
        const lines = `[...document.querySelectorAll(".label-lines .folder-line")].map((l) => l.dataset.key).join()`;
        if (width > 720) {
          await see(`${lines} === "house,tax,trips"`, "the labels are not in the column");
          const more = (l) => p.run(`document.querySelector('.label-lines [data-key="${l}"] c-iconbutton button').click()`);
          await more("house");
          await inMenu("Red");
          await see(`getComputedStyle(document.querySelector('.label-lines [data-key="house"] .icon')).color === "${RED}"`, "the column does not show a label's colour");
          await more("trips");
          await inMenu("Move up");
          await see(`${lines} === "house,trips,tax" && ${asked({ do: "labelPut", label: "trips", before: "tax" })}`, "Move up does not move a label");
          // dragged to the end, and what the app then says is no other order
          await p.run(`(() => { const row = document.querySelector(".label-lines"), a = row.querySelector('[data-key="house"]'), r = a.getBoundingClientRect(), b = [...row.querySelectorAll(".folder-line")].at(-1).getBoundingClientRect(); const ev = (t, on, x, y) => on.dispatchEvent(new PointerEvent(t, { bubbles: true, cancelable: true, pointerId: 7, pointerType: "mouse", button: 0, clientX: x, clientY: y })); ev("pointerdown", a.querySelector(".folder"), r.left + 40, r.top + 10); ev("pointermove", row, r.left + 40, r.top + 30); ev("pointermove", row, r.left + 40, b.bottom + 2); ev("pointerup", row, r.left + 40, b.bottom + 2); })()`);
          await see(`${lines} === "trips,tax,house" && ${asked({ do: "labelPut", label: "house", before: null })}`, "a label is not dragged to the end");
          await p.run(`document.querySelector('.label-lines [data-key="tax"] .folder').focus(); document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", altKey: true, bubbles: true }))`);
          await see(`${lines} === "tax,trips,house" && document.activeElement.textContent === "tax"`, "Alt with an arrow does not move a label");
          await again();
          await pause();
          if (!await p.run(`${lines} === "tax,trips,house"`)) found.push("the labels are in another order once they are read again");
        } else {
          const over = () => p.run(`document.querySelector(".phone-tabs c-iconbutton button").click()`);
          await over();
          await inMenu("house");
          await see(`document.querySelector(".list-head h1").textContent === "house"`, "a label does not open on a phone");
          await over();
          await see(`document.querySelector(".c-menu")`, "the menu over a label's list does not open");
          // (another menu opens in its place)
          await p.run(`[...document.querySelectorAll(".c-menu button")].find((b) => b.textContent.trim() === "Colour and place")?.click()`);
          await inMenu("Red");
          await mail();
        }
        await see(`document.querySelector('.msg[data-id="2"] .label-dot') && getComputedStyle(document.querySelector('.msg[data-id="2"] .label-dot')).backgroundColor === "${RED}" && document.querySelectorAll(".msg .label-dot").length === 1`, "a message's row does not show its label's colour");
        if (process.argv[4]) writeFileSync(`${process.argv[4]}/labels-${width}.png`, await p.shot());
        await row("2");
        await see(`[...document.querySelectorAll(".tags .chip")].map((c) => Boolean(c.querySelector(".label-dot"))).join() === "false,true"`, "an open message does not show its label's colour");
        await p.run(`window.__labels = []; window.__colours = {}`);
        await mail();
        await see(`!document.querySelector(".label-lines")`, "labels that are gone stay in the column");
        if (width > 720 && await p.run(`[...document.querySelectorAll(".folders .folder")].some((f) => f.offsetHeight < 34)`)) found.push("the folders are squeezed in a low window");
        await p.run("window.__labels = null");
      }
      // snoozed: out of the inbox until a time, listed with it, and back; by
      // the clock too, at the top where it came back
      {
        const picksIn = (name) => p.run(`[...document.querySelectorAll(".c-menu button")].find((b) => b.querySelector(".words").textContent === "${name}")?.click()`);
        const sleeps = "window.__mail.filter((a) => a.do === 'snooze')";
        await mail();
        await see(there("1"), "the first message is not listed");
        await row("1");
        await see(shows("About the boiler", "1"), "the first message does not open for Snooze");
        const menu = async () => {
          if (width > 720) await cmd("Snooze");
          else { await p.run(`document.querySelector(".phone-acts c-iconbutton button").click()`); await see(`document.querySelector(".c-menu")`, "More does not open for Snooze"); await picksIn("Snooze"); }
          await see(`[...document.querySelectorAll(".c-menu .words")].some((w) => w.textContent === "Tomorrow")`, "Snooze offers no times");
        };
        await menu();
        if (process.argv[4]) writeFileSync(`${process.argv[4]}/snooze-${width}.png`, await p.shot());
        await picksIn("Pick a time");
        await see(`document.querySelectorAll(".pick-time input").length === 2`, "a time cannot be picked");
        if (process.argv[4]) writeFileSync(`${process.argv[4]}/snooze-pick-${width}.png`, await p.shot());
        const day = (d) => p.run(`(() => { const f = document.querySelector(".pick-time c-field"); f.value = "${d}"; [...document.querySelectorAll(".c-popup-foot button")].find((b) => b.textContent.trim() === "Snooze").click(); })()`);
        await day("2020-02-03");
        await see(`document.querySelector(".pick-time")?.innerText.includes("That time has passed")`, "a time that has passed is taken");
        await day("2099-02-03");
        await see(`!${there("1")} && ${tells("Snoozed until")}`, "a snoozed message stays in the inbox");
        if (!await p.run(`${sleeps}.at(-1).emails[0].until === new Date(2099, 1, 3, 8) / 1000`)) found.push("the time picked is not the person's own clock's");
        if (width > 720) await press("Snoozed"); else { await p.run(`document.querySelector(".phone-tabs c-iconbutton button").click()`); await see(`document.querySelector(".c-menu")`, "the menu over the list does not open"); await picksIn("Snoozed"); }
        await see(`${there("1")} && document.querySelectorAll(".items .msg").length === 1 && !document.querySelector(".items .day") && document.querySelector(".msg .time").textContent.includes("2099")`, "Snoozed does not list it with its time");
        if (process.argv[4]) writeFileSync(`${process.argv[4]}/snoozed-${width}.png`, await p.shot());
        await row("1");
        await see(`${shows("About the boiler", "1")} && document.querySelector(".reader").innerText.includes("Snoozed until")`, "a snoozed message does not say so");
        await menu();
        await picksIn("Back to the inbox now");
        await see(`!${there("1")}`, "back in the inbox, it is still under Snoozed");
        await mail();
        await see(there("1"), "a message does not come back from Snoozed");
        // by the clock: the list is read again by itself
        await p.run(`(async () => { const { invoke } = window.__TAURI__.core; const first = document.querySelector(".items .msg:last-of-type").dataset.id; window.__late = first; await invoke("mail", { action: { do: "snooze", emails: [{ ids: [first], until: Date.now() / 1000 + 2 }] } }); })()`);
        await mail();
        await see(`![...document.querySelectorAll(".items .msg")].some((m) => m.dataset.id === window.__late)`, "a snoozed message is in the inbox");
        await see(`document.querySelector(".items .msg")?.dataset.id === window.__late && document.querySelector(".items .day")?.textContent === "Today"`, "a snoozed message does not come back by itself, at the top");
        await p.run(`window.__TAURI__.core.invoke("mail", { action: { do: "snooze", emails: [{ ids: [window.__late], until: null }] } })`);
        await mail();
      }
      // the signature: in a new mail, which is no draft until something is written; written anew, and of two the other taken
      {
        const body = `document.querySelector("#compose-body")`, saves = "window.__mail.filter((a) => a.do === 'draftSave').length", opens = () => p.run(`import("./app.js").then((m) => { m.go("compose"); })`);
        const before = await p.run(saves);
        await opens();
        await see(`${body}?.value === "\\n\\nAnn Bell\\nGarden 4" && ${body}.selectionStart === 0`, "a new email has no signature under it");
        if (process.argv[4]) writeFileSync(`${process.argv[4]}/signed-${width}.png`, await p.shot());
        await p.run(`[...document.querySelectorAll(".compose-bar button")].find((b) => b.textContent.trim() === "Close").click()`);
        await see(`document.querySelector(".mail .msg")`, "a new email does not close");
        if (await p.run(saves) !== before) found.push("a new email with a signature alone is kept as a draft");
        await p.run(`import("./app.js").then((m) => { m.go("mailSettings"); })`);
        const act = (name) => p.run(`[...document.querySelectorAll("c-settings .sect:nth-child(5) c-row button")].find((b) => b.textContent.trim() === "${name}")?.click()`), says = `document.querySelector("c-settings .sect:nth-child(5)")?.innerText`;
        await see(`${says}?.includes("Ann Bell, Garden 4") && ${says}.includes("From another device")`, "the settings do not show the signature and the other");
        await act("Use");
        await see(`${says}?.includes("From another device") && window.__signed.text.startsWith("A. Bell") && window.__signed.copies[0].text.startsWith("Ann Bell")`, "the other signature is not taken");
        await act("Delete");
        await see(`!${says}?.includes("From another device")`, "a copy is not deleted");
        await act("Edit");
        await see(`document.querySelector(".c-popup textarea")?.value.startsWith("A. Bell")`, "the signature does not open");
        await p.run(`(() => { document.querySelector(".c-popup textarea").value = "Ann Bell\\nGarden 4"; [...document.querySelectorAll(".c-popup-foot button")].find((b) => b.textContent.trim() === "Save").click(); })()`);
        await see(`!document.querySelector(".c-popup") && ${says}?.includes("Ann Bell, Garden 4")`, "a signature is not saved");
        await mail();
        await see(`document.querySelector('.msg[data-id="1"]')`, "Mail does not come back from its settings");
      }
      // the person's folders: moved there by the menu, back by Undo, dragged there, and deleted
      const here = `[...document.querySelectorAll(".items .msg")].map((m) => m.dataset.id).join()`;
      const undoes = () => p.run(`[...document.querySelectorAll(".c-toast button")].findLast((b) => b.textContent === "Undo")?.click()`);
      // a part of the column is folded away and stays so; on a phone the menu has
      // the Archive and the Trash before the folders, and what is unread in these
      if (width > 720) {
        const part = (name) => `[...document.querySelectorAll(".folders .fold")].find((b) => b.textContent.startsWith("${name}"))`;
        const shown = `[...document.querySelectorAll(".folders .folder-line .folder[data-to]")].map((f) => f.dataset.to).join()`;
        const all = await p.run(shown);
        await p.run(`${part("Folders")}.click()`);
        await see(`${shown} === "" && ${part("Folders")}.ariaExpanded === "false" && ${part("Folders")}.textContent === "Folders1,234" && document.activeElement === ${part("Folders")}`, "the folders are not folded away");
        await p.run(`import("./app.js").then((m) => m.go("home"))`);
        await mail();
        await see(`${shown} === "" && localStorage.getItem("mail.folded") === '["Folders"]'`, "the folders do not stay folded away");
        await p.run(`${part("Folders")}.click()`);
        await see(`${shown} === ${JSON.stringify(all)} && ${JSON.stringify(all)} !== ""`, "the folders do not come back");
      } else {
        await p.run(`document.querySelector(".phone-tabs c-iconbutton button").click()`);
        await see(`document.querySelector(".c-menu")`, "the menu over the list does not open");
        await see(`(() => { const all = [...document.querySelectorAll(".c-menu button")].map((b) => b.textContent.trim()), at = (x) => all.indexOf(x); return at("Archive") >= 0 && at("Archive") < at("Trash") && at("Trash") < at("Trips") && at("Work1,234 unread") > at("Trips"); })()`, "the phone's menu has the folders first, or not what is unread in them");
        if (process.argv[4]) writeFileSync(`${process.argv[4]}/menu-${width}.png`, await p.shot());
        await p.run(`document.querySelector(".c-menu").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }))`);
        await see(`!document.querySelector(".c-menu")`, "Esc does not close the menu over the list");
      }
      const inFolder = async (name) => {
        if (width > 720) await p.run(`document.querySelector('.folder[data-to="${name}"]').click()`);
        else { await p.run(`document.querySelector(".phone-tabs c-iconbutton button").click()`); await see(`document.querySelector(".c-menu")`, "the menu over the list does not open"); await picksIn(name.replaceAll("/", " / ")); }
        await see(`document.querySelector(".list-head h1").textContent === "${name.split("/").at(-1)}"`, `the folder ${name} does not open`);
      };
      await mail();
      await see(there("1"), "the first message is not listed");
      await row("1");
      await see(shows("About the boiler", "1"), "the first message does not open");
      const opensMove = async () => {
        if (width > 720) await cmd("Move");
        else { await p.run(`document.querySelector(".phone-acts c-iconbutton button").click()`); await see(`document.querySelector(".c-menu")`, "More does not open"); await picksIn("Move"); }
        await see(`document.querySelector(".c-picker")`, "Move does not open");
      };
      await opensMove();
      const to = `[...document.querySelectorAll(".c-picker .pick-line .pick-words")].map((w) => w.textContent).join()`;
      const picksTo = (name) => p.run(`[...document.querySelectorAll(".c-picker .pick-line")].find((l) => l.querySelector(".pick-words").textContent === "${name}")?.click()`);
      const narrows = (text) => p.run(`(() => { const i = document.querySelector(".c-picker input"); i.value = "${text}"; i.dispatchEvent(new Event("input", { bubbles: true })); })()`);
      const enters = () => p.run(`document.querySelector(".c-picker input").dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }))`);
      await see(`${to} === "Archive,Trips,Work,Work / Clients with a rather long name,New folder,Always, for mail like this"`, "Move does not offer the folders");
      // typed into: the folders that say so, and one there is not yet
      await narrows("rather");
      await see(`${to} === "Work / Clients with a rather long name,New: rather"`, "Move is not narrowed by what is typed");
      if (process.argv[4]) writeFileSync(`${process.argv[4]}/move-${width}.png`, await p.shot());
      await narrows("Tax papers");
      await see(`${to} === "New: Tax papers"`, "Move does not offer to make a folder that is typed");
      await enters();
      await see(`!${there("1")} && ${tells("Moved to Tax papers")}`, "a folder that is typed is not made, or the message not moved there");
      await undoes();
      await p.run(`import("./app.js").then((m) => m.invoke("mail", { action: { do: "folderRemove", folder: "Tax papers" } }))`);
      await mail();
      await see(there("1"), "Undo does not bring back what went to a new folder");
      await row("1");
      await see(shows("About the boiler", "1"), "the message does not open again after Undo");
      await opensMove();
      await narrows("work");
      await enters();
      await see(`!${there("1")} && ${tells("Moved to Work")}`, "a message moved to a folder stays in the inbox");
      await inFolder("Work");
      await see(`${here} === "1"`, "a message moved to a folder is not in it");
      // searched from there: all mail, each saying where it stands, or that folder alone
      const search = (text) => p.run(`(() => { window.__mail = window.__mail.filter((a) => a.do !== "list"); document.querySelector("c-header").dispatchEvent(new CustomEvent("search", { detail: "${text}" })); })()`);
      const last = (is) => `(({ filter: f }) => ${is})(window.__mail.findLast((a) => a.do === "list") ?? { filter: {} })`;
      const only = (words) => `[...document.querySelectorAll(".pick-rest button")].filter((b) => b.checkVisibility() && b.textContent === "${words}")`;
      await search("boiler");
      await see(`${last("f.text === 'boiler' && !f.folder")} && ${only("Only in Work")}.length === 1`, "a search from a folder does not offer that folder alone");
      await see(`document.querySelector('.msg[data-id="1"] .stands-in')?.textContent === "Work"`, "a message found does not say which folder it is in");
      if (await p.run(`(() => { const r = document.querySelector('.msg[data-id="1"]'), b = r.querySelector(".stands-in").getBoundingClientRect(); return b.width < 10 || b.right > r.getBoundingClientRect().right; })()`)) found.push("the folder of a message found is cut off");
      if (process.argv[4]) writeFileSync(`${process.argv[4]}/found-${width}.png`, await p.shot());
      await p.run(`${only("Only in Work")}[0].click()`);
      await see(`${last("f.text === 'boiler' && f.folder === 'Work'")} && ${only("In all mail")}.length === 1 && ${here} === "1" && !document.querySelector(".stands-in")`, "a search is not of the folder alone");
      // of what is found, what has a file
      const showing = (what) => p.run(`(() => { const i = document.querySelector(".list-head c-select select"); i.value = "${what}"; i.dispatchEvent(new Event("change", { bubbles: true })); })()`);
      await showing("files");
      await see(last("f.text === 'boiler has:attachment'"), "a search is not narrowed to mail with files");
      await showing("all");
      await search("boiler loud");
      await see(last("f.text === 'boiler loud' && f.folder === 'Work'"), "a search typed on leaves its folder");
      await p.run(`${only("In all mail")}[0].click()`);
      await see(last("f.text === 'boiler loud' && !f.folder"), "a search does not go back to all mail");
      await p.run(`document.querySelector('.list-head [aria-label="Clear search"]').click()`);
      await see(`${last("!f.text && f.folder === 'Work'")} && ${here} === "1" && document.querySelector(".list-head h1").textContent === "Work" && !${only("Only in Work")}.length && ![...document.querySelectorAll(".list-head option")].some((o) => o.value === "files")`, "a search that ends does not go back to its folder");
      await row("1");
      await see(shows("About the boiler", "1"), "a message in a folder does not open");
      if (await p.run(`document.querySelector(".reader .tags")?.innerText.includes("Work")`)) found.push("a folder's name stands at its mail as a label");
      await undoes();
      await see(`${here} === ""`, "Undo leaves a message in the folder");
      await mail();
      await see(there("1"), "Undo does not bring a message back from a folder");
      // always for mail like it: a filter from the open message, with the mail it takes
      await row("1");
      await see(shows("About the boiler", "1"), "the first message does not open again");
      await opensMove();
      await see(`${to}.endsWith("Always, for mail like this")`, "Move offers no filter");
      await picksTo("Always, for mail like this");
      await see(`document.querySelector(".filter-form")`, "the filter does not open");
      await see(`document.querySelector(".filter-count")?.textContent === "1,234 emails here match" && document.querySelectorAll(".filter-hit").length > 2`, "a filter does not show the mail it takes");
      const put = (label, value) => p.run(`(() => { const f = [...document.querySelectorAll(".filter-form c-select, .filter-form c-field, .filter-form c-check, .filter-here")].find((x) => x.textContent.startsWith(${JSON.stringify(label)})), i = f.querySelector("select, input"); if (i.type === "checkbox") return i.click(); i.value = ${JSON.stringify(value)}; i.dispatchEvent(new Event(i.tagName === "SELECT" ? "change" : "input", { bubbles: true })); })()`);
      const wide = await p.run(`(() => { const b = document.querySelector(".c-popup-body"), r = document.querySelector(".c-popup").getBoundingClientRect(); return b.scrollWidth > b.clientWidth || r.right > innerWidth || r.bottom > innerHeight; })()`);
      if (wide) found.push("the filter is wider than its window");
      const pic = process.argv[4];
      if (pic) writeFileSync(`${pic}/filter-${width}.png`, await p.shot());
      if (!await p.run(`(() => { const r = document.querySelector(".filter-here").getBoundingClientRect(), f = document.querySelector(".c-popup-foot").getBoundingClientRect(); return r.height > 0 && r.top >= f.top && r.bottom <= Math.min(f.bottom, innerHeight); })()`)) found.push("the choice for the mail already here is out of sight");
      const saves = () => p.run(`[...document.querySelectorAll(".c-popup-foot button")].find((b) => b.textContent.trim() === "Save").click()`);
      await saves();
      await pause();
      if (!await p.run(`document.querySelector(".filter-form") && window.__rules.length === 1`)) found.push("a filter that does nothing is saved");
      // the folder can be made on the way
      await put("Put it in", "+");
      await see(`[...document.querySelectorAll(".c-popup")].some((x) => x.ariaLabel === "New folder")`, "no new folder from the filter");
      await p.run(`(() => { const x = [...document.querySelectorAll(".c-popup")].at(-1); x.querySelector("input").value = "Bob"; x.querySelector("form").requestSubmit(); })()`);
      await see(`document.querySelectorAll(".c-popup").length === 1 && [...document.querySelectorAll(".filter-form select")].at(-1).value === "f:Bob"`, "a folder made for a filter is not chosen in it");
      await put("Also for", "");
      // by Enter in a field
      await p.run(`document.querySelector(".filter-form input").focus()`);
      await p.key("Enter", 13, "\r");
      await see(`!document.querySelector(".c-popup") && ${tells("Filter saved, done with 1,234 emails")}`, "a filter is not saved");
      if (await p.run(`(() => { const r = window.__rules.at(-1); return r.from !== "bob" || r.folder !== "Bob" || r.trash || r.archive || r.read; })()`)) found.push("a filter is not saved as it was made");
      await undoes();
      await see(`window.__mail.at(-1).do !== "ruleRun" && window.__mail.filter((a) => a.do === "ruleUndo" && a.run === 7).length === 1 && ${tells("The mail is back as it was")} && !${tells("done with 1,234")}`, "what a filter did is not taken back, or not once");
      // in the settings: changed, deleted and back
      await p.run(`import("./app.js").then((m) => m.go("mailSettings"))`);
      const rowsOf = (title) => `[...[...document.querySelectorAll("c-settings .sect")].find((s) => s.querySelector("h2, h3")?.textContent.trim() === "${title}").querySelectorAll("c-row")]`;
      const listed = (n, title = "Filters") => `${rowsOf(title)}.filter((r) => r.textContent.includes("Change")).length === ${n}`;
      await see(listed(2), "the filters are not listed");
      await p.run(`[...document.querySelectorAll("c-settings .sect:nth-child(3) c-row button")].findLast((b) => b.textContent === "Delete").click()`);
      await see(listed(1), "a filter is not deleted");
      await undoes();
      await see(listed(2), "Undo does not bring a filter back");
      // groups: a new one out of another program's list, changed, deleted and back
      const inGroups = (name) => p.run(`${rowsOf("Groups")}.flatMap((r) => [...r.querySelectorAll("button")]).findLast((b) => b.textContent === "${name}").click()`);
      await see(listed(2, "Groups"), "the groups are not listed");
      await inGroups("New group");
      await see(`document.querySelector(".group-form textarea")`, "a new group does not open");
      await p.run(`(() => { const t = document.querySelector(".group-form textarea"), d = new DataTransfer(); d.setData("text/plain", "Eve Hill <eve@elsewhere.example>, fay@elsewhere.example"); document.querySelector(".group-form input").value = "Garden"; t.focus(); t.dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, bubbles: true, cancelable: true })); })()`);
      if (process.argv[4]) writeFileSync(`${process.argv[4]}/group-${width}.png`, await p.shot());
      await p.run(`document.querySelector(".group-form").requestSubmit()`);
      await see(`!document.querySelector(".c-popup") && ${listed(3, "Groups")} && window.__groups.at(-1).people.join() === "eve@elsewhere.example,fay@elsewhere.example"`, "a group is not saved as it was pasted");
      await inGroups("Delete");
      await see(listed(2, "Groups"), "a group is not deleted");
      await undoes();
      await see(listed(3, "Groups"), "Undo does not bring a group back");
      // old mail out of a file, and stopped
      const press1 = (name) => p.run(`[...document.querySelectorAll("c-settings c-row button")].find((b) => b.textContent === "${name}").click()`);
      await press1("Choose files");
      await see(`document.querySelector("c-settings").innerText.includes("12% read, 3,400 added, 12 from Spam, Trash and Drafts left out")`, "old mail does not say how far it is");
      await p.run(`window.__old = { ...window.__old, percent: 40, noRoom: true }`);
      await see(`document.querySelector("c-settings").innerText.includes("Waiting for room on this device, 3,400 added")`, "old mail stands still on the screen");
      await press1("Stop");
      await see(`document.querySelector("c-settings").innerText.includes("Stopped: 3,400 added")`, "old mail does not stop");
      // and straight from another mailbox: refused, let in, on its way
      await press1("Connect");
      const fill = (password) => p.run(`(() => { const f = document.querySelectorAll(".mailbox-form input"); f[0].value = "ann.with.a.long.name@old.example"; f[1].value = "${password}"; f[1].dispatchEvent(new Event("input", { bubbles: true })); document.querySelector(".mailbox-form").requestSubmit(); })()`);
      await fill("wrong");
      await see(`document.querySelector(".c-popup .wrong:not([hidden])")?.textContent.includes("Invalid credentials")`, "a mailbox that refuses says nothing");
      // asked how far it is every 300 ms, so the page has no rest: twice asked, and the form stays
      const asked = `window.__mail.filter((a) => a.do === "oldState").length`, already = await p.run(asked);
      await fill("right");
      await see(`${asked} >= ${already + 2}`, "nobody asks how far another mailbox is");
      if (!(await p.run(`Boolean(document.querySelector(".mailbox-form"))`))) found.push("the form goes before the mailbox let this in");
      await p.run(`window.__old = { ...window.__old, connecting: false, percent: 7, new: 200 }`);
      await see(`!document.querySelector(".mailbox-form") && document.querySelector("c-settings").innerText.includes("ann.with.a.long.name@old.example: 7% read, 200 added")`, "another mailbox does not say how far it is");
      if (!(await p.run(`window.__mail.some((a) => a.do === "bringFrom" && a.server === null)`))) found.push("a server not named is not left to be found");
      await press1("Stop");
      await see(`document.querySelector("c-settings").innerText.includes("Stopped: 200 added")`, "another mailbox does not stop");
      await press1("Change");
      await see(`document.querySelector(".filter-form input")?.value === "@a-shop-with-a-long-name.example.org" && document.querySelector(".filter-count")?.textContent === "No email here matches. 3 emails not on this device may match too"`, "a filter is not opened as it is");
      await p.run(`document.querySelector(".c-popup-x").click()`);
      await p.run(`import("./app.js").then((m) => m.go("mail"))`);
      await mail();
      await see(there("1"), "the list does not come back after the settings");
      // many folders and a label under them: the column scrolls, never the window under it
      if (width > 720) {
        const forty = (act) => p.run(`(async () => { for (let i = 0; i < 40; i++) await window.__TAURI__.core.invoke("mail", { action: ${act} }); })()`);
        await p.run(`window.__before = window.__labels; window.__labels = ["house"]`);
        await forty('{ do: "folderMake", name: "Many " + i, within: null }');
        await mail();
        await see(`document.querySelectorAll(".folder-line").length > 40`, "forty folders are not listed");
        if (await p.run(`(() => { const v = document.querySelector("#view"), f = document.querySelector(".folders"); return v.scrollHeight > v.clientHeight || f.scrollHeight <= f.clientHeight; })()`)) found.push("with many folders the window scrolls, or their column does not");
        await p.run("window.__labels = window.__before");
        await forty('{ do: "folderRemove", folder: "Many " + i }');
        await mail();
        await see(`document.querySelectorAll(".folder-line").length < 10`, "the forty folders stay");
      }
      const drags = (id, to) => p.run(`(() => { const a = document.querySelector('.msg[data-id="${id}"]').getBoundingClientRect(), b = document.querySelector('${to}').getBoundingClientRect(), ev = (n, x, y, on) => on.dispatchEvent(new PointerEvent(n, { clientX: x, clientY: y, button: 0, pointerType: "mouse", bubbles: true, cancelable: true })); ev("pointerdown", a.x + 20, a.y + 20, document.querySelector('.msg[data-id="${id}"] .subj')); ev("pointermove", b.x + 30, b.y + 10, window); window.__drag = [document.querySelector(".mail-drag")?.textContent, document.querySelector(".folder.over")?.dataset.to]; ev("pointerup", b.x + 30, b.y + 10, window); })()`);
      if (width > 720) {
        // dragged by the mouse: onto a folder, and let go beside one it stays
        await drags("1", '.folder[data-to="Trips"]');
        await see(`window.__drag.join() === "About the boiler,Trips" && !${there("1")} && !document.querySelector(".mail-drag")`, "a message is not dragged into a folder");
        await undoes();
        await see(there("1"), "Undo does not bring a dragged message back");
        const moved = `window.__mail.filter((a) => a.do === "move").length`, n = await p.run(moved);
        await drags("1", ".list-head h1");
        await pause();
        if (await p.run(moved) !== n || !await p.run(there("1"))) found.push("a message let go over no folder moves");
        // made, renamed and deleted from the column
        const named = async (name, yes) => { await see(`document.querySelector(".c-popup input")`, "no name is asked for"); await p.run(`(() => { const i = document.querySelector(".c-popup input"); i.value = "${name}"; i.dispatchEvent(new Event("input", { bubbles: true })); [...document.querySelectorAll(".c-popup button")].find((b) => b.textContent.trim() === "${yes}").click(); })()`); };
        const lines = `[...document.querySelectorAll(".folder-line .folder")].map((f) => f.dataset.to).join("|")`;
        const menuOf = async (name, what) => { await p.run(`document.querySelector('.folder[data-to="${name}"]').parentElement.querySelector("c-iconbutton button").click()`); await see(`document.querySelector(".c-menu")`, "a folder's menu does not open"); await picksIn(what); };
        await p.run(`document.querySelector(".head-row c-iconbutton button").click()`);
        await named("Bills", "Create");
        await see(`${lines}.startsWith("Bills|") && document.querySelector(".list-head h1").textContent === "Bills"`, "a folder made does not open");
        await menuOf("Bills", "Rename");
        await named("Accounts", "Rename");
        await see(`${lines}.startsWith("Accounts|") && document.querySelector(".list-head h1").textContent === "Accounts"`, "a folder is not renamed");
        await mail();
        await see(there("1"), "the first message is not listed");
        await drags("1", '.folder[data-to="Accounts"]');
        await see(`!${there("1")}`, "a message is not dragged into a new folder");
        await menuOf("Accounts", "Delete");
        await see(`!${lines}.includes("Accounts") && ${there("1")} && ${tells("Accounts deleted, its mail is in the inbox")}`, "a folder deleted keeps its mail");
        await undoes();
        await see(`${lines}.startsWith("Accounts|") && !${there("1")}`, "Undo does not bring a folder back with its mail");
        await menuOf("Accounts", "Delete");
        await see(there("1"), "a folder deleted again keeps its mail");
      }
      // archived: out of the inbox, in the Archive, and back by Undo
      await mail();
      const undo = () => p.run(`[...document.querySelectorAll(".c-toast button")].findLast((b) => b.textContent === "Undo")?.click()`);
      const open1 = async () => { await see(there("1"), "the first message is not listed"); await row("1"); await see(shows("About the boiler", "1"), "the first message does not open"); };
      await open1();
      await p.run(`[...document.querySelectorAll(".cmdbar .cmd button, .phone-acts button")].find((b) => b.checkVisibility() && b.textContent.trim() === "Archive")?.click()`);
      await see(`!${there("1")} && !document.querySelector(".reader h2")`, "an archived message stays in the inbox");
      await undo();
      await see(there("1"), "Undo does not bring an archived message back");
      await open1();
      await p.run(`[...document.querySelectorAll(".cmdbar .cmd button, .phone-acts button")].find((b) => b.checkVisibility() && b.textContent.trim() === "Archive")?.click()`);
      await see(`!${there("1")}`, "an archived message stays in the inbox");
      if (width >= 720) {
        await press("Archive");
        await see(there("1"), "the Archive does not show what was archived");
        await row("1");
        await see(shows("About the boiler", "1"), "an archived message does not open");
        if (await p.run(`[...document.querySelectorAll(".tags .chip")].some((t) => t.textContent.includes("archived"))`)) found.push("Mail's own word is shown as a label");
        await cmd("Move to inbox");
        await see(`!${there("1")}`, "a message moved to the inbox stays in the Archive");
      } else await undo();
      const offered = () => p.run(`[...document.querySelectorAll(".c-menu button")].map((b) => b.textContent.trim()).join("|")`);
      const choose = (name) => p.run(`[...document.querySelectorAll(".c-menu button")].find((b) => b.textContent.trim() === "${name}")?.click()`);
      const opens = async (button) => { await p.run(`document.querySelector("${button} c-iconbutton button")?.click()`); await see(`document.querySelector(".c-menu")`, `${button} opens no menu`); return offered(); };
      // pressed the moment it is drawn, a button's menu opens all the same
      if (width < 720) {
        await mail();
        await see(there("1"), "the first message is not listed");
        await p.run(`new MutationObserver((_, o) => { const b = document.querySelector(".phone-acts c-iconbutton button"); if (b) { o.disconnect(); b.click(); } }).observe(document.body, { childList: true, subtree: true })`);
        await row("1");
        await see(`document.querySelector(".c-menu")`, "a press as the message is drawn opens no menu");
        await p.run(`document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }))`);
        await see(`!document.querySelector(".c-menu")`, "Esc leaves the menu open");
      }
      // under the mouse a row offers Archive and Delete in the place of its
      // time, no taller for it; neither opens the message
      if (width >= 720) {
        const over = async (id) => { const [x, y] = await p.run(`(() => { const r = document.querySelector('.msg[data-id="${id}"]').getBoundingClientRect(); return [r.left + 40, r.top + 20]; })()`); await p.move(x, y); };
        const offers = (id) => `[...document.querySelectorAll('.msg[data-id="${id}"] .quick > span')].filter((s) => s.checkVisibility()).map((s) => s.dataset.act).join()`;
        const tall = `document.querySelector('.msg[data-id="1"]').getBoundingClientRect().height`;
        for (const [does, change] of [["archive", "archived"], ["trash", "trashed"]]) {
          await mail();
          await see(there("1"), "the first message is not listed");
          await p.move(2, 2);
          if (await p.run(offers("1"))) found.push("a row offers its acts with no mouse over it");
          const was = await p.run(tall);
          await over("1");
          await see(`${offers("1")} === "archive,trash"`, "a row under the mouse does not offer Archive and Delete");
          if (await p.run(tall) !== was) found.push("a row grows under the mouse");
          if (process.argv[4]) writeFileSync(`${process.argv[4]}/over-${width}.png`, await p.shot());
          const [x, y] = await p.run(`(() => { const r = document.querySelector('.msg[data-id="1"] .quick [data-act=${does}]').getBoundingClientRect(); return [r.left + 15, r.top + 15]; })()`);
          await p.click(x, y);
          await see(`!${there("1")} && !document.querySelector(".reader h2") && window.__mail.some((a) => a.do === "markAll" && a.${change} === true && a.ids.join() === "41,40,1")`, `${does} on a row does not do it to its conversation`);
          await undo();
          await see(there("1"), `Undo does not bring back what ${does} on a row took`);
        }
        await over("3");
        await see(`${offers("3")} === "trash"`, "a sent message's row offers more than Delete");
        await p.move(2, 2);
      }
      // a star: pressed on a row it opens nothing, shows before it is saved,
      // and goes when that fails; S, the open message and Starred know it
      {
        const lit = (id) => `document.querySelector('.msg[data-id="${id}"] .star')?.classList.contains("lit")`;
        const tap = (id) => p.run(`document.querySelector('.msg[data-id="${id}"] .star').click()`);
        const last = `JSON.stringify(window.__mail.findLast((a) => a.do === "star"))`;
        const starredView = async () => {
          if (width > 720) return press("Starred");
          await p.run(`document.querySelector(".phone-tabs c-iconbutton button").click()`);
          await see(`document.querySelector(".c-menu")`, "the menu over the list does not open for Starred");
          await p.run(`[...document.querySelectorAll(".c-menu button")].find((b) => b.textContent.trim() === "Starred").click()`);
        };
        await mail();
        await see(there("1"), "the first message is not listed");
        const tall = await p.run(`document.querySelector('.msg[data-id="1"]').getBoundingClientRect().height`);
        await p.run(`window.__held = "star"`);
        await tap("1");
        await see(`${lit("1")} && !document.querySelector(".reader h2")`, "a star waits for its save, or opens its message");
        await p.run(`window.__held = null; window.__answer("the disk is full")`);
        await see(`${lit("1")} === false`, "a star that could not be saved stays");
        await tap("1");
        await see(`${lit("1")} && ${last} === '{"do":"star","ids":["1"],"on":true}'`, "a star is not on the message itself");
        if (await p.run(`document.querySelector('.msg[data-id="1"]').getBoundingClientRect().height`) !== tall) found.push("a row grows with its star");
        await starredView();
        await see(`document.querySelector(".list-head h1").textContent === "Starred" && document.querySelectorAll(".msg").length === 1 && ${lit("1")}`, "Starred does not list what has a star, and only that");
        if (process.argv[4]) writeFileSync(`${process.argv[4]}/starred-${width}.png`, await p.shot());
        await row("1");
        await see(`document.querySelector(".sender .star.lit") && getComputedStyle(document.querySelector(".sender .star.lit button")).color === getComputedStyle(document.querySelector(".msg .star.lit")).color`, "the open message does not show its star");
        if (await p.run(`document.querySelector(".tags")?.innerText.includes("starred")`)) found.push("a star is shown as a label");
        if (process.argv[4]) writeFileSync(`${process.argv[4]}/star-open-${width}.png`, await p.shot());
        await p.run(`document.activeElement?.blur(); document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "s", bubbles: true, cancelable: true }))`);
        await see(`document.querySelector(".sender .star:not(.lit)") && ${last} === '{"do":"star","ids":["41","40","1"],"on":false}'`, "S does not take the star off the whole conversation");
        await mail();
        await see(`${there("1")} && !document.querySelector(".msg .star.lit")`, "a star taken off is still in the inbox");
      }
      // on a phone a finger pushes a message out of the inbox, to either side;
      // a little, or up and down, it does nothing, and none of it opens one
      if (width < 720) {
        const push = async (id, x, y = 0, half = null) => {
          const at = await p.run(`(() => { const r = document.querySelector('.msg[data-id="${id}"]').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
          const touch = (type, n) => p.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x: at[0] + x * n, y: at[1] + y * n }] });
          await touch("touchStart", 0);
          for (let i = 1; i <= 8; i++) { await touch("touchMove", i / 8); await p.run("new Promise((r) => setTimeout(r, 40))"); }
          await half?.();
          await touch("touchEnd", 1);
          await p.run("new Promise((r) => setTimeout(r, 300))");
        };
        const opened = `document.querySelector(".mail.reading")`;
        for (const by of [170, -170]) {
          await mail();
          await see(there("1"), "the first message is not listed");
          await push("1", by, 0, async () => {
            if (process.argv[4]) writeFileSync(`${process.argv[4]}/pushed${by}-${width}.png`, await p.shot());
            // the finger is still down: the last move is waited for
            await see(`(() => { const r = document.querySelector(".pushed-to").getBoundingClientRect(); return document.documentElement.scrollWidth <= innerWidth && document.querySelector(".items").scrollLeft === 0 && (${by} > 0 ? Math.round(r.right) === ${by} : Math.round(r.left) === document.querySelector(".items").clientWidth + ${by}); })()`, "what a pushed message uncovers is not beside it");
          });
          await see(`!${there("1")} && !${opened} && window.__mail.some((a) => a.do === "markAll" && a.archived === true && a.ids.join() === "41,40,1")`, "a message pushed aside is not archived");
          await undo();
          await see(there("1"), "Undo does not bring a pushed message back");
        }
        await p.run("window.__mail.length = 0");
        await push("1", 60);
        await push("1", 0, 120);
        await push("3", 200);
        if (await p.run(`Boolean(${opened} || document.querySelector(".pushed, .pushed-to") || document.querySelector('.msg[style*="translate"]') || window.__mail.some((a) => a.archived)) || !${there("1")} || !${there("3")}`)) found.push("a message pushed a little, scrolled past or sent is archived, opened or left aside");
      }
      // several at once: picked by their boxes (a held finger on a phone), one
      // act for all of them, one Undo
      await mail();
      await see(there("1"), "the first message is not listed");
      const said = `document.querySelector(".pick-bar")?.checkVisibility() && document.querySelector(".pick-bar b")?.textContent`;
      const act = (name) => p.run(`document.querySelector('.pick-bar [aria-label="${name}"]')?.click()`);
      if (width >= 720) await p.run(`document.querySelector('.msg[data-id="1"] .pick').dispatchEvent(new MouseEvent("click", { bubbles: true }))`);
      else {
        await p.run(`document.querySelector('.msg[data-id="1"]').dispatchEvent(new PointerEvent("pointerdown", { pointerType: "touch", bubbles: true }))`);
        await see(`${said} === "1 selected"`, "a held finger does not pick a message");
        await p.run(`(() => { const r = document.querySelector('.msg[data-id="1"]'); r.dispatchEvent(new PointerEvent("pointerup", { pointerType: "touch", bubbles: true })); r.click(); })()`);
      }
      await see(`${said} === "1 selected"`, "a message is not picked");
      await p.run(`document.querySelector('.msg[data-id="2"]').dispatchEvent(new MouseEvent("click", { bubbles: true, ctrlKey: true }))`);
      await see(`${said} === "2 selected" && !document.querySelector(".reader h2")`, "a second message is not picked");
      // one the person sent with them: only what goes for all is offered
      const acts = () => p.run(`[...document.querySelectorAll(".pick-bar c-iconbutton button")].map((b) => b.ariaLabel).join()`);
      const sentToo = () => p.run(`document.querySelector('.msg[data-id="3"]').dispatchEvent(new MouseEvent("click", { bubbles: true, ctrlKey: true }))`);
      if (await acts() !== "Clear selection,Archive,Move,Delete,Label,More") found.push(`the selected are offered ${await acts()}`);
      await sentToo();
      await see(`${said} === "3 selected"`, "a sent message is not picked");
      if (await acts() !== "Clear selection,Delete,Label,More") found.push(`with a sent one the selected are offered ${await acts()}`);
      await sentToo();
      const tooWide = `(() => { const b = document.querySelector(".pick-bar"); return b.scrollWidth > b.clientWidth; })()`;
      if (await p.run(tooWide)) found.push("the bar over picked messages is wider than the list");
      // the smallest window, and a long number beside All
      if (width === 1280) {
        await p.resize(800, 600);
        const past = `(() => { const b = document.querySelector(".pick-bar"), at = b.getBoundingClientRect().right + 1, all = [...b.children].map((x) => x.getBoundingClientRect().right); return Math.max(...all) > at; })()`;
        if (await p.run(past)) found.push("the bar over picked messages is wider than the list at 800 px");
        await p.run(`document.querySelector(".pick-bar b").firstChild.data = "1,234"`);
        if (await p.run(past)) found.push("a long number makes the bar wider than the list at 800 px");
        if (process.argv[4]) writeFileSync(`${process.argv[4]}/pick-800.png`, await p.shot());
        await p.run(`document.querySelector(".pick-bar b").firstChild.data = "2"`);
        await p.resize(1280, 720);
      }
      // labelled at once, by a label there is and by a new one
      const pickMenu = async (l) => {
        const item = `[...document.querySelectorAll(".c-menu button")].find((b) => b.textContent.trim() === "${l}")`;
        await act("Label");
        await see(`Boolean(${item})`, `${l} is not among the labels to pick from`);
        await p.run(`${item}?.click()`);
      };
      await pickMenu("New label");
      await p.run(`(() => { const f = document.querySelector(".new-label c-field"); f.value = "winter"; f.closest("form").requestSubmit(); })()`);
      await see(`!document.querySelector(".new-label") && window.__mail.some((a) => a.do === "label" && a.on && a.label === "winter" && a.ids.join() === "41,40,1,2")`, "several are not labelled as one");
      await pickMenu("winter");
      await see(`window.__mail.some((a) => a.do === "label" && !a.on && a.ids.length === 4)`, "a label all of them have is not taken off");
      await see(`${said} === "2 selected"`, "labelling lets go of the selected messages");
      await act("Archive");
      await see(`!${there("1")} && !${there("2")} && !document.querySelector(".pick-bar").checkVisibility()`, "the picked messages are not archived");
      await see(`window.__mail.some((a) => a.do === "markAll" && a.archived && a.ids.join() === "41,40,1,2")`, "several are not archived as one");
      await see(`[...document.querySelectorAll(".c-toast")].some((t) => t.textContent.includes("2 archived"))`, "it does not say how many it archived");
      // back before it is saved
      await p.run(`window.__held = "markAll"`);
      await undo();
      await see(`${there("1")} && ${there("2")}`, "Undo waits for the save");
      await p.run("window.__held = null; window.__answer()");
      await pause();
      await see(`${there("1")} && ${there("2")}`, "Undo does not bring both back");
      // deleted: into the Trash, with Undo, and put back from there
      // more than were read: all of them only when that is pressed, and as one
      const n = Number(process.env.LONG ?? 3000);
      await p.run(`window.__mailbox = ${n}`);
      await mail();
      await see(there("long-0"), "a long mailbox is not listed");
      const rest = `document.querySelector(".pick-rest")?.checkVisibility()`;
      await p.run(`document.querySelector('.msg[data-id="long-0"]').dispatchEvent(new MouseEvent("click", { bubbles: true, ctrlKey: true }))`);
      await see(`${said} === "1 selected"`, "a message of a long mailbox is not picked");
      if (await p.run(rest)) found.push("one is picked and all are offered");
      const allOf = (sel) => p.run(`[...document.querySelectorAll("${sel} c-button")].find((b) => /^(All|Select all in Inbox)$/.test(b.textContent.trim())).querySelector("button").click()`);
      await allOf(".pick-bar");
      await see(`${rest} && document.querySelector(".pick-rest").textContent === "Select all in Inbox" && Number(document.querySelector(".pick-bar b").textContent.match(/\\d+/)[0]) < 1000`, "All picks more than is listed, or the rest is not offered");
      if (process.argv[4]) writeFileSync(`${process.argv[4]}/pick-rest-${width}.png`, await p.shot());
      if (await p.run(tooWide)) found.push("the bar over a hundred picked messages is wider than the list");
      // read in vain: it says so, and what was picked stays
      const few = await p.run(`document.querySelector(".pick-bar b").textContent`);
      await p.run('window.__why = "the disk does not answer"; window.__fails = "list"');
      await allOf(".pick-rest");
      await see(`[...document.querySelectorAll(".c-toast")].some((t) => t.textContent.includes("the disk does not answer")) && ${rest} && ${said} === "${few}" && !document.querySelector(".pick-rest button").disabled`, "all could not be read, and it does not say so or offers it no more");
      // let go of while they are read: nothing is picked when they come
      await p.run('window.__fails = null; window.__held = "list"');
      await allOf(".pick-rest");
      await see(`document.querySelector(".pick-rest button").disabled`, "nothing shows that all are being read");
      await act("Clear selection");
      await p.run("window.__held = null; window.__answer()");
      await pause();
      if (await p.run(`document.querySelectorAll(".msg.picked").length || document.querySelector(".pick-bar").checkVisibility()`)) found.push("let go of while all are read, they are picked all the same");
      await mail();
      await p.run(`document.querySelector('.msg[data-id="long-0"]').dispatchEvent(new MouseEvent("click", { bubbles: true, ctrlKey: true }))`);
      await see(`${said} === "1 selected"`, "a message of a long mailbox is not picked again");
      await allOf(".pick-bar");
      await see(rest, "the rest is not offered again");
      const began = Date.now();
      await allOf(".pick-rest");
      await see(`${said} === "${n.toLocaleString("en-US")} selected" && !${rest}`, "Select all in Inbox does not pick all of them");
      if (process.env.TIMES) console.log(`${width}: all ${n} picked in ${Date.now() - began} ms`);
      if (process.argv[4]) writeFileSync(`${process.argv[4]}/pick-whole-${width}.png`, await p.shot());
      if (await p.run(tooWide)) found.push("the bar over thousands of picked messages is wider than the list");
      // those further down are drawn as the person gets there, picked
      const made = `document.querySelectorAll(".items .msg").length`, were = await p.run(made);
      if (were > 1000) found.push(`${were} rows are drawn to pick them`);
      await p.run(`(() => { const i = document.querySelector(".items"); i.scrollTop = i.scrollHeight; })()`);
      await see(`${made} > ${were} && !document.querySelector(".items .msg:not(.picked)")`, "a row further down is not drawn, or not picked");
      await act("More");
      await see(`document.querySelector(".c-menu")`, "More opens no menu");
      if ((await offered()).includes("Spam")) found.push("a whole mailbox can be marked as spam");
      await choose("Mark read");
      await see(`window.__mail.some((a) => a.do === "markAll" && a.read && a.ids.length === ${n})`, "they are not marked as one");
      await see(`${said} === "${n.toLocaleString("en-US")} selected"`, "marked read, they are picked no more");
      const pressed = Date.now();
      await act("Archive");
      await see(`window.__mail.some((a) => a.do === "markAll" && a.archived && a.ids.length === ${n}) && ${`[...document.querySelectorAll(".c-toast")].some((t) => t.textContent.includes("${n.toLocaleString("en-US")} archived"))`}`, "they are not archived as one");
      if (process.env.TIMES) console.log(`${width}: archived in ${Date.now() - pressed} ms`);
      await p.run("window.__mailbox = 0; document.querySelectorAll('.c-toast').forEach((t) => t.remove())");
      await mail();
      await see(there("1"), "the first message is not listed");
      const pickTwo = async () => { for (const id of ["1", "2"]) await p.run(`document.querySelector('.msg[data-id="${id}"]').dispatchEvent(new MouseEvent("click", { bubbles: true, ctrlKey: true }))`); await see(`${said} === "2 selected"`, "two messages are not picked"); };
      const toast = (t) => `[...document.querySelectorAll(".c-toast")].some((x) => x.textContent.includes("${t}"))`;
      await pickTwo();
      await act("Delete");
      await see(`!${there("1")} && !${there("2")} && ${toast("2 moved to Trash")}`, "the picked messages are not deleted");
      await undo();
      await see(`${there("1")} && ${there("2")}`, "Undo does not bring back what was deleted");
      await pickTwo();
      await act("Delete");
      await see(`window.__mail.filter((a) => a.do === "markAll" && a.trashed && a.ids.join() === "41,40,1,2").length === 2`, "several are not deleted as one");
      if (width >= 720) await press("Trash");
      else { await opens(".phone-tabs"); await choose("Trash"); }
      await see(`${there("1")} && ${there("2")} && !${there("30")} && document.querySelector(".list-head h1").textContent === "Trash"`, "the Trash does not hold what was deleted");
      if (width >= 720) {
        // dragged out of it into a folder, and back in it by Undo; dropped on the Trash it stays
        await drags("1", '.folder[data-to=" trash"]');
        await pause();
        if (!await p.run(there("1"))) found.push("a message in the Trash dropped on the Trash is put back");
        await p.run(`window.__mail = []`);
        await drags("1", '.folder[data-to="Trips"]');
        await see(`!${there("1")} && ${toast("to Trips")}`, "a message is not dragged out of the Trash");
        if (!await p.run(`(() => { const did = window.__mail.filter((a) => a.do === "move" || (a.do === "markAll" && a.trashed !== undefined)); return did.length === 2 && did[0].trashed === false && did[1].moves[0].to === "Trips"; })()`)) found.push("a message dragged out of the Trash is not in its folder");
        await undoes();
        await see(there("1"), "Undo does not bring a message back into the Trash");
      }
      await p.run(`document.querySelectorAll(".c-toast").forEach((t) => t.remove())`);
      await row("2");
      await see(shows("A subject that", "2"), "a message in the Trash does not open");
      const offers = await p.run(`[...document.querySelectorAll(".cmdbar .cmd button, .phone-acts > c-button button")].filter((b) => b.checkVisibility() && !b.disabled).map((b) => b.textContent.trim()).join("|")`);
      if (!offers.includes("Put back") || /Archive|Spam|Delete/.test(offers)) found.push(`a message in the Trash is offered ${offers}`);
      if (await p.run(`document.querySelector(".tags").textContent.includes("trash")`)) found.push("the Trash is shown as a label");
      await p.run(`[...document.querySelectorAll(".cmdbar .cmd button, .phone-acts > c-button button")].find((b) => b.checkVisibility() && b.textContent.trim() === "Put back").click()`);
      await see(`!${there("2")} && ${toast("Put back")}`, "a message is not put back");
      await p.run(`document.querySelector('.msg[data-id="1"]').dispatchEvent(new MouseEvent("click", { bubbles: true, ctrlKey: true }))`);
      await see(`${said} === "1 selected"`, "a message in the Trash is not picked");
      if (await acts() !== "Clear selection,Put back,Label,More") found.push(`the selected in the Trash are offered ${await acts()}`);
      await act("Put back");
      await see(`document.querySelector(".items").textContent.includes("Nothing here")`, "the Trash is not empty");
      await press("Inbox");
      await see(`${there("1")} && ${there("2")}`, "what was put back is not where it was");
      await p.run(`document.querySelectorAll(".c-toast").forEach((t) => t.remove())`);
      // a mark and a label show at once, and one that is not saved is put back
      if (width >= 1000) {
        await row("2");
        await see(shows("A subject that", "2"), "message 2 does not open");
        const unread = `document.querySelector('.msg[data-id="2"]')?.classList.contains("unread")`, tagged = `[...document.querySelectorAll(".tags .chip")].some((c) => c.textContent.includes("bills"))`;
        await p.run(`window.__held = "markAll"`);
        const press = (name) => p.run(`[...document.querySelectorAll(".cmdbar .cmd button")].find((b) => b.textContent.trim() === "${name}").click()`);
        await press("Mark unread");
        await see(unread, "Mark unread waits for the save");
        await p.run(`window.__held = null; window.__answer("the disk is full")`);
        await see(`!${unread}`, "a mark that is not saved stands");
        await p.run(`window.__held = "label"`);
        await press("Label");
        await p.run(`(() => { const f = document.querySelector(".label-field"); f.value = "bills"; f.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })); })()`);
        await see(tagged, "a label waits for the save");
        await p.run(`window.__held = null; window.__answer("the disk is full")`);
        await see(`!${tagged}`, "a label that is not saved stands");
        await p.run(`document.querySelectorAll(".c-toast").forEach((t) => t.remove())`);
        await mail();
      }
      // by the keyboard: along the list, archived and back, a reply, and no key
      // of a reply's own text taken for one
      if (width >= 720) {
        // clicked into an HTML message, its frame has the keyboard: a real
        // press there still moves along the list
        await p.run(`window.__html = ${JSON.stringify(`<!DOCTYPE html><html><head><script>${FRAME_SCRIPT}</script></head><body><p style="height:80px">Words</p></body></html>`)}`);
        await mail();
        await p.run(`document.getElementById("mail-html").addEventListener("load", (e) => { if (e.target.srcdoc) { window.__there = true; window.__loads = (window.__loads ?? 0) + 1; } })`);
        await row("30");
        await see("window.__there", "an HTML message does not load");
        await see(`document.getElementById("mail-html").checkVisibility()`, "no HTML message");
        await pause();
        // loaded a second time, Chromium can leave it blank
        const loads = await p.run("window.__loads");
        if (loads !== 1) found.push(`an HTML message is loaded ${loads} times as it opens, not once`);
        const [x, y] = await p.run(`(() => { const r = document.getElementById("mail-html").getBoundingClientRect(); return [r.x + 40, r.y + 40]; })()`);
        // the frame is being shown: a click into one that was loaded and not
        // drawn yet goes nowhere, and Chromium may never say it was taken
        await p.drawn("Words");
        await p.click(x, y);
        await see(`document.activeElement?.id === "mail-html"`, "the click did not go into the message");
        // not waited for: the frame it is pressed in goes with it, and Chromium
        // then may never say that the press was taken. What it did is looked at
        p.key("k", 75, "k").catch(() => {});
        await see(`document.querySelector(".reader h2")?.textContent === "What Ann wrote"`, "after a click into an HTML message the keys do nothing");
        const key = (k) => p.run(`(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key: "${k}", bubbles: true, cancelable: true }))`);
        // pictures on other servers: only by the press, for this message
        const asked = `window.__mail.filter((a) => a.do === "pictures").length`;
        const load = async (came) => { await p.run(`window.__pictures = 3; window.__came = ${came}`); await mail(); await row("30"); await see(`document.querySelector(".mail-pictures c-button")?.checkVisibility()`, "no Show pictures"); };
        await load(0);
        if (await p.run(asked)) found.push("pictures are asked for without a press");
        if (!await p.run(`document.querySelector(".mail-pictures").textContent.includes("The sender can see that you opened it.")`)) found.push("Show pictures does not say what the sender sees");
        const showThem = `document.querySelector(".mail-pictures c-button").click()`;
        await p.run(showThem);
        await see(`[...document.querySelectorAll(".c-toast")].some((t) => t.textContent.includes("The pictures did not load"))`, "pictures that did not come are not said");
        if (!await p.run(`Boolean(document.querySelector(".mail-pictures"))`)) found.push("Show pictures is gone though none came");
        await load(2);
        await p.run(showThem);
        await see(`document.getElementById("mail-html").srcdoc.includes("Drawn") && !document.querySelector(".mail-pictures") && document.querySelector(".pictures-left")?.textContent === "1 remote image not loaded"`, "Show pictures does not draw them");
        // on paper as it stands: with them now, without them once it is opened again
        const paper = async (shown) => {
          const n = await p.run(`window.__mail.filter((a) => a.do === "print").length`);
          await p.run(`document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "p", ctrlKey: true, bubbles: true, cancelable: true }))`);
          await see(`((all) => all.length === ${n + 1} && all.at(-1).id === "30" && all.at(-1).pictures === ${shown})(window.__mail.filter((a) => a.do === "print"))`, `printed ${shown ? "without the pictures shown" : "with pictures that are not shown"}`);
        };
        await paper(true);
        await p.run("window.__pictures = 0");
        await mail();
        await row("30");
        await see(`document.getElementById("mail-html")?.checkVisibility()`, "no HTML message");
        if (await p.run(`Boolean(document.querySelector(".mail-pictures"))`)) found.push("Show pictures stands where there are none");
        await paper(false);
        await mail();
        await see(there("1"), "the first message is not listed");
        await p.run("document.activeElement?.blur()");
        await key("j");
        await see(shows("About the boiler", "1"), "J does not open the first message");
        await key("j");
        await see(shows("A subject that", "2"), "J does not open the next message");
        await key("k");
        await see(shows("About the boiler", "1"), "K does not go back");
        await p.run(`window.__held = "markAll"`);
        await key("e");
        if (await p.run(`${there("1")} || Boolean(document.querySelector(".reader h2"))`)) found.push("an archived message waits for its save to leave the list");
        await p.run("window.__held = null; window.__answer()");
        await see(`[...document.querySelectorAll(".c-toast")].some((t) => t.textContent.includes("Archived"))`, "E does not say that it archived");
        await key("j");
        await see(shows("A subject that", "2"), "J after E does not open the message that took its place");
        await key("z");
        await see(there("1"), "Z does not take it back");
        await see(`![...document.querySelectorAll(".c-toast button")].some((b) => b.textContent === "Undo")`, "what Z took back still offers its Undo");
        await key("k");
        await see(shows("About the boiler", "1"), "K does not go back");
        await key("r");
        await see(`document.activeElement?.matches(".reply textarea")`, "R does not reply");
        await key("e");
        await pause();
        if (!await p.run(shows("About the boiler", "1"))) found.push("a letter typed in a reply archives the message");
        await p.run("document.activeElement.blur()");
        await key("/");
        if (!await p.run(`document.activeElement?.matches("c-header input")`)) found.push("/ does not go to the search");
        await p.run("document.activeElement.blur()");
        await key("Escape");
        await see(`!document.querySelector(".reader h2")`, "Esc does not close the message");
        await key("?");
        await see(`document.querySelector(".mail-keys dd")`, "? does not list the keys");
        await key("Escape");
      }
      // the header's search stays in Mail, looks everywhere, and is cleared
      await p.run(`document.querySelector("c-header").dispatchEvent(new CustomEvent("search", { detail: "boiler" }))`);
      await see(`window.__mail.some((a) => a.do === "list" && a.filter.text === "boiler" && !a.filter.archived && !a.filter.sent && !a.filter.spam) && document.querySelector(".list-head h1")?.textContent === (matchMedia("(max-width: 720px)").matches ? "“boiler”" : "Results") && document.querySelector(".list-head h1").checkVisibility()`, "a search from Mail does not show in Mail");
      if (!await p.run(`document.querySelector("c-header input").value === "boiler"`)) found.push("the header forgets what is searched");
      await p.run(`document.querySelector('.list-head c-iconbutton button')?.click()`);
      await see(`!window.__mail.findLast((a) => a.do === "list").filter.text && document.querySelector("c-header input").value === "" && document.querySelector(".list-head c-iconbutton").hidden`, "a search is not cleared");
      // a reply is written under its message, which stays; another message takes
      // it to Drafts, and sending leaves the message open
      const writes = (words) => p.run(`(() => { const b = document.querySelector(".reply textarea"); b.value = ${JSON.stringify(words)}; b.dispatchEvent(new Event("input", { bubbles: true })); })()`);
      const answer = () => p.run(`[...document.querySelectorAll(".cmdbar .cmd button, .phone-acts button")].find((b) => b.checkVisibility() && b.textContent.trim() === "Reply")?.click()`);
      const saved = (words) => `window.__mail.some((a) => a.do === "draftSave" && a.text.body === ${JSON.stringify(words)} && a.text.to === "bob" && a.text.subject === "Re: About the boiler")`;
      await mail();
      await open1();
      await answer();
      await see(`document.activeElement === document.querySelector(".reader .reply textarea") && ${shows("About the boiler", "1")}`, "a reply is not written under its message");
      // one nothing was written in leaves no word behind
      if (width >= 720) {
        const kept = `[...document.querySelectorAll(".c-toast")].some((t) => t.textContent.includes("Reply kept"))`;
        await row("2");
        await see(shows("A subject that", "2"), "the second message does not open");
        if (await p.run(kept)) found.push("an empty reply is said to be kept");
        await open1();
        await answer();
      }
      // what a message quotes is folded away; an answer quotes it when asked to
      const quoted = `document.querySelector(".text-body .quoted")`;
      if (!await p.run(`!${quoted}.checkVisibility() && ${quoted}.textContent.includes("> The boiler is loud") && ![...document.querySelectorAll(".text-body > div:first-child")].some((d) => d.textContent.includes("wrote:"))`)) found.push("what a message quotes is not folded away");
      await p.run(`document.querySelector(".text-body c-iconbutton button").click()`);
      if (!await p.run(`${quoted}.checkVisibility()`)) found.push("what a message quotes does not open");
      if (await p.run(`(() => { const r = document.querySelector(".reader-in"); return r.scrollWidth > r.clientWidth; })()`)) found.push("an answer is wider than its message");
      await writes("yes");
      await p.run(`[...document.querySelectorAll(".reply button")].find((b) => b.textContent.trim() === "Quote").click()`);
      if (!await p.run(`/^yes\\n\\nOn [^\\n]*20\\d\\d[^\\n]*, bob wrote:\\n> Hello Ann, and more\\.\\n>\\n> Bob$/.test(document.querySelector(".reply textarea").value)`)) found.push("Quote does not put the message into the answer");
      await writes("half an answer");
      await see(saved("half an answer"), "a reply is not saved as it is typed");
      if (width >= 720) {
        await cmd("Mark unread");
        await pause();
        if (!await p.run(`document.querySelector(".reply textarea")?.value === "half an answer"`)) found.push("a reply is lost when its message is marked");
        await row("2");
        await see(shows("A subject that", "2"), "the second message does not open");
        if (await p.run(`Boolean(document.querySelector(".reply"))`)) found.push("a reply stands under another message");
        await open1();
        await answer();
      }
      await writes("the whole answer");
      // a mail waits 6 s for its Undo: here less, or this check would take a minute
      await p.run(`(() => { const was = window.setTimeout; window.setTimeout = (does, ms, ...more) => was(does, ms === 6000 ? 1500 : ms, ...more); })()`);
      // a slow line: it says that it is sending, and the text stands
      const slowly = () => p.run(`window.__held = "checkSend"; [...document.querySelectorAll(".reply button")].find((b) => b.textContent.trim() === "Send").click()`);
      await slowly();
      await see(`document.querySelector(".reply .send button")?.disabled && document.querySelector(".reply .send").textContent === "Sending" && document.querySelector(".reply textarea").readOnly`, "a mail being sent does not say so");
      // left while it is sent: the person stays where they went, and hears of it
      await p.run(`import("./app.js").then((m) => m.go("mailSettings"))`);
      await see(`document.querySelector('c-settings[data-app=mail]')`, "Addresses does not open");
      await p.run("window.__held = null; window.__answer()");
      await see(`[...document.querySelectorAll(".c-toast")].some((t) => t.textContent.trim().startsWith("Sent"))`, "a mail sent after its screen was left is not said to be");
      await pause();
      if (!await p.run(`Boolean(document.querySelector('c-settings[data-app=mail]'))`)) found.push("a mail sent late takes the person off the screen they went to");
      await mail();
      await open1();
      await answer();
      await writes("the whole answer");
      await slowly();
      await see(`document.querySelector(".reply textarea").readOnly`, "a mail being sent can be typed in");
      await p.run(`import("./app.js").then((m) => m.go("mailSettings"))`);
      await see(`document.querySelector('c-settings[data-app=mail]')`, "Addresses does not open");
      await p.run(`window.__held = null; window.__fails = "send"; window.__why = "the line is down"`);
      await see(`[...document.querySelectorAll(".c-toast")].some((t) => t.textContent.includes("the line is down"))`, "a mail that was not sent, its screen left, is not said to be");
      await p.run("window.__fails = null; window.__answer()");
      await mail();
      await open1();
      await answer();
      await writes("the whole answer");
      // sent, and taken back while it waits: it never went, and is written on
      const sending = `[...document.querySelectorAll(".reply .send button, .compose .send button")].find((b) => b.checkVisibility())?.click()`;
      const gone = `window.__mail.some((a) => a.do === "send" && a.to === "bob" && a.body === "the whole answer")`;
      await p.run(`window.__mail = window.__mail.filter((a) => a.do !== "send"); document.querySelectorAll(".c-toast").forEach((t) => t.remove()); ${sending}`);
      await see(`${tells("Sending")} && !document.querySelector(".reply") && ${shows("About the boiler", "1")}`, "a reply sent does not leave its message open");
      await p.run(`[...${tells("Sending")}?.querySelectorAll("button") ?? []].find((b) => b.textContent === "Undo")?.click()`);
      await see(`document.querySelector("#compose-body")?.value === "the whole answer" && !${tells("Sending")}`, "Undo does not bring back what was sent");
      // kept at once, for an app that ends within its Undo, and no more after it
      await see(`window.__mail.filter((a) => a.do === "sendSoon").slice(-2).map((a) => JSON.stringify(a.confirm)).join() === "{},null"`, "that Send was pressed is not kept, or still is after Undo");
      await p.run("new Promise((r) => setTimeout(r, 2000))");
      if (await p.run(gone)) found.push("a mail taken back is sent");
      // its time passes, and it goes; one refused then is told, with its draft
      await p.run(sending);
      await see(tells("Sending"), "a mail sent does not say so");
      await p.run(`window.__fails = "send"; window.__why = "the line is down"`);
      await see(`${tells("The mail is under Drafts")} && ${gone}`, "a mail that could not go is not said to be");
      await p.run(`window.__fails = null; window.__mail = window.__mail.filter((a) => a.do !== "send"); [...${tells("The mail is under Drafts")}?.querySelectorAll("button") ?? []].find((b) => b.textContent === "Open")?.click()`);
      await see(`document.querySelector("#compose-body")?.value === "the whole answer"`, "the mail that could not go does not open again");
      // the app ends before that: it goes at once
      await p.run(sending);
      await see(tells("Sending"), "a mail sent again does not say so");
      if (await p.run(gone)) found.push("a mail goes before its Undo has passed");
      await p.run(`window.dispatchEvent(new CustomEvent("commonty-finish", { detail: [] }))`);
      await see(gone, "a mail that waits does not go when the app ends");
      await see(tells("Sent"), "a mail that went is not said to be sent");
      if (width < 720) {
        // by hand on a phone: Reply and Archive without scrolling, Back closes
        // a menu and then the message, also one found by a search
        const reads = `document.querySelector(".mail.reading") !== null`;
        await mail();
        await p.run(`document.querySelector('.items .msg[data-id="1"]').click()`);
        await see(`${reads} && document.querySelector(".phone-acts")`, "a message does not open");
        const acts = `(() => { const r = document.querySelector(".phone-acts").getBoundingClientRect(); return r.bottom <= innerHeight && r.top >= 0; })()`;
        if (!await p.run(`document.querySelector(".reader-in").scrollTop === 0 && ${acts}`)) found.push("Reply is not at hand at the start of a message");
        await p.run(`document.querySelector(".reader-in").scrollTop = 1e6`);
        if (!await p.run(`Math.round(document.querySelector(".phone-acts").getBoundingClientRect().bottom) === innerHeight`)) found.push("Reply moves at the end of a message");
        await p.run(`document.querySelector(".phone-acts c-iconbutton button").click()`);
        await see(`document.querySelector(".c-layer")`, "the message's menu does not open");
        // a note that comes meanwhile covers none of it, and is on top again after it
        await p.run(`import("./app.js").then((m) => { m.toast("A note as long as the ones there are", "", () => {}); })`);
        await see(`document.querySelector(".c-toast")`, "no note is shown");
        const top = (what) => `[...document.querySelectorAll("${what}")].every((b) => { const r = b.getBoundingClientRect(); return b.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)); })`;
        const over = await p.run(`(() => { const [a, b] = [".c-layer", ".c-toast"].map((s) => document.querySelector(s).getBoundingClientRect()); return a.bottom > b.top && a.top < b.bottom; })()`);
        if (!over) found.push("the note is not where the menu is: this checks nothing");
        if (!await p.run(top(".c-layer button"))) found.push("a note covers an open menu");
        if (!await p.run(`window.__back() && !document.querySelector(".c-layer") && ${reads}`)) found.push("Back leaves a menu open, or the message behind it");
        if (!await p.run(top(".c-toast button"))) found.push("a note stays under the page after the menu");
        if (!await p.run(`window.__back() && !${reads}`)) found.push("Back does not leave a message");
        await p.run(`(() => { document.querySelector("c-header .search-open").click(); const i = document.querySelector("c-header input"); i.value = "boiler"; i.dispatchEvent(new Event("input", { bubbles: true })); })()`);
        await see(`document.querySelector(".list-head").innerText.includes("boiler") && document.querySelector(".items .msg")`, "a phone's search finds nothing as it is typed");
        await p.run(`document.querySelector('.items .msg').click()`);
        await see(`${reads} && document.querySelector("c-header .home").checkVisibility()`, "a found message has no way back");
        await p.run(`document.querySelector("c-header .home").click()`);
        await see(`!${reads} && document.querySelector(".list-head").innerText.includes("boiler")`, "back from a found message does not lead to what was found");
        await p.run(`document.querySelector(".list-head c-iconbutton button").click()`);
      }
      // a message that comes from a box: what the list knows of it at once, and
      // it does not open when another was picked meanwhile
      await mail();
      await p.run(`window.__held = "open"; document.querySelector('.items .msg[data-id="2"]').click()`);
      await see(`document.querySelector(".reader [aria-busy] h2")?.textContent.startsWith("A subject that") && document.querySelector(".reader").innerText.includes("Opening")`, "a message on its way shows nothing");
      if (await p.run(`[...document.querySelectorAll(".cmdbar .cmd button")].some((b) => /Archive|Spam|Forward/u.test(b.textContent) && !b.disabled)`)) found.push("a message on its way can be acted on");
      await p.run("window.__held = null; window.__answer()");
      await see(shows("A subject that", "2"), "a message that was on its way does not open");
      // Forward opens at once, and its files come while it is written
      if (width >= 1000) {
        await p.run(`window.__held = "forward"; [...document.querySelectorAll(".cmdbar button")].find((b) => b.textContent.trim() === "Forward").click()`);
        await see(`document.querySelector("#compose-body")?.value.includes("Forwarded message") && document.querySelector(".compose").innerText.includes("Adding files")`, "a forward waits for its files");
        await p.run("window.__held = null; window.__answer()");
        await see(`document.querySelector(".compose").innerText.includes("plan.pdf") && !document.querySelector(".compose").innerText.includes("Adding files")`, "a forward's files do not come");
        // Send waits for files on their way; they do not come: it stays, and says why
        const all = `[...document.querySelectorAll(".compose button")].filter((b) => b.checkVisibility())`, button = (name) => p.run(`${all}.find((b) => b.textContent.trim() === "${name}").click()`);
        const last = `window.__mail.findLast((a) => a.do === "draftSave")`, went = `window.__mail.some((a) => /^(checkSend|send)$/u.test(a.do))`;
        const forwards = async () => {
          await mail();
          await see(`document.querySelector('.items .msg[data-id="2"]')`, "the list does not come back");
          await p.run(`document.querySelector('.items .msg[data-id="2"]').click()`);
          await see(shows("A subject that", "2"), "the message does not open");
          await p.run(`window.__held = "forward"; [...document.querySelectorAll(".cmdbar button")].find((b) => b.textContent.trim() === "Forward").click()`);
          await see(`document.querySelector("#compose-to") && document.querySelector(".compose").innerText.includes("Adding files")`, "a forward does not open");
          await p.run(`(() => { window.__mail = window.__mail.filter((a) => !/^(checkSend|send)$/u.test(a.do)); const to = document.querySelector("#compose-to"); to.value = "bob"; to.dispatchEvent(new Event("input", { bubbles: true })); })()`);
        };
        const asks = `/plan\.pdf/u.test(document.querySelector(".compose")?.innerText)`, missing = `document.querySelector(".compose")?.innerText.includes("are not in this mail")`;
        await forwards();
        await button("Send");
        await see(`${all}.some((b) => b.textContent.trim() === "Sending")`, "Send does not wait for the files");
        await p.run(`window.__held = null; window.__answer("the box is away")`);
        await see(`document.querySelector(".compose")?.innerText.includes("the box is away") && ${missing} && ${all}.some((b) => b.textContent.trim() === "Send")`, "a forward without its files does not say so");
        await button("Send");
        await p.run("new Promise((r) => setTimeout(r, 300))");
        if (await p.run(went)) found.push("a mail went without its files");
        await button("Add them");
        await see(`${asks} && !(${missing}) && ${last}.text.files.length === 3 && !${last}.text.filesOf`, "the files are not added when asked for");
        // files picked that cannot be read: the same
        await p.run(`window.__held = "attach"; 0`);
        await button("Attach");
        await button("Send");
        await p.run(`new Promise((r) => setTimeout(r, 100)).then(() => { window.__held = null; window.__answer("the file cannot be read"); })`);
        await see(`document.querySelector(".compose")?.innerText.includes("the file cannot be read")`, "a file that cannot be added is not said to be");
        if (await p.run(went)) found.push("a mail went without a file that was picked");
        // locked while they come: the draft knows whose files it lacks
        await forwards();
        await see(`${last}.text.filesOf === "2" && ${last}.text.to === "bob"`, "a draft without its files does not say so");
        const again = async () => { await p.run(`(() => { const d = ${last}.id; return import("./app.js").then((m) => { m.go("mail"); m.go("compose", { draft: d }); }); })()`); };
        await p.run(`window.__held = null; window.__fails = "forward"; window.__why = "no box"`);
        await again();
        await see(missing, "opened again it does not say that files are missing");
        await p.run("window.__fails = null");
        await again();
        await see(asks, "opened again its files do not come");
        await forwards();
        await p.run(`window.__held = null; window.__answer("no box")`);
        await see(missing, "its files are not said to be missing");
        await button("Leave them out");
        await button("Send");
        await see(`${went} && !(window.__mail.findLast((a) => a.do === "checkSend").files.length)`, "a forward without files does not go when asked to");
        // searched as it is typed: what is typed is left alone
        await mail();
        await p.run(`(() => { const i = document.querySelector("header input[type=search], c-header input[type=search], #header input[type=search]"); i.focus(); i.value = "boiler "; i.dispatchEvent(new Event("input", { bubbles: true })); })()`);
        await see(`window.__mail.some((a) => a.do === "list" && a.filter.text === "boiler") && document.querySelector(".list-head").innerText.includes("Results") && document.activeElement.value === "boiler "`, "a search does not follow what is typed");
        await p.run(`(() => { const i = document.activeElement; i.value = ""; i.dispatchEvent(new Event("input", { bubbles: true })); })()`);
        await see(`document.querySelector(".list-head").innerText.includes("Inbox")`, "an emptied search does not end");
      }
      // sent later: it says when and from where, stands under Drafts with that,
      // and does not go once it is changed
      await mail();
      await open1();
      await answer();
      await writes("for tomorrow");
      await p.run(`window.__from = window.__mail.length; [...document.querySelectorAll(".reply-acts button")].find((b) => b.textContent.includes("Send later")).click()`);
      await see(`document.querySelector(".c-menu")?.innerText.includes("Tomorrow")`, "Send later offers no times");
      await p.run(`[...document.querySelectorAll(".c-menu button")].find((b) => b.textContent.includes("Tomorrow")).click()`);
      await see(`(() => { const d = new Date(), a = window.__mail.slice(window.__from).find((x) => x.do === "sendLater"); return a?.when === new Date(d.getFullYear(), d.getMonth(), d.getDate() + 1, 8) / 1000; })() && [...document.querySelectorAll(".c-toast")].some((t) => /Sends tomorrow.*when one of your devices is open/u.test(t.textContent))`, "a mail sent later does not say when, and from where");
      // every held mail goes now, so a send of this one would be seen; only this mail
      // counts, as the forward before it may go out after its Undo too
      await p.run(`window.dispatchEvent(new CustomEvent("commonty-finish", { detail: [] }))`);
      if (await p.run(`window.__mail.slice(window.__from).some((a) => a.do === "send" && a.body?.includes("for tomorrow"))`)) found.push("a mail sent later goes at once");
      if (process.argv[4]) writeFileSync(`${process.argv[4]}/later-${width}.png`, await p.shot());
      await p.run(`document.querySelectorAll(".c-toast").forEach((t) => t.remove())`);
      await mail();
      await press("Drafts");
      await see(`document.querySelector(".items").innerText.includes("Sends tomorrow, 8:00 AM")`, "Drafts does not say when a mail goes");
      await p.run(`import("./app.js").then((m) => m.go("compose", { draft: window.__mail.findLast((a) => a.do === "draftSave").id }))`);
      const notes = `[...document.querySelectorAll(".compose .missing")].some((m) => m.checkVisibility() && m.textContent.includes("when one of your devices is open"))`;
      await see(notes, "a mail sent later does not say so when it is opened");
      if (process.argv[4]) writeFileSync(`${process.argv[4]}/later-open-${width}.png`, await p.shot());
      await p.run(`(() => { const b = document.querySelector("#compose-body"); b.value += " or not"; b.dispatchEvent(new Event("input", { bubbles: true })); })()`);
      await see(`!${notes} && window.__sends === null`, "a mail that was changed still goes by itself");
      await see(`(({ body, goes }) => body.endsWith(" or not") && goes === false)(window.__mail.findLast((x) => x.do === "draftSave").text)`, "a mail that was changed is still kept as one that goes by itself");
      // nothing answers: it waits, says so under Drafts, and goes by itself
      await mail();
      await open1();
      await answer();
      await writes("the whole answer");
      await p.run(`window.__away = true; window.__held = "checkSend"; ${sending}`);
      await see(tells("Sending"), "with no line a mail does not leave the screen");
      await see(tells("Sends when you are online"), "a mail that waits does not say so");
      await mail();
      await press("Drafts");
      await see(`document.querySelector(".items").innerText.includes("Waiting to send")`, "Drafts does not say what waits");
      await p.run(`window.__away = false; window.__held = null; document.querySelectorAll(".c-toast").forEach((t) => t.remove()); window.dispatchEvent(new CustomEvent("commonty-reach", { detail: { offline: false } }))`);
      await see(`${tells("Sent")} && !document.querySelector(".items").innerText.includes("Waiting to send")`, "what waited does not go once there is a line");
      // one that waits and is discarded does not go while there is an Undo, and waits again after it
      await p.run(`window.__waits = window.__away = true; window.__mail.push({ do: "draftSave", id: "d1", text: { to: "bob", cc: "", bcc: "", subject: "Half a letter", body: "as it waits", files: [] } }); import("./app.js").then((m) => m.go("compose", { draft: "d1" }))`);
      await see(`document.querySelector("#compose-subject")?.value === "Half a letter"`, "a draft that waits does not open");
      await p.run(`window.__from = window.__mail.length; [...document.querySelectorAll(".compose-bar button")].find((b) => b.textContent.includes("Discard")).click()`);
      const since = (is) => `window.__mail.slice(window.__from).some((a) => ${is})`;
      await see(since(`a.do === "draftHold" && a.id === "d1" && a.held`), "a mail that waits is not held when it is discarded");
      await p.run(`window.__away = false; window.dispatchEvent(new CustomEvent("commonty-reach", { detail: { offline: false } }))`);
      await see(since(`a.do === "sendWaiting"`), "what waits is not tried once there is a line");
      if (!await p.run(`window.__mail.slice(window.__from).filter((a) => a.do === "sendWaiting").every((a) => a.but.includes("d1"))`)) found.push("a mail that waits goes after it was discarded");
      await p.run(`[...document.querySelectorAll(".c-toast")].find((t) => t.textContent.includes("Draft discarded")).querySelector("button").click()`);
      await see(since(`a.do === "draftHold" && a.id === "d1" && !a.held`), "a mail that waited does not wait again after Undo");
      await p.run(`window.__waits = false; document.querySelectorAll(".c-toast").forEach((t) => t.remove())`);
      // Drafts are not filtered: no filter stands over them
      await mail();
      await press("Drafts");
      await pause();
      if (await p.run(`document.querySelector(".list-head c-select").checkVisibility()`)) found.push("a filter that does nothing stands over the drafts");
      if (await p.run(`document.querySelector(".items").innerText.includes("Waiting to send")`)) found.push("a draft nobody sent says that it waits");
      // no key acts on the inbox behind the drafts
      const keys = (...ks) => p.run(`(async () => { for (const key of ${JSON.stringify(ks)}) { document.body.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true })); await window.__settled(); } })()`);
      const before = await p.run("window.__mail.length");
      for (const k of ["e", "!", "u"]) await keys("a", k);
      await pause();
      const hidden = await p.run(`JSON.stringify(window.__mail.slice(${before}).filter((a) => a.ids || a.id))`);
      if (hidden !== "[]" || await p.run(`Boolean(document.querySelector(".picking"))`)) return [...found, `keys in Drafts act on messages not shown: ${hidden}`];
      await press("Inbox");
      await expect(list, "the inbox after Drafts");
      // a phone has no folder pane and no command bar: all they offer is there
      if (width < 720) {
        const all = await opens(".phone-tabs");
        for (const w of ["Unread", "From members", "shopping.ab2c@example.com", "Manage addresses"]) if (!all.includes(w)) found.push(`a phone does not offer ${w}`);
        await choose("shopping.ab2c@example.com");
        await see(`(() => { const h = document.querySelector(".list-head h1"); return h.checkVisibility() && h.textContent === "shopping.ab2c@example.com"; })()`, "the address picked on a phone is not named");
        if (await p.run(`Boolean(document.querySelector('.phone-tabs [aria-selected="true"]'))`)) found.push("a folder looks picked while an address is");
        await press("Inbox");
        await see(`!document.querySelector(".list-head h1").checkVisibility()`, "the inbox pressed does not come back from an address");
        await row("2");
        await see(shows("A subject that", "2"), "the message does not open");
        // the list is under the open message: no key selects in it
        await keys("a");
        if (await p.run(`Boolean(document.querySelector(".picking"))`)) return [...found, "A selects in the list under an open message"];
        const acts = await opens(".phone-acts");
        for (const w of ["Mark unread", "Label", "Spam"]) if (!acts.includes(w)) found.push(`a phone does not offer ${w}`);
        await choose("Label");
        await see(`document.activeElement?.closest(".label-field")?.checkVisibility()`, "a phone has no field for a label");
        await p.run(`document.querySelector("#view .label-field")?.remove()`);
        // its notice pressed: from another folder, and for a message that is
        // only now taken in
        const notice = (act) => p.run(`window.__notes = [{ id: "1", act: "${act}" }]; document.dispatchEvent(new Event("visibilitychange"))`);
        await mail();
        await press("Sent");
        await notice("reply");
        await see(`${shows("About the boiler", "1")} && document.querySelector(".reader-in textarea, .reader-in [contenteditable]")?.checkVisibility()`, "Reply in a notice opens no answer");
        await mail();
        await press("Sent");
        await notice("archive");
        await see(`[...document.querySelectorAll(".c-toast")].some((t) => t.textContent.includes("Archived")) && !${there("1")}`, "Archive in a notice does not archive");
        if (await p.run(`Boolean(document.querySelector(".mail.reading"))`)) found.push("Archive in a notice leaves the message open");
        await p.run(`[...document.querySelectorAll(".c-toast button")].findLast((b) => b.textContent === "Undo")?.click()`);
        await see(there("1"), "Undo does not bring back what a notice archived");
        await notice("open");
        await see(shows("About the boiler", "1"), "a notice does not open its message");
        await see("!window.__notes.length", "a notice done is not let go");
        // two at once, before the page asks
        await mail();
        await p.run(`window.__notes = [{ id: "1", act: "archive" }, { id: "2", act: "archive" }]; document.dispatchEvent(new Event("visibilitychange"))`);
        await see(`!window.__notes.length && !${there("1")} && !${there("2")}`, "of two notices at once only one is archived");
        await p.run(`(async () => { for (const id of ["1", "2"]) await window.__TAURI__.core.invoke("mail", { action: { do: "markAll", ids: [id], archived: false } }); })()`);
        await mail();
        await see(`${there("1")} && ${there("2")}`, "the two are not back");
        await mail();
        // the app is locked as the phone gives the notice: it opens after the unlock
        const again = () => p.run(`window.dispatchEvent(new Event("commonty-account"))`);
        const look = `import("./app.js").then((m) => m.refresh()).then(() => null)`;
        await p.run(`window.__lockNow = true; window.__notes = [{ id: "1", act: "open" }]; ${look}`);
        await see(`window.__locked === true`, "the phone is not asked for its notice");
        await p.run(look);
        await see(`Boolean(document.querySelector(".locked"))`, "a locked app does not say so");
        await p.run(`window.__give(); new Promise((r) => setTimeout(r, 50))`);
        if (await p.run(shows("About the boiler", "1"))) found.push("a notice opens its message in a locked app");
        await p.run(`window.__lockNow = false; window.__locked = false`);
        await again();
        await see(shows("About the boiler", "1"), "a notice pressed as the app locked is lost");
        await mail();
      }
      await row("2");
      await see(shows("A subject that", "2"), "the second message does not open");
      // a message that does not open leaves the one before marked in the list
      await p.run(`window.__fails = "open"; window.__why = "it does not open"`);
      await row("1");
      await pause();
      await p.run("window.__fails = null");
      if (!await p.run(shows("A subject that", "2"))) found.push("the row marked is not the message shown");
      // a label comes off again
      await p.run(`document.querySelector('.tags button[aria-label="Remove label house"]')?.click()`);
      await see(`[...document.querySelectorAll(".tags > *")].map((t) => t.textContent.trim()).join() === "a-label-with-a-long-name"`, "a label does not come off");
      // one that is in use is put on with one press: it stands beside the field
      const pick = `[...document.querySelectorAll(".label-picks button")].find((b) => b.textContent.trim() === "garden")`;
      const tag = `[...document.querySelectorAll(".tags .chip")].some((t) => t.textContent.trim() === "garden")`;
      const field = async () => { if (width < 720) { await opens(".phone-acts"); await choose("Label"); } else await cmd("Label"); await see(`document.querySelector(".label-field")?.checkVisibility()`, "no field for a label"); };
      const types = (v, enter = false) => p.run(`(() => { const f = document.querySelector(".label-field"); f.value = "${v}"; f.dispatchEvent(${enter} ? new KeyboardEvent("keydown", { key: "Enter", bubbles: true }) : new Event("input", { bubbles: true })); })()`);
      await field();
      // drawn again behind a label being typed, the field stays with it
      await types("gar");
      await p.run(`window.__outside = { on: true, stopped: null, most: 4, known: true, mails: [] }; window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["mail"] } }))`);
      await pause();
      if (!await p.run(`document.querySelector(".label-field")?.checkVisibility() && document.querySelector(".label-field").value === "gar"`)) found.push("a label being typed loses its field when the message is drawn again");
      await p.run(`window.__outside = null; window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["mail"] } }))`);
      await pause();
      await types("garden", true);
      await see(tag, "a label typed is not put on");
      if (await p.run(`Boolean(${pick})`)) found.push("a label the message has is offered");
      await p.run(`document.querySelector('.tags button[aria-label="Remove label garden"]').click()`);
      await see(`!${tag}`, "a label just put on does not come off");
      await field();
      await see(`${pick}?.checkVisibility()`, "the labels in use are not offered");
      await types("zz");
      if (await p.run(`Boolean(${pick})`)) found.push("a label that does not say what is typed is offered");
      await types("gar");
      await p.run(`${pick}?.click()`);
      await see(tag, "a label pressed is not put on");
      await p.run(`document.querySelector('.tags button[aria-label="Remove label garden"]')?.click()`);
      await pause();
      // a draft that cannot be read is said once, not at every look
      await p.run(`document.querySelectorAll(".c-toast").forEach((t) => t.remove()); window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["mail"] } }))`);
      await pause();
      if (await p.run(`[...document.querySelectorAll(".c-toast")].some((t) => t.textContent.includes("a draft cannot be read now"))`)) found.push("a draft that cannot be read is said again at every look");
      // answered to all who see it: named above the text, and sent to
      const clicksIn = (where, name) => p.run(`[...document.querySelectorAll("${where} button")].find((b) => b.textContent.trim() === "${name}")?.click()`);
      await p.run(`import("./app.js").then((m) => m.go("mail", { open: "1" }))`);
      await see(`document.querySelector(".reader .route")?.textContent.endsWith("ann, carol · Cc jacob")`, "whom a mail went to is not said");
      await clicksIn(".cmdbar", "Reply");
      await see(`document.querySelector(".reply-to")?.textContent.startsWith("bob") && !document.querySelector(".reply-to").textContent.includes("carol")`, "Reply does not go to the sender alone");
      await clicksIn(".cmdbar", "Reply all");
      await see(`document.querySelector(".reply-to")?.textContent.startsWith("bob, carol · Cc jacob")`, "Reply all does not name everyone");
      await p.run(`(() => { const b = document.querySelector(".reply textarea"); b.value = "to you all"; b.dispatchEvent(new Event("input", { bubbles: true })); })()`);
      await clicksIn(".reply", "Send");
      await see(`window.__mail.some((a) => a.do === "checkSend" && a.to === "bob, carol" && a.cc === "jacob" && a.bcc === "" && a.body === "to you all")`, "Reply all does not go to everyone");
      await see(`window.__mail.some((a) => a.do === "send" && a.to === "bob, carol" && a.cc === "jacob" && a.body === "to you all")`, "a mail to several is not sent");
      // sent on: the words under a short head, the files with them, To empty
      await p.run(`import("./app.js").then((m) => m.go("mail", { open: "2" }))`);
      await see(`document.querySelector(".reader h2")?.textContent.startsWith("A subject that goes on")`, "the mail to send on does not open");
      if (await p.run(`[...document.querySelectorAll(".cmdbar button")].some((b) => b.textContent.trim() === "Reply all" && b.checkVisibility())`)) found.push("Reply all is offered where one person is answered");
      await clicksIn(".cmdbar", "Forward");
      await see(`document.activeElement?.id === "compose-to" && document.querySelector("#compose-subject").value.startsWith("Fwd: A subject") && document.querySelectorAll(".compose .attached .chip").length === 3`, "Forward does not open with its subject and files");
      if (!await p.run(`/^\\n\\nAnn Bell\\nGarden 4\\n\\nForwarded message\\nFrom: Your bank[^\\n]*<somebody[^\\n]*>\\nDate: [^\\n]+\\nSubject: A subject[^\\n]+\\nTo: ann\\n\\nHello Ann, and more\\.\\n\\nBob$/.test(document.querySelector("#compose-body").value)`)) found.push("Forward does not hold the words");
      // some have it: its words stand, and the rest can have a new one
      await p.run(`window.__mail.push({ do: "draftSave", id: "b1", text: { to: "bob, carol", cc: "jacob", bcc: "", subject: "Half gone", body: "these words", files: [], several: true, begun: { words: "00", had: [{ name: "bob", role: "to", account: "b", copied: true }] } } }); import("./app.js").then((m) => m.go("compose", { draft: "b1" }))`);
      await see(`document.querySelector(".went")?.textContent.includes("bob has this mail. Send goes to carol, jacob.") && document.querySelector("#compose-body").readOnly && !document.querySelector("#compose-to").readOnly`, "a mail that some have does not say so");
      await clicksIn(".went", "Edit as new email");
      await see(`document.querySelector("#compose-to")?.value === "carol" && document.querySelector("#compose-cc").value === "jacob" && !document.querySelector("#compose-body").readOnly && document.querySelector(".went").hidden`, "a new mail for the rest does not open");
      await see(`window.__mail.some((a) => a.do === "draftRemove" && a.draft.id === "b1")`, "the draft of the mail that some have stays");
      // a draft discarded by mistake comes back as it was
      await p.run(`import("./app.js").then((m) => m.go("home")).then(() => import("./app.js")).then((m) => m.go("compose"))`);
      await see(`document.querySelector("#compose-body")`, "writing does not open");
      // Ctrl and Enter send, from any field: here it says who is missing
      await p.run(`document.querySelector("#compose-body").dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", ctrlKey: true, bubbles: true, cancelable: true }))`);
      await see(`document.querySelector(".compose").textContent.includes("Who is it to?")`, "Ctrl+Enter does not send");
      // an outside address is refused here, and the mail service not asked
      // To offers those written with; a name taken goes in whole
      // `then`: the first of the groups below them
      const listsNames = (is, then = "") => `(() => { const all = [...document.querySelectorAll(".mail-names .name")], of = (g) => all.filter((n) => Boolean(n.querySelector(".many")) === g).map((n) => n.firstChild.textContent); return of(false).join() === "${is}" && (of(true)[0] ?? "").startsWith("${then}") && !(of(true).length && !"${then}"); })()`;
      const fillsTo = (t) => p.run(`(() => { const t = document.querySelector("#compose-to"); t.focus(); t.value = "${t}"; t.dispatchEvent(new Event("input", { bubbles: true })); })()`);
      await fillsTo("ob");
      await see(listsNames("bob,jacob"), "To does not offer those written with");
      if (width < 600) { const r = await p.run(`(() => { const r = document.querySelector(".mail-names").getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth; })()`); if (!r) found.push("the names are out of the window"); }
      await fillsTo("b");
      await see(listsNames("bob,jacob", "Book club"), "To does not offer the name that begins so first");
      const pressesIn = (k) => p.run(`document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "${k}", bubbles: true, cancelable: true }))`);
      await pressesIn("Tab");
      if (await p.run(`document.querySelector("#compose-to").value !== "b"`)) found.push("Tab puts another name in than was typed");
      await pressesIn("ArrowDown");
      await pressesIn("ArrowDown");
      await pressesIn("Enter");
      await see(`document.querySelector("#compose-to").value === "jacob" && !document.querySelector(".mail-names")`, "Enter does not take the name");
      await fillsTo("car");
      await see(listsNames("carol"), "To does not offer a name again");
      await pressesIn("Escape");
      await see(`document.querySelector("#compose-to").value === "car" && !document.querySelector(".mail-names") && document.querySelector(".compose")`, "Esc does not put the names away alone");
      // a group is offered by a word of its name, and who stands there already is not put in twice
      await fillsTo("carol, club");
      await see(`document.querySelector(".mail-names .name")?.textContent === "Book club3 people"`, "To does not offer a group");
      if (process.argv[4]) writeFileSync(`${process.argv[4]}/group-to-${width}.png`, await p.shot());
      await pressesIn("ArrowDown");
      await pressesIn("Enter");
      await see(`document.querySelector("#compose-to").value === "carol, bob, dan"`, "a group's people are not put in");
      await fillsTo("Book cl");
      await see(`document.querySelector(".mail-names .name")?.textContent === "Book club3 people"`, "two words of a group's name do not find it");
      await p.run(`document.querySelector(".mail-names .name").click()`);
      await see(`document.querySelector("#compose-to").value === "bob, carol, dan"`, "the group's name stays beside its people");
      await p.run(`document.querySelector("#compose-to").value = "friend@elsewhere.example"; [...document.querySelectorAll(".compose-bar button")].find((b) => b.textContent.trim() === "Send").click()`);
      await see(`document.querySelector(".compose").textContent.includes("members only") && !window.__mail.some((a) => a.do === "send" && a.to.includes("elsewhere"))`, "an outside address is not refused at once");
      // it speaks of a file and has none: asked once, and not once there is one or it speaks of none
      const forgets = `document.querySelector(".compose").innerText.includes("there is none")`, bodyIs = (t) => p.run(`(() => { const b = document.querySelector(".compose textarea"); b.value = ${JSON.stringify(t)}; b.dispatchEvent(new Event("input", { bubbles: true })); })()`);
      const sendsIt = `[...document.querySelectorAll(".compose-bar button")].find((b) => b.textContent.trim() === "Send").click()`, wentTo = `window.__mail.some((a) => (a.do === "send" || a.do === "checkSend") && a.to === "carol" && a.body.includes("plan"))`;
      await p.run(`document.querySelector("#compose-to").value = "carol"`);
      await bodyIs("The plan is attached.");
      await p.run(sendsIt);
      await see(`${forgets} && !${wentTo}`, "a mail that speaks of a file goes without one, and nothing is asked");
      if (process.argv[4]) writeFileSync(`${process.argv[4]}/forgotten-${width}.png`, await p.shot());
      await bodyIs("The plan is attached. Or not");
      if (await p.run(forgets)) found.push("what was asked of other words stays");
      await p.run(sendsIt);
      await see(forgets, "it is not asked again");
      await clicksIn(".compose .confirm", "Send without a file");
      await see(wentTo, "a mail does not go without the file it speaks of");
      await see(tells("Sending"), "it does not say that it sends without the file");
      await p.run(`[...document.querySelectorAll(".c-toast button")].find((b) => b.textContent === "Undo")?.click()`);
      await see(`document.querySelector("#compose-to")?.value === "carol"`, "it is not taken back");
      await bodyIs("");
      await p.run(`document.querySelector("#compose-to").value = "friend@elsewhere.example"`);
      // where mail to people outside can be sent: said once that it can be read on its way, then sent
      await p.run(`window.__outside = { on: true, stopped: null, most: 2, known: false, mails: [] }`);
      const sends = `[...document.querySelectorAll(".compose-bar button")].find((b) => b.textContent.trim() === "Send").click()`;
      await p.run(sends);
      await pause();
      await p.run(`document.querySelector("#compose-to").value = "a@x.example b@x.example c@x.example"; ${sends}`);
      await see(`document.querySelector(".compose").textContent.includes("at most 2 people outside")`, "too many outside are not refused at once");
      await p.run(`document.querySelector("#compose-to").value = "friend@elsewhere.example"; ${sends}`);
      await see(`document.querySelector(".compose").textContent.includes("can be read on its way") && !window.__mail.some((a) => a.do === "send" && a.to.includes("elsewhere"))`, "the first mail to somebody outside goes without a word");
      // the names changed: it is no longer said of them
      await fillsTo("friend@elsewhere.exampl");
      if (await p.run(`document.querySelector(".compose").innerText.includes("can be read on its way")`)) found.push("what was said of other names stays");
      await p.run(`document.querySelector("#compose-to").value = "friend@elsewhere.example"; ${sends}`);
      await see(`document.querySelector(".compose .confirm button")?.checkVisibility()`, "the first mail to somebody outside is not asked about again");
      await clicksIn(".compose .confirm", "Send");
      await see(tells("Sending"), "a mail to somebody outside is not sent");
      await p.run(`[...document.querySelectorAll(".c-toast button")].find((b) => b.textContent === "Undo")?.click()`);
      await see(`document.querySelector("#compose-to")?.value === "friend@elsewhere.example"`, "a mail to somebody outside is not taken back");
      await p.run(sends);
      await see(tells("Sending"), "it is said a second time that such mail can be read");
      await p.run(`[...document.querySelectorAll(".c-toast button")].find((b) => b.textContent === "Undo")?.click()`);
      await see(`document.querySelector("#compose-to")?.value === "friend@elsewhere.example"`, "a mail to somebody outside is not taken back again");
      // several people: a name after a comma is offered too, one there already is not
      await fillsTo("bob, o");
      await see(listsNames("carol,jacob", "A group"), "To does not offer a second name");
      await pressesIn("ArrowDown");
      await pressesIn("Enter");
      await see(`document.querySelector("#compose-to").value === "bob, carol"`, "a second name does not stand beside the first");
      const linesOf = `[...document.querySelectorAll(".compose-form .line")].filter((l) => l.checkVisibility()).length`;
      if (await p.run(`${linesOf} !== 2`)) found.push("Cc and Bcc stand there unasked");
      await p.run(`document.querySelector(".compose .ccs button").click()`);
      await see(`${linesOf} === 4 && document.activeElement?.id === "compose-cc"`, "Cc and Bcc do not open");
      await p.run(`document.querySelector("#compose-to").value = Array.from({ length: 51 }, (_, i) => "p" + i).join(); [...document.querySelectorAll(".compose-bar button")].find((b) => b.textContent.trim() === "Send").click()`);
      await see(`document.querySelector(".compose").textContent.includes("at most 50")`, "too many people are not said at once");
      await p.run(`for (const [f, v] of [["to", "bob, carol"], ["cc", "jacob"], ["bcc", "dora"]]) { const i = document.querySelector("#compose-" + f); i.value = v; i.dispatchEvent(new Event("input", { bubbles: true })); }`);
      await see(`window.__mail.some((a) => a.do === "draftSave" && a.text.to === "bob, carol" && a.text.cc === "jacob" && a.text.bcc === "dora")`, "Cc and Bcc are not saved");
      await p.run(`for (const f of ["cc", "bcc"]) document.querySelector("#compose-" + f).value = ""`);
      // the person's own emoji: picked into the text at the cursor, and drawn under it
      const drawn = `[...document.querySelectorAll(".pictured .ownemoji")].map((i) => i.title).join()`;
      await p.run(`(() => { const b = document.querySelector("#compose-body"); b.value = "hello there"; b.setSelectionRange(5, 5); [...document.querySelectorAll(".compose .foot button")].find((x) => x.textContent.trim() === "Emoji").click(); })()`);
      await see(`document.querySelector(".icopick section[aria-label=Yours] .ico[title=cat] img")`, "the person's own emoji are not offered");
      await p.run(`document.querySelector(".icopick .ico[title=cat]")?.click()`);
      await see(`document.querySelector("#compose-body").value === "hello :cat: there" && ${drawn} === "cat"`, "an own emoji is not put into the mail");
      // as the app reads them: none in a link, a quoted line or behind a letter
      for (const [text, its] of [["a:cat: 10:30: http://a.example/:cat: :\\n> :cat:", ""], [":x :dog::cat: :dog:", "dog,cat"], ["", ""]]) {
        await p.run(`(() => { const b = document.querySelector("#compose-body"); b.value = "${text}"; b.dispatchEvent(new Event("input", { bubbles: true })); })()`);
        await see(`${drawn} === "${its}"`, `the emoji of "${text}" are not "${its}"`);
      }
      // the narrowest phones name what is written, also while it is sent
      if (width < 720) {
        await p.resize(360, 740);
        const cut = await p.run(`(() => { const h = document.querySelector(".compose-bar h1"), b = document.querySelector(".compose-bar .send"), was = b.label; b.label = "Sending"; const cut = h.scrollWidth > h.clientWidth; b.label = was; return cut; })()`);
        if (cut) found.push("the heading of a new mail is cut short on a narrow phone");
        await p.resize(width, 844);
      }
      await p.run(`document.querySelector("#compose-to").value = ""`);
      await p.run(`(() => { const b = document.querySelector("#compose-body"); b.value = "a long letter"; b.dispatchEvent(new Event("input", { bubbles: true })); })()`);
      await see(`window.__mail.some((a) => a.do === "draftSave" && a.text.body === "a long letter")`, "a draft is not saved");
      await pause();
      await p.run(`[...document.querySelectorAll(".compose-bar button")].find((b) => b.textContent.includes("Discard")).click()`);
      await see(`[...document.querySelectorAll(".c-toast button")].some((b) => b.textContent === "Undo")`, "a draft discarded has no Undo");
      await p.run(`[...document.querySelectorAll(".c-toast button")].find((b) => b.textContent === "Undo")?.click()`);
      await see(`document.querySelector("#compose-body")?.value === "a long letter"`, "Undo does not bring the draft back");
      // (of this letter: one discarded before it may be going just now, its ten seconds over)
      if (await p.run(`window.__mail.some((a) => a.do === "draftRemove" && window.__mail.some((b) => b.do === "draftSave" && b.id === a.draft.id && b.text.body === "a long letter"))`)) found.push("a draft discarded is removed before its Undo has passed");
      await p.run(`[...document.querySelectorAll(".compose-bar button")].find((b) => b.textContent.includes("Close"))?.click()`);
      await pause();
      // a picture pasted into the text goes with the mail; words are pasted as words
      await p.run(`import("./app.js").then((m) => m.go("home")).then(() => import("./app.js")).then((m) => m.go("compose"))`);
      await see(`document.querySelector("#compose-body")`, "writing does not open");
      const pastes = (what) => p.run(`(() => { const d = new DataTransfer(); ${what}; const e = new ClipboardEvent("paste", { clipboardData: d, bubbles: true, cancelable: true }); document.querySelector("#compose-body").dispatchEvent(e); return e.defaultPrevented; })()`);
      const shot = `d.items.add(new File(["shot"], "image.png", { type: "image/png" }))`;
      if (await pastes(`${shot}; d.setData("text/plain", "a table")`)) found.push("words pasted with a picture of them are not pasted as words");
      if (!await pastes(shot)) found.push("a picture pasted is left to the text field");
      await see(`document.querySelector(".compose .attached")?.textContent.includes("image.png") && window.__mail.filter((a) => a.do === "attachPasted").length === 1 && window.__mail.some((a) => a.do === "attachPasted" && a.pasted[0].base64 === btoa("shot"))`, "a picture pasted is not attached");
      await pastes(`d.items.add(new File([new Uint8Array(26 * 1024 * 1024)], "film.mp4"))`);
      await see(`document.querySelector(".compose").textContent.includes("at most 25 MB") && window.__mail.filter((a) => a.do === "attachPasted").length === 1`, "more than a mail holds is not refused at once");
      await p.run(`[...document.querySelectorAll(".compose-bar button")].find((b) => b.textContent.includes("Close"))?.click()`);
      await pause();
      // Sent says what became of a mail to people outside, and somebody outside is answered
      await p.run(`window.__outside = { on: true, stopped: null, most: 5, known: true, mails: [
        { entry: "3", at: Date.now() / 1000, to: "dan@elsewhere.example", state: "bounced", why: "550 no such user", when: null }, { entry: "3", at: Date.now() / 1000, to: "eve@elsewhere.example", state: "waiting", why: null, when: Math.floor(Date.now() / 1000) + 86400 }] }`);
      await mail();
      if (!await expect(list, "the list is not there")) return found;
      await see(tells("Not delivered to dan@elsewhere.example"), "a mail that came back is not told");
      await row("3");
      await see(`document.querySelector(".reader")?.innerText.includes("Not delivered to dan@elsewhere.example: 550 no such user") && document.querySelector(".reader").innerText.includes("To eve@elsewhere.example: goes tomorrow")`, "a sent mail does not say how it stands outside");
      await see(`document.querySelector('.msg[data-id="3"]').innerText.includes("Not delivered to dan@elsewhere.example")`, "the list does not mark a mail that came back");
      await row("2");
      await see(`document.querySelector(".msg.on")?.dataset.id === "2" && !document.querySelector(".reader").innerText.includes("cannot be answered") && [...document.querySelectorAll(".cmdbar button, .phone-acts button")].some((b) => b.checkVisibility() && b.textContent.trim() === "Reply" && !b.disabled)`, "somebody outside cannot be answered");
      await p.run(`[...document.querySelectorAll(".cmdbar button, .phone-acts button")].find((b) => b.checkVisibility() && b.textContent.trim() === "Reply").click()`);
      await see(`document.querySelector(".reader #compose-body")`, "an answer to somebody outside does not open");
      await p.run(`(() => { const b = document.querySelector("#compose-body"); b.value = "an answer"; b.dispatchEvent(new Event("input", { bubbles: true })); })()`);
      await see(`window.__mail.some((a) => a.do === "draftSave" && a.text.body === "an answer" && a.text.answers === "2")`, "an answer does not say what it answers");
      await p.run(`[...document.querySelectorAll(".compose-bar button")].find((b) => b.textContent.includes("Discard"))?.click()`);
      await p.run(`window.__outside = null`);
      await pause();
      // mail that does not open here is said in the inbox and nowhere else, and
      // mail whose sender is still to be checked says so
      await mail();
      const line = `document.querySelector(".not-opened")`;
      await see(`${line}?.checkVisibility() && ${line}.textContent === "2 emails do not open on this device" && ${line}.querySelector(".c-copy")`, "the inbox does not say that mail does not open");
      await see(`document.querySelector('.msg[data-id="31"] .who')?.textContent === "Sender not checked yet"`, "the list does not say that a sender is not checked yet");
      await row("31");
      await see(`document.querySelector(".reader .names")?.textContent.includes("Sender not checked yet") && !document.querySelector(".reader .names").textContent.includes("Unverified")`, "a message does not say that its sender is not checked yet");
      // so does mail from a device that was removed since
      await mail();
      await see(`document.querySelector('.msg[data-id="32"]')?.innerText.includes("From a device since removed")`, "the list does not mark mail from a removed device");
      await row("32");
      await see(`document.querySelector(".reader .names")?.textContent.includes("bobRemoved device") && document.querySelector(".reader")?.innerText.includes("Sent from a device that has since been removed") && !document.querySelector(".reader").innerText.includes("Unverified")`, "a message does not say that its device was removed");
      if (await p.run("innerWidth") > 700) {
        await press("Sent");
        await see(`!${line}.checkVisibility()`, "Sent says that mail does not open");
      }
      await mail();
      // a list that stands stays when it cannot be read again; another folder never shows it as its own
      await mail();
      if (!await expect(list, "the list is not there")) return found;
      await p.run(`window.__asked = 0; window.__mode = "refused"; window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["mail"] } }))`);
      await p.until("window.__asked > 0", "the list read again").catch(() => found.push("a change does not read the list again"));
      await p.settled();
      if (!list(await items())) found.push("the list that stood is gone");
      // Drafts asks for the inbox's list beside its own: neither stands for the other
      await press("Drafts");
      await expect((d) => d.includes("Half a letter"), "Drafts, read before and refused now, shows");
      await p.settled();
      await press("Inbox");
      await expect((said) => said.includes(why) && !said.includes("Half a letter"), "the inbox after Drafts, refused, shows");
      await press("Sent");
      await expect((said) => !list(said) && said.includes(why), "Sent, refused, shows");
    }
    return found;
  },
});
