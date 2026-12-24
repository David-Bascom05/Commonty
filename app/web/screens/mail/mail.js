// Mail: folders, the list and the message, opened and searched in the app;
// writing, saved by itself as drafts; the member's addresses. HTML mail shows only in the page's one
// frame, as the app cleaned it, and a link leaves for the browser only
// after the person says yes to its real host
"use strict";

import { el, icon } from "../../kit/dom.js";
import { keeps } from "../../kit/keeps.js";
import { invoke, $, status, go, toast, fail, size, when, isToday, phone } from "../../app.js";

// the page's one frame, kept in index.html's #frames while no HTML shows
const frame = document.getElementById("mail-html");
function park() {
  $("frames").append(frame);
  $("mail-html").srcdoc = "";
  frame.hidden = true;
}

// what the mail screen remembers while the app runs
const view = { folder: "inbox", show: "all", to: null, label: null, pane: true, labels: new Set() };
let screen = null;

function filter(text) {
  return {
    unread: view.show === "unread",
    membersOnly: view.show === "members",
    spam: view.folder === "spam",
    sent: view.folder === "sent",
    to: view.to,
    label: view.label,
    text: text || null,
  };
}

// an address as people write it: the member's own names carry the domain
const full = (a) => (a.includes("@") ? a : `${a}@${status.mailDomain}`);

const folderName = () => (view.to ? full(view.to) : null) ?? view.label ?? { inbox: "Inbox", drafts: "Drafts", sent: "Sent", spam: "Spam" }[view.folder];

const mailDo = (action) => invoke("mail", { action });
// the window no longer has a draft open: Mail opens on its list
const forgetOpen = () => mailDo({ do: "draftKeepOpen", open: null }).catch(() => {});

function cmd(label, name, onclick, extra = {}) {
  return el("button", { type: "button", className: "cmd", onclick, ...extra }, icon(name), label ? el("span", { text: label }) : null);
}

// a sender as a person reads it: a member by name, outside mail by its
// display name, or its real address where the name dresses as another
function who(e) {
  if (e.sent) return `To ${e.to}`;
  if (e.spoofed) return e.fromAddress;
  return e.member ? e.from : (e.from || e.fromAddress || "unknown sender");
}

export const mail = {
  frame: "app",
  service: "Mail",
  render(p) {
    screen = { open: null, message: null, entries: [], drafts: [], query: p.query ?? "" };
    const root = el("div", { className: "mail" });
    screen.root = root;

    // the command bar
    const toggle = cmd("", "menu", () => { view.pane = !view.pane; drawFolders(); toggle.ariaExpanded = String(view.pane); },
      { ariaLabel: "Show or hide folders", ariaExpanded: String(view.pane) });
    toggle.classList.add("square");
    const write = el("button", { type: "button", className: "cmd new", dataset: { monty: "mail.compose-button" }, onclick: () => go("compose") }, icon("plus"), el("span", { text: "New email" }));
    screen.spam = cmd("Spam", "spam", () => mark({ spam: !screen.message.entry.spam }), { disabled: true });
    screen.read = cmd("Mark read", "read", () => mark({ read: !screen.message.entry.read }), { disabled: true });
    screen.labelField = el("input", { className: "label-field", placeholder: "Label", ariaLabel: "Label", hidden: true,
      onkeydown: (e) => { if (e.key === "Enter") addLabel(); if (e.key === "Escape") screen.labelField.hidden = true; } });
    screen.label = cmd("Label", "label", () => { screen.labelField.hidden = !screen.labelField.hidden; screen.labelField.focus(); }, { disabled: true });
    screen.reply = cmd("Reply", "reply", reply, { disabled: true });
    screen.replyTip = el("span", { className: "tip", tabIndex: -1 }, screen.reply);
    const bar = el("div", { className: "cmdbar", role: "toolbar", ariaLabel: "Mail" },
      toggle, write, el("span", { className: "rule" }), screen.spam, screen.read, screen.label, screen.labelField,
      el("span", { className: "grow" }), screen.replyTip);

    screen.folders = el("nav", { className: "folders", ariaLabel: "Mail folders" });
    screen.title = el("h1");
    const show = el("select", { ariaLabel: "Show", onchange: () => { view.show = show.value; load(); } },
      el("option", { value: "all", text: "All" }), el("option", { value: "unread", text: "Unread" }), el("option", { value: "members", text: "From members" }));
    show.value = view.show;
    screen.tabs = el("c-tabs", { tabs: [{ key: "inbox", label: "Inbox" }, { key: "drafts", label: "Drafts" }, { key: "sent", label: "Sent" }, { key: "spam", label: "Spam" }], active: view.folder });
    screen.tabs.addEventListener("change", (e) => pick({ folder: e.detail }));
    screen.protection = el("c-notice", { tone: "warn", hidden: true });
    screen.items = el("div", { className: "items", onscroll: () => {
      const i = screen?.items;
      if (i && i.scrollTop + i.clientHeight * 2 > i.scrollHeight) more();
    } });
    const list = el("section", { className: "list", ariaLabel: "Messages" },
      el("div", { className: "list-head" }, screen.title, el("label", { className: "show", dataset: { monty: "mail.filters" } }, icon("filter", 16), show, icon("down", 14))),
      el("div", { className: "phone-tabs" }, screen.tabs),
      screen.protection, screen.items);
    screen.reader = el("article", { className: "reader" });
    const fab = el("button", { type: "button", className: "fab", ariaLabel: "New email", onclick: () => go("compose") }, icon("plus"));
    root.append(bar, el("div", { className: "mail-body" }, screen.folders, list, screen.reader), fab);
    drawFolders();
    drawReader();
    load().then(() => { if (p.open) open(p.open); });
    if (!p.open && !p.query) resume(screen);
    return root;
  },
  leave() {
    // the frame goes back where it waits, emptied
    park();
    $("header").update({ sub: false });
    screen = null;
  },
  back() {
    if (!screen?.root.classList.contains("reading")) return false;
    closeMessage();
    return true;
  },
};

// a draft left open by a lock, a restart or another screen: back to it
async function resume(mine) {
  const at = await mailDo({ do: "draftLastOpen" }).catch(() => null);
  if (at?.id && screen === mine) go("compose", { draft: at.id, at });
}

function pick(change) {
  Object.assign(view, { folder: "inbox", to: null, label: null }, change);
  screen.query = "";
  screen.tabs.active = view.folder;
  closeMessage();
  drawFolders();
  load();
}

function drawFolders() {
  const f = screen.folders;
  f.classList.toggle("closed", !view.pane);
  const item = (label, name, on, onclick, n, cls = "") => el("button", { type: "button", className: `folder ${cls}${on ? " on" : ""}`, onclick },
    icon(name, cls.includes("small") ? 16 : undefined), el("span", { className: "name", text: label, title: label }), n ? el("span", { className: "n", text: String(n) }) : null);
  const plain = !view.to && !view.label;
  f.replaceChildren(
    item("Inbox", "inbox", plain && view.folder === "inbox", () => pick({ folder: "inbox" }), screen.unread),
    item("Drafts", "file", plain && view.folder === "drafts", () => pick({ folder: "drafts" }), screen.drafts.length),
    item("Sent", "sent", plain && view.folder === "sent", () => pick({ folder: "sent" })),
    item("Spam", "spam", plain && view.folder === "spam", () => pick({ folder: "spam" })),
    ...(view.labels.size ? [el("div", { className: "rule" }), el("span", { className: "head", text: "Labels" }),
      ...[...view.labels].sort().map((l) => item(l, "label", view.label === l, () => pick({ label: l }), 0, "small"))] : []),
    el("div", { className: "rule" }),
    el("span", { className: "head", text: "Addresses" }),
    ...(screen.addresses ?? []).map((a) => item(full(a), "at", view.to === a, () => pick({ to: a }), 0, "small addr")),
    item("Manage addresses", "plus", false, () => go("addresses"), 0, "small manage"));
}

// the rows asked for at a time: a mailbox of any size draws a page
const PAGE = 100;

// the list from the device at once, then new mail behind it
async function load() {
  await read();
  if (screen) takeIn();
}

async function read() {
  screen.title.textContent = screen.title.title = screen.query ? `“${screen.query}”` : folderName();
  // beside the list, never before it: a draft from another device may still
  // be on its way
  readDrafts(screen);
  const mine = screen;
  // read again after something changed: as many rows as are shown
  const look = `${JSON.stringify(filter(mine.query))}`;
  const limit = mine.look === look ? Math.max(PAGE, mine.entries.length) : PAGE;
  const asked = mine.asked = (mine.asked ?? 0) + 1;
  // no page of the list before goes under this one
  mine.next = null;
  mine.paging = false;
  let l;
  try { l = await invoke("mail", { action: { do: "list", filter: { ...filter(mine.query), limit } } }); }
  catch (e) { fail(e); return; }
  if (screen !== mine || mine.asked !== asked) return;
  mine.look = look;
  mine.next = l.next ?? null;
  screen.entries = l.entries;
  screen.protection.hidden = !l.protectionWarning;
  screen.protection.textContent = l.protectionWarning || "";
  screen.unread = l.unread;
  screen.addresses = l.addresses;
  for (const x of l.labels ?? []) view.labels.add(x);
  drawFolders();
  drawList();
  fill();
}

// a search that has not found a page yet goes on through older mail
function fill() {
  if (screen?.next && screen.query && screen.entries.length < PAGE) more();
}

// the next page, under the rows there are
async function more() {
  const mine = screen;
  if (!mine?.next || mine.paging || view.folder === "drafts") return;
  mine.paging = true;
  const asked = mine.asked;
  let l;
  try { l = await invoke("mail", { action: { do: "list", filter: { ...filter(mine.query), limit: PAGE, after: mine.next } } }); }
  catch (e) { fail(e); }
  if (screen !== mine || mine.asked !== asked) return;
  mine.paging = false;
  if (!l) return;
  mine.next = l.next ?? null;
  const from = mine.entries.length;
  mine.entries.push(...l.entries);
  // a page that found nothing changes nothing, unless it was the last
  if (l.entries.length || !mine.next) drawList(from);
  fill();
}

async function readDrafts(mine) {
  const drafts = await mailDo({ do: "drafts" }).catch(() => []);
  if (screen !== mine) return;
  mine.drafts = Array.isArray(drafts) ? drafts : [];
  drawFolders();
  if (view.folder === "drafts") drawList();
}

// new mail taken in behind the list already drawn, one at a time; drawn
// again only if something came
let taking = false;
async function takeIn() {
  if (taking) return;
  taking = true;
  try {
    const t = await invoke("mail", { action: { do: "takeIn" } });
    if (!screen) return;
    if (t.changed) await read();
    if (screen && t.warning) { screen.protection.hidden = false; screen.protection.textContent = t.warning; }
  } catch {
    // offline or away: the list stands, and the next look takes it in
  } finally {
    taking = false;
  }
}

// `from`: rows from there on are added, those above stay as they are
function drawList(from = 0) {
  const items = screen.items;
  if (view.folder === "drafts") { drawDrafts(); return; }
  if (!screen.entries.length) {
    // still looking: nothing is said yet
    if (screen.next) { items.replaceChildren(); return; }
    const empty = view.folder === "inbox" && !view.to && !view.label && view.show === "all" && !screen.query;
    items.replaceChildren(el("div", { className: "nothing" }, icon(view.folder === "sent" ? "sent" : "inbox", 40),
      el("b", { text: empty ? "Inbox is empty" : "Nothing here" }),
      empty ? el("span", {}, "Mail to ", el("span", { className: "addr", text: `${status.username}@${status.mailDomain}` }), " lands here.") : null));
    return;
  }
  const rows = [];
  const dayOf = (e) => (isToday(e.received) ? "Today" : "Earlier");
  let day = from ? dayOf(screen.entries[from - 1]) : null;
  for (const e of screen.entries.slice(from)) {
    const today = dayOf(e);
    if (today !== day) { day = today; rows.push(el("span", { className: "day", text: today })); }
    const row = el("button", { type: "button", className: `msg${e.read ? "" : " unread"}${screen.open === e.id ? " on" : ""}`, onclick: () => open(e.id) },
      el("span", { className: "top" }, el("span", { className: "who", text: who(e), title: who(e) }),
        el("span", { className: "time" }, e.attachments ? icon("clip", 14) : null, when(e.received))),
      el("span", { className: "subj", text: e.subject || "(no subject)", title: e.subject || "(no subject)" }));
    row.dataset.id = e.id;
    rows.push(row);
  }
  if (from) items.append(...rows);
  else items.replaceChildren(...rows);
}

function drawDrafts() {
  if (!screen.drafts.length) {
    screen.items.replaceChildren(el("div", { className: "nothing" }, icon("file", 40), el("b", { text: "No drafts" })));
    return;
  }
  screen.items.replaceChildren(...screen.drafts.map((d) => {
    const row = el("button", { type: "button", className: "msg draft", onclick: () => go("compose", { draft: d.id }) },
      el("span", { className: "top" }, el("span", { className: "who", text: d.to ? `To ${d.to}` : "To no one yet" }),
        el("span", { className: "time" }, d.files ? icon("clip", 14) : null, when(d.at))),
      el("span", { className: "subj", text: d.subject || "(no subject)", title: d.subject || "(no subject)" }),
      d.maybeSent ? el("span", { className: "versions", text: "May already have been sent" }) : null,
      d.versions > 1 ? el("span", { className: "versions", text: `${d.versions} versions` }) : null);
    return row;
  }));
}

async function open(id) {
  screen.open = id;
  for (const r of screen.items.querySelectorAll(".msg")) r.classList.toggle("on", r.dataset.id === id);
  let m;
  try { m = await invoke("mail", { action: { do: "open", id, quietly: true } }); }
  catch (e) { fail(e); return; }
  if (!screen || screen.open !== id) return;
  screen.message = m;
  const e = screen.entries.find((x) => x.id === id);
  if (!m.entry.read) {
    m.entry.read = true;
    // marked behind the message shown, which never waits for a sync; one
    // not marked shows as unread at the next look
    invoke("mail", { action: { do: "mark", id, read: true, spam: null } }).catch(() => {});
    if (m.entry.spam !== true) screen.unread = Math.max(0, (screen.unread ?? 1) - 1);
    if (e) e.read = true;
    screen.items.querySelector(`.msg[data-id="${CSS.escape(id)}"]`)?.classList.remove("unread");
    drawFolders();
  }
  screen.root.classList.add("reading");
  if (phone.matches) $("header").update({ sub: true });
  drawReader();
}

function closeMessage() {
  if (!screen) return;
  screen.open = null;
  screen.message = null;
  screen.root.classList.remove("reading");
  $("header").update({ sub: false });
  for (const r of screen.items.querySelectorAll(".msg.on")) r.classList.remove("on");
  drawReader();
}

// the person's word before a link leaves for the browser: its real host
function askOpen(index) {
  const url = screen.message.links[index];
  if (!url) return;
  let host = url;
  try { host = new URL(url).host; } catch { /* shown whole */ }
  screen.asking?.remove();
  const id = screen.message.entry.id;
  const bar = el("div", { className: "ask-open", role: "alertdialog", ariaLabel: `Open ${host}?` },
    el("span", {}, "Open ", el("span", { className: "host", text: host }), "?"),
    el("span", { className: "grow" }),
    el("button", { type: "button", text: "Cancel", onclick: () => bar.remove() }),
    el("button", { type: "button", className: "go", text: "Open", autofocus: true, onclick: async () => {
      bar.remove();
      try { await invoke("mail", { action: { do: "openLink", id, index } }); }
      catch (e) { fail(e); }
    } }));
  screen.asking = bar;
  screen.reader.prepend(bar);
  bar.querySelector(".go").focus();
}

// a link clicked in the frame: the app's one script there says which by its
// place in the message's links. Only from the frame, only a place in range;
// the address opened is the app's own parse of the message, never sent here
window.addEventListener("message", (e) => {
  if (!e.source || e.source !== frame.contentWindow) return;
  const m = screen?.message;
  const n = e.data?.link;
  if (!m || m.html === null || !Number.isInteger(n) || n < 0 || n >= m.links.length) return;
  askOpen(n);
});

// text mail as the app split it: its links are the app's own list, each
// asked for by its place, never found here
function linked(m) {
  return m.parts.map((p) => (p.link === null || p.link === undefined || !m.links[p.link]
    ? p.text
    : el("button", { type: "button", className: "link", text: m.links[p.link], title: m.links[p.link], onclick: () => askOpen(p.link) })));
}

function drawReader() {
  const r = screen.reader;
  const m = screen.message;
  park();
  for (const b of [screen.spam, screen.read, screen.label, screen.reply]) b.disabled = !m;
  screen.labelField.hidden = true;
  screen.replyTip.dataset.tip = "";
  if (!m) {
    r.replaceChildren(el("div", { className: "none" }, icon("mail")));
    return;
  }
  const e = m.entry;
  screen.spam.lastChild.textContent = e.spam ? "Not spam" : "Spam";
  screen.read.lastChild.textContent = e.read ? "Mark unread" : "Mark read";
  screen.reply.disabled = !e.canReply;
  screen.replyTip.dataset.tip = e.canReply ? "" : (m.noReply ?? "");
  screen.replyTip.classList.toggle("tip", !e.canReply);

  const name = e.sent ? e.to : (e.member ? e.from : (e.from || e.fromAddress));
  const badges = [];
  if (e.member) badges.push(el("c-badge", { text: "Member", tone: "green" }));
  else if (!e.sent) {
    badges.push(el("c-badge", { text: "Outside", tone: "grey" }));
    if (e.label === "unverified") badges.push(el("c-badge", { text: "Unverified", tone: "amber" }));
  }
  const route = e.sent ? `${full(status.username)} → ${full(e.to)}` : `${e.member ? full(e.from) : e.fromAddress} → ${full(e.to)}`;
  const parts = [
    el("h2", { text: e.subject || "(no subject)" }),
    el("div", { className: "sender" },
      el("span", { className: "avatar", text: (name || "?").slice(0, 1).toUpperCase() }),
      el("span", { className: "names" },
        el("span", { className: "line" }, el("b", { text: e.sent ? `To ${e.to}` : name }), ...badges),
        el("span", { className: "route", text: route })),
      el("span", { className: "time", text: when(e.received) })),
  ];
  // a display name dressed as another address: the real one, first
  if (e.spoofed) parts.push(el("c-notice", { tone: "warn", text: `Really from ${e.fromAddress}` }));
  const tags = e.labels.filter((l) => l !== "filtered");
  if (tags.length) parts.push(el("div", { className: "tags" }, ...tags.map((t) => el("c-badge", { text: t, tone: "blue" }))));
  if (m.attachments.length) {
    parts.push(el("div", { className: "files" }, ...m.attachments.map((a) => el("div", { className: "file-chip" },
      icon("clip"),
      // the real extension on its own: a name cannot hide it
      el("c-badge", { text: a.ext ? a.ext.toUpperCase() : "No extension", tone: "grey" }),
      el("span", { className: "fname", text: a.name, title: `${a.name} (${a.mime})` }),
      el("span", { className: "fsize", text: size(a.size) }),
      el("button", { type: "button", text: "Save", onclick: async () => {
        try {
          const done = await invoke("mail", { action: { do: "save", id: e.id, index: a.index } });
          if (done?.ok) toast(`Saved ${a.name}`);
        } catch (err) { fail(err); }
      } })))));
  }
  // HTML only in the mail frame, as the app cleaned it; else the text
  if (m.html !== null) {
    parts.push(el("div", { className: "html-body" }));
  } else {
    parts.push(el("div", { className: "text-body" }, ...linked(m)));
  }
  const notes = [];
  if (m.blocked) notes.push(`${m.blocked} remote ${m.blocked === 1 ? "image" : "images"} not loaded`);
  if (m.note) notes.push(m.note);
  // why Reply is off, said on the page and not only in the button's tip
  if (!e.canReply && !e.sent && m.noReply) notes.push(m.noReply);
  if (notes.length) parts.push(el("span", { className: "quiet", text: notes.join(". ") }));
  parts.push(el("div", { className: "phone-acts" },
    e.canReply ? el("c-button", { label: "Reply", onclick: reply }) : null,
    el("c-button", { label: e.spam ? "Not spam" : "Spam", variant: "secondary", onclick: () => mark({ spam: !e.spam }) })));
  r.replaceChildren(el("div", { className: "reader-in" }, ...parts));
  if (m.html !== null) {
    r.querySelector(".html-body").append(frame);
    $("mail-html").srcdoc = m.html ?? "";
    frame.hidden = false;
  }
}

async function mark(change) {
  const e = screen.message.entry;
  try {
    await invoke("mail", { action: { do: "mark", id: e.id, read: change.read ?? null, spam: change.spam ?? null } });
    if (change.spam !== undefined) {
      toast(change.spam ? "Marked as spam" : "Back in the inbox");
      closeMessage();
    } else {
      e.read = change.read;
      drawReader();
    }
    await load();
  } catch (err) { fail(err); }
}

async function addLabel() {
  const label = screen.labelField.value.trim();
  if (!label || !screen.message) return;
  try {
    await invoke("mail", { action: { do: "label", id: screen.message.entry.id, label, on: true } });
    screen.message.entry.labels.push(label);
    view.labels.add(label);
    screen.labelField.value = "";
    drawReader();
    drawFolders();
  } catch (e) { fail(e); }
}

function reply() {
  const e = screen?.message?.entry;
  if (!e?.canReply) return;
  go("compose", { to: e.sent ? e.to : e.from, subject: e.subject.startsWith("Re: ") ? e.subject : `Re: ${e.subject}` });
}

const newId = () => Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, "0")).join("");

// the draft the window has open
let writing = null;
// the last save of the screen left, waited for before a draft is read again
let settling = Promise.resolve();
// what was typed and is not saved yet: said until it is
let banner = null;
function unsaved(why) {
  banner?.remove();
  banner = why === null ? null : el("div", { className: "mail-unsaved", role: "alert", text: `This draft is not saved yet (${why}). Trying again…` });
  if (banner) document.body.append(banner);
}
// hidden, or closing: what was typed is saved at once
const flush = () => writing?.atOnce();
document.addEventListener("visibilitychange", () => { if (document.hidden) flush(); });
window.addEventListener("pagehide", flush);
window.addEventListener("commonty-closing", flush);

export const compose = {
  frame: "app",
  service: "Mail",
  sub: true,
  render(p) {
    let id = p.draft ?? newId();
    const to = el("input", { id: "compose-to", ariaLabel: "To (a member)", autocomplete: "off", spellcheck: false, value: p.to ?? "", autofocus: !p.to && !p.draft });
    const subject = el("input", { id: "compose-subject", ariaLabel: "Subject", autocomplete: "off", value: p.subject ?? "" });
    const body = el("textarea", { id: "compose-body", ariaLabel: "Message", autofocus: Boolean(p.to) });
    const attached = el("div", { className: "attached" });
    const others = el("div", { className: "others" });
    const problem = el("c-notice", { tone: "warn", hidden: true });
    const confirm = el("div", { className: "confirm", hidden: true });
    const say = (text, tone = "warn") => { problem.tone = tone; problem.text = text; problem.hidden = false; };
    // the draft's files, and what of the draft this window has
    let files = [], stamp = null;

    const text = () => ({ to: to.value, subject: subject.value, body: body.value, files });
    const blank = (t) => !t.to.trim() && !t.subject.trim() && !t.body.trim() && !t.files.length;
    // where the person is in it, to come back to
    const place = () => {
      const a = [to, subject, body].includes(document.activeElement) ? document.activeElement : body;
      return { id, field: a.id, start: a.selectionStart, end: a.selectionEnd, top: body.scrollTop };
    };
    const write = async ({ draft, at }) => {
      // nothing typed yet is no draft
      if (!stamp && blank(draft)) return;
      try {
        let r = await mailDo({ do: "draftSave", id, text: draft, on: stamp });
        if (r.changed) {
          // another window saved it: this text is kept as a draft of its own
          id = newId();
          at.id = id;
          r = await mailDo({ do: "draftSave", id, text: draft, on: null });
          toast("Changed in another window: kept as its own draft");
        }
        stamp = r.stamp;
        mine.failed = false;
        unsaved(null);
        await mailDo({ do: "draftKeepOpen", open: at });
      } catch (e) {
        mine.failed = true;
        unsaved(String(e));
        if (!mine.closed) keeper.changed();
      }
    };
    const keeper = keeps(() => ({ draft: text(), at: place() }), write);
    // the screen goes: saved with no pause
    const atOnce = () => {
      return keeper.now();
    };
    const changed = () => keeper.changed();
    for (const f of [to, subject, body]) f.addEventListener("input", changed);

    const drawAttached = () => {
      attached.replaceChildren(...files.map((f, i) => el("span", { className: "chip" }, `${f.name} (${size(f.size)})`,
        el("button", { type: "button", ariaLabel: `Remove ${f.name}`, onclick: () => {
          files = files.filter((_, n) => n !== i);
          drawAttached();
          changed();
          keeper.now();
        } }, icon("x")))));
    };
    // the other texts of this draft: shown until the person lets one go
    const drawOthers = (list) => {
      others.replaceChildren(...list.map((o) => {
        const gone = () => mailDo({ do: "draftRemove", draft: { id, stamp: o.stamp } });
        const act = (label, run) => el("c-button", { label, size: "tiny", variant: "secondary", onclick: async () => {
          try { await run(); await reload(); } catch (e) { fail(e); }
        } });
        return el("div", { className: "other" },
          el("div", { className: "other-head" }, el("b", { text: `Another version, ${when(o.at)}` }),
            act("Open as its own draft", async () => {
              await mailDo({ do: "draftSave", id: newId(), text: { to: o.to, subject: o.subject, body: o.body, files: o.files }, on: null });
              await gone();
            }),
            act("Delete", gone)),
          el("div", { className: "other-text", text: [o.to && `To ${o.to}`, o.subject, o.body].filter(Boolean).join("\n") }));
      }));
    };
    const show = (d) => {
      for (const [field, value] of [[to, d.to], [subject, d.subject], [body, d.body]]) if (field.value !== value) field.value = value;
      files = d.files;
      stamp = d.stamp;
      drawAttached();
    };
    // the draft as it is now: what another device did with it
    const reload = async () => {
      if (keeper.waiting || mine.closed) return;
      const d = await mailDo({ do: "draftOpen", id }).catch(() => undefined);
      if (d === undefined || keeper.waiting || mine.closed) return;
      if (d === null) {
        if (!stamp) return;
        toast("Sent or discarded on another device");
        await done();
        return;
      }
      if (d.stamp !== stamp) show(d);
      drawOthers(d.others ?? []);
    };

    // leaving for good: nothing more is saved, and Mail opens on its list
    const done = async () => {
      mine.closed = true;
      await keeper.stop();
      unsaved(null);
      await forgetOpen();
      go("mail");
    };
    const close = async () => {
      await atOnce();
      // not saved: the screen stays, and says why
      if (!mine.failed) await done();
    };

    const send = el("button", { type: "button", className: "send", text: "Send" });
    const sendAs = async (confirmed) => {
      problem.hidden = true;
      confirm.hidden = true;
      send.disabled = true;
      try {
        await atOnce();
        const message = { do: "send", to: to.value.trim(), subject: subject.value, body: body.value, confirm: confirmed, files, draft: stamp && { id, stamp } };
        const sent = await mailDo(message);
        // an alias: only the mail service says whose it is, so the sender confirms
        if (sent.ok === false && sent.aliasOf) {
          say(`${message.to} is an alias. The mail service says it reaches ${sent.aliasOf}.`, "wait");
          confirm.replaceChildren(el("c-button", { label: `Send to ${sent.aliasOf}`, size: "tiny", onclick: () => sendAs(sent.aliasOf) }));
          confirm.hidden = false;
          return;
        }
        if (sent.ok) {
          toast(sent.notKept ? `Sent. The copy in Sent was not kept: ${sent.notKept}` : "Sent", sent.notKept ? "error" : "");
          await done();
        }
      } catch (e) {
        say(String(e));
      } finally { send.disabled = false; }
    };
    send.addEventListener("click", () => {
      if (!to.value.trim()) { say("Who is it to? A member's username."); to.focus(); return; }
      sendAs(null);
    });
    const attach = el("button", { type: "button", className: "ghost", onclick: async () => {
      try {
        const all = await mailDo({ do: "attach", files });
        if (!Array.isArray(all)) return;
        files = all;
        drawAttached();
        changed();
        keeper.now();
      } catch (e) { fail(e); }
    } }, icon("clip"), el("span", { text: "Attach" }));
    const discard = el("button", { type: "button", className: "ghost", ariaLabel: "Discard", onclick: async () => {
      mine.closed = true;
      await keeper.stop();
      try {
        if (stamp) await mailDo({ do: "draftRemove", draft: { id, stamp } });
      } catch (e) { mine.closed = false; fail(e); return; }
      await done();
    } }, icon("trash"), el("span", { text: "Discard" }));
    const closing = el("button", { type: "button", className: "ghost", ariaLabel: "Close", onclick: close }, icon("x"), el("span", { text: "Close" }));

    const mine = { keeper, closed: false, failed: false, reload, close, place, atOnce, stamped: () => stamp };
    writing = mine;
    if (p.draft) {
      settling.then(() => mailDo({ do: "draftOpen", id })).then(async (d) => {
        if (mine.closed || writing !== mine) return;
        // sent or discarded since: nothing to come back to
        if (!d) { await done(); return; }
        // typed before it was read: that is saved, and both are kept
        if (keeper.waiting || stamp) return;
        show(d);
        drawOthers(d.others ?? []);
        // sent with no answer heard: the person decides, nothing is lost
        if (d.maybeSent) say("This may already have been sent: no answer was heard. Look in Sent before sending it again.");
        const at = p.at?.id === id ? p.at : null;
        const field = { "compose-to": to, "compose-subject": subject }[at?.field] ?? body;
        field.focus();
        if (at) {
          field.setSelectionRange(at.start, at.end);
          body.scrollTop = at.top;
        }
        await mailDo({ do: "draftKeepOpen", open: place() });
      }).catch((e) => say(String(e)));
    }
    return el("div", { className: "compose" },
      el("div", { className: "compose-bar" }, el("h1", { text: p.to ? "Reply" : p.draft ? "Draft" : "New email" }),
        el("div", { className: "buttons" }, closing, attach, discard, send)),
      el("div", { className: "compose-form" },
        el("label", { className: "line" }, el("span", { text: "To" }), to),
        el("label", { className: "line" }, el("span", { text: "Subject" }), subject),
        attached, problem, confirm, others, body));
  },
  // the screen goes (another one, or the lock): saved at once, and where the
  // person was
  leave() {
    const mine = writing;
    writing = null;
    if (!mine || mine.closed) return;
    const at = mine.place();
    settling = mine.atOnce().then(async () => {
      if (mine.stamped()) await mailDo({ do: "draftKeepOpen", open: at });
    }).catch(() => {});
  },
  // the lock button: saved before the app locks
  flush: () => writing?.atOnce(),
  changed(services) {
    if (services.includes("mail")) writing?.reload();
  },
  back() { writing?.close(); return true; },
};

// the member's addresses: the username and its aliases, each on or off
export const addresses = {
  frame: "app",
  service: "Mail",
  sub: true,
  render() {
    const suffix = Array.from(crypto.getRandomValues(new Uint8Array(4)), (b) => "abcdefghjkmnpqrstvwxyz23456789"[b % 30]).join("");
    const list = el("div");
    const problem = el("c-notice", { tone: "warn", hidden: true, className: "problem" });
    const name = el("c-field", { id: "alias-name", label: "New address", placeholder: "shopping", autofocus: true });
    const draw = async () => {
      let aliases;
      try { aliases = await invoke("mail", { action: { do: "aliases" } }); }
      catch (e) { problem.text = String(e); problem.hidden = false; return; }
      list.replaceChildren(
        el("div", { className: "addr-row" }, el("span", { className: "addr", text: `${status.username}@${status.mailDomain}` }), el("c-badge", { text: "Main" })),
        ...aliases.map((a) => {
          const t = el("c-toggle", { label: `${a.name}@${status.mailDomain}`, checked: a.on });
          t.addEventListener("change", async (e) => {
            try { await invoke("mail", { action: { do: "switchAlias", name: a.name, on: e.detail } }); toast(e.detail ? "Address on" : "Address off"); }
            catch (err) { t.checked = !e.detail; fail(err); }
          });
          return el("div", { className: "addr-row" }, el("span", { className: "addr", text: `${a.name}@${status.mailDomain}` }), t);
        }));
    };
    const make = el("form", { className: "addr-form", noValidate: true },
      name, el("span", { className: "suffix", text: `.${suffix}@${status.mailDomain}` }),
      el("c-button", { label: "Make address", type: "submit" }));
    make.addEventListener("submit", async (e) => {
      e.preventDefault();
      problem.hidden = true;
      const prefix = name.value.trim().toLowerCase();
      if (!/^[a-z0-9][a-z0-9-]{0,30}$/u.test(prefix)) { problem.text = "Letters, numbers and hyphens."; problem.hidden = false; return; }
      try {
        await invoke("mail", { action: { do: "makeAlias", name: `${prefix}.${suffix}` } });
        toast(`${prefix}.${suffix}@${status.mailDomain} made`);
        go("addresses");
      } catch (err) { problem.text = String(err); problem.hidden = false; }
    });
    draw();
    return el("div", { className: "addresses" },
      el("button", { type: "button", className: "back-link", onclick: () => go("mail") }, icon("back"), "Mail"),
      el("h1", { text: "Mail addresses" }),
      el("div", { className: "card" }, make, problem, list));
  },
  back() { go("mail"); return true; },
};
