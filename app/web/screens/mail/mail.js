// Mail: folders, the list and the message, opened and searched in the app;
// writing, saved by itself as drafts. HTML mail shows only in the page's one
// frame, as the app cleaned it, and a link leaves for the browser only
// after the person says yes to its real host
"use strict";

import { speaksOfFile } from "./forgotten.js";
import { el, icon } from "../../kit/dom.js";
import { copyDetails, failure } from "../../kit/failure.js";
import { drawn, ownEmoji, ownImage } from "../../shared/emoji/own.js";
import { pickEmoji } from "../../shared/emoji/picker.js";
import { keeps } from "../../kit/keeps.js";
import { popup } from "../../kit/popup.js";
import { moreRows, rows } from "../../kit/rows.js";
import { barButton, fileViewer } from "../../shared/file/file.js";
import { kindOf } from "../../shared/file/kinds.js";
import { blocking } from "./block.js";
import { filterPopup, senderOf } from "./filters.js";
import { folders, ownName } from "./folders.js";
import { pulls } from "./pull.js";
import { swipes } from "./swipe.js";
import { labels } from "./labels.js";
import { namesIn, suggest } from "./people.js";
import { times, until, within } from "./snooze.js";
import * as star from "./star.js";
import { invoke, $, status, isOpen, go, toast, fail, size, when, moment, isToday, phone } from "../../app.js";
import * as device from "../../here.js";

// the page's one frame, kept in index.html's #frames while no HTML shows
const frame = document.getElementById("mail-html");
function park() {
  $("frames").append(frame);
  $("mail-html").srcdoc = "";
  frame.hidden = true;
}

// what the mail screen remembers while the app runs
// (`filed`: one of the person's own folders, and `folders` all of them)
const view = { folder: "inbox", show: "all", to: null, label: null, filed: null, pane: null, labels: new Set(), colours: {}, folders: [] };
let screen = null;
// the attachment shown over the mail, from the press on View: one at a time
let over = null;
function shutFile() {
  const was = over;
  over = null;
  was?.v.stop();
  was?.node.remove();
  if (was?.from?.isConnected) was.from.focus({ preventScroll: true });
}

// index.rs, ARCHIVED: with the space it is no label a person can type
const ARCHIVED = " archived", TRASHED = " trash";
const OWN = ["filtered", ARCHIVED, TRASHED, star.STARRED]; // said by where a message stands

// "after:2026-03" and "before:2026-03-09" in a search, from when the day began
// here: the app does not know the person's zone
const dated = (text) => text.replace(/(^|\s)(before|after):(\d{4})(?:[-/.](1[0-2]|0?[1-9])(?:[-/.](3[01]|[12]\d|0?[1-9]))?)?(?=\s|$)/giu,
  (_, gap, sign, y, m = 1, d = 1) => `${gap}${sign}:${Math.max(new Date(y, m - 1, d) / 1000, 10000)}`);

function filter(text) {
  return {
    unread: view.show === "unread",
    membersOnly: view.show === "members",
    spam: view.folder === "spam",
    sent: view.folder === "sent",
    archived: view.folder === "archive",
    folder: view.filed,
    trash: view.folder === "trash",
    snoozed: view.folder === "snoozed",
    to: view.to,
    label: view.folder === "starred" ? star.STARRED : view.label,
    text: text ? dated(text) + (view.show === "files" ? " has:attachment" : "") : null,
  };
}

// an address as people write it: the member's own names carry the domain
const full = (a) => (a.includes("@") ? a : `${a}@${status.mailDomain}`);

const SHOWS = [["all", "All"], ["unread", "Unread"], ["members", "From members"]];
// of what a search found too
const shows = () => (screen?.query ? [...SHOWS, ["files", "With files"]] : SHOWS);

const folderName = () => (view.to ? full(view.to) : null) ?? view.label ?? (view.filed ? ownName(view.filed) : null) ?? { inbox: "Inbox", starred: "Starred", drafts: "Drafts", sent: "Sent", archive: "Archive", spam: "Spam", trash: "Trash", snoozed: "Snoozed" }[view.folder];
// the folder's tab on a phone: an address, a label, the Archive, the Trash, what is snoozed and what is starred have none,
// so that the way back is pressed
const tab = () => (view.to || view.label || view.filed || ["archive", "trash", "snoozed", "starred"].includes(view.folder) ? null : view.folder);

const mailDo = (action) => invoke("mail", { action });
// the window no longer has a draft open: Mail opens on its list
const forgetOpen = () => mailDo({ do: "draftKeepOpen", open: null }).catch(() => {});

// the menu's own files are read when Mail is first drawn, after its list's.
// Once they are here a button has its menu at once; a press before that opens
// it as soon as they are
let menus = null;
const withMenu = (button, items, more) => {
  if (menus) return menus.menuButton(button, items, more);
  let pressed = false;
  const early = () => { pressed = !pressed; };
  button.addEventListener("click", early);
  import("../../kit/iconbutton.js").then(() => import("../../kit/menu.js")).then((m) => {
    menus = m;
    button.removeEventListener("click", early);
    m.menuButton(button, items, more);
    if (pressed && button.isConnected) button.click();
  }).catch(fail);
  return button;
};

const btn = (label, onclick, more) => el("c-button", { label, onclick, size: "tiny", variant: "secondary", ...more });

// a button that says it is at work while `act` runs
async function atWork(ev, act) {
  const b = ev.currentTarget;
  b.busy = true;
  try { await act(); } finally { b.busy = false; }
}

function cmd(label, name, onclick, extra = {}) {
  // its words as its tip where the window has room for the icon alone (mail.css)
  const tips = () => { if (!label) return; if (words.clientWidth > 1) delete b.dataset.tip; else b.dataset.tip = words.textContent; };
  const words = label ? el("span", { text: label }) : null;
  const b = el("button", { type: "button", className: "cmd", onclick, onpointerover: tips, onfocus: tips, ...extra }, icon(name), words);
  return b;
}

// a sender as a person reads it: a member by name, outside mail by its
// display name, or its real address where the name dresses as another
function who(e) {
  if (e.sent) return `To ${e.to}`;
  if (e.spoofed) return e.fromAddress;
  if (e.label === "unchecked") return "Sender not checked yet";
  return e.member ? e.from : (e.from || e.fromAddress || "unknown sender");
}

export const mail = {
  frame: "app",
  service: "Mail",
  settings: "mailSettings",
  placeholder: "Search mail",
  render(p) {
    // a place can open a folder (`folder`); anything else keeps the person's own
    if (["inbox", "sent", "spam"].includes(p.folder)) Object.assign(view, { folder: p.folder, to: null, label: null });
    if (p.act) Object.assign(view, { folder: "inbox", to: null, label: null, filed: null, show: "all" });
    if (view.show === "files") view.show = "all";
    // looked for from another screen: in all mail
    if (p.query) Object.assign(view, ALL);
    screen = { open: null, message: null, picked: new Set(), entries: [], ahead: [], drafts: [], query: p.query ?? "" };
    const root = el("div", { className: "mail" });
    screen.root = root;

    // the command bar
    // until the person says, a small window has none (mail.css)
    const toggle = cmd("", "menu", () => { view.pane = !screen.folders.checkVisibility(); drawFolders(); toggle.ariaExpanded = String(view.pane); },
      { ariaLabel: "Show or hide folders", ariaExpanded: String(view.pane ?? innerWidth > 860) });
    toggle.classList.add("square");
    const write = btn("New email", () => go("compose"), { className: "new", variant: "primary", icon: "plus", dataset: { monty: "mail.compose-button" } });
    screen.archive = cmd("Archive", "box", () => putAway(screen.message.entry), { disabled: true });
    screen.spam = cmd("Spam", "spam", () => asSpam(screen.message.entry), { disabled: true });
    screen.moveTo = cmd("Move", "folder", () => own.moves(screen.moveTo, [screen.message.entry]), { disabled: true, ariaHasPopup: "dialog", ariaExpanded: "false" });
    screen.snooze = withMenu(cmd("Snooze", "clock", null, { disabled: true }), () => sleeps(screen.message.entry), { label: "Snooze until" });
    screen.trash = cmd("Delete", "trash", () => throwAway(screen.message.entry), { disabled: true });
    screen.read = cmd("Mark read", "read", () => mark({ read: !screen.message.entry.read }), { disabled: true });
    screen.labelField = el("c-field", { className: "label-field", bare: true, placeholder: "Label", label: "Label",
      onkeydown: (e) => { if (e.key === "Enter") addLabel(); if (e.key === "Escape") { e.stopPropagation(); askLabel(false); } } });
    screen.label = cmd("Label", "label", () => askLabel(!screen.labelField.isConnected), { disabled: true });
    screen.reply = cmd("Reply", "reply", () => reply(), { disabled: true });
    screen.replyTip = el("span", { className: "why", tabIndex: -1 }, screen.reply);
    screen.replyAll = cmd("Reply all", "reply-all", () => reply(true), { hidden: true });
    screen.replyAll.classList.add("brief");
    screen.forward = cmd("Forward", "forward", forward, { disabled: true });
    screen.forward.classList.add("brief");
    const bar = el("div", { className: "cmdbar", role: "toolbar", ariaLabel: "Mail" },
      toggle, write, el("span", { className: "rule" }), el("span", { className: "cmd-acts" }, screen.archive, screen.snooze, screen.moveTo, screen.trash, screen.spam, screen.read, screen.label),
      el("span", { className: "grow" }), screen.replyTip, screen.replyAll, screen.forward);

    screen.folders = el("nav", { className: "folders", ariaLabel: "Mail folders" });
    screen.title = el("h1");
    screen.unfind = el("c-iconbutton", { icon: "x", label: "Clear search", hidden: true, onclick: () => find("") });
    const show = screen.show = el("c-select", { bare: true, size: "small", label: "Show", value: view.show, dataset: { monty: "mail.filters" }, onchange: () => { view.show = show.value; load(); },
      options: SHOWS.map(([value, label]) => ({ value, label })) });
    screen.tabs = el("c-tabs", { tabs: [{ key: "inbox", label: "Inbox" }, { key: "drafts", label: "Drafts" }, { key: "sent", label: "Sent" }, { key: "spam", label: "Spam" }], active: tab() });
    screen.tabs.addEventListener("change", (e) => pick({ folder: e.detail }));
    screen.protection = el("c-notice", { tone: "warn", hidden: true });
    screen.closed = el("div", { className: "not-opened quiet", hidden: true });
    screen.items = el("div", { className: "items", onscroll: () => {
      const i = screen?.items;
      if (i && i.scrollTop + i.clientHeight * 2 > i.scrollHeight) more();
    } });
    const list = el("section", { className: "list", ariaLabel: "Messages" },
      el("div", { className: "list-head" }, screen.title, screen.unfind, show),
      el("div", { className: "phone-tabs" }, screen.tabs,
        screen.choices = withMenu(el("c-iconbutton", { icon: "filter", label: "Labels, addresses and filters" }), picks, { label: "Labels, addresses and filters", align: "end" })),
      screen.pickBar = el("div", { className: "pick-bar", role: "toolbar", ariaLabel: "Selected messages", hidden: true }),
      screen.pickRest = el("div", { className: "pick-rest", hidden: true }),
      screen.scoped = el("div", { className: "pick-rest of-one", hidden: true }),
      screen.protection, screen.closed, screen.items);
    pulls(screen.items, { may: () => phone.matches && view.folder !== "drafts" && !screen.picked.size, look: () => takeIn() });
    screen.reader = el("article", { className: "reader" });
    const fab = el("button", { type: "button", className: "fab", ariaLabel: "New email", onclick: () => go("compose") }, icon("plus"));
    root.append(bar, el("div", { className: "mail-body" }, screen.folders, list, screen.reader), fab);
    drawFolders();
    drawReader();
    document.addEventListener("keydown", onKey);
    $("header").addEventListener("input", onTyped);
    load().then(() => (p.act ? fromNotice(p) : p.open ? open(p.open) : null)).finally(() => p.did?.());
    if (!p.open && !p.query) resume(screen);
    return root;
  },
  // over everything but spam and the Trash, or over one of these from there.
  // Begun in another folder it can be of that one alone (drawScope)
  onSearch(text, typing = false) {
    if (text && !apart() && !screen.scope) {
      const { folder, to, label, filed } = view;
      screen.scope = { ...ALL, folder: folder === "drafts" ? "inbox" : folder, to, label, filed };
      Object.assign(view, ALL);
    }
    find(text, typing);
  },
  // another device's mail or marks: the list drawn again in place, the open
  // message left as it is
  changed(services) {
    if (!services.includes("mail")) return;
    load();
    writing?.reload();
  },
  // the lock button: what was discarded goes before the app locks
  flush: () => Promise.all([writing?.atOnce(), discardNow()]),
  leave() {
    shutFile();
    document.removeEventListener("keydown", onKey);
    $("header").removeEventListener("input", onTyped);
    clearTimeout(typed);
    leaveWriting();
    // the frame goes back where it waits, emptied
    park();
    $("header").sub = false;
    screen = null;
  },
  back() {
    if (over) { shutFile(); return true; }
    if (!screen?.root.classList.contains("reading")) return false;
    closeMessage();
    return true;
  },
};

// a draft left open by a lock, a restart or another screen: back to it
async function resume(mine) {
  const at = await mailDo({ do: "draftLastOpen" }).catch((e) => { toast(String(e), "error"); return null; });
  if (at?.id && screen === mine && !outgoing.some((o) => o.id === at.id)) go("compose", { draft: at.id, at });
}

// every message but spam and the Trash, to read with no connection
const ALL_MAIL = [{ app: "mail", id: "all", title: "All mail" }];

// on a phone there is no folder pane: what else it and the list's head offer
function picks() {
  const plain = tab() !== null;
  return [
    ...(view.folder === "drafts" ? [] : [{ heading: "Show" },
      ...shows().map(([value, label]) => ({ label, checked: view.show === value, onpick: () => { view.show = value; screen.show.value = value; load(); } }))]),
    { heading: "Mail" }, { label: "Starred", icon: "star", onpick: () => pick({ folder: "starred" }) }, { label: "Archive", icon: "box", onpick: () => pick({ folder: "archive" }) },
    { label: "Snoozed", icon: "clock", onpick: () => pick({ folder: "snoozed" }) },
    { label: "Trash", icon: "trash", onpick: () => pick({ folder: "trash" }) },
    ...own.listed(),
    ...tagged.picks(screen.choices),
    { heading: "Addresses" },
    ...(screen.addresses ?? []).map((a) => ({ label: full(a), checked: view.to === a, onpick: () => pick({ to: a }) })),
    ...(plain ? [] : [{ label: "Whole inbox", onpick: () => pick({}) }]),
    "-", { label: "Manage addresses", icon: "at", onpick: () => go("mailSettings") },
    { heading: "All mail" }, device.item(ALL_MAIL),
  ];
}

const ALL = { folder: "inbox", to: null, label: null, filed: null };
function pick(change) {
  screen.scope = null;
  Object.assign(view, ALL, change);
  find("");
}

// where a message stands: "" the inbox, the Archive, or a folder's whole name
const placeOf = (e) => (!archived(e) ? "" : view.folders.find((f) => e.labels.includes(f.name))?.name ?? ARCHIVED);
const tagged = labels({
  view,
  folded: (part) => folded(part),
  at: () => view.label,
  show: (label) => pick({ label }),
  opens: (...a) => own.opens(...a),
  drawn: () => { if (!screen) return; drawFolders(); drawList(); if (screen.message) drawReader(); },
  load: () => { if (screen) load(); },
});
const own = folders({
  folded: (part) => folded(part),
  all: () => view.folders,
  at: () => view.filed,
  show: (name) => pick({ filed: name }),
  put: (list, to, where) => move(list, { to }, `${several(list, "Moved", "moved")} to ${where}`),
  place: placeOf,
  load: () => { if (screen) load(); },
  undoes: (f, only) => { if (!only || undo === only) undo = f; },
  always: (e) => filterPopup({ from: senderOf(e), done: (back) => { if (back !== undefined) undo = back; if (screen) load(); } }),
});
// what was dragged onto a place in the column
function dropped(list, to) {
  // out of the Trash or Spam, where a move does not reach: back first
  const out = list.every(trashed) ? "trashed" : list.every((e) => e.spam) ? "spam" : null;
  if (to === TRASHED) { if (out !== "trashed") throwAway(...list); }
  else if (to === " spam") { if (!out) asSpam(...list); }
  else if (out) { const mine = list.filter((e) => !e.sent && (out === "spam" || !e.spam)); if (mine.length) move(mine, { to, out }, saysMoved(mine, to)); }
  else if (to === "" && list.some((e) => e.snoozed)) snooze(list, null);
  else if (list.some((e) => placeOf(e) !== to)) move(list, { to }, saysMoved(list, to));
}
const saysMoved = (list, to) => `${several(list, "Moved", "moved")} to ${{ "": "the inbox", [ARCHIVED]: "the archive" }[to] ?? ownName(to)}`;

// the list of a search, or without one the folder's own
// searched as it is typed, once the person rests a moment
let typed = null;
function onTyped(ev) {
  if (ev.target.type !== "search" || ev.isComposing) return;
  const text = ev.target.value.trim();
  clearTimeout(typed);
  typed = setTimeout(() => { if (screen) mail.onSearch(text, true); }, 40);
}
function find(text, typing = false) {
  clearTimeout(typed);
  // typed already, and Enter pressed after it
  if (typing && text === screen.query) return;
  screen.query = text;
  screen.picked.clear();
  drawPicked();
  // ended: back where it began
  if (!text && view.show === "files") view.show = "all";
  if (!text && screen.scope) { Object.assign(view, screen.scope); screen.scope = null; }
  if (!typing) $("header").update({ query: text });
  screen.tabs.active = screen.query && !onlyHere() ? null : tab();
  closeMessage();
  drawFolders();
  load();
}

// The parts of the column that are folded away, on this device: their
// headings alone, as what the person called their folders is sealed. The one
// shown stays in sight
const FOLDED = "mail.folded";
// how large photos go into a mail, as chosen last on this device
const PHOTO_SIZE = "mail.photos";
const photoSize = () => { try { return ["small", "medium"].find((s) => s === localStorage.getItem(PHOTO_SIZE)) ?? "full"; } catch { return "full"; } };
let folds = null;
const folded = (part) => {
  if (!folds) { try { folds = new Set(JSON.parse(localStorage.getItem(FOLDED)) ?? []); } catch { folds = new Set(); } }
  return folds.has(part);
};
// `n`: the unread mail in it, said while it is folded
function head(part, n = 0) {
  const shut = folded(part);
  return el("button", { type: "button", className: "head fold", ariaExpanded: String(!shut), onclick: () => {
    if (shut) folds.delete(part); else folds.add(part);
    try { localStorage.setItem(FOLDED, JSON.stringify([...folds])); } catch { /* this run only */ }
    drawFolders();
    [...screen.folders.querySelectorAll(".fold")].find((b) => b.firstChild.textContent === part)?.focus();
  } }, el("span", { text: part }), icon("down", 14), el("span", { className: "grow" }), shut && n ? el("span", { className: "n", text: n.toLocaleString() }) : null);
}

function drawFolders() {
  const f = screen.folders;
  // one is being dragged: drawn once it is let go
  if (f.querySelector(".arranging")) return;
  f.classList.toggle("closed", view.pane === false);
  f.classList.toggle("open", view.pane === true);
  const item = (label, name, on, onclick, n, cls = "") => el("button", { type: "button", className: `folder ${cls}${on ? " on" : ""}`, onclick },
    icon(name, cls.includes("small") ? 16 : undefined), el("span", { className: "name", text: label, title: label }), n ? el("span", { className: "n", text: n.toLocaleString() }) : null);
  const plain = !view.to && !view.label && !view.filed && !screen.query;
  // one that mail can be dropped on
  const drop = (to, row) => { row.dataset.to = to; return row; };
  f.replaceChildren(
    drop("", item("Inbox", "inbox", plain && view.folder === "inbox", () => pick({ folder: "inbox" }), screen.unread)),
    item("Starred", "star", plain && view.folder === "starred", () => pick({ folder: "starred" })),
    item("Snoozed", "clock", plain && view.folder === "snoozed", () => pick({ folder: "snoozed" })),
    item("Drafts", "file", plain && view.folder === "drafts", () => pick({ folder: "drafts" }), screen.drafts.length),
    item("Sent", "sent", plain && view.folder === "sent", () => pick({ folder: "sent" })),
    drop(ARCHIVED, item("Archive", "box", plain && view.folder === "archive", () => pick({ folder: "archive" }))),
    drop(" spam", item("Spam", "spam", plain && view.folder === "spam", () => pick({ folder: "spam" }))),
    drop(TRASHED, item("Trash", "trash", plain && view.folder === "trash", () => pick({ folder: "trash" }))),
    ...own.column(item, head),
    ...tagged.column(item, head),
    el("div", { className: "rule" }),
    head("Addresses"),
    ...(screen.addresses ?? []).filter((a) => !folded("Addresses") || view.to === a).map((a) => item(full(a), "at", view.to === a, () => pick({ to: a }), 0, "small addr")),
    item("Manage addresses", "plus", false, () => go("mailSettings"), 0, "small manage"),
    el("div", { className: "rule" }),
    el("span", { className: "head", text: "All mail" }),
    screen.keepAll ??= device.button(ALL_MAIL));
}

// the rows asked for at a time: a mailbox of any size draws a page
const PAGE = 100;

// the list from the device at once, then new mail behind it
async function load() {
  await read();
  if (screen) { takeIn(); lookOutside(); }
}

// mail to people outside: whether it can be sent, and how each that was sent
// lately stands. Asked behind the screen; with no answer the last one stands
let outward = { on: false, known: true, stopped: null, most: 5, mails: [] }, looking = null, lookAgain = null, warned = null; // who was told that such mail can be read
const toldBack = new Set();
const cameBack = (m) => ["refused", "bounced", "reported"].includes(m.state);
const outsideOf = (e) => (e.sent ? outward.mails.filter((m) => m.entry === e.id) : []);
function lookOutside() {
  clearTimeout(lookAgain);
  return looking ??= (async () => {
    try {
      const v = await mailDo({ do: "outside" });
      if (!v?.mails) return;
      v.known ||= warned === status.username;
      const news = JSON.stringify(v) !== JSON.stringify(outward);
      // what the open message shows of it; drawn again, it shuts an open menu
      const shown = () => JSON.stringify([outward.on, outward.stopped, screen?.message && outsideOf(screen.message.entry)]), had = shown();
      outward = v;
      for (const m of v.mails.filter(cameBack)) {
        const key = `${m.entry} ${m.to}`;
        if (toldBack.has(key)) continue;
        toldBack.add(key);
        // one of longer ago was told then; it stands at the mail
        if (Date.now() / 1000 - (m.at ?? 0) < 2 * 86400) toast(`Not delivered to ${m.to}`, "error", [["Open", () => go("mail", { open: m.entry })]]);
      }
      if (news && screen) {
        if (view.folder === "sent") drawList();
        if (screen.message && !writing && shown() !== had) drawReader();
      }
      // one just handed over is on its way within the minute
      if (v.mails.some((m) => m.state === "waiting" && (m.when ?? 0) * 1000 < Date.now() + 60000)) lookAgain = setTimeout(() => { if (screen) lookOutside(); }, 20000);
    } catch { /* away: asked again at the next look */ } finally { looking = null; }
  })();
}
// when one that waits is expected to go
function goesAt(m) {
  if (!m.when) return "waits";
  const at = new Date(m.when * 1000);
  if (at - Date.now() < 10 * 60000) return "is on its way";
  const day = new Date();
  if (at.toDateString() === day.toDateString()) return "goes later today";
  day.setDate(day.getDate() + 1);
  return at.toDateString() === day.toDateString() ? "goes tomorrow" : `goes on ${at.toLocaleDateString(undefined, { weekday: "long", month: "short", day: "numeric" })}`;
}
const canAnswer = (m) => m.entry.canReply || (outward.on && !m.entry.sent && !m.entry.spam && m.answer?.to?.length > 0);

async function read() {
  screen.show.hidden = view.folder === "drafts";
  // what was searched for stands in the box above, but on a phone, where it folds away
  const said = `“${screen.query}”`, where = onlyHere() ? ` in ${folderName()}` : "";
  screen.title.textContent = !screen.query ? folderName() : phone.matches ? said + where : "Results";
  screen.root.classList.toggle("found", Boolean(screen.query));
  screen.unfind.hidden = !screen.query;
  if (screen.show.options.length !== shows().length) screen.show.options = shows().map(([value, label]) => ({ value, label }));
  screen.show.value = view.show;
  drawScope();
  screen.title.title = screen.query ? said + where : folderName();
  // (a phone names the list only where no tab does)
  screen.root.classList.toggle("narrowed", Boolean(!tab() || screen.query || view.show !== "all") && view.folder !== "drafts");
  const mine = screen, of = place(), turn = mine.turn = (mine.turn ?? 0) + 1;
  // another folder was picked meanwhile, or the list asked for again: its own
  // answer is the one to show
  const now = () => screen === mine && mine.turn === turn && place() === of;
  // read again after something changed: as many rows as are shown
  mine.whole = false;
  mine.want = mine.shown === of ? Math.max(PAGE, mine.entries.length) : PAGE;
  // those picked further down are read again with them
  const deep = mine.shown === of && mine.ahead.some((e) => mine.picked.has(e.id));
  const limit = !deep ? mine.want : mine.next ? mine.entries.length + mine.ahead.length : null;
  // no page of the list before goes under this one
  mine.next = null;
  mine.paging = false;
  // beside the list, never before it: a draft from another device may still
  // be on its way
  readDrafts(screen);
  // never another folder's messages under this name
  if (view.folder === "drafts") drawList();
  let l;
  try { l = await invoke("mail", { action: { do: "list", filter: { ...filter(mine.query), limit } } }); }
  catch (e) { if (now()) { notRead(e, of); drawPicked(); } return; }
  if (!now()) return;
  screen.shown = of;
  screen.next = l.next ?? null;
  screen.entries = deep ? l.entries.slice(0, mine.want) : l.entries;
  screen.ahead = deep ? l.entries.slice(mine.want) : [];
  // (of the messages, so not over the drafts)
  screen.protection.hidden = !l.protectionWarning || view.folder === "drafts";
  screen.protection.text = l.protectionWarning || "";
  drawClosed(l.notOpened ?? []);
  // (what left the list is picked no more)
  screen.picked = new Set(pickedOnes().map((e) => e.id));
  screen.unread = l.unread;
  wakes(l.wakes);
  screen.addresses = l.addresses;
  tagged.listed(l);
  if (l.folders) view.folders = l.folders;
  // the one shown was renamed or deleted on another device
  if (view.filed && l.folders && !l.folders.some((f) => f.name === view.filed)) { pick({}); return; }
  drawFolders();
  drawList();
  drawPicked();
  fill();
  // the open conversation has another message by now
  const e = screen.open && entryFor(screen.open);
  if (e && screen.message && idsOf(e).join() !== idsOf(screen.message.entry).join()) openAgain();
}

// mail on the boxes that does not open here: a line in the inbox, with what
// who helps needs to know
function drawClosed(ones) {
  screen.closed.hidden = !ones.length || view.folder !== "inbox" || Boolean(view.filed || screen.query);
  const said = ones.join("\n");
  if (screen.closed.hidden || screen.closed.dataset.said === said) return;
  screen.closed.dataset.said = said;
  const text = `${ones.length} ${ones.length === 1 ? "email does" : "emails do"} not open on this device`;
  screen.closed.replaceChildren(text, copyDetails(failure({ text, plain: `${text}\n${said}` })));
}

// a search that has not found a page yet goes on through older mail
function fill() {
  if (screen?.next && screen.query && screen.entries.length < screen.want) more();
}

// the next page, under the rows there are. `whole`: all the rest, which is
// known then and drawn as the person gets there
async function more(whole = false) {
  const mine = screen;
  if (!mine || mine.paging || view.folder === "drafts") return;
  if (!whole && mine.ahead.length) {
    const from = mine.entries.length;
    mine.entries = mine.entries.concat(mine.ahead.splice(0, PAGE));
    drawList(from);
    return;
  }
  if (!mine.next) return;
  mine.paging = true;
  const of = place(), turn = mine.turn;
  const now = () => screen === mine && mine.turn === turn && place() === of;
  let l;
  try { l = await invoke("mail", { action: { do: "list", filter: { ...filter(mine.query), limit: whole ? null : PAGE, after: mine.next } } }); }
  catch (e) {
    if (!now()) return;
    mine.paging = false;
    // the rows that stand stay
    if (mine.entries.length) fail(e); else notRead(e, null);
    return;
  }
  if (!now()) return;
  mine.paging = false;
  mine.next = l.next ?? null;
  if (whole) { mine.ahead = mine.ahead.concat(l.entries); return; }
  const from = mine.entries.length;
  mine.entries = mine.entries.concat(l.entries);
  // a page that found nothing changes nothing, unless it was the last
  if (l.entries.length || (!from && !mine.next)) drawList(from);
  drawPicked();
  fill();
}

// which list is looked at: Drafts asks for the inbox's beside its own
const place = () => JSON.stringify([view.folder, filter(screen.query)]);

// what could not be read is said in its place
function sayNotRead(e) {
  rows(screen.items, [el("c-empty", { className: "nothing", failure: e, action: el("c-button", { label: "Try again", variant: "secondary", size: "small", onclick: load }) })], (x) => x);
}

// the list could not be read: the one that stands stays, if it is this one.
// The drafts are read by themselves
function notRead(e, of) {
  if (view.folder === "drafts") screen.shown = null;
  if (view.folder === "drafts" || screen.shown === of) { fail(e); return; }
  screen.shown = null;
  screen.entries = [];
  screen.ahead = [];
  sayNotRead(e);
}

// what the look before said of drafts that cannot be read
let told = new Set();
async function readDrafts(mine) {
  let read;
  try { read = await mailDo({ do: "drafts" }); }
  catch (e) {
    if (screen !== mine) return;
    // the drafts that stand stay; else the Drafts list says what went wrong
    if (!mine.draftsRead) mine.draftsFailed = e;
    if (view.folder !== "drafts") return;
    if (mine.draftsRead) fail(e); else drawList();
    return;
  }
  if (screen !== mine) return;
  mine.draftsRead = true;
  mine.draftsFailed = null;
  const all = Array.isArray(read) ? read : [];
  mine.drafts = all.filter((d) => !d.problem && ![...discards, ...outgoing].some((x) => x.id === d.id));
  mine.problems = all.flatMap((d) => d.problem ?? []);
  // a damaged one is said by one look only: not left to the Drafts list. One
  // that every look finds is said once, not at each of them
  if (view.folder !== "drafts") mine.problems.filter((p) => !told.has(p)).forEach((p) => toast(p, "error"));
  told = new Set(mine.problems);
  drawFolders();
  if (view.folder === "drafts") drawList();
}

// new mail taken in behind the list already drawn, one at a time; drawn
// again only if something came
let taking = null;
const takeIn = () => taking ??= takeInNow().finally(() => { taking = null; });
async function takeInNow() {
  try {
    const t = await invoke("mail", { action: { do: "takeIn" } });
    if (!screen) return;
    if (t.changed) await read();
  } catch {
    // offline or away: the list stands, and the next look takes it in
  }
}

// a phone's notice was pressed (app.js): its message, which may only now be
// taken in, is opened, and answered; or archived, and the inbox stays
async function fromNotice({ open: id, act }) {
  const mine = screen;
  if (!mine) return;
  if (!entryFor(id)) await takeIn();
  if (screen !== mine) return;
  const e = entryFor(id);
  if (act === "archive" && e) { if (!archived(e)) await putAway(e); return; }
  await open(id);
  if (screen !== mine || mine.message?.entry.id !== id) return;
  if (act === "reply") reply();
  if (act === "archive" && !archived(mine.message.entry)) await putAway(mine.message.entry);
}

// `from`: the rows from there on are added, those above stay as they are
function drawList(from = 0) {
  const items = screen.items;
  if (view.folder === "drafts") { drawDrafts(); return; }
  if (!screen.entries.length) {
    rows(items, [], () => el("span"));
    // still looking further back
    if (screen.next) { items.replaceChildren(el("p", { className: "looking", role: "status", text: "Searching…" })); return; }
    const empty = view.folder === "inbox" && !view.to && !view.label && !view.filed && view.show === "all" && !screen.query;
    items.replaceChildren(el("c-empty", { className: "nothing", icon: { sent: "sent", archive: "box", trash: "trash", snoozed: "clock", starred: "star" }[view.folder] ?? (view.filed ? "folder" : "inbox"), title: empty ? "Inbox is empty" : screen.query ? "No messages found" : view.folder === "starred" ? "Nothing starred" : "Nothing here",
      line: empty ? `Mail to ${status.username}@${status.mailDomain} lands here.` : "" }));
    return;
  }
  const dayOf = (e) => (view.folder === "snoozed" ? "" : isToday(stands(e)) ? "Today" : "Earlier");
  const listed = (start) => {
    const list = [];
    let day = start ? dayOf(screen.entries[start - 1]) : null;
    for (const e of screen.entries.slice(start)) {
      if (dayOf(e) !== (day ?? "")) { day = dayOf(e); list.push(day); }
      list.push(e);
    }
    return list;
  };
  const make = (e) => {
    if (typeof e === "string") return el("span", { className: "day", text: e });
    const picked = screen.picked.has(e.id);
    const row = el("button", { type: "button", className: `msg${e.read ? "" : " unread"}${idsOf(e).includes(screen.open) ? " on" : ""}${picked ? " picked" : ""}`, ariaPressed: screen.picked.size ? String(picked) : null,
      onclick: (ev) => {
        if (took() || pushed()) return;
        const act = ev.target.closest("[data-act]")?.dataset.act;
        if (act) { ({ archive: putAway, trash: throwAway, star: starred })[act](entryFor(e.id) ?? e); return; }
        // on a phone, while some are picked, a tap picks
        if (ev.shiftKey || ev.ctrlKey || ev.metaKey || ev.target.closest(".pick") || (phone.matches && screen.picked.size)) pickRow(e.id, ev.shiftKey);
        else open(e.id);
      } },
      el("span", { className: "top" }, el("span", { className: "who", text: who(e), title: who(e) }),
        idsOf(e).length > 1 ? el("span", { className: "many", text: String(idsOf(e).length), title: `${idsOf(e).length} messages` }) : null,
        tagged.dots(e),
        el("span", { className: "time" }, e.attachments ? icon("clip", 14) : null, e.snoozed || e.back ? icon("clock", 14) : null, e.snoozed ? until(e.snoozed) : when(stands(e))), quick(e)),
      el("span", { className: "below" }, el("span", { className: "subj", text: e.subject || "(no subject)", title: e.subject || "(no subject)" }),
        standsIn(e), star.mark(e), el("span", { className: "pick", ariaHidden: "true" }, icon("check", 12))),
      standsOut(e),
      e.start ? el("span", { className: "start", text: e.start }) : null);
    const { took, stop } = held(row, e.id);
    // on a phone: only out of the inbox, and not while some are picked
    const pushed = swipes(row, { may: () => phone.matches && !screen.picked.size && canArchive(e) && !archived(e), done: () => putAway(entryFor(e.id) ?? e), begins: stop });
    row.dataset.id = e.id;
    own.drags(row, () => (screen.picked.has(e.id) ? pickedOnes() : [entryFor(e.id) ?? e]).filter((x) => canArchive(x) || (!x.sent && (x.spam || trashed(x)))), dropped);
    return row;
  };
  if (!from || !moreRows(items, listed(from), make)) rows(items, listed(0), make);
}

// under the mouse, in the place of the time: what is done most, with no need
// to open or select it. (The keys and the bar over a selection do the same)
function quick(e) {
  const act = (name, does, title) => el("span", { title, dataset: { act: does } }, icon(name, 16));
  return el("span", { className: "quick", ariaHidden: "true" },
    canArchive(e) ? act("box", "archive", archived(e) ? "Move to inbox" : "Archive") : null,
    trashed(e) ? act("undo", "trash", "Put back") : act("trash", "trash", "Delete"));
}

// in Sent: one that did not reach someone outside, or waits to go to them
function standsOut(e) {
  if (e.label === "removed") return el("span", { className: "versions", text: "From a device since removed" });
  const all = outsideOf(e), back = all.filter(cameBack);
  if (back.length) return el("span", { className: "versions", text: `Not delivered to ${back.map((m) => m.to).join(", ")}` });
  return all.some((m) => m.state === "waiting") ? el("span", { className: "versions", text: "Waiting to send" }) : null;
}

// one that was snoozed stands in the inbox where it came back
const stands = (e) => e.back ?? e.received;
// the next one comes back: the list is read again then, or when this window
// is looked at after it (a computer that slept)
let waking = null, woken = null;
function wakes(at) {
  clearTimeout(waking);
  woken = at;
  if (at) waking = setTimeout(() => (Date.now() < at * 1000 ? wakes(at) : screen && load()), Math.min(Math.max(at * 1000 - Date.now(), 0) + 500, 3600000));
}
document.addEventListener("visibilitychange", () => { if (!document.hidden && woken && woken * 1000 <= Date.now() && screen) load(); });

// the open message's row marked, and no other
function markOpen() {
  for (const r of screen.items.querySelectorAll(".msg.on")) r.classList.remove("on");
  if (screen.open) rowOf(screen.open)?.classList.add("on");
}
const rowOf = (id) => screen.items.querySelector(`.msg[data-id="${CSS.escape(entryFor(id)?.id ?? id)}"]`);

function drawDrafts() {
  if (screen.draftsFailed) { sayNotRead(screen.draftsFailed); return; }
  // not answered yet: nothing is said of them
  if (!screen.draftsRead) { rows(screen.items, [], (x) => x); return; }
  const problems = (screen.problems ?? []).map((p) => el("c-notice", { tone: "warn", text: p }));
  if (!screen.drafts.length && !problems.length) {
    rows(screen.items, [el("c-empty", { className: "nothing", icon: "file", title: "No drafts" })], (e) => e);
    return;
  }
  // (by `rows`, which stops a longer list still being drawn)
  rows(screen.items, [...problems, ...screen.drafts], (d) => {
    if (d instanceof Node) return d;
    const row = el("button", { type: "button", className: "msg draft", onclick: () => go("compose", { draft: d.id }) }, // a list row, as a message's is
      el("span", { className: "top" }, el("span", { className: "who", text: d.to ? `To ${d.to}` : "To no one yet" }),
        el("span", { className: "time" }, d.files ? icon("clip", 14) : null, when(d.at))),
      el("span", { className: "subj", text: d.subject || "(no subject)", title: d.subject || "(no subject)" }),
      d.had?.length ? el("span", { className: "versions", text: `${d.had.join(", ")} ${d.had.length > 1 ? "have" : "has"} it, not everyone` })
        : d.waits || (d.sends && d.sends * 1000 < Date.now()) ? el("span", { className: "versions", text: "Waiting to send" }) : d.sends ? el("span", { className: "versions", text: `Sends ${within(d.sends)}` }) : d.maybeSent ? el("span", { className: "versions", text: "May already have been sent" }) : null,
      d.versions > 1 ? el("span", { className: "versions", text: `${d.versions} versions` }) : null);
    row.dataset.id = d.id;
    return row;
  });
}

async function open(id) {
  shutFile();
  screen.open = id;
  markOpen();
  // not on this device: what the list knows of it stands until it is here
  const mine = screen, was = mine.message, e = entryFor(id);
  const slow = setTimeout(() => {
    if (screen !== mine || mine.open !== id || !e) return;
    mine.message = null;
    mine.coming = e;
    mine.root.classList.add("reading");
    if (phone.matches) $("header").sub = true;
    drawReader();
  }, 80);
  let m;
  try { m = await invoke("mail", { action: { do: "open", id, quietly: true } }); }
  catch (e) {
    fail(e);
    clearTimeout(slow);
    if (screen === mine && mine.open === id && mine.coming) {
      mine.coming = null;
      if (was) { mine.message = was; drawReader(); } else { closeMessage(); }
    }
    // the message that stands is the one marked in the list
    if (screen?.open === id) { screen.open = screen.message?.entry.id ?? null; markOpen(); }
    return;
  }
  clearTimeout(slow);
  if (!screen || screen.open !== id) return;
  screen.coming = null;
  screen.message = m;
  sawIt(m, m.entry);
  screen.root.classList.add("reading");
  if (phone.matches) $("header").sub = true;
  drawReader();
}

// read now: marked behind the message shown. Its row says so once the whole
// conversation `m` is of has been
function sawIt(m, entry) {
  if (entry.read) return;
  entry.read = true;
  invoke("mail", { action: { do: "mark", id: entry.id, read: true, spam: null } }).catch(() => {}); // it shows as unread at the next look
  if (entry.spam !== true) screen.unread = Math.max(0, (screen.unread ?? 1) - 1);
  if (m.entry.read && (m.conversation ?? []).every((t) => t.entry.read)) {
    const e = entryFor(entry.id);
    if (e) e.read = true;
    rowOf(entry.id)?.classList.remove("unread");
  }
  drawFolders();
}

// the open message as the device has it now, its conversation above all: an
// answer came or was sent. Not under a reply being written
async function openAgain() {
  const mine = screen, was = mine?.message;
  if (!was || mine.answer) return;
  const m = await mailDo({ do: "open", id: was.entry.id, quietly: true }).catch((e) => console.error("mail: the conversation as it stands stays", e));
  if (!m || screen !== mine || mine.message !== was || mine.answer) return;
  m.turned = was.turned;
  mine.message = m;
  drawReader();
}

function closeMessage() {
  if (!screen) return;
  screen.open = null;
  screen.message = null;
  screen.coming = null;
  screen.root.classList.remove("reading");
  $("header").sub = false;
  markOpen();
  drawReader();
}

// the person's word before a link leaves for the browser: its real host
function askOpen(index, m = screen.message) {
  const url = m.links[index];
  if (!url) return;
  let host = url;
  try { host = new URL(url).host; } catch { /* shown whole */ }
  screen.asking?.remove();
  const id = m.entry.id;
  const bar = el("div", { className: "ask-open", role: "alertdialog", ariaLabel: `Open ${host}?` },
    el("span", {}, "Open ", el("span", { className: "host", text: host }), "?"),
    el("span", { className: "grow" }),
    btn("Cancel", () => bar.remove()),
    btn("Open", async () => {
      bar.remove();
      try { await invoke("mail", { action: { do: "openLink", id, index } }); }
      catch (e) { fail(e); }
    }, { className: "go", variant: "primary" }));
  screen.asking = bar;
  screen.reader.prepend(bar);
  bar.querySelector(".go").focus();
}

// a link clicked in the frame: the app's one script there says which by its
// place in the message's links. Only from the frame, only a place in range;
// the address opened is the app's own parse of the message, never sent here.
// After a click in the frame the keys go there: it passes them on
window.addEventListener("message", (e) => {
  if (!e.source || e.source !== frame.contentWindow) return;
  const m = screen?.message;
  if (typeof e.data?.key === "string") { onKey({ key: e.data.key, target: frame, preventDefault() {} }); return; }
  const n = e.data?.link;
  if (!m || m.html === null || !Number.isInteger(n) || n < 0 || n >= m.links.length) return;
  askOpen(n);
});

// text mail as the app split it: its links are the app's own list, each
// asked for by its place, never found here
function linked(m, parts = m.parts) {
  return parts.map((p) => (p.link === null || p.link === undefined || !m.links[p.link]
    ? (m.emoji?.[p.emoji] ? drawn(p.text.slice(1, -1), m.emoji[p.emoji]) : p.text)
    : el("button", { type: "button", className: "link", text: m.links[p.link], title: m.links[p.link], onclick: () => askOpen(p.link, m) })));
}

// Where the text a message quotes at its end begins ("On ..., bob wrote:" and
// lines with ">"), or -1
function quotedAt(text) {
  const lines = text.split("\n");
  let n = lines.length;
  while (n && (!lines[n - 1].trim() || lines[n - 1].startsWith(">"))) n--;
  if (!lines.slice(n).some((l) => l.startsWith(">"))) return -1;
  // the line naming whose they are, which may be over two
  if (n && /:\s*$/.test(lines[n - 1])) n -= n > 1 && !/^On\b/.test(lines[n - 1]) && /^On\b/.test(lines[n - 2]) ? 2 : 1;
  const at = lines.slice(0, n).join("\n");
  // nothing but a quote: shown
  return at.trim() ? at.length : -1;
}

// A text message, what it quotes folded away
function textOf(m) {
  const said = (p) => (p.link === null || p.link === undefined || !m.links[p.link] ? p.text ?? "" : m.links[p.link]);
  const at = quotedAt(m.parts.map(said).join(""));
  const body = el("div", { className: "text-body" });
  if (at < 0) { body.append(...linked(m)); return body; }
  const own = [], quoted = [];
  let n = 0;
  for (const p of m.parts) {
    const t = said(p), end = n + t.length;
    if (end <= at) own.push(p);
    else if (n >= at) quoted.push(p);
    else { own.push({ text: t.slice(0, at - n) }); quoted.push({ text: t.slice(at - n) }); }
    n = end;
  }
  const rest = el("div", { className: "quoted", hidden: true }, ...linked(m, quoted));
  const fold = el("c-iconbutton", { icon: "more", label: "Show quoted text", variant: "edge", size: "small", pressed: false, onclick: () => { rest.hidden = !rest.hidden; fold.pressed = !rest.hidden; } });
  body.append(el("div", {}, ...linked(m, own)), fold, rest);
  return body;
}

// the person's own emoji that a text names, `:cat:`, as they go with the mail:
// not in a link or a quoted line, nor right behind a letter or a number
// (app/core/src/message.rs, with_emoji)
function ownIn(text, all) {
  const by = new Map(all.map((e) => [e.name, e])), found = new Set();
  for (const line of text.replace(/https?:\/\/[^\s<>"']+/g, " ").split("\n")) {
    if (line.startsWith(">")) continue;
    for (let at = line.indexOf(":"); at >= 0; at = line.indexOf(":", at + 1)) {
      const end = line.indexOf(":", at + 1), e = by.get(line.slice(at + 1, end));
      if (end < 0) break;
      if (!e || /[\p{L}\p{N}]$/u.test(line.slice(0, at))) continue;
      found.add(e);
      at = end;
    }
  }
  return [...found];
}

// a message's text as an answer quotes it
const quote = (m) => `On ${new Date(m.entry.received * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" })}, ${m.entry.from} wrote:\n${m.text.trimEnd().split("\n").map((l) => (l ? `> ${l}` : ">")).join("\n")}`;

// where the bytes of a message's file answer, for this sitting (app/tauri/src/opened.rs)
function address(m, a, kind = "ev") {
  let base; try { base = window.__TAURI__.core.convertFileSrc("", "photo"); } catch { base = "photo://localhost/"; }
  return `${base}${m.token}/${kind}/mail/${Array.from(new TextEncoder().encode(`${m.entry.id} ${a.index}`), (b) => b.toString(16).padStart(2, "0")).join("")}`;
}

// what can be had of a message's file (shared/file/file.js)
function had(m, a) {
  const id = m.entry.id, index = a.index;
  return {
    name: a.name, size: a.size, id: `mail ${id} ${index}`, save: () => saveFile(m, a),
    text: async () => {
      const v = await mailDo({ do: "look", id, index });
      if (v.text === null) throw new Error("not text");
      return v.text;
    },
    url: () => address(m, a), shapes: () => address(m, a, "es"),
    // one that names others: those that came with it, never the person's own
    beside: (path) => { const o = m.attachments.find((x) => x.name === path); return o ? address(m, o) : null; },
    pdf: async (room) => {
      const session = await invoke("open_mail_pdf", { id, index, room });
      let base; try { base = window.__TAURI__.core.convertFileSrc("", "pdf"); } catch { base = "pdf://localhost/"; }
      return { session, call: (action) => invoke("pdf", { action }), begunUrl: `${base}${session}/begun`, tileUrl: (s, page, scale) => `${base}${s}/${page}/${scale}` };
    },
  };
}

async function saveFile(m, a) {
  try {
    const done = await mailDo({ do: "save", id: m.entry.id, index: a.index });
    if (done?.ok) toast(`Saved ${a.name}`);
  } catch (err) { fail(err); }
}

// all of a message's files at once, into a folder; on a phone as one zip
async function saveFiles(m) {
  try {
    const { files } = await mailDo({ do: "saveAll", id: m.entry.id });
    if (files) toast(`Saved ${files} files`);
  } catch (err) { fail(err); }
}

// a message's files are looked at over the mail, in the one viewer every app
// opens a file in; the others with a viewer are a key away
// files pasted into a mail, as the app takes them; more than a mail holds is
// refused before it is read
const MOST_FILES = 25 * 1024 * 1024; // message.rs, MOST
async function pastedFiles(given) {
  if (given.reduce((n, f) => n + f.size, 0) > MOST_FILES) throw "too large: a message is at most 25 MB, files included, once encoded";
  return Promise.all(given.map((f) => new Promise((done, not) => {
    const reads = new FileReader();
    reads.onload = () => done({ name: f.name || "picture.png", base64: reads.result.slice(reads.result.indexOf(",") + 1) });
    reads.onerror = () => not("what was pasted cannot be read");
    reads.readAsDataURL(f);
  })));
}
const viewed = (a) => !["other", "mail"].includes(kindOf(a.name)) && !/\.heic$/i.test(a.name); // (a HEIC is drawn by nothing here)
function look(m, a) {
  if (over) return;
  const all = m.attachments.filter(viewed), from = document.activeElement;
  let at = all.indexOf(a);
  const step = (d) => { if (all[at + d]) { at += d; show(); } };
  const prev = barButton("Previous", "back", () => step(-1)), next = barButton("Next", "back", () => step(1));
  prev.classList.add("prev"); next.classList.add("next");
  const v = fileViewer({ back: shutFile, before: all.length > 1 ? [prev, next] : [] });
  const show = () => {
    prev.disabled = at === 0; next.disabled = at === all.length - 1;
    v.show({ ...had(m, all[at]), note: all.length > 1 ? `${at + 1} of ${all.length}` : "" });
  };
  const key = (e) => {
    // a key of the viewer's own is no step to the next file
    if (v.takes(e)) return;
    if (e.key === "ArrowRight") step(1); else if (e.key === "ArrowLeft") step(-1);
  };
  over = { v, node: el("div", { className: "file-over", onkeydown: key }, v.node), from };
  screen.root.append(over.node);
  show();
  v.stage.focus();
}

function filesOf(m) {
  return el("div", { className: "files" }, ...m.attachments.map((a) => el("div", { className: "file-chip" },
    icon("clip"),
    // the real extension on its own: a name cannot hide it
    el("c-badge", { text: a.ext ? a.ext.toUpperCase() : "No extension", tone: "grey" }),
    el("span", { className: "about" }, el("span", { className: "fname", text: a.name, title: a.mime }), el("span", { className: "fsize", text: size(a.size) })),
    viewed(a) ? btn("View", () => look(m, a)) : null,
    btn("Save", (ev) => atWork(ev, () => saveFile(m, a))))),
    m.attachments.length > 1 ? el("c-button", { className: "save-all", label: "Save all", icon: "download", variant: "secondary", size: "small", onclick: (ev) => atWork(ev, () => saveFiles(m)) }) : "");
}

// the messages before the open one: of a long conversation the first and the
// last, and those not read; the others behind one line, so that what is new
// is not far down
function earlier(m, turns) {
  const away = m.unfolded ? [] : turns.slice(1, -1).filter((t) => t.entry.read && !m.turned?.has(t.entry.id));
  const drawn = turns.filter((t) => away.length < 3 || !away.includes(t)).map((t) => turn(m, t));
  if (away.length < 3) return drawn;
  const fold = el("c-button", { className: "earlier", label: `${away.length} earlier messages`, variant: "secondary", size: "small", onclick: () => { m.unfolded = true; drawReader(); } });
  return [drawn[0], fold, ...drawn.slice(1)];
}

// Another message of the open one's conversation: a line that opens to its
// text in place. HTML has the page's one frame, so that one takes the open
// message's place
function turn(m, t) {
  const e = t.entry, turned = m.turned ??= new Map();
  const box = el("section", { className: `turn${e.read ? "" : " unread"}` });
  const head = el("button", { type: "button", className: "turn-head", ariaExpanded: "false", onclick: () => show(head.ariaExpanded !== "true") }, // a conversation's own fold
    el("span", { className: "avatar", text: (e.from || "?").slice(0, 1).toUpperCase() }),
    el("b", { text: e.sent ? "You" : e.from }), el("span", { className: "start", text: t.start }), el("span", { className: "time", text: moment(e.received) }));
  const body = el("div", { className: "turn-body", hidden: true });
  async function show(on) {
    if (on && !turned.get(e.id)?.of) {
      let of;
      try { of = await mailDo({ do: "open", id: e.id, quietly: true }); } catch (err) { fail(err); return; }
      if (screen?.message !== m) return;
      if (of.html !== null) { open(e.id); return; }
      turned.set(e.id, { of });
    }
    const it = turned.get(e.id);
    if (!it) return;
    it.on = on;
    if (on && !body.firstChild) body.append(...(it.of.attachments.length ? [filesOf(it.of)] : []), textOf(it.of));
    head.ariaExpanded = String(on);
    body.hidden = !on;
    if (on) { sawIt(m, e); box.classList.remove("unread"); }
  }
  box.append(head, body);
  // unread ones stand open, and what was opened stays so
  if (turned.has(e.id) ? turned.get(e.id).on : !e.read) show(true);
  return box;
}

function drawReader() {
  const at = screen.answer?.w.el.contains(document.activeElement) ? document.activeElement : null;
  // drawn again: the person stays where they read, a label being typed too
  const again = Boolean(screen.message) && screen.drawn === screen.message.entry.id;
  const top = again ? screen.reader.firstChild?.scrollTop : 0;
  const label = again && screen.labelField.isConnected, typing = label && screen.labelField.contains(document.activeElement);
  drawMessage();
  if (label) askLabel(true, typing);
  keepReply();
  screen.drawn = screen.message?.entry.id;
  if (top) screen.reader.firstChild.scrollTop = top;
  if (at?.isConnected) at.focus({ preventScroll: true });
}

function drawMessage() {
  const r = screen.reader;
  const m = screen.message;
  park();
  for (const b of [screen.archive, screen.snooze, screen.moveTo, screen.trash, screen.spam, screen.read, screen.label, screen.reply, screen.forward]) b.disabled = !m;
  screen.replyAll.hidden = !m?.answerAll;
  // what the person sent is no spam
  if (m && !canSpam(m.entry)) screen.spam.disabled = true;
  if (m && !canArchive(m.entry)) screen.archive.disabled = screen.moveTo.disabled = true;
  if (m && !canSnooze(m.entry)) screen.snooze.disabled = true;
  screen.labelField.remove();
  delete screen.replyTip.dataset.tip;
  if (!m && screen.coming) {
    const e = screen.coming, name = e.sent ? e.to : e.from || e.fromAddress;
    r.replaceChildren(el("div", { className: "reader-in", ariaBusy: "true" },
      el("h2", { text: e.subject || "(no subject)" }),
      el("div", { className: "sender" },
        el("span", { className: "avatar", text: (name || "?").slice(0, 1).toUpperCase() }),
        el("span", { className: "names" }, el("span", { className: "line" }, el("b", { text: e.sent ? `To ${e.to}` : name }))),
        el("span", { className: "time", text: moment(e.received) })),
      el("span", { className: "coming" }, el("span", { className: "c-spin" }), "Opening")));
    return;
  }
  if (!m) {
    r.replaceChildren(el("div", { className: "none" }, icon("mail")));
    return;
  }
  const e = m.entry;
  screen.archive.lastChild.textContent = archived(e) ? "Move to inbox" : "Archive";
  screen.trash.lastChild.textContent = trashed(e) ? "Put back" : "Delete";
  screen.spam.lastChild.textContent = e.spam ? "Not spam" : "Spam";
  screen.read.lastChild.textContent = e.read ? "Mark unread" : "Mark read";
  screen.reply.disabled = !canAnswer(m);
  if (!canAnswer(m) && m.noReply) screen.replyTip.dataset.tip = m.noReply;

  const name = e.sent ? e.to : (e.member ? e.from : (e.from || e.fromAddress));
  const badges = [];
  const removed = e.label === "removed";
  if (e.member) badges.push(el("c-badge", { text: "Member", tone: "green" }));
  else if (removed) badges.push(el("c-badge", { text: "Removed device", tone: "amber" }));
  else if (!e.sent) {
    badges.push(el("c-badge", { text: "Outside", tone: "grey" }));
    if (e.label === "unchecked") badges.push(el("c-badge", { text: "Sender not checked yet", tone: "grey" }));
    if (e.label === "unverified") badges.push(el("c-badge", { text: "Unverified", tone: "amber" }));
  }
  const { to = [], cc = [], bcc = [] } = m.people ?? {};
  // a mailing says itself where it is left. Not offered where nobody vouches for
  // the sender, nor in Spam: there it tells who sent it that the mail is read
  if (Number.isInteger(m.unsubscribe) && !e.member && !e.sent && !e.spam && !e.spoofed && e.label === "verified")
    badges.push(el("c-button", { label: "Unsubscribe", variant: "quiet", size: "tiny", onclick: () => askOpen(m.unsubscribe, m) }));
  // to one, the whole address; to several, their names
  const whom = to.length + cc.length + bcc.length > 1
    ? [to.join(", "), cc.length && `Cc ${cc.join(", ")}`, bcc.length && `Bcc ${bcc.join(", ")}`].filter(Boolean).join(" · ") : full(e.to);
  const route = `${e.sent ? full(status.username) : e.member || removed ? full(e.from) : e.fromAddress} → ${whom}`;
  const before = (t) => idsOf(e).indexOf(t.entry.id) < idsOf(e).indexOf(e.id);
  const turns = m.conversation ?? [];
  const parts = [
    el("h2", { text: e.subject || "(no subject)" }),
    ...earlier(m, turns.filter(before)),
    el("div", { className: "sender" },
      el("span", { className: "avatar", text: (name || "?").slice(0, 1).toUpperCase() }),
      el("span", { className: "names" },
        el("span", { className: "line" }, el("b", { text: e.sent ? `To ${e.to}` : name }), ...badges),
        el("span", { className: "route", text: route })),
      el("span", { className: "time", text: moment(e.received) }), star.button(e, () => starred(entryFor(e.id) ?? e)), ...(e.sent && !PRINTS ? [] : [about(e)])),
  ];
  // a display name dressed as another address: the real one, first
  if (e.snoozed) parts.push(el("c-notice", { tone: "wait", text: `Snoozed until ${within(e.snoozed)}` }));
  if (e.spoofed) parts.push(el("c-notice", { tone: "warn", text: `Really from ${e.fromAddress}` }));
  if (removed) parts.push(el("c-notice", { tone: "warn", text: "Sent from a device that has since been removed" }));
  // what became of it, for each outside whom it did not reach yet
  for (const o of outsideOf(e)) {
    const said = { waiting: `To ${o.to}: ${goesAt(o)}`, reported: `${o.to} marked it as spam` }[o.state] ?? `Not delivered to ${o.to}${o.why ? `: ${o.why}` : ""}`;
    if (o.state === "waiting" || cameBack(o)) parts.push(el("c-notice", { tone: o.state === "waiting" ? "wait" : "warn", text: said }));
  }
  const tags = e.labels.filter((l) => !OWN.includes(l) && l !== placeOf(e));
  parts.push(el("div", { className: "tags", hidden: !tags.length }, ...tags.map((t) => el("span", { className: "chip" }, tagged.dot(t), el("span", { className: "name", text: t, title: t }),
    el("button", { type: "button", ariaLabel: `Remove label ${t}`, onclick: () => setLabel(t, false) }, icon("x")))))); // a chip's own remove, as in c-chips
  if (m.attachments.length) parts.push(filesOf(m));
  // HTML only in the mail frame, as the app cleaned it; else the text
  if (m.html !== null) {
    if (m.pictures) parts.push(picturesOf(m));
    parts.push(el("div", { className: "html-body" }));
  } else {
    parts.push(textOf(m));
  }
  const notes = [];
  parts.push(...notLoaded(m));
  if (m.note) notes.push(m.note);
  // why Reply is off, said on the page and not only in the button's tip
  if (!canAnswer(m) && !e.sent && m.noReply) notes.push(m.noReply);
  if (notes.length) parts.push(el("span", { className: "quiet", text: notes.join(". ") }));
  parts.push(...turns.filter((t) => !before(t)).map((t) => turn(m, t)));
  const acts = el("div", { className: "phone-acts" },
    canAnswer(m) ? el("c-button", { label: "Reply", onclick: () => reply() }) : null,
    trashed(e) ? el("c-button", { label: "Put back", variant: "secondary", onclick: () => throwAway(e) }) : null,
    !canArchive(e) ? null : el("c-button", { label: archived(e) ? "Move to inbox" : "Archive", variant: "secondary", onclick: () => putAway(e) }),
    withMenu(el("c-iconbutton", { variant: "edge", size: "large", label: "More" }), () => [
      ...(m.answerAll ? [{ label: "Reply all", icon: "reply-all", onpick: () => reply(true) }] : []),
      { label: "Forward", icon: "forward", onpick: forward },
      ...(canArchive(e) ? [{ label: "Move", icon: "folder", onpick: () => own.moves(r.querySelector(".phone-acts"), [e], { align: "end" }) }] : []),
      ...(canSnooze(e) ? [{ label: "Snooze", icon: "clock", onpick: () => own.opens(r.querySelector(".phone-acts"), sleeps(e), { label: "Snooze until", align: "end" }) }] : []),
      { label: e.read ? "Mark unread" : "Mark read", icon: "read", onpick: () => mark({ read: !e.read }) },
      { label: "Label", icon: "label", onpick: () => askLabel(true) },
      ...(canSpam(e) ? [{ label: e.spam ? "Not spam" : "Spam", icon: "spam", onpick: () => asSpam(e) }] : []),
      ...paper(e),
      ...(e.sent ? [] : [{ label: "The sender", icon: "person", onpick: () => aboutMenu(r.querySelector(".phone-acts"), e) }]),
      ...(trashed(e) ? [] : [{ label: "Delete", icon: "trash", onpick: () => throwAway(e) }]),
    ], { label: "More", align: "end" }));
  r.replaceChildren(el("div", { className: "reader-in" }, ...parts), acts);
  if (m.html !== null) {
    // filled where it waits, and only then moved: what it shows loads once, as
    // it comes in. Moved first it loads twice, and Chromium can leave it blank
    $("frames").append(frame);
    $("mail-html").srcdoc = m.html ?? "";
    frame.hidden = false;
    r.querySelector(".html-body").append(frame);
  }
}

// pictures on other servers come only by this press, for this message as it is
// open: who has them there sees it (app/mail/src/pictures.rs)
function picturesOf(m) {
  const mine = screen, show = el("c-button", { label: "Show pictures", variant: "secondary", size: "small", onclick: async () => {
    show.busy = true;
    try {
      const got = await invoke("mail", { action: { do: "pictures", id: m.entry.id } });
      if (!got.came) { toast("The pictures did not load"); return; }
      // the message as it is by then: it may have been drawn again meanwhile
      if (!still(mine, m.entry)) return;
      Object.assign(mine.message, { html: got.html, blocked: got.blocked, pictures: 0, picturesShown: true });
      $("mail-html").srcdoc = got.html;
      const on = mine.reader.querySelector(".mail-pictures"), left = mine.reader.querySelector(".pictures-left");
      on?.remove();
      if (left) left.replaceWith(...notLoaded(mine.message));
    } catch (e) { fail(e); } finally { show.busy = false; }
  } });
  return el("div", { className: "mail-pictures" }, show, el("span", { className: "quiet", text: "The sender can see that you opened it." }));
}
const notLoaded = (m) => (m.blocked ? [el("span", { className: "quiet pictures-left", text: `${m.blocked} remote ${m.blocked === 1 ? "image" : "images"} not loaded` })] : []);

// The message on paper: the app makes the page, and the system's own dialog asks
// which printer. A phone's window has no printing
const PRINTS = !/Android/.test(navigator.userAgent);
const paper = (e) => (PRINTS ? [{ label: "Print", icon: "print", onpick: () => print(e) }] : []);
const print = (e) => mailDo({ do: "print", id: e.id, pictures: Boolean(screen.message?.picturesShown && screen.message.entry.id === e.id), when: new Date(e.received * 1000).toLocaleString(undefined, { dateStyle: "long", timeStyle: "short" }) }).catch(fail);

// print it, and what is done about who sent it. On a phone it stands in the one menu there
function about(e) {
  const more = el("c-iconbutton", { className: "about", icon: "more", label: e.sent ? "More" : "More about the sender", onclick: () => aboutMenu(more, e, paper(e)) });
  return more;
}
async function aboutMenu(anchor, e, first = []) {
  try {
    const sender = e.sent ? [] : [{ label: "Filter mail like this", icon: "filter", onpick: () => own.always(e) }, ...await blocking(e)];
    if (still(screen, e)) own.opens(anchor, [...first, ...sender], { label: first.length ? "More" : "The sender", align: "end" });
  } catch (err) { fail(err); }
}

// whether `e` is still the message open on `mine`: another may have been
// opened, or the screen left, while something was done to it
const still = (mine, e) => screen === mine && mine.open === e.id;

// what is done to the open message shows at once and is saved behind it, one
// after the other: only the last one reads the list again, and one that fails
// is put back
let saves = Promise.resolve(), unsavedMarks = 0;
async function behind(mine, send, back) {
  mine.turn = (mine.turn ?? 0) + 1;
  unsavedMarks++;
  const ok = await (saves = saves.then(send).then(() => true, (err) => { back(); fail(err); return false; }));
  if (!--unsavedMarks && screen === mine) await load();
  return ok;
}

function mark({ read }) {
  const mine = screen, e = mine.message.entry;
  const show = (on) => {
    e.read = on;
    if (screen !== mine) return;
    const row = entryFor(e.id);
    if (row) row.read = on;
    rowOf(e.id)?.classList.toggle("unread", !on);
    if (still(mine, e)) drawReader();
  };
  show(read);
  // read: the whole conversation; unread: this message of it
  return behind(mine, () => mailDo({ do: "markAll", ids: read ? idsOf(e) : [e.id], read }), () => show(!read));
}

function starred(...list) {
  const mine = screen;
  return star.flip(list, { idsOf, open: mine.message?.entry, behind: (action, back) => behind(mine, () => mailDo(action), back),
    drawn: () => { if (screen !== mine) return; drawList(); if (mine.message) drawReader(); } });
}

const archived = (e) => e.labels.includes(ARCHIVED);
const trashed = (e) => e.labels.includes(TRASHED);
// in the Trash there is only the way back
const canArchive = (e) => !e.sent && !e.spam && !trashed(e);
const canSnooze = (e) => canArchive(e) && !archived(e);
const canSpam = (e) => !e.sent && !trashed(e);
// searched by itself, and in no other search
const apart = () => ["spam", "trash"].includes(view.folder);
const narrow = () => view.folder !== "inbox" || Boolean(view.to || view.label || view.filed);
// a search of the folder shown and no other
const onlyHere = () => Boolean(screen.query) && narrow();
// one begun in a folder: in all mail, and a press away in that folder alone
function drawScope() {
  const bar = screen.scoped, { scope } = screen, was = { ...view };
  if (scope) Object.assign(view, scope);
  bar.hidden = !screen.query || !scope || !narrow();
  const name = folderName();
  Object.assign(view, was);
  if (bar.hidden) return;
  const all = !onlyHere();
  bar.replaceChildren(el("c-button", { label: all ? `Only in ${name}` : "In all mail", variant: "secondary", size: "small", onclick: () => {
    Object.assign(view, all ? scope : ALL);
    find(screen.query);
  } }));
}
// where a message of a list that is of no one folder stands, but in the inbox
function standsIn(e) {
  if (view.filed || ["archive", "sent", "snoozed"].includes(view.folder) || apart() || !(screen.query || narrow()) || e.sent) return null;
  const at = placeOf(e);
  if (!at) return null;
  const name = at === ARCHIVED ? "Archive" : ownName(at);
  return el("span", { className: "stands-in", text: name, title: at === ARCHIVED ? name : at.replaceAll("/", " / ") });
}
const several = (list, one, more) => (list.length === 1 ? one : `${list.length.toLocaleString()} ${more}`);
// one message or several: those that are not there yet, or all of them back
function putAway(...list) {
  const inbox = list.filter((e) => !archived(e));
  return inbox.length ? move(inbox, { archived: true }, several(inbox, "Archived", "archived")) : move(list, { to: "" }, several(list, "Moved to the inbox", "moved to the inbox"));
}
// out of the inbox until a time, or back in it now
const sleeps = (...list) => [...times((until) => snooze(list, until), "Snooze until", "Snooze"),
  ...(list.some((e) => e.snoozed) ? ["-", { label: "Back to the inbox now", icon: "inbox", onpick: () => snooze(list, null) }] : [])];
const sleepMany = () => own.opens(screen.moreMany, sleeps(...pickedOnes()), { label: "Snooze until", align: "end" });
const snooze = (list, to) => move(list, { until: to }, to ? `${several(list, "Snoozed", "snoozed")} until ${within(to)}` : several(list, "Back in the inbox", "back in the inbox"));
function asSpam(...list) {
  const good = list.filter((e) => !e.spam);
  return good.length ? move(good, { spam: true }, several(good, "Marked as spam", "marked as spam")) : move(list, { spam: false }, several(list, "Back in the inbox", "back in the inbox"));
}
// into the Trash, or back to where they were
function throwAway(...list) {
  const good = list.filter((e) => !trashed(e));
  return good.length ? move(good, { trashed: true }, several(good, "Moved to Trash", "moved to Trash")) : move(list, { trashed: false }, several(list, "Put back", "put back"));
}
async function markPicked() {
  const mine = screen, list = pickedOnes(), read = list.some((e) => !e.read);
  for (const e of list) {
    e.read = read;
    if (read ? idsOf(e).includes(mine.open) : still(mine, e)) { mine.message.entry.read = read; drawReader(); }
  }
  drawList();
  drawPicked();
  try { await mailDo({ do: "markAll", ids: list.flatMap((e) => (read ? idsOf(e) : [e.id])), read }); } catch (err) { fail(err); }
  if (screen === mine) await load();
}

// ---- several messages picked: a click on a row's box, Ctrl or Shift with a
// click, X, or a long press ----

// a row stands for its whole conversation
const idsOf = (e) => (e.conversation?.length ? e.conversation : [e.id]);
const entryFor = (id) => screen.entries.find((e) => e.id === id) ?? screen.entries.find((e) => idsOf(e).includes(id));
const pickedOnes = () => (screen.picked.size ? [...screen.entries, ...screen.ahead].filter((e) => screen.picked.has(e.id)) : []);
function pickRow(id, range = false) {
  const list = screen.entries, at = list.findIndex((e) => e.id === id);
  if (at < 0) return;
  const from = range ? list.findIndex((e) => e.id === screen.pickedLast) : -1;
  if (from >= 0) for (const e of list.slice(Math.min(from, at), Math.max(from, at) + 1)) screen.picked.add(e.id);
  else if (!screen.picked.delete(id)) screen.picked.add(id);
  screen.pickedLast = id;
  drawPicked();
}
function pickAll() {
  screen.picked = new Set(screen.entries.map((e) => e.id));
  drawPicked();
}
// all there are here, those further down than the list has been read too
async function pickWhole() {
  const mine = screen, of = place(), turn = mine.turn;
  mine.whole = true;
  drawPicked();
  // let go of, or read again, meanwhile: no more is picked
  const here = () => screen === mine && mine.whole && mine.turn === turn && place() === of;
  while (here() && mine.next) {
    if (mine.paging) { await new Promise((then) => setTimeout(then, 50)); continue; }
    // (a search reads some of the older ones at a time)
    const from = mine.next;
    await more(true);
    if (mine.next === from) break;
  }
  const done = here() && !mine.next;
  if (screen !== mine) return;
  mine.whole = false;
  if (done) mine.picked = new Set([...mine.entries, ...mine.ahead].map((e) => e.id));
  drawPicked();
}
function unpick() {
  screen.whole = false;
  screen.picked.clear();
  drawPicked();
}
// what is picked, on the rows there are and over the list
function drawPicked() {
  const list = pickedOnes(), bar = screen.pickBar;
  screen.root.classList.toggle("picking", list.length > 0);
  for (const r of screen.items.querySelectorAll(".msg")) {
    r.classList.toggle("picked", screen.picked.has(r.dataset.id));
    r.ariaPressed = list.length ? String(screen.picked.has(r.dataset.id)) : null;
  }
  bar.hidden = !list.length;
  drawRest(list.length);
  if (!list.length) return;
  const act = (name, label, onclick) => el("c-iconbutton", { icon: name, label, size: "small", onclick });
  bar.replaceChildren(act("x", "Clear selection", unpick), el("b", {}, list.length.toLocaleString(), el("span", { text: " selected" })), ...(list.length < screen.entries.length ? [btn("All", pickAll)] : []), el("span", { className: "grow" }),
    ...(!list.every(canArchive) ? [] : [act("box", list.every(archived) ? "Move to inbox" : "Archive", () => putAway(...pickedOnes()))]),
    ...(!list.every(canArchive) ? [] : [screen.moveMany ??= Object.assign(act("folder", "Move", () => own.moves(screen.moveMany, pickedOnes())), { popup: "dialog", expanded: false })]),
    act(list.every(trashed) ? "undo" : "trash", list.every(trashed) ? "Put back" : "Delete", () => throwAway(...pickedOnes())),
    // the same one however often the bar is drawn: its menu may be open
    screen.labelMany ??= withMenu(act("label", "Label"), labelsFor, { label: "Label", align: "end" }),
    screen.moreMany ??= withMenu(act("more", "More"), () => {
      const now = pickedOnes();
      return [{ label: now.some((e) => !e.read) ? "Mark read" : "Mark unread", icon: "read", onpick: markPicked },
        { label: now.every((e) => e.starred) ? "Unstar" : "Star", icon: "star", onpick: () => starred(...now) },
        ...(now.every(canSnooze) ? [{ label: "Snooze", icon: "clock", onpick: sleepMany }] : []),
        // (each is read for the spam filter: a few hundred, not a whole folder)
        ...(now.length <= 500 && now.every(canSpam) ? [{ label: now.every((e) => e.spam) ? "Not spam" : "Spam", icon: "spam", onpick: () => asSpam(...now) }] : [])];
    }, { label: "More", align: "end" }));
}
// every row there is has been picked, and there are more further down
function drawRest(n) {
  const rest = screen.pickRest;
  const { entries, ahead, next, whole } = screen;
  rest.hidden = !n || !whole && (n < entries.length || !next && n === entries.length + ahead.length);
  if (rest.hidden) return;
  const where = screen.query ? "Select all results" : `Select all in ${folderName()}`;
  rest.replaceChildren(el("c-button", { label: where, variant: "secondary", size: "small", busy: Boolean(screen.whole), onclick: pickWhole }));
}
// the labels there are, ticked where all the selected have them, and a new one
function labelsFor() {
  const all = (l) => pickedOnes().every((e) => e.labels.includes(l));
  const there = [...view.labels].map((l) => ({ label: l, icon: "label", tint: tagged.tint(l), many: true, checked: all(l), onpick: () => labelPicked(l, !all(l)) }));
  return [...there, ...(there.length ? ["-"] : []), { label: "New label", icon: "plus", onpick: askNewLabel }];
}
function askNewLabel() {
  const field = el("c-field", { label: "Label", autofocus: true });
  const p = popup({ title: "New label", body: el("form", { className: "new-label", onsubmit: async (ev) => {
    ev.preventDefault();
    const label = field.value.trim();
    if (label && await labelPicked(label, true)) p.close();
  } }, field, el("c-button", { label: "Add", type: "submit" })) });
}
async function labelPicked(label, on) {
  const mine = screen, list = pickedOnes();
  try { await mailDo({ do: "label", ids: list.flatMap(idsOf), label, on }); } catch (err) { fail(err); return false; }
  // the open message is another copy of its row's
  for (const e of new Set([...list, ...(mine.message && list.some((x) => idsOf(x).includes(mine.open)) ? [mine.message.entry] : [])])) e.labels = [...e.labels.filter((l) => l !== label), ...(on ? [label] : [])];
  if (screen !== mine) return true;
  if (on) view.labels.add(label);
  if (mine.message && !mine.answer) drawReader();
  drawFolders();
  load();
  return true;
}
// a finger held still on a row picks it; the click that follows is not another
function held(row, id) {
  let timer = null, took = false, from = null;
  const stop = () => { clearTimeout(timer); row.classList.remove("held"); };
  row.addEventListener("pointerdown", (ev) => {
    took = false;
    if (ev.pointerType !== "touch") return;
    row.classList.add("held");
    timer = setTimeout(() => { took = true; pickRow(id); }, 450);
    from = ev;
  });
  // (one that pulls the list down slowly is not held still)
  row.addEventListener("pointermove", (ev) => { if (Math.hypot(ev.clientX - from?.clientX, ev.clientY - from?.clientY) > 8) stop(); });
  for (const over of ["pointerup", "pointercancel", "pointerleave"]) row.addEventListener(over, stop);
  row.addEventListener("contextmenu", (ev) => { if (took) ev.preventDefault(); });
  return { took: () => took, stop };
}

// messages to another folder, and Undo, wherever the person is by then. Out
// of the list at once, saved behind it
async function move(list, change, said) {
  let ids = list.flatMap(idsOf);
  const mine = screen, these = new Set(ids);
  // (into a folder, or out of one: the app answers where each was)
  let was = null;
  const send = async (c) => {
    if (c.until !== undefined) {
      ({ was } = await mailDo({ do: "snooze", emails: was ?? [{ ids, until: c.until }] }));
      return {};
    }
    if (c.to === undefined) return await mailDo({ do: "markAll", ids, ...c });
    const { out } = change, first = !was;
    // (only those that were in there, for Undo)
    if (out && first) ids = (await mailDo({ do: "markAll", ids, [out]: false })).ids ?? ids;
    ({ was } = await mailDo({ do: "move", moves: was ?? [{ ids, to: c.to }] }));
    if (out && !first) await mailDo({ do: "markAll", ids, [out]: true });
    return {};
  };
  const [what, on] = Object.entries(change)[0];
  // (a search and a label's list hold it still: they are read again)
  mine.turn = (mine.turn ?? 0) + 1;
  mine.beside = Math.max(0, mine.entries.findIndex((x) => these.has(x.id)));
  const of = place(), gone = mine.entries.filter((x) => these.has(x.id));
  mine.entries = mine.entries.filter((x) => !these.has(x.id));
  mine.ahead = mine.ahead.filter((x) => !these.has(x.id));
  mine.picked.clear();
  if (ids.includes(mine.open)) closeMessage();
  if (view.folder !== "drafts") drawList();
  drawPicked();
  // Undo puts back what this changed, and nothing that was so before
  try { ids = (await send(change)).ids ?? ids; } catch (err) {
    fail(err);
    if (screen) load();
    return;
  }
  let note = null;
  const back = async () => {
    if (undo === back) undo = null;
    // by Z too: nothing is left to take back
    note?.then((shut) => shut?.());
    // where they were taken from, their rows are back before it is saved
    if (screen && view.folder !== "drafts" && screen.shown === of && place() === of) {
      screen.turn = (screen.turn ?? 0) + 1;
      screen.entries = [...screen.entries.filter((x) => !these.has(x.id)), ...gone].sort((a, b) => stands(b) - stands(a));
      drawList();
    }
    try { await send({ [what]: !on }); } catch (err) { fail(err); }
    if (screen) load();
  };
  undo = back;
  note = toast(said, "", back);
  if (screen === mine) await load();
}
// what Z takes back: the last message put elsewhere
let undo = null;

// the message after or before the one open, or where the last one left the list
function step(by) {
  if (view.folder === "drafts") return;
  const list = screen.entries, at = list.indexOf(entryFor(screen.open));
  const next = list[at >= 0 ? at + by : (screen.beside ?? 0) + (by < 0 ? -1 : 0)];
  if (!next) return;
  open(next.id);
  rowOf(next.id)?.scrollIntoView({ block: "nearest" });
}

const KEYS = [
  ["J / K", "Next / previous message"], ["X", "Select"], ["A", "Select all"], ["S", "Star"], ["E", "Archive"], ["B", "Snooze"], ["V", "Move"], ["#", "Delete"], ["!", "Spam"], ["U", "Mark unread"], ["L", "Label"], ["R", "Reply"], ["Shift + R", "Reply all"], ["F", "Forward"],
  ["C", "New email"], ["Ctrl + Enter", "Send"], ...(PRINTS ? [["Ctrl + P", "Print"]] : []), ["/", "Search"], ["Z", "Undo"], ["Esc", "Close"], ["?", "These keys"],
];

// the messages' rows are on the screen: not under Drafts, where the inbox is
// asked for too, nor when it could not be read or a message covers it
const listShows = () => view.folder !== "drafts" && Boolean(screen.items.querySelector(".msg")?.checkVisibility());

// no key acts on a message that is not on the screen
function onKey(ev) {
  // a key a popup or a menu took, or one typed into a field, is not the list's
  if (!screen?.root.isConnected || ev.defaultPrevented) return;
  // the open message, never the window around it
  if (PRINTS && (ev.ctrlKey || ev.metaKey) && !ev.altKey && !ev.shiftKey && ev.key.toLowerCase() === "p" && screen.message && !over && !document.querySelector(".c-veil, .c-menu")) {
    ev.preventDefault();
    if (!ev.repeat) print(screen.message.entry);
    return;
  }
  if (ev.ctrlKey || ev.metaKey || ev.altKey) return;
  if (document.querySelector(".c-veil, .c-menu") || ev.target.closest?.("input, textarea, select, c-select, [contenteditable]")) return;
  // a file covers the mail: nothing behind it is acted on
  if (over) {
    if (ev.key === "Escape") { ev.preventDefault(); shutFile(); }
    return;
  }
  const press = (b) => () => { if (!b.disabled) b.click(); };
  const on = (many, b) => () => (screen.picked.size && listShows() ? many() : press(b)());
  const act = {
    s: () => { const at = screen.message?.entry, these = screen.picked.size && listShows() ? pickedOnes() : at ? [entryFor(at.id) ?? at] : []; if (these.length) starred(...these); },
    j: () => step(1), k: () => step(-1), x: () => { if (listShows()) pickRow(screen.open); }, a: () => { if (listShows()) pickAll(); },
    e: on(() => { if (pickedOnes().every(canArchive)) putAway(...pickedOnes()); }, screen.archive), "!": on(() => { if (pickedOnes().every(canSpam)) asSpam(...pickedOnes()); }, screen.spam),
    "#": on(() => throwAway(...pickedOnes()), screen.trash), Delete: on(() => throwAway(...pickedOnes()), screen.trash), u: on(markPicked, screen.read), b: on(() => { if (pickedOnes().every(canSnooze)) sleepMany(); }, screen.snooze), v: on(() => { if (screen.moveMany?.isConnected) press(screen.moveMany)(); }, screen.moveTo), l: on(() => press(screen.labelMany)(), screen.label), r: () => press(ev.shiftKey && !screen.replyAll.hidden ? screen.replyAll : screen.reply)(), f: press(screen.forward),
    c: () => go("compose"), "/": () => { const f = $("header").querySelector("input[type=search]"); f.focus(); f.select(); }, z: () => undo?.(),
    Escape: () => { if (screen.picked.size) unpick(); else if (screen.open) closeMessage(); else if (screen.query) find(""); },
    "?": () => popup({ title: "Keys", className: "mail-keys", body: el("dl", {}, ...KEYS.flatMap(([k, w]) => [el("dt", {}, el("kbd", { text: k })), el("dd", { text: w })])) }),
  }[ev.key.length === 1 ? ev.key.toLowerCase() : ev.key];
  if (!act) return;
  ev.preventDefault();
  act();
}

// the field for a new label stands after the labels there are
function askLabel(on, focus = on) {
  const tags = screen.reader.querySelector(".tags");
  if (!tags) return;
  tags.querySelector(".label-picks")?.remove();
  if (on) tags.append(screen.labelField, labelPicks()); else screen.labelField.remove();
  tags.hidden = !tags.childElementCount;
  if (focus) screen.labelField.focus();
}

// the labels there are, one press each: those the message has not, that say
// what is typed
const PICKS = 6;
function labelPicks() {
  const picks = el("span", { className: "label-picks" });
  const draw = () => {
    const typed = screen.labelField.value.trim().toLowerCase(), has = screen.message.entry.labels;
    picks.replaceChildren(...[...view.labels].filter((l) => !has.includes(l) && l.toLowerCase().includes(typed)).slice(0, PICKS)
      .map((l) => el("c-button", { label: l, title: l, icon: "label", size: "tiny", variant: "secondary", onclick: () => { screen.labelField.value = ""; setLabel(l, true); } })));
  };
  screen.labelField.oninput = draw;
  draw();
  return picks;
}

async function addLabel() {
  const label = screen.labelField.value.trim();
  if (!label || !screen.message) return;
  if (await setLabel(label, true)) screen.labelField.value = "";
}

async function setLabel(label, on) {
  const mine = screen, e = mine.message.entry, had = e.labels;
  if (on) askLabel(false);
  const show = (labels) => { e.labels = labels; if (still(mine, e)) drawReader(); };
  show([...had.filter((l) => l !== label), ...(on ? [label] : [])]);
  if (on) { view.labels.add(label); drawFolders(); }
  return await behind(mine, () => mailDo({ do: "label", ids: idsOf(e), label, on }), () => show(had)) && screen === mine;
}

// what went to several is answered to its sender, or to `all` who see it
function reply(all = false) {
  const e = screen?.message?.entry;
  if (!e || !canAnswer(screen.message)) return;
  const mine = screen, whom = (all && mine.message.answerAll) || mine.message.answer;
  const people = { to: whom.to.join(", "), cc: whom.cc.join(", "), bcc: whom.bcc.join(", ") };
  if (mine.answer?.id !== e.id) {
    const w = writer({ ...people, answers: e.id, subject: /^re:/iu.test(e.subject) ? e.subject : `Re: ${e.subject}` }, () => {
      w.el.remove();
      if (mine.answer?.w === w) mine.answer = null;
      if (writing === w) writing = null;
      openAgain();
    }, mine.message);
    mine.answer = { id: e.id, w };
    mine.reader.querySelector(".reader-in").append(w.el);
  } else mine.answer.w.people(people);
  mine.answer.w.focus();
}

// a new mail with this one's words under a short head, and its files
const forwarded = (m) => {
  const e = m.entry, { to = [], cc = [] } = m.people ?? {};
  const on = new Date(e.received * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
  return ["", "", "Forwarded message", `From: ${e.member ? e.from : [e.from, e.fromAddress && `<${e.fromAddress}>`].filter(Boolean).join(" ")}`, `Date: ${on}`, `Subject: ${e.subject}`,
    `To: ${to.length ? to.join(", ") : e.sent ? "" : e.to}`, ...(cc.length ? [`Cc: ${cc.join(", ")}`] : []), "", m.text.trimEnd()].join("\n");
};
async function forward() {
  const m = screen?.message;
  if (!m) return;
  const mine = screen, id = newId(), subject = m.entry.subject;
  try {
    await mailDo({ do: "draftSave", id, text: { to: "", subject: /^fwd?:/iu.test(subject) ? subject : `Fwd: ${subject}`, body: `${signature ? `\n\n${signature}` : ""}${forwarded(m)}`, files: [], filesOf: m.attachments.length ? m.entry.id : null }, on: null, now: true });
    // its files come while it is written: until then the draft says whose they are
    if (screen === mine && screen.message === m) go("compose", { draft: id, title: "Forward", at: { id, field: "compose-to", start: 0, end: 0, top: 0 } });
    else toast("The mail is under Drafts");
  } catch (e) { fail(e); }
}

// drawn again, the message keeps the reply under it; another message has none:
// what was written for the one before is under Drafts
function keepReply() {
  const r = screen.answer;
  if (!r) return;
  if (screen.message?.entry.id === r.id) { screen.reader.querySelector(".reader-in").append(r.w.el); return; }
  screen.answer = null;
  if (writing !== r.w) return;
  leaveWriting(false);
  if (!r.w.untouched()) toast("Reply kept under Drafts");
}

const newId = () => Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, "0")).join("");

// A draft discarded: out of the list at once, and removed once its Undo has
// passed, so that a file attached a moment ago comes back too. An app that
// ends before that still has the draft
let discards = [];
function discarded(ref, text) {
  // typed and discarded before its first save: there is nothing to remove
  let gone = !ref.stamp;
  const drop = () => { clearTimeout(timer); discards = discards.filter((d) => d !== it); };
  // one that waits to be sent does not go meanwhile, nor after an app that ends
  const hold = (held) => mailDo({ do: "draftHold", id: ref.id, held }).catch(fail);
  const holding = gone ? null : hold(true);
  const it = {
    id: ref.id,
    async go() {
      if (!discards.includes(it)) return;
      const had = !gone;
      gone = true;
      drop();
      if (had) await mailDo({ do: "draftRemove", draft: ref }).catch(fail);
    },
    async undo() {
      let id = ref.id;
      // the Undo was looked at for longer than that: its text as a new draft
      if (gone) {
        id = newId();
        try { await mailDo({ do: "draftSave", id, text, on: null }); } catch (e) { fail(e); return; }
      } else if (holding) {
        clearTimeout(timer);
        await holding;
        await hold(false);
      }
      drop();
      go("compose", { draft: id });
    },
  };
  const timer = setTimeout(it.go, 10000);
  discards.push(it);
  return it;
}
// A mail that Send was pressed for: it goes once its Undo has passed, or at
// once when the person locks, closes or leaves the app. The press is kept on
// this device: one that ends before that sends it when it is open again
const HELD = 6000;
// the longest that Send waits to hear whether the names are good
const SOON = 1000;
const reaches = (aliases, how) => Object.entries(aliases).map(([a, whose]) => `${a} ${how} ${whose}`).join(", ");
let outgoing = [];
function sendSoon(message) {
  const id = message.draft.id;
  let shown = null;
  const kept = mailDo({ do: "sendSoon", id, confirm: message.confirm }).then(() => true, (e) => { console.error("mail: that Send was pressed is not kept", e); return false; });
  const drop = () => { clearTimeout(timer); outgoing = outgoing.filter((o) => o !== it); shown?.then((shut) => shut?.()); if (undo === it.undo) undo = null; };
  const it = {
    id,
    going: null,
    go() {
      clearTimeout(timer);
      return it.going ??= (async () => {
        shown?.then((shut) => shut?.());
        if (undo === it.undo) undo = null;
        await kept; // or it would be said to have its Undo again
        try {
          const sent = await mailDo(message);
          lookOutside();
          // the alias passed on to somebody else since it was looked up, or not looked up yet
          if (!sent.ok) throw new Error(`${reaches(sent.aliases, "reaches")}: not sent`);
          if (sent.waits) { toast("Sends when you are online"); later(FIRST); } else toast(sent.notKept ? `Sent. The copy in Sent was not kept: ${sent.notKept}` : "Sent", sent.notKept ? "error" : "");
          if (!writing) await forgetOpen();
        } catch (e) {
          fail(e);
          toast("The mail is under Drafts", "", [["Open", () => go("compose", { draft: id })]]);
        } finally {
          drop();
          if (screen) readDrafts(screen);
        }
      })();
    },
    async undo() {
      if (it.going) return;
      clearTimeout(timer);
      shown?.then((shut) => shut?.());
      // not taken back, it would go by itself
      if (await kept) {
        try { await mailDo({ do: "sendSoon", id, confirm: null }); } catch (e) { fail(e); drop(); return; }
      }
      drop();
      go("compose", { draft: id });
    },
    drop,
  };
  const timer = setTimeout(it.go, HELD);
  outgoing.push(it);
  shown = toast("Sending", "", it.undo);
  undo = it.undo;
  // not kept: an app that ends now opens on the draft
  kept.then((is) => { if (!is && !writing && outgoing.includes(it)) mailDo({ do: "draftKeepOpen", open: { id, field: "compose-body", start: 0, end: 0, top: 0 } }).catch(() => {}); }); // it is under Drafts all the same
}
// What waits because the mail service gave no answer goes by itself: tried soon
// after an unlock and once the app is online again, then ever more seldom
const FIRST = 15000, SELDOM = 5 * 60000;
let trying = null, pause = FIRST;
function later(ms, next) {
  clearTimeout(trying);
  pause = ms;
  // sooner for one that goes by itself then; its time may come from another
  // device, so it is looked for as long as the app is open
  trying = setTimeout(sendWaiting, next ? Math.min(ms, Math.max(next * 1000 - Date.now(), 0) + 500) : ms);
}
async function sendWaiting() {
  clearTimeout(trying);
  if (!isOpen()) return;
  // one at a time, each time but for what the person has in hand by then
  let r, sent = 0;
  const problems = [];
  do {
    const mine = writing && !writing.closed ? [writing.id] : [];
    try { r = await mailDo({ do: "sendWaiting", but: [...mine, ...[...outgoing, ...discards].map((o) => o.id)] }); }
    catch (e) { console.error("mail: what waits is tried again later", e); break; }
    if (!r) break;
    sent += r.sent;
    problems.push(...r.problems ?? []);
  } while (r.sent && r.waiting && isOpen());
  if (!isOpen()) return;
  if (sent) toast(sent > 1 ? `Sent ${sent} emails` : "Sent");
  for (const p of problems) toast(p.why, "error", [["Open", () => go("compose", { draft: p.id })]]);
  if (screen && (sent || problems.length)) readDrafts(screen);
  later(r?.waiting ? Math.min(pause * 2, SELDOM) : SELDOM, r?.next);
}
window.addEventListener("commonty-reach", (e) => { if (!e.detail?.offline) later(FIRST / 15); });
window.addEventListener("commonty-opened", () => later(FIRST / 3));
window.addEventListener("commonty-locked", () => clearTimeout(trying));
const sendNow = () => Promise.all(outgoing.map((o) => o.go()));
window.addEventListener("commonty-finish", (e) => e.detail.push(sendNow()));
document.addEventListener("visibilitychange", () => { if (document.hidden) sendNow(); });
window.addEventListener("commonty-closing", sendNow);
// locked by something else than the person's button: it goes after the unlock
window.addEventListener("commonty-locked", () => outgoing.filter((o) => !o.going).forEach((o) => o.drop()));

const discardNow = () => Promise.all(discards.map((d) => d.go()));

// the draft the window has open
let writing = null;
// the last save of the screen left, waited for before a draft is read again
let settling = Promise.resolve();
// what was typed and is not saved yet: said until it is, but not on the lock
// screen; it is tried again there too, and said again once unlocked
let banner = null;
function unsaved(why) {
  banner?.remove();
  banner = why === null || !status.unlocked || !status.setUp || status.needsLock ? null
    : el("c-notice", { className: "mail-unsaved", failure: failure(`This draft is not saved yet. Trying again: ${why}`) });
  if (banner) document.body.append(banner);
}
window.addEventListener("commonty-locked", () => unsaved(null));
// hidden, or closing: what was typed is saved at once
const flush = () => writing?.atOnce();
document.addEventListener("visibilitychange", () => { if (document.hidden) flush(); });
window.addEventListener("pagehide", flush);
window.addEventListener("commonty-closing", () => { flush(); discardNow(); });

// whose words are being saved: they go with a sign-out, a lock keeps them
let person = {};
window.addEventListener("commonty-locked", () => { if (!status.setUp) person = {}; });

// what stands under a new mail, read ahead so that it is there at once
let signature = "";
const readSignature = async () => {
  if (!isOpen()) return;
  try { signature = (await mailDo({ do: "signature" }))?.text ?? ""; } catch (e) { console.error("mail: the signature is not read", e); }
};
window.addEventListener("commonty-opened", readSignature);
window.addEventListener("commonty-locked", () => { signature = ""; });

// a phone's keyboard came up over a reply: its words stay in sight
window.addEventListener("resize", () => {
  const at = document.activeElement;
  if (at?.matches(".reply textarea, .reply input")) at.scrollIntoView({ block: "nearest" });
});

// What a mail is written in: a screen of its own, or a part below
// `under`, the message it answers. `over`: what follows once it is sent, closed or
// discarded
function writer(p, over, under = null) {
    let id = p.draft ?? newId();
    // what a phone's keyboard is told: no capital in a name, and the @ at hand
    const NAMES = { autocomplete: "off", spellcheck: false, inputMode: "email", autocapitalize: "none", enterKeyHint: "next" };
    const to = el("input", { id: "compose-to", ariaLabel: "To (members)", ...NAMES, value: p.to ?? "", autofocus: !p.to && !p.draft });
    const cc = el("input", { id: "compose-cc", ariaLabel: "Cc", ...NAMES, value: p.cc ?? "" }); // lines of the mail's head, as To is
    const bcc = el("input", { id: "compose-bcc", ariaLabel: "Bcc: nobody else sees these", ...NAMES, value: p.bcc ?? "" }); // and this one
    const asked = () => mailDo({ do: "people" });
    const groups = () => mailDo({ do: "groups" });
    for (const f of [to, cc, bcc]) suggest(f, asked, groups);
    const subject = el("input", { id: "compose-subject", ariaLabel: "Subject", autocomplete: "off", autocapitalize: "sentences", enterKeyHint: "next", value: p.subject ?? "" });
    const body = el("textarea", { id: "compose-body", ariaLabel: "Message", autocapitalize: "sentences", autofocus: Boolean(p.to) });
    const attached = el("div", { className: "attached" });
    // the person's own emoji in the text, drawn: the text has their names
    const pictured = el("div", { className: "pictured", role: "group", ariaLabel: "Your emoji in this mail", hidden: true });
    let shownOwn = "";
    const drawOwn = async () => {
      const all = body.value.includes(":") ? await ownEmoji().catch(() => []) : []; // not read: the names are sent, and stand in the text
      const its = ownIn(body.value, all), now = its.map((e) => e.id).join();
      if (now === shownOwn) return;
      shownOwn = now;
      pictured.replaceChildren(...its.map(ownImage));
      pictured.hidden = !its.length;
    };
    const others = el("div", { className: "others" });
    const problem = el("c-notice", { tone: "warn", hidden: true });
    const confirm = el("div", { className: "confirm", hidden: true });
    const say = (text, tone = "warn") => { problem.tone = tone; problem.text = text; problem.hidden = false; };
    // the draft's files, and what of the draft this window has
    let files = [], stamp = null;
    // how often the person changed it here, and whether to read it again once
    // that is saved
    let typed = 0, again = false;
    // files on their way into it; answers false when some did not come
    let adding = null;
    // the message forwarded whose files are not in it yet
    let filesOf = null;
    // kept with the draft once it began to go: who has it already
    let begun = null;
    // when it goes by itself
    let sends = null;
    // the message it answers
    let answers = p.answers ?? null;
    // it waits, or goes by itself: until it is changed
    let goes = false;

    const text = () => ({ to: to.value, cc: cc.value, bcc: bcc.value, subject: subject.value, body: body.value, files, begun, filesOf, answers, goes });
    // the signature it was given: with nothing but that, nothing is written yet
    let signed = "";
    const bare = (words) => !words.trim() || words === signed;
    const sign = () => {
      if (p.draft || stamp || mine.closed || !signature) return;
      // words another app gave stand above it
      if (p.shared?.text && body.value === p.shared.text) { body.value += `\n\n${signature}`; body.setSelectionRange(0, 0); }
      if (body.value) return;
      signed = body.value = `\n\n${signature}`;
      body.setSelectionRange(0, 0);
      drawOwn();
    };
    const blank = (t) => !t.to.trim() && !t.cc.trim() && !t.bcc.trim() && !t.subject.trim() && bare(t.body) && !t.files.length;
    // where the person is in it, to come back to
    const place = () => {
      const a = [to, cc, bcc, subject, body].includes(document.activeElement) ? document.activeElement : body;
      return { id, field: a.id, start: a.selectionStart, end: a.selectionEnd, top: body.scrollTop };
    };
    const whose = person;
    const write = async ({ draft, at }) => {
      if (whose !== person) return;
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
        if (r.warning) say(r.warning);
        await mailDo({ do: "draftKeepOpen", open: at });
      } catch (e) {
        mine.failed = true;
        unsaved(String(e));
        if (!mine.closed && whose === person) keeper.changed();
      }
    };
    const idle = () => { if (again) { again = false; reload(); } };
    const keeper = keeps(() => ({ draft: text(), at: place() }), write, { idle });
    // the screen goes: saved with no pause
    const atOnce = () => {
      return keeper.now();
    };
    const changed = () => { typed++; goes = false; if (sends) notThen(); keeper.changed(); };
    for (const f of [to, cc, bcc, subject, body]) f.addEventListener("input", changed);
    // what was said of the people before is not so of these
    for (const f of [to, cc, bcc]) f.addEventListener("input", () => { if (!busy) problem.hidden = confirm.hidden = true; });
    body.addEventListener("input", drawOwn);
    // it was asked whether a file was forgotten: not said of other words
    let forgot = false;
    body.addEventListener("input", () => { if (forgot && !busy) forgot = !(problem.hidden = confirm.hidden = true); });

    const drawAttached = () => {
      attached.replaceChildren(...files.map((f, i) => el("span", { className: "chip" }, `${f.name} (${size(f.size)})`,
        begun ? null : el("button", { type: "button", ariaLabel: `Remove ${f.name}`, onclick: () => {
          files = files.filter((_, n) => n !== i);
          drawAttached();
          drawPhotos();
          changed();
          keeper.now();
        } }, icon("x")))),
      ...(adding ? [el("span", { className: "chip" }, el("span", { className: "c-spin" }), "Adding files")] : []));
      missing.hidden = !filesOf || Boolean(adding);
    };
    // large photos can go smaller: what they take in each size
    const photos = el("div", { className: "photo-size", hidden: true });
    let measured = 0;
    const drawPhotos = async () => {
      const one = ++measured;
      let s = null;
      // sizes that cannot be told are not offered: the photos go as they are
      try { if (files.some((f) => f.mime === "image/jpeg") && !begun) s = await mailDo({ do: "photoSizes", files }); } catch (e) { console.error("mail: photo sizes", e); }
      if (one !== measured) return;
      photos.hidden = !s;
      if (!s) return;
      const options = [["small", "Small", s.small], ["medium", "Medium", s.medium], ["full", "As it is", s.full]].map(([value, label, n]) => ({ value, label: `${label} (${size(n)})`, disabled: value === "full" && !s.fullFits }));
      photos.replaceChildren(el("span", { text: "Photo size" }), el("c-select", { label: "Photo size", bare: true, size: "small", options, value: s.now, onchange: (e) => {
        try { localStorage.setItem(PHOTO_SIZE, e.detail); } catch { /* this mail only */ }
        const had = files;
        const these = adding = Promise.all([adding, inSize(had, e.detail)]).then((all) => {
          if (adding === these) adding = null;
          drawAttached();
          drawPhotos();
          return !all.includes(false);
        });
        drawAttached();
      } }));
    };
    const inSize = async (had, to) => {
      try {
        const now = await mailDo({ do: "photoSize", files: had, size: to });
        // one taken off or added meanwhile stays so
        files = files.map((f) => now[had.indexOf(f)] ?? f);
        changed();
        keeper.now();
        return true;
      } catch (e) {
        if (writing !== mine) fail(e);
        else { problem.tone = "warn"; problem.failure = e; problem.hidden = false; }
        return false;
      }
    };
    // Cc and Bcc have their lines once they are asked for, or have a name
    const more = el("c-button", { className: "ccs", label: "Cc Bcc", size: "tiny", variant: "secondary", onclick: () => { drawCopies(true); cc.focus(); } });
    const copies = [["Cc", cc], ["Bcc", bcc]].map(([name, f]) => el("label", { className: "line" }, el("span", { text: name }), f));
    const drawCopies = (on) => {
      const both = on || Boolean(cc.value.trim() || bcc.value.trim());
      more.hidden = both;
      for (const l of copies) l.hidden = !both;
      whom.textContent = [to.value, cc.value.trim() && `Cc ${cc.value}`, bcc.value.trim() && `Bcc ${bcc.value}`].filter(Boolean).join(" · ");
    };
    const missing = el("div", { className: "missing", hidden: true },
      el("c-notice", { text: "The files of the forwarded email are not in this mail." }),
      el("c-button", { label: "Add them", size: "tiny", variant: "secondary", onclick: () => { problem.hidden = true; addFiles("forward", filesOf); } }),
      el("c-button", { label: "Leave them out", size: "tiny", variant: "secondary", onclick: () => { filesOf = null; problem.hidden = true; drawAttached(); changed(); keeper.now(); } }));
    const timed = el("div", { className: "missing", hidden: true });
    const drawTimed = () => {
      timed.hidden = !sends;
      if (sends) timed.replaceChildren(el("c-notice", { tone: "wait", text: `Sends ${within(sends)}, when one of your devices is open.` }), el("c-button", { label: "Do not send then", size: "tiny", variant: "secondary", onclick: () => notThen() }));
    };
    // taken back, or changed: it waits for the person again
    const notThen = () => {
      sends = null;
      drawTimed();
      return mailDo({ do: "sendLater", id, when: null }).catch((e) => say(String(e)));
    };
    // under a message: whom the reply goes to
    const whom = el("span");
    // some have it: its words stand, and it goes to the rest
    const went = el("div", { className: "went", hidden: true });
    // a text for those who have it not yet
    const rest = (t) => {
      const had = (t.begun?.had ?? []).map((h) => h.name), left = (names) => namesIn(names ?? "").filter((n) => !had.includes(n.toLowerCase().replace(`@${status.mailDomain}`, ""))).join(", ");
      return { to: left(t.to), cc: left(t.cc), bcc: left(t.bcc), subject: t.subject, body: t.body, files: t.files, filesOf: t.filesOf ?? null, answers: t.answers ?? null };
    };
    const asNew = async () => {
      try {
        await atOnce();
        if (mine.failed) return;
        const fresh = newId();
        await mailDo({ do: "draftSave", id: fresh, text: rest(text()), on: null });
        mine.closed = true;
        await keeper.stop();
        // Sent has the copy of those who have it
        if (begun.had.length && begun.had.every((h) => h.copied)) await mailDo({ do: "draftRemove", draft: { id, stamp } });
        go("compose", { draft: fresh });
      } catch (e) { fail(e); }
    };
    let busy = false;
    const drawBegun = () => {
      const stands = busy || Boolean(begun);
      for (const f of [to, cc, bcc]) f.readOnly = busy;
      subject.readOnly = body.readOnly = stands;
      attach.disabled = emoji.disabled = stands;
      timing.disabled = busy;
      quoting.disabled = stands || quoted;
      discard.disabled = busy;
      went.hidden = !begun;
      if (!begun) return;
      const had = begun.had.map((h) => h.name), t = rest(text()), left = [t.to, t.cc, t.bcc].filter(Boolean).join(", ");
      went.replaceChildren(
        el("c-notice", { text: had.length ? `${had.join(", ")} ${had.length > 1 ? "have" : "has"} this mail. ${left ? `Send goes to ${left}.` : "Send finishes it."}` : "This may already have been sent. Sent again, it arrives once." }),
        el("c-button", { label: "Edit as new email", size: "tiny", variant: "secondary", onclick: asNew }));
    };
    // the other texts of this draft: shown until the person lets one go
    const drawOthers = (list) => {
      others.replaceChildren(...list.map((o) => {
        const gone = () => mailDo({ do: "draftRemove", draft: { id, stamp: o.stamp } });
        const act = (label, run) => btn(label, async () => {
          try { await run(); await reload(); } catch (e) { fail(e); }
        });
        return el("div", { className: "other" },
          el("div", { className: "other-head" }, el("b", { text: `Another version, ${when(o.at)}` }),
            act("Open as its own draft", async () => {
              await mailDo({ do: "draftSave", id: newId(), text: rest(o), on: null });
              await gone();
            }),
            act("Delete", gone)),
          el("div", { className: "other-text", text: [o.to && `To ${o.to}`, o.cc && `Cc ${o.cc}`, o.bcc && `Bcc ${o.bcc}`, o.subject, o.body].filter(Boolean).join("\n") }));
      }));
    };
    const show = (d) => {
      for (const [field, value] of [[to, d.to], [cc, d.cc ?? ""], [bcc, d.bcc ?? ""], [subject, d.subject], [body, d.body]]) if (field.value !== value) field.value = value;
      files = d.files;
      stamp = d.stamp;
      begun = d.begun ?? null;
      filesOf = d.filesOf ?? null;
      answers = d.answers ?? null;
      goes = Boolean(d.goes);
      sends = d.waits ? null : d.sends ?? null;
      drawTimed();
      drawAttached();
      drawCopies(!copies[0].hidden);
      drawBegun();
      drawOwn();
    };
    // the draft as it is now: what another device did with it. What is typed
    // or saved here while it is read, which can take seconds, stands: the
    // answer is of an older text then, and it is asked again after the save
    const reload = async () => {
      if (mine.closed) return;
      if (keeper.waiting) { again = true; return; }
      const was = [typed, stamp];
      // (the text here stands, and the next change asks again)
      const d = await mailDo({ do: "draftOpen", id }).catch((e) => { say(String(e)); return undefined; });
      if (d === undefined || mine.closed) return;
      if (keeper.waiting || typed !== was[0] || stamp !== was[1]) { await reload(); return; }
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
      const here = writing === mine;
      await forgetOpen();
      // sent after the person went elsewhere: they stay there
      if (here && writing === mine) over();
    };
    // files picked go with the draft; a forward's it asks for again
    const taken = async () => Boolean(filesOf) || await adding !== false;
    const close = async () => {
      if (!await taken()) return;
      await atOnce();
      // not saved: the screen stays, and says why
      if (!mine.failed) await done();
    };

    const send = btn("Send", undefined, { className: "send", variant: "primary" });
    // `then`: not now, but by itself from that time on
    const sendAs = async (confirmed = {}, then = null) => {
      problem.hidden = true;
      confirm.hidden = true;
      // a slow line: it says that it is sending, and what is being sent stands
      const still = (on) => { send.disabled = busy = on; send.label = on ? "Sending" : "Send"; drawBegun(); };
      still(true);
      try {
        // without them it does not go: what is wrong is said here
        if (await adding === false || filesOf) return;
        await atOnce();
        const message = { do: "send", to: to.value.trim(), cc: cc.value.trim(), bcc: bcc.value.trim(), subject: subject.value, body: body.value, confirm: confirmed, files, draft: stamp && { id, stamp } };
        // a draft that is kept goes after its Undo; what is wrong with it is said here
        const held = Boolean(message.draft) && !mine.failed;
        if (then && !held) return; // it is not saved: that is said already
        const asked = mailDo(held ? { ...message, do: "checkSend" } : message);
        // a slow line, or none: it goes on, and the send itself says what is wrong
        const sent = await (held ? Promise.race([asked, new Promise((r) => { setTimeout(r, SOON, { ok: true }); })]) : asked);
        if (held) asked.catch(() => {}); // refused later than that: said when it goes
        // an alias: only the mail service says whose it is, so the sender confirms
        if (sent.ok === false && sent.aliases) {
          const whose = Object.values(sent.aliases);
          say(whose.length > 1 ? `The mail service says that ${reaches(sent.aliases, "reaches")}.` : `${Object.keys(sent.aliases)[0]} is an alias. The mail service says it reaches ${whose[0]}.`, "wait");
          confirm.replaceChildren(el("c-button", { label: `Send to ${whose.join(", ")}`, size: "tiny", onclick: () => sendAs({ ...confirmed, ...sent.aliases }, then) }));
          confirm.hidden = false;
          return;
        }
        if (sent.ok && then) {
          await mailDo({ do: "sendLater", id, when: then, confirm: confirmed });
          await done();
          later(FIRST / 15);
          toast(`Sends ${within(then)}, when one of your devices is open`, "", async () => {
            try { await mailDo({ do: "sendLater", id, when: null }); } catch (e) { fail(e); return; }
            go("compose", { draft: id });
          });
          if (screen) readDrafts(screen);
        } else if (sent.ok && held) {
          await done();
          sendSoon(message);
        } else if (sent.ok) {
          toast(sent.notKept ? `Sent. The copy in Sent was not kept: ${sent.notKept}` : "Sent", sent.notKept ? "error" : "");
          await done();
        }
      } catch (e) {
        // left meanwhile: said where the person is now, and the draft is kept
        if (writing !== mine) { fail(e); return; }
        problem.tone = "warn";
        problem.failure = e;
        problem.hidden = false;
      } finally { still(false); }
    };
    const press = (then = null) => {
      const all = [to, cc, bcc].flatMap((f) => namesIn(f.value));
      if (!all.length) { say(outward.on ? "Who is it to? A member's username or an address." : "Who is it to? A member's username."); to.focus(); return; }
      if (all.length > 50) { say("A mail goes to at most 50 people."); to.focus(); return; }
      const outside = status.mailDomain ? all.filter((n) => n.includes("@") && n.toLowerCase().split("@").at(-1) !== status.mailDomain) : [];
      if (outside.length && !outward.on) { say(`Mail can be sent to members only: ${outside.join(", ")} ${outside.length > 1 ? "are" : "is"} outside.`); to.focus(); lookOutside(); return; }
      if (outside.length > outward.most) { say(`A mail goes to at most ${outward.most} people outside.`); to.focus(); return; }
      // said once, before the first such mail
      if (outside.length && !outward.known) {
        say(`${outside.join(", ")} ${outside.length > 1 ? "are" : "is"} outside Commonty. Mail to other providers can be read on its way, and by them.`, "wait");
        confirm.replaceChildren(el("c-button", { label: "Send", size: "tiny", onclick: () => { warned = status.username; outward.known = true; press(then); } }));
        confirm.hidden = false;
        return;
      }
      // "I've attached the plan", and nothing is
      if (!files.length && !adding && !filesOf && speaksOfFile(body.value, signature)) {
        say("You wrote that a file is attached, and there is none.", "wait");
        confirm.replaceChildren(el("c-button", { label: "Send without a file", size: "tiny", onclick: () => sendAs({}, then) }));
        confirm.hidden = false;
        forgot = true;
        return;
      }
      sendAs({}, then);
    };
    send.addEventListener("click", () => press());
    const timing = withMenu(btn("Send later", undefined, { icon: "clock", className: "sign" }), () => times(press, "Send later", "Send later"), { label: "Send later" });
    const byKey = (ev) => {
      if (ev.key !== "Enter" || !(ev.ctrlKey || ev.metaKey) || ev.isComposing) return;
      ev.preventDefault();
      if (!ev.repeat && !send.disabled) send.click();
    };
    const adds = async (ask, had, from) => {
      try {
        const all = await mailDo(await ask);
        if (!Array.isArray(all)) return true;
        // brought in, or left out, meanwhile
        if (from && filesOf !== from) return true;
        filesOf = from ? null : filesOf;
        // the new ones, beside those there are by now
        files = [...files, ...all.slice(had)];
        changed();
        keeper.now();
        return true;
      } catch (e) {
        if (writing !== mine) fail(e);
        else { problem.tone = "warn"; problem.failure = e; problem.hidden = false; }
        return false;
      }
    };
    const addFiles = (how, from, pasted, more) => {
      // there is one now
      if (forgot) forgot = !(problem.hidden = confirm.hidden = true);
      const has = files, ask = from ? { do: how, id: from } : pasted ? pasted.then((all) => ({ do: how, files: has, pasted: all })) : { do: how, files, size: photoSize(), ...more };
      const these = adding = Promise.all([adding, adds(ask, from ? 0 : files.length, from)]).then((all) => {
        if (adding === these) adding = null;
        drawAttached();
        drawPhotos();
        return !all.includes(false);
      });
      drawAttached();
      return these;
    };
    // on a phone also a photo taken now, or out of its gallery
    const attach = btn("Attach", () => (!status.canScan ? addFiles("attach") : own.opens(attach, [
      { label: "Camera", icon: "camera", onpick: () => addFiles("attach", null, null, { camera: true }) },
      { label: "Photos", icon: "photos", onpick: () => addFiles("attach", null, null, { photos: true }) },
      { label: "Files", icon: "file", onpick: () => addFiles("attach") }], { label: "Attach", align: "end" })), { icon: "clip", className: "sign" });
    // a picture pasted, or files copied elsewhere; words beside them are what was meant
    body.addEventListener("paste", (ev) => {
      const given = [...(ev.clipboardData?.files ?? [])];
      if (!given.length || ev.clipboardData.getData("text/plain")) return;
      ev.preventDefault();
      if (!attach.disabled) addFiles("attachPasted", null, pastedFiles(given));
    });
    const put = (text) => {
      const at = body.selectionStart;
      // a name right behind a letter is none
      const gap = text.length > 2 && text.startsWith(":") && /[\p{L}\p{N}]$/u.test(body.value.slice(0, at)) ? " " : "";
      body.focus();
      body.setRangeText(gap + text, at, body.selectionEnd, "end");
      body.dispatchEvent(new Event("input", { bubbles: true }));
    };
    const emoji = btn("Emoji", () => pickEmoji({ anchor: emoji, used: () => [], choose: put, own: (e) => put(`:${e.name}:`) }).catch(fail), { icon: "emoji", className: "sign" });
    // what is quoted stands in the text, so that it can be seen and cut
    let quoted = false;
    const quoting = btn("Quote", () => {
      const at = body.selectionStart;
      body.value = `${body.value.trimEnd()}\n\n${quote(under)}`;
      quoted = quoting.disabled = true;
      body.focus();
      body.setSelectionRange(at, at);
      changed();
    });
    const discard = btn("Discard", async () => {
      const was = text();
      mine.closed = true;
      await keeper.stop();
      const now = discarded({ id, stamp }, was);
      if (blank(was)) await now.go();
      else toast("Draft discarded", "", now.undo);
      await done();
    }, { icon: "trash", className: "sign" });
    const closing = btn("Close", close, { icon: "x", className: "closing" });

    // the same draft on a screen of its own
    const whole = async () => {
      if (!await taken()) return;
      await atOnce();
      if (mine.failed) return;
      const at = place(), has = stamp;
      mine.closed = true;
      over();
      go("compose", has ? { draft: id, at } : { ...p, to: to.value, cc: cc.value, bcc: bcc.value });
    };

    const mine = { id, keeper, closed: false, failed: false, reload, close, place, atOnce, stamped: () => stamp,
      // Reply made Reply all, or the other way
      people: (whose) => {
        for (const [f, name] of [[to, "to"], [cc, "cc"], [bcc, "bcc"]]) f.value = whose[name];
        drawCopies(false);
        if (!bare(body.value)) changed();
      },
      untouched: () => !stamp && bare(body.value),
      drop: () => { if (!attach.disabled) addFiles("attachDropped"); } };
    writing = mine;
    if (p.shared) body.value = p.shared.text;
    sign();
    if (!p.draft && !signature) readSignature().then(sign);
    if (p.shared) {
      drawCopies(false);
      changed();
      if (p.shared.files) addFiles("attachShared");
      if (p.shared.refused) say(p.shared.refused > 1 ? `${p.shared.refused} of the files cannot be read here.` : "One of the files cannot be read here.");
    }
    if (p.draft) {
      settling.then(() => mailDo({ do: "draftOpen", id })).then(async (d) => {
        if (mine.closed || writing !== mine) return;
        // typed before it was read: that is saved, and both are kept
        if (typed) return;
        // sent or discarded since: nothing to come back to
        if (!d) { await done(); return; }
        show(d);
        drawOthers(d.others ?? []);
        // sent with no answer heard: the person decides, nothing is lost
        if (d.maybeSent && !d.begun) say("This may already have been sent: no answer was heard. Look in Sent before sending it again.");
        if (d.waits) say("Sends when you are online", "wait");
        if (d.problem) say(d.problem);
        const at = p.at?.id === id ? p.at : null;
        const field = { "compose-to": to, "compose-cc": cc, "compose-bcc": bcc, "compose-subject": subject }[at?.field] ?? body;
        field.focus();
        if (at) {
          field.setSelectionRange(at.start, at.end);
          body.scrollTop = at.top;
        }
        if (filesOf) addFiles("forward", filesOf);
        await mailDo({ do: "draftKeepOpen", open: place() });
      }).catch((e) => say(String(e)));
    }
    drawCopies(false);
    if (under) {
      mine.el = el("section", { className: "reply", ariaLabel: `Reply to ${p.to}` },
        el("div", { className: "reply-to" }, icon("reply", 16), whom, el("span", { className: "grow" }),
          btn("Full page", whole)),
        body, pictured, attached, photos, missing, timed, went, problem, confirm, others,
        el("div", { className: "reply-acts" }, send, timing, attach, emoji, quoting, el("span", { className: "grow" }), discard));
      mine.el.addEventListener("keydown", byKey);
      mine.focus = () => { body.focus(); mine.el.scrollIntoView({ block: "nearest" }); };
      return mine;
    }
    mine.el = el("div", { className: "compose" },
      el("div", { className: "compose-bar" }, el("h1", { text: p.title ? p.title : p.to ? "Reply" : p.draft ? "Draft" : "New email" }),
        el("div", { className: "buttons" }, closing, attach, discard, timing, send)),
      el("div", { className: "compose-form" },
        el("label", { className: "line" }, el("span", { text: "To" }), to, more),
        ...copies,
        el("label", { className: "line" }, el("span", { text: "Subject" }), subject),
        attached, photos, missing, timed, went, problem, confirm, others, body,
        el("div", { className: "foot" }, emoji, pictured)));
    mine.el.addEventListener("keydown", byKey);
    return mine;
}

// files dropped on the window go into what is being written, if anything is.
// The app has them, the page is told only that they came (app/tauri/src/lib.rs)
window.addEventListener("commonty-drop", (e) => {
  const on = writing?.el?.isConnected ? writing : null;
  on?.el.classList.toggle("over", e.detail === true);
  if (e.detail === "dropped") on?.drop();
});

// what is being written goes (another screen, or the lock): saved at once, and
// where the person was
function leaveWriting(again = true) {
  const mine = writing;
  writing = null;
  if (!mine || mine.closed) return;
  const at = mine.place();
  settling = mine.atOnce().then(async () => {
    if (mine.stamped()) await mailDo({ do: "draftKeepOpen", open: again ? at : null });
  }).catch(() => {}); // the draft is saved; Mail opens on its list
}

export const compose = {
  frame: "app",
  service: "Mail",
  sub: true,
  render: (p) => writer(p, () => go("mail")).el,
  leave: () => leaveWriting(),
  // the lock button: saved before the app locks
  flush: () => writing?.atOnce(),
  changed(services) {
    if (services.includes("mail")) writing?.reload();
  },
  back() { writing?.close(); return true; },
};
