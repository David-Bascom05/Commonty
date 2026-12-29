// Passwords (docs/design/passwords.md, The Passwords screen; David's design
// of 2026-12-20, layout A): the left pane is its navigation (the category
// picker and the items), the right pane the item, its fields as label-over-
// value rows in a card. Opening it while Passwords is closed shows
// Commonty's own lock card over the page. The outer frame is drawn in one
// place (frame()), so the navigation can change shape without touching the
// views
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, toast, go, size, status, take, when, isOpen } from "../../app.js";
import { ask as askLinks, linkPopup, linksWith, offered, options } from "../../shared/links.js";
import { lockCard } from "../signin/signin.js";
import { passwordsSettings, setUpApps } from "./settings.js";
import { popup } from "../../kit/popup.js";
import { hold, tell } from "../../leaving.js";
import "../../kit/sidenav.js";
import "../../kit/listitem.js";
import "../../kit/meter.js";
import "../../kit/ring.js";
import "../../kit/copyfield.js";
import "../../kit/field.js";
import { strength, ageWords, tileTone } from "../../kit/strength.js";
import { unreadLine, sections, firstScreen, emptyList, notHere, passwordCheck } from "./views.js";
import { parts, kept, startsWith } from "./versions.js";
import { KINDS, typeOf, fresh, asKind, fields, filled, under } from "./kinds.js";
import { reconcile, toKeep, keyOf, newName, inOrder } from "./draft.js";
import { totp, halves } from "./codes.js";
import { newFolder, people, moveInto } from "./shared.js";
import { within } from "../../kit/within.js";
import { lockCancel, escCancels, sayRenewed, openWith } from "./settings.js";

const ask = (action) => invoke("passwords", { action });

// a link to one entry for someone without Commonty: it opens once, and not after a week
let linking = false;
const WEEK = 7 * 86400;
function linkFor(r) {
  linksWith({ invoke, fail, size, when, go });
  const make = (pin, then) => linkPopup("passwords", [`item/${r.id}`], { opens: 1, until: Math.floor(Date.now() / 1000) + WEEK, pin }, then);
  // one that asks for the PIN each time it leaves Commonty. A device without a PIN asks in its own way
  if (!r.reprompt || !status?.needsPin) return make(null);
  const pin = el("c-pin", { id: "link-pin", label: "Device PIN" });
  let busy = false;
  const copy = async () => {
    if (busy) return;
    if (!pin.complete) { pin.focus(); return; }
    const typed = pin.value;
    pin.value = "";
    busy = true;
    if (!await make(typed, () => p.close())) pin.focus();
    busy = false;
  };
  pin.addEventListener("keydown", (e) => { if (e.key === "Enter") copy(); });
  const p = popup({ title: `Copy a link to ${r.name}`, body: pin, foot: [el("c-button", { label: "Copy link", onclick: copy })] });
  pin.focus();
}

// what the screen holds while open: drawn from it at once, refreshed behind
let data = null;
let places = []; // where a new shared folder can be made: the app says so by itself
let failed = null; // why the entries could not be read, until they are
let kind = "all";
let picked = null; // an entry's key (draft.js, keyOf), never its id alone
let editing = null;
let shown = new Set();
// Shared links (Sends), only where the link page exists
let sends = null;
let sendPicked = null;
let others = {}; // a new entry as the kinds it was before, while it is typed: { of: its name, 1: entry, ... }
let sendEditing = null;
// what an entry or a Send being typed was when it was opened: a change from it is unsaved
let editBase = null;
let sendBase = null;
// unfinished entries kept over a lock (draft.js, draft.rs): the ones read back and not open, newest first; the write
// that is waiting; and whether they were read yet since the unlock
let drafts = [];
let draftTimer = 0;
let draftsRead = false;
const draftCalls = inOrder();
// the draft the entry being typed is kept under, and whether this edit wrote or opened one: only such a draft is its own to drop
let editName = null;
let editWrote = false;

// What an edit was when it was opened is kept as a short fingerprint, never as a copy of it (a copy would hold the
// password in the clear after the edit is over). Keys sorted, so the same edit is the same fingerprint
const fingerprint = (s) => {
  let h1 = 0xdeadbeef, h2 = 0x41c6ce57;
  for (let i = 0; i < s.length; i++) { const c = s.charCodeAt(i); h1 = Math.imul(h1 ^ c, 2654435761); h2 = Math.imul(h2 ^ c, 1597334677); }
  h1 = Math.imul(h1 ^ (h1 >>> 16), 2246822507) ^ Math.imul(h2 ^ (h2 >>> 13), 3266489909);
  h2 = Math.imul(h2 ^ (h2 >>> 16), 2246822507) ^ Math.imul(h1 ^ (h1 >>> 13), 3266489909);
  return 4294967296 * (2097151 & h2) + (h1 >>> 0);
};
const sorted = (k, v) => (v && typeof v === "object" && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => (a < b ? -1 : 1))) : v);
const snap = (x) => fingerprint(JSON.stringify(x, sorted));
const startEditing = (r, name) => { editing = r; editBase = snap(r); editName = name ?? keyOf(r) ?? newName(); editWrote = false; };
const startSend = (x) => { sendEditing = x; sendBase = snap(x); };
// the one place an edit ends: what was typed and what it is compared with are let go together
function endEdit(which = "both", locking = false) {
  if (which !== "send") {
    // saved, discarded or trashed: the draft this edit wrote or opened goes (no other); at a lock it stays
    if (editing && editWrote && !locking) dropDraft(editName);
    editing = null; editBase = null; editName = null; editWrote = false; others = {};
  }
  if (which !== "item") { sendEditing = null; sendBase = null; }
}
const dirtyItem = () => Boolean(editing) && snap(editing) !== editBase;
const dirtySend = () => Boolean(sendEditing) && snap(sendEditing) !== sendBase;
// typed and not saved: the app asks before it locks, closes or quits (leaving.js)
export const holds = () => dirtyItem() || dirtySend();
hold("passwords", holds);
const here = () => document.querySelector(".pw");

// a lock: nothing read from the vault stays in the page
export function forgetSession() {
  document.querySelector(".locked.over")?.remove();
  data = checks = null; kind = "all"; picked = null; shown = new Set(); query = "";
  sends = null; sendPicked = null;
  drafts = []; draftsRead = false;
  endEdit("both", true);
}

const TYPE_WORD = { 1: "Login", 2: "Note", 3: "Card", 4: "Identity", 5: "SSH key" };
// the colour it has in the list (c-listitem)
const tile = (r) => el("span", { className: `pw-tile t${tileTone(r.name)}`, text: (r.name || "?").slice(0, 1).toUpperCase(), ariaHidden: "true" });

function generate(length = 20, symbols = true) {
  const a = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789" + (symbols ? "!@#$%^&*-_=+" : "");
  const r = crypto.getRandomValues(new Uint32Array(length));
  return [...r].map((x) => a[x % a.length]).join("");
}

// a secret by the app, which takes it off the clipboard again after a while (copying.rs); a user name
// or a link, and all of it on a phone, by the page
const PLAIN = ["Username", "Link"];
async function copy(text, what) {
  try {
    if (PLAIN.includes(what) || !(await ask({ do: "copy", text }))?.copied) await navigator.clipboard.writeText(text);
    toast(`${what} copied`);
  }
  catch { toast(`${what} could not be copied`, "error"); }
}

// one value shown: its label, the value, and what is done with it (kit/copyfield.js)
function cf(props, ...kids) {
  const f = el("c-copyfield", props, ...kids);
  if (props.oncopy) f.addEventListener("copy", props.oncopy);
  f.addEventListener("open", (e) => ask({ do: "openSite", url: e.detail }).catch(fail));
  return f;
}
const copying = (label, value) => ({ label, value, oncopy: (e) => copy(e.detail, label) });

// one value typed
function input(label, value, onput, opts = {}) {
  const f = el("c-field", { label, ...opts });
  f.value = value ?? "";
  f.addEventListener("input", () => onput(f.value));
  return f;
}

// on a phone what is picked takes the list's place: the way back to it
function toList(page, onclick) {
  const back = el("c-button", { label: "Back", variant: "quiet", size: "small", onclick: () => { onclick(); redraw(page); } });
  back.classList.add("pw-tolist");
  return back;
}

// ---- the frame: the sidebar, the list, the view (one place to reshape; a phone shows one of the list and the view) ----
// with nothing in it there is no list: the first screen has its place, and on a phone comes before the sections
// a section with nothing in it has the whole width too, for what it says and its one action
function frame(side, list, view, showing, first, none) {
  return el("div", { className: `pw-page${showing ? " showing" : ""}${first ? " first" : ""}${none ? " none" : ""}` }, el("aside", { className: "pw-side" }, side), el("section", { className: "pw-listcol" }, ...list), el("section", { className: "pw-view" }, view));
}

// every item the member can see: their own, and those of folders shared with them
const everyItem = () => [...(data?.items ?? []), ...(data?.shared ?? []).flatMap((f) => f.items.map((r) => ({ ...r, editable: f.write, _shared: { folder: f.id, name: f.name, account: f.accountName ?? f.account, write: f.write } })))];

// what an item is of, for the sidebar's sections
const inKind = (r) => ({
  all: () => true,
  login: () => r.type === 1,
  passkey: () => (r.login?.fido2Credentials ?? []).length > 0,
  card: () => r.type === 3,
  note: () => r.type === 2,
  identity: () => r.type === 4,
  weak: () => Boolean(checked(r)),
})[kind]?.() ?? (kind.startsWith("folder:") ? !r._shared && r.folderId === kind.slice(7) : kind.startsWith("shared:") ? r._shared?.folder === kind.slice(7) : false);
const live = () => everyItem().filter((r) => !r.deletedDate);
const inView = () => (kind === "trash" ? everyItem().filter((r) => r.deletedDate) : live().filter(inKind)).sort((a, b) => a.name.localeCompare(b.name));
let query = "";
// which passwords are weak or used twice, as the app found them; read behind the list, never waited for
let checks = null, looksForLeaks = false;
const checked = (r) => (r.deletedDate || !r.editable && !r._shared ? null : passwordCheck(checks, keyOf(r), (key) => live().find((x) => keyOf(x) === key)?.name));
async function readChecks(page) {
  const of = data, found = await ask({ do: "checks" }).catch(() => null); // no marks: the entries are all there without
  if (of !== data) return;
  const show = (now) => {
    const same = JSON.stringify(now) === JSON.stringify(checks);
    checks = now;
    if (!same && !editing && !sendEditing && page.isConnected) redraw(page);
  };
  show({ ...found, leaked: checks?.leaked ?? [] });
  // an outside service, only where it was turned on: some at a time, until all are known
  if (!looksForLeaks) return;
  for (let more = true; more;) {
    const r = await ask({ do: "leaks" }).catch((e) => ({ failed: e }));
    if (of !== data) return;
    if (r.leaked) show({ ...checks, leaked: r.leaked });
    if (r.failed) return fail(`Leaked passwords could not be looked up: ${r.failed}`);
    more = r.more;
  }
}
// what the list shows: the section's entries, less those the search leaves out. The keys go along these too
const found = () => {
  const q = query.trim().toLowerCase();
  return inView().filter((r) => !q || [r.name, r.login?.username, ...(r.login?.uris ?? []).map((u) => u.uri)].filter(Boolean).join(" ").toLowerCase().includes(q));
};
// the one shown when none is chosen: the first of the list, or of every entry while nothing is searched for
// the entry shown without being pressed: only where it stands beside the list, never in its place (a phone)
const wide = () => matchMedia("(min-width: 901px)").matches;
const first = () => !wide() ? null : keyOf(query.trim() ? found()[0] : inView()[0] ?? live().sort((a, b) => a.name.localeCompare(b.name))[0]);

let sectionName = ""; // the open section's, for its search

// on a phone the list is under the sections: a section picked brings it into view
function showList(page) {
  const frame = page.querySelector(".pw-page"), top = page.querySelector(".pw-top");
  if (!wide() && frame && top?.checkVisibility()) frame.scrollTop += top.getBoundingClientRect().top - frame.getBoundingClientRect().top;
}

// a new entry of the open section's kind; in Shared links a new link
async function addNew(page) {
  if (kind === "trash" || !(await settleEdits())) return;
  if (kind === "links") startSend({ name: "", text: "", deleteInDays: 7, maxAccessCount: null, hidden: false });
  else {
    const f = openShared();
    startEditing({ ...fresh(typeOf(kind)), ...(f?.write ? { _shared: { folder: f.id, name: f.name, account: f.accountName, write: true } } : {}) });
    picked = null;
  }
  redraw(page);
}

// the shared links the search finds
const foundLinks = () => { const q = query.trim().toLowerCase(); return (sends?.sends ?? []).filter((x) => !q || [x.name, x.text, x.fileName].filter(Boolean).join(" ").toLowerCase().includes(q)); };

// the shared folder that is open, if one is
const openShared = () => (kind.startsWith("shared:") ? data?.shared?.find((f) => `shared:${f.id}` === kind) : null);

function sidebar(page) {
  const items = live();
  const counts = { all: items.length, login: items.filter((r) => r.type === 1).length, passkey: items.filter((r) => (r.login?.fido2Credentials ?? []).length).length,
    card: items.filter((r) => r.type === 3).length, note: items.filter((r) => r.type === 2).length, identity: items.filter((r) => r.type === 4).length };
  const folders = (data?.folders ?? []).map((f) => ({ id: f.id, name: f.name, count: items.filter((r) => r.folderId === f.id).length }));
  const shared = (data?.shared ?? []).map((f) => ({ id: f.id, name: f.name, count: items.filter((r) => r._shared?.folder === f.id).length }));
  const sects = sections({ counts, folders, shared, weak: items.filter(checked).length, leaks: looksForLeaks, trash: everyItem().filter((r) => r.deletedDate).length, links: sends?.available ? sends.sends.length : null });
  sectionName = sects.find((x) => x.key === kind)?.label ?? "";
  const nav = el("c-sidenav", { className: "strong", label: "Passwords", tabs: sects.map((x) => ({ key: x.key, label: x.label, icon: x.icon, count: data ? x.count : undefined })), active: kind });
  // the focus without its scrolling on a phone: WebKit would bring the section back into sight after the list
  nav.addEventListener("change", async (e) => { if (!(await settleEdits())) { redraw(page); return; } kind = e.detail; endEdit(); query = ""; picked = kind === "links" || !wide() ? null : keyOf(inView()[0]); redraw(page); page.querySelector(".pw-side c-sidenav")?.focusActive?.({ preventScroll: !wide() }); showList(page); });
  // a folder one is no longer in: its section is gone, and what was open there with it
  if (data && kind.startsWith("shared:") && !openShared()) { kind = "all"; return sidebar(page); }
  return [nav, places.length && data ? el("c-button", { className: "pw-newshared", label: "New shared folder", variant: "quiet", size: "small", onclick: () => newFolder(places, async (id) => { kind = `shared:${id}`; picked = null; await load(page); toast("Shared folder made"); }) }) : null].filter(Boolean);
}

// the list: a search that is always on top, New, and the rows; or one line and its one action
function listPane(page) {
  const search = el("c-search", { id: "pw-search", label: kind !== "all" && sectionName ? `Search ${sectionName}` : wide() ? "Search (press /)" : "Search", value: query, wait: 0, size: "small" });
  search.addEventListener("input", (e) => { query = e.detail ?? ""; picked = null; redrawList(page); });
  const top = el("div", { className: "pw-top" }, search, openShared() ? el("c-button", { label: "People", variant: "secondary", onclick: () => people(openShared()) }) : null, kind === "trash" || (openShared() && !openShared().write) ? null : el("c-button", { label: kind === "links" ? "New link" : "New", onclick: () => addNew(page) }));
  const left = openShared()?.unread ?? 0;
  const away = notHere(data?.away, day);
  return [top, away ? el("c-notice", { className: "pw-away", text: away }) : null, left ? el("c-notice", { className: "pw-unread", tone: "warn", text: unreadLine(left) }) : null, el("div", { className: "pw-list", id: "pw-list", role: "listbox", ariaLabel: "Passwords" }, ...listRows(page))].filter(Boolean);
}

function listRows(page) {
  if (!data) return failed === null ? [] : [el("c-empty", { failure: failed, action: el("c-button", { label: "Try again", variant: "secondary", onclick: () => begin(page) }) })];
  if (kind === "links" && foundLinks().length) return foundLinks().map((x) => el("c-listitem", { title: x.name, meta: x.type === 1 ? "File" : "Text", selected: (sendEditing ? sendEditing.id : sendPicked) === x.id, onpick: async () => { if (!(await settleEdits())) return; sendPicked = x.id; endEdit("send"); redraw(page); } }));
  const q = query.trim().toLowerCase();
  const rows = found();
  // unfinished entries first, wherever a new entry may be; a search finds them by name
  const unfinished = kind === "links" || kind === "trash" ? [] : drafts.filter((d) => !q || (d.item.name || "New item").toLowerCase().includes(q));
  if (!live().length && !unfinished.length && !query && kind === "all") return [];
  const none = emptyList({ category: kind, query, rows: kind === "links" ? 0 : rows.length + unfinished.length });
  if (none) {
    const act = none.does === "clear" ? () => { query = ""; redraw(page); } : none.does ? () => addNew(page) : null;
    return [el("c-empty", { className: "quiet", title: none.line, action: none.action && act ? el("c-button", { label: none.action, variant: "secondary", onclick: act }) : undefined, quiet: true })];
  }
  const open = (d) => el("c-listitem", { className: "pw-unfinished", title: d.item.name || "New item", meta: "Not saved yet", badge: "Unfinished", tone: "amber",
    onpick: async () => { if (!(await settleEdits())) return; openDraft(d); redraw(page); } });
  return [...unfinished.map(open), ...rows.map((r) => el("c-listitem", { title: r.name, meta: [kind === "weak" ? checked(r)?.short : null, r._shared ? `Shared · ${r._shared.name}` : null, r.login?.username || under(r) || TYPE_WORD[r.type] || "", r.goes ? `Goes ${day(r.goes)}` : null].filter(Boolean).join(" · "), badge: r.editable ? undefined : "Conflict", selected: (editing ? keyOf(editing) : picked) === keyOf(r),
    onpick: async () => { if (!(await settleEdits())) return; picked = keyOf(r); endEdit("item"); shown = new Set(); redraw(page); } }))];
}

// only the list again, while typing in the search (the search keeps its focus)
function redrawList(page) {
  const list = page.querySelector("#pw-list");
  if (list) list.replaceChildren(...listRows(page));
}

// ---- attachments: a file kept with an item (own items; up to 50 MB) ----
const fileB64 = async (file) => {
  const b = new Uint8Array(await file.arrayBuffer());
  let out = "";
  for (let i = 0; i < b.length; i += 0x8000) out += String.fromCharCode(...b.subarray(i, i + 0x8000));
  return btoa(out);
};
const sizeWords = (n) => n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(0)} KB` : `${(n / 1048576).toFixed(1)} MB`;

async function saveAttachment(r, att) {
  try {
    const got = await ask({ do: "attachmentGet", id: r.id, attachment: att.id, name: att.fileName });
    if (got.saved) toast(`Saved ${got.name}`);
  } catch (e) { fail(e); }
}

// ---- typed and not saved: kept while the screen is left, asked about when it would be lost ----
// "Save this entry?": Save, Discard or Keep editing (closing the question is Keep editing). One question
// at a time: asked again while it is open, the open one is given back, and its one answer is every caller's
let asking = null;
function question(what) {
  if (asking) return asking;
  asking = new Promise((resolve) => {
    let said = false;
    const end = (answer) => { if (said) return; said = true; asking = null; box.close(); resolve(answer); };
    const box = popup({ title: `Save this ${what}?`, body: el("p", { text: "It has changes that are not saved." }),
      foot: el("div", { className: "pw-ask" },
        el("c-button", { label: "Keep editing", variant: "secondary", onclick: () => end("keep") }),
        el("c-button", { label: "Discard", variant: "secondary", onclick: () => end("discard") }),
        el("c-button", { label: "Save", autofocus: true, onclick: () => end("save") })),
      onclose: () => end("keep") });
  });
  return asking;
}

// before what is typed would be lost: true when it may go on (saved, discarded, or nothing to lose)
export async function settleEdits() {
  const what = dirtyItem() ? "entry" : dirtySend() ? "shared link" : null;
  // the draft of an entry just saved or discarded is gone before Passwords closes or locks, or it would come
  // back as unfinished; a device that does not answer holds nobody up
  if (!what) {
    await within(draftCalls.done(), 2000).catch(() => {}); // not answered in time: the draft shows as Unfinished, to discard there
    return true;
  }
  const answer = await question(what);
  if (answer === "keep") return false;
  if (answer === "discard") {
    endEdit(what === "entry" ? "item" : "send");
    redraw(here());
  } else if (!(await (what === "entry" ? saveEntry(here(), editing) : saveSend(here(), sendEditing)))) return false;
  return settleEdits();
}

// the lock, or Passwords closing by itself: it cannot ask, so an entry being typed is kept sealed (a Send is dropped)
export function drop() {
  flushDraft();
  endEdit("both", true);
  // read again at the next opening: the form opens by itself where it was
  drafts = []; draftsRead = false;
  tell(invoke, fail);
}

// ---- an unfinished entry is kept as it is typed (sealed by the app, on this device), at most once a second ----
function keepDraft() {
  if (!editing || draftTimer) return;
  if (!dirtyItem()) {
    // typed and then undone: what was kept of it, with the typed password, goes
    if (editWrote) dropDraft(editName);
    return;
  }
  draftTimer = setTimeout(flushDraft, 1000);
}
function flushDraft() {
  clearTimeout(draftTimer);
  draftTimer = 0;
  const plain = editing && dirtyItem() ? toKeep(editing) : null;
  if (!plain) return;
  editWrote = true;
  const name = editName;
  draftCalls.run(() => ask({ do: "draftKeep", name, item: plain })).catch(() => {}); // locked meanwhile: what was kept before is what stays
}
// the draft of this name is removed (the entry it belongs to is saved, discarded or trashed)
function dropDraft(name) {
  clearTimeout(draftTimer);
  draftTimer = 0;
  if (name === editName) editWrote = false;
  draftCalls.run(() => ask({ do: "draftDrop", name })).catch(() => {}); // locked: it stays, and comes back as an Unfinished row where it can be discarded
}
// after an unlock: what was typed is back where it was, with "Not saved yet"; more than one is listed as Unfinished
async function readDrafts(page) {
  let found;
  try { found = (await draftCalls.run(() => ask({ do: "draftRead" }))).drafts ?? []; } catch { return; }
  const list = reconcile(found, everyItem(), data?.shared);
  if (!draftsRead && !editing && !sendEditing && list.length) {
    const [first, ...rest] = list;
    openDraft(first, rest);
  } else drafts = list.filter((d) => d.name !== editName);
  draftsRead = true;
  redraw(page);
}
function openDraft(d, rest = drafts.filter((x) => x !== d)) {
  editing = d.item; editBase = snap(d.base); editName = d.name; editWrote = true; picked = null; drafts = rest;
}

// One save at a time: pressed again while it runs, the running one is given back, never a second save
const saving = { item: null, send: null };

function saveEntry(page, r) {
  return (saving.item ??= doSaveEntry(page, r).finally(() => { saving.item = null; }));
}

// The save alone decides true or false. Typed while it ran, the editor stays, with what is typed, and what was
// saved (its id, its revision) is what the edit goes on from; reading the list again may fail on its own
async function doSaveEntry(page, r) {
  if (!r.name.trim()) { toast("Give it a name", "error"); return false; }
  const sent = structuredClone(r);
  let saved;
  try {
    const { _shared, _was, _gone, ...plain } = sent;
    saved = _shared ? await ask({ do: "sharedSave", folder: _shared.folder, item: plain, revisionDate: plain.revisionDate ?? null }) : await ask({ do: "save", item: plain, revisionDate: plain.revisionDate ?? null });
  } catch (e) { fail(e); return false; }
  picked = keyOf({ id: saved.beside ?? saved.id, _shared: sent._shared });
  if (editing === r && !saved.beside && snap(r) !== snap(sent)) {
    // typed while it saved: the editor goes on from what was saved; the draft it had is the saved one's, a new one follows
    dropDraft(editName);
    r.id = saved.id;
    delete r._was; delete r._gone;
    r.revisionDate = saved.revisionDate ?? r.revisionDate;
    // the version it is now, which the next save is made on
    if (saved.version) r.version = saved.version;
    editBase = snap({ ...sent, id: r.id, revisionDate: r.revisionDate, ...(saved.version && { version: r.version }) });
  } else if (editing === r) endEdit("item");
  // somebody else changed it since it was opened: theirs stayed, and this one stands beside it
  if (sent._shared && sent.id && saved.id !== sent.id) toast("Somebody else changed it meanwhile: yours is kept beside it");
  else if (saved.beside) toast("Saved. Another device changed this entry too: choose what to keep of each", { ms: 15000 });
  else toast("Saved");
  try { await load(page); } catch (e) { fail(e); }
  return true;
}

// a Send's password is a secret field: it is only taken, straight into the call, never read into the
// screen's state. The state knows only that one was typed (and, once the screen was left, lost)
function sendPassword(x) {
  const f = el("c-field", { id: "send-password", label: "Password (optional)", type: "password", placeholder: x._lostPw ? "Type the password again: it is not kept when you leave" : "Asked for when it is opened" });
  f.addEventListener("input", () => { x._typedPw = true; x._lostPw = false; });
  return f;
}

function saveSend(page, x) {
  return (saving.send ??= doSaveSend(page, x).finally(() => { saving.send = null; }));
}

async function doSaveSend(page, x) {
  if (!x.name.trim() || !x.text.trim()) { toast("Give it a name and a text", "error"); return false; }
  // the screen was left after a password was typed: it is gone, and a Send meant to have one is not saved without it
  if ((x._lostPw || x._typedPw) && !document.getElementById("send-password")) { toast("Open Passwords to save this shared link: its password has to be typed again", "error"); return false; }
  const hadPw = Boolean(x._typedPw);
  const call = invoke("passwords", { action: { do: "sendSave", id: x.id ?? null, name: x.name, text: x.text, notes: x.notes ?? "", deleteInDays: x.deleteInDays, maxAccessCount: x.maxAccessCount, hidden: x.hidden, password: take("send-password") || null } });
  // the password field was taken (emptied) as the call was made: what is typed from here on is new
  x._typedPw = false;
  x._lostPw = false;
  const sent = structuredClone(x);
  let saved;
  try { saved = await call; } catch (e) { x._lostPw = hadPw; fail(e); return false; }
  sendPicked = saved.id;
  if (sendEditing === x && snap(x) !== snap(sent)) {
    x.id = saved.id;
    sendBase = snap({ ...sent, id: x.id });
  } else if (sendEditing === x) endEdit("send");
  toast("Saved");
  try { sends = await ask({ do: "sends" }); } catch (e) { fail(e); }
  redraw(page);
  return true;
}

// ---- the item: each value with its large Copy; the code with its countdown; the strength and age ----
function detail(page, r) {
  const login = r.login ?? {};
  const pw = login.password ?? "";
  const rows = [];
  const months = r.revisionDate ? Math.max(0, Math.floor((Date.now() - Date.parse(r.revisionDate)) / (30.44 * 86400000))) : null;
  if (login.username) rows.push(cf(copying("Username", login.username)));
  if (pw) {
    const s = strength(pw);
    rows.push(cf({ ...copying("Password", pw), secret: true, mono: true }, s ? el("c-meter", { percent: s.percent, tone: s.tone, text: s.word, note: months === null ? undefined : `changed ${ageWords(months)}` }) : null));
  }
  if (login.totp) {
    const code = el("span", { className: "pw-totp", text: "······" });
    const ring = el("c-ring", { left: 30, period: 30 });
    const field = cf({ label: "One-time code", value: "", oncopy: () => copy(code.textContent.replace(" ", ""), "Code") }, el("span", { className: "pw-otp" }, code, ring));
    const tick = async () => {
      if (!code.isConnected) return;
      const t = await totp(login.totp).catch(() => null);
      if (!t) { code.textContent = "Not a valid key"; return; }
      code.textContent = halves(t.code);
      ring.update({ left: t.left, period: t.period });
      setTimeout(tick, 1000);
    };
    // the first read waits for the code to be on the page: the item is built before it is drawn
    let tries = 0;
    const begin = () => { if (code.isConnected) tick(); else if (++tries < 120) requestAnimationFrame(begin); };
    begin();
    rows.push(field);
  }
  for (const p of login.fido2Credentials ?? []) rows.push(cf({ label: "Passkey", value: `Saved on this item · ${p.rpId ?? ""}`, copy: "" }));
  for (const f of filled(r)) rows.push(cf({ ...copying(f.label, f.value), secret: f.secret, mono: f.mono }));
  for (const u of login.uris ?? []) if (u.uri) rows.push(cf({ label: "Website", value: u.uri, copy: "", open: /^https?:\/\//.test(u.uri) ? "Open site" : undefined }));
  if (r.notes) rows.push(cf({ label: "Notes", value: r.notes, copy: "" }));
  for (const f of r.fields ?? []) if (f.name) rows.push(cf({ ...copying(f.name, f.value ?? ""), secret: f.type === 1 }));
  for (const att of r.commontyAttachments ?? []) {
    const row = el("c-row", { icon: "clip", title: att.fileName, meta: sizeWords(att.size), action: "Save", action2: r.editable && !r._shared ? "Remove" : undefined });
    row.onaction = () => saveAttachment(r, att);
    row.onaction2 = async () => { try { await ask({ do: "attachmentDelete", id: r.id, attachment: att.id }); await load(page); toast("Removed"); } catch (e) { fail(e); } };
    rows.push(row);
  }
  const trashed = Boolean(r.deletedDate), attach = r.editable && !r._shared && !trashed ? el("label", { className: "pw-attach" }, el("c-button", { label: "Attach a file", variant: "secondary", size: "small", onclick: (e) => e.currentTarget.parentElement.querySelector("input").click() }),
    el("input", { type: "file", hidden: true, onchange: async (e) => {
      const f = e.target.files?.[0];
      if (!f) return;
      if (f.size > 50 * 1024 * 1024) { toast("Files are at most 50 MB", "error"); return; }
      try { await ask({ do: "attachmentAdd", id: r.id, name: f.name, data: await fileB64(f) }); await load(page); toast("Attached"); } catch (err) { fail(err); }
    } })) : null;
  const folder = r._shared ? `Shared by ${r._shared.account}${r._shared.write ? "" : " · view only"}` : data.folders.find((f) => f.id === r.folderId)?.name;
  const weak = checked(r);
  const history = (login.passwordHistory ?? r.passwordHistory ?? []).length;
  return el("div", { className: "pw-item" }, toList(page, () => { picked = null; }),
    el("div", { className: "pw-ihead" }, tile(r),
      el("div", { className: "pw-it" }, el("h1", { text: r.name, title: r.name }), el("span", { className: "pw-sub", text: [TYPE_WORD[r.type], folder].filter(Boolean).join(" · ") })),
      attach,
      r.editable && !r._shared && !trashed && (data.shared ?? []).some((f) => f.write) ? el("c-button", { label: "Share", variant: "secondary", size: "small", onclick: () => moveInto(r, data.shared.filter((f) => f.write), async (to) => { kind = `shared:${to}`; picked = keyOf({ id: r.id, _shared: { folder: to } }); await load(page); toast("Moved to the shared folder"); }) }) : null,
      linking && r.editable && !r._shared && !trashed && (r.type === 1 || (r.type === 2 && r.notes)) ? el("c-iconbutton", { className: "pw-link", icon: "link", label: "Copy a link that opens once", onclick: () => linkFor(r) }) : null,
      r.editable && !trashed ? el("c-button", { label: "Edit", variant: "secondary", size: "small", onclick: () => { const d = drafts.find((x) => keyOf(x.item) === keyOf(r)); if (d) openDraft(d); else startEditing(structuredClone(r)); redraw(page); } }) : null),
    weak ? el("c-notice", { tone: "warn", text: weak.text }) : null,
    rows.length ? el("div", { className: "card pw-card" }, ...rows) : null,
    history ? el("div", { className: "pw-foot", text: `${history} older password${history > 1 ? "s" : ""} kept` }) : null,
    leaving(page, r));
}

const day = (at) => (at ? new Date(at).toLocaleDateString() : "");

// an entry beside another version of it: each part that differs is chosen, passkeys and attachments of both stay unless
// unticked, and one entry is made of it. What is not chosen stays in the entry's earlier versions
async function choose(page, id, version) {
  let c;
  try { c = await ask({ do: "compare", id, version }); } catch (e) { fail(e); return load(page).catch(fail); }
  const theirs = `from ${c.device || day(c.at)}`;
  const list = parts(c, data?.folders), all = kept(c, theirs), take = startsWith(list), out = new Set();
  const rows = el("div", { className: "pw-parts" });
  const draw = (open) => rows.replaceChildren(...list.map((p) => {
    const line = (v) => p.secret && !open && v !== "Empty" && v !== "None" ? "•".repeat(8) : v;
    const pick = el("c-choice", { options: [{ value: "now", label: "As it is now", line: line(p.now) }, { value: "other", label: `F${theirs.slice(1)}`, line: line(p.other) }], value: take.has(p.field) ? "other" : "now", cols: 2 });
    pick.addEventListener("change", (e) => { if (e.detail === "other") take.add(p.field); else take.delete(p.field); });
    return el("section", { ariaLabel: p.label }, el("h3", { text: p.label }), pick);
  }));
  draw(false);
  const show = list.some((p) => p.secret) ? el("c-check", { label: "Show what is hidden" }) : null;
  show?.addEventListener("change", (e) => draw(e.detail));
  const tick = (x) => { const box = el("c-check", { label: x.label, line: x.line, checked: true }); box.addEventListener("change", (e) => { if (e.detail) out.delete(x.id); else out.add(x.id); }); return box; };
  const both = [...all.passkeys, ...all.attachments].map(tick);
  const ids = (of) => of.filter((x) => !out.has(x.id)).map((x) => x.id);
  const save = el("c-button", { label: "Save this entry", onclick: async () => {
    try {
      const made = await ask({ do: "settle", id, version, take: [...take], passkeys: ids(all.passkeys), attachments: ids(all.attachments) });
      box.close();
      picked = keyOf(made);
      toast("Saved. The other version stays under Earlier versions");
    } catch (e) { box.close(); fail(e); }
    await load(page).catch(fail);
  } });
  const box = popup({ title: `Which ${c.now.name}?`, className: "pw-choose",
    body: el("div", {}, show, rows, both.length ? el("section", {}, el("h3", { text: "Kept from both" }), ...both) : null),
    foot: el("div", { className: "pw-ask" }, el("c-button", { label: "Cancel", variant: "secondary", onclick: () => box.close() }), save) });
}

// what the entry was before, by day: one is compared and, if wanted, put back
async function earlier(page, r) {
  let versions;
  try { ({ versions } = await ask({ do: "earlier", id: r.id })); } catch (e) { return fail(e); }
  const box = popup({ title: `${r.name}, earlier`, body: versions.length
    ? el("div", { className: "rows" }, ...versions.map((v) => { const row = el("c-row", { icon: "clock", title: new Date(v.at).toLocaleString(), action: "Compare" }); row.onaction = () => { box.close(); choose(page, r.id, v.version); }; return row; }))
    : el("c-empty", { quiet: true, title: "There is no earlier version" }),
    foot: el("div", { className: "pw-ask" }, el("c-button", { label: "Close", variant: "secondary", onclick: () => box.close() })) });
}

// an entry in Trash: back out of it, or gone for good (by itself on the day it says; not while another device's version
// of it is there too). A second version of an entry, which another device wrote meanwhile: made into one with the
// other, or deleted, by a person only. Any other entry: what it was before
function leaving(page, r) {
  if (r._shared && !r.deletedDate) return null;
  if (!r._shared && r.editable && !r.deletedDate) {
    const row = el("c-row", { icon: "clock", title: "Earlier versions", action: "Show" });
    row.onaction = () => earlier(page, r);
    return el("div", { className: "rows" }, row);
  }
  const does = (action, said) => async () => {
    // refused as it changed elsewhere meanwhile: said, and shown as it is now
    try { await ask(action); picked = null; toast(said); } catch (e) { fail(e); }
    try { await load(page); } catch (e) { fail(e); }
  };
  const gone = (title, meta, action, confirm) => { const row = el("c-row", { icon: "trash", title, meta, action, danger: true, confirm }); row.onaction = does(r._shared ? { do: "sharedDelete", folder: r._shared.folder, id: r.id, revisionDate: r.revisionDate ?? null } : { do: "purge", id: r.id }, "Deleted"); return row; };
  // a shared folder's Trash is everybody's: whoever may change the folder brings back or deletes
  if (r._shared) {
    const kept = el("c-row", { icon: "clock", title: `In Trash · ${r._shared.name}`, meta: "Stays until somebody deletes it", action: r.editable ? "Restore" : undefined });
    kept.onaction = does({ do: "sharedTrash", folder: r._shared.folder, id: r.id, on: false, revisionDate: r.revisionDate ?? null }, "Restored");
    return el("div", { className: "rows" }, kept, r.editable ? gone("Delete now", "For everyone in the folder", "Delete forever", "It cannot be brought back.") : null);
  }
  if (!r.editable) {
    const pick = el("c-row", { icon: "clock", title: "Two devices changed this entry", meta: "Choose what to keep of each", action: "Choose" });
    pick.onaction = () => choose(page, r.id);
    return el("div", { className: "rows" }, pick, gone("Keep only the other one", "", "Delete this version", "Delete this version? The other one stays."));
  }
  const back = el("c-row", { icon: "clock", title: "In Trash", meta: r.goes ? `Deleted for good on ${day(r.goes)}` : "Stays until you delete it", action: "Restore" });
  back.onaction = does({ do: "trash", id: r.id, on: false }, "Restored");
  return el("div", { className: "rows" }, back, gone("Delete now", "", "Delete forever", "It cannot be brought back."));
}

// ---- new and edit, in place: the same fields as inputs, the generator beside the password ----
function editor(page, r) {
  // (what is not a login never gets the parts of one)
  const login = r.type === 1 ? (r.login ??= { username: "", password: "", uris: [] }) : { uris: [] };
  const name = input("Name", r.name, (v) => { r.name = v; }, { placeholder: "Name" });
  name.classList.add("pw-name-input");
  const meter = el("c-meter", {});
  const rate = (v) => { const s = strength(v); meter.hidden = !s; if (s) meter.update({ percent: s.percent, tone: s.tone, text: s.word }); };
  const pw = input("Password", login.password, (v) => { login.password = v; rate(v); }, { mono: true });
  rate(login.password);
  // every website has a field of its own, and what else is kept with one stays; one emptied goes. A checksum is of
  // the address it was made for, so it goes with a change
  const sites = (login.uris ??= []).filter((u) => u.uri);
  const siteFields = el("div", { className: "pw-sites" });
  const site = (i) => siteFields.appendChild(input("Website", sites[i]?.uri, (v) => {
    const { uriChecksum, ...kept } = sites[i] ?? { match: null };
    sites[i] = { ...kept, uri: v };
    login.uris = sites.filter((u) => u?.uri);
  }, { placeholder: "https://" }));
  for (let i = 0; i < Math.max(1, sites.length); i++) site(i);
  const moreSites = el("c-button", { label: "Add a website", variant: "quiet", size: "small", onclick: () => site(siteFields.children.length).focus() });
  // the generator opens under the password, in the form: a length, symbols, the password it would make
  const panel = el("div", { className: "pw-genslot" });
  const generator = el("c-button", { label: "Generate", variant: "secondary" });
  generator.onclick = () => {
    if (panel.firstChild) { panel.replaceChildren(); return; }
    const g = { len: 20, symbols: true, words: false, many: 5, mixed: true, value: "" };
    const shown = el("div", { className: "pw-gen mono" });
    const bar = el("c-meter", {});
    const show = (v) => { g.value = v; shown.textContent = v; const s = strength(v); bar.update({ percent: s.percent, tone: s.tone, text: s.word }); };
    // the words are picked by the app, which has the list
    let turn = 0;
    const again = () => {
      const n = ++turn;
      if (!g.words) return show(generate(g.len, g.symbols));
      ask({ do: "make", words: g.many, digits: g.mixed }).then(({ password }) => { if (n === turn) show(password); }).catch(fail);
    };
    const length = el("c-slider", { label: "Length", min: 8, max: 48, step: 1, value: g.len });
    length.addEventListener("input", (e) => { g.len = e.detail; again(); });
    const many = el("c-slider", { label: "Words", min: 3, max: 8, step: 1, value: g.many });
    many.addEventListener("input", (e) => { g.many = e.detail; again(); });
    const mixed = el("c-toggle", { label: "Capital and digit", checked: true });
    mixed.addEventListener("change", (e) => { g.mixed = e.detail; again(); });
    const easy = el("c-toggle", { label: "Easy to say", checked: false });
    const line = (word, t) => el("label", { className: "pw-line" }, el("span", { text: word }), t);
    const symbols = el("c-toggle", { label: "Symbols", checked: true });
    symbols.addEventListener("change", (e) => { g.symbols = e.detail; again(); });
    // one made and used is kept on this device for a while: the form may never be saved
    const before = el("div", { className: "pw-made" });
    ask({ do: "madeRead" }).then(({ made }) => {
      if (!made?.length) return;
      const list = el("div", { className: "card pw-card", hidden: true }, ...made.map((m) => { const f = el("c-copyfield", { label: new Date(m.at).toLocaleString(), value: m.password, secret: true, mono: true }); f.addEventListener("copy", (e) => copy(e.detail, "Password")); return f; }),
        el("c-button", { label: "Clear", variant: "quiet", size: "small", onclick: () => ask({ do: "madeClear" }).then(() => before.replaceChildren()).catch(fail) }));
      before.append(el("c-button", { label: "Made before", variant: "quiet", size: "small", onclick: () => { list.hidden = !list.hidden; } }), list);
    }).catch(fail);
    const use = el("c-button", { label: "Use this", onclick: () => { ask({ do: "madeKeep", password: g.value }).catch(fail); pw.value = g.value; login.password = g.value; rate(g.value); panel.replaceChildren(); typed(); } });
    const ofLetters = [length, line("Symbols", symbols)], ofWords = [many, line("Capital and digit", mixed)];
    const kind = () => { for (const [l, on] of [[ofLetters, !g.words], [ofWords, g.words]]) for (const x of l) x.hidden = !on; again(); };
    easy.addEventListener("change", (e) => { g.words = e.detail; kind(); });
    kind();
    panel.append(el("div", { className: "pw-genpanel", role: "group", ariaLabel: "Password generator" }, shown, bar, line("Easy to say, made of words", easy), ...ofLetters, ...ofWords,
      el("div", { className: "pw-line" }, el("c-button", { label: "Another", variant: "secondary", onclick: again }), use), before));
  };
  const folderChoice = r._shared ? el("c-empty", { quiet: true, title: `Shared · ${r._shared.name}` }) : el("c-select", { label: "Folder", options: [{ value: "", label: "None" }, ...data.folders.map((f) => ({ value: f.id, label: f.name }))], value: r.folderId ?? "" });
  if (!r._shared) folderChoice.addEventListener("change", (e) => { r.folderId = e.detail || null; typed(); }); // the select's change stays with it
  const notes = input("Notes", r.notes, (v) => { r.notes = v || null; }, { lines: r.type === 2 ? 10 : 4 });
  // a new entry can be made another kind; what was typed for the one before is there again on going back
  const ofKind = !r.id && !r._gone && !r._shared ? el("c-select", { label: "Kind", options: KINDS.map(([v, label]) => ({ value: String(v), label })), value: String(r.type) }) : null;
  ofKind?.addEventListener("change", (e) => {
    const typedIn = dirtyItem(), type = Number(e.detail);
    if (others.of !== editName) others = { of: editName };
    others[r.type] = r;
    editing = { ...(others[type] ?? asKind(r, type)), name: r.name, notes: r.notes ?? null, folderId: r.folderId ?? null };
    editBase = snap(typedIn ? fresh(type) : editing);
    if (typedIn) keepDraft();
    redraw(page);
    page.querySelector(".pw-form c-select")?.focus();
  });
  const half = (list) => { const out = []; for (const x of list) { const e = input(x.label, x.value, x.set, { mono: x.mono, placeholder: x.placeholder }); if (x.half && out.at(-1)?.className === "pw-two" && out.at(-1).children.length < 2) out.at(-1).append(e); else out.push(x.half ? el("div", { className: "pw-two" }, e) : e); } return out; };
  const card = r.type !== 1 ? el("div", { className: "card pw-form" }, ofKind, ...(r.type === 2 ? [notes] : half(fields(r))), folderChoice, r.type === 2 ? null : notes) : el("div", { className: "card pw-form" }, ofKind,
    input("Username", login.username, (v) => { login.username = v; }),
    el("div", { className: "pw-pwrow" }, pw, generator), panel, meter,
    input("One-time code key", login.totp, (v) => { login.totp = v || null; }, { mono: true }),
    siteFields, el("div", {}, moreSites),
    folderChoice,
    notes);
  const save = () => saveEntry(page, r);
  const trash = r.id ? el("c-row", { icon: "trash", title: r._shared ? "Remove it from the shared folder" : "Remove this item", action: "Move to Trash", danger: true, confirm: r._shared ? "Move to Trash for everyone in the folder?" : "Move to Trash?" }) : null;
  if (trash) trash.onaction = async () => {
    try { if (r._shared) await ask({ do: "sharedTrash", folder: r._shared.folder, id: r.id, on: true, revisionDate: r.revisionDate ?? null }); else await ask({ do: "trash", id: r.id, on: true }); endEdit("item"); picked = null; await load(page); toast("Moved to Trash"); }
    catch (e) { fail(e); }
  };
  const unsaved = el("span", { className: "pw-unsaved", text: "Not saved yet", hidden: !dirtyItem() });
  const typed = () => { tell(invoke, fail); unsaved.hidden = !dirtyItem(); keepDraft(); };
  return el("div", { className: "pw-item", oninput: typed, onchange: typed },
    r._gone ? el("div", { className: "pw-note", text: r._gone === "folder" ? "You can no longer change the shared folder this was typed in. Saving makes it an entry of your own." : "This entry was deleted on another device. Saving makes it a new one." }) : null,
    el("div", { className: "pw-ihead" }, tile(r), el("div", { className: "pw-it" }, name, unsaved),
      el("c-button", { label: "Cancel", variant: "secondary", size: "small", onclick: async () => { if (!(await settleEdits())) return; endEdit("item"); redraw(page); } }),
      el("c-button", { label: "Save", size: "small", onclick: save })),
    card, trash ? el("div", { className: "rows" }, trash) : null);
}

// the first screen, when Passwords holds nothing: three actions and what it does (views.js)
function firstView(page) {
  const f = firstScreen();
  const card = (a) => el("div", { className: "pw-act card" }, el("h2", { text: a.title }),
    a.text ? el("p", { text: a.text }) : null,
    a.formats ? el("div", { className: "pw-formats" }, ...a.formats.map((x) => el("c-badge", { text: x, tone: "grey" }))) : null,
    a.steps ? el("ol", {}, ...a.steps.map((t) => el("li", { text: t }))) : null,
    el("c-button", { label: a.button, full: true, onclick: () => {
      if (a.key === "add") { startEditing(fresh(1)); redraw(page); }
      else if (a.key === "import") go("passwordsSettings", { page: "import" });
      else setUpApps(() => go("passwordsSettings", { page: "apps" })).catch(fail);
    } }));
  return el("div", { className: "pw-first" }, el("h1", { text: f.title }), el("p", { className: "pw-lead", text: f.lead }),
    el("div", { className: "pw-three" }, ...f.actions.map(card)),
    el("ul", { className: "pw-can" }, ...f.abilities.map((t) => el("li", { text: t }))));
}

// nothing to list in this section, and nothing being typed
const bare = () => data ? !editing && !sendEditing && !query && !starts() && (kind === "links" ? Boolean(sends) && !sends.sends?.length : !inView().length && (kind === "trash" || !drafts.length)) : failed !== null && !editing && !sendEditing;
const starts = () => Boolean(data) && !data.away?.length && !editing && !live().length && !query && kind === "all";

function viewPane(page) {
  if (kind === "links" && sends?.available) return sendEditing ? sendEditor(page, sendEditing) : sendsView(page);
  // an entry kept while another app was shown is drawn when the vault is read again
  if (editing) return data ? editor(page, editing) : el("div", { className: "empty", text: "" });
  if (starts()) return firstView(page);
  const r = everyItem().find((x) => keyOf(x) === picked);
  if (r) return detail(page, r);
  return el("div", { className: "empty", text: "" });
}

function redraw(page) {
  tell(invoke, fail);
  if (!page || (!page.isConnected && page.__drawn)) return;
  page.__drawn = true;
  // nothing picked and nothing being typed (a discard, a return from another app): the first entry is shown
  // in an empty section nothing is: an entry of another section does not stand beside "No cards yet"
  const none = bare();
  if (none) picked = null;
  else if (data && !picked && !editing && !sendEditing && kind !== "links") picked = first();
  // and the first shared link, where it has a place beside the list
  if (kind === "links" && !sendPicked && !sendEditing && wide()) sendPicked = sends?.sends?.[0]?.id ?? null;
  const showing = Boolean(editing || sendEditing || picked || (kind === "links" && sendPicked));
  keepPlace(page, showing, () => page.replaceChildren(frame(sidebar(page), listPane(page), viewPane(page), showing, starts() && !drafts.length, none)));
}

// the page is drawn anew after every press: a long list stays where it was, with the entry shown in sight, and on a
// phone it is there again on coming back from an entry. Another section, or another search, starts at its top
function keepPlace(page, showing, draw) {
  const at = (sel) => page.querySelector(sel)?.scrollTop ?? 0;
  const key = JSON.stringify([kind, query]), was = page.__place;
  const now = { key, showing, item: keyOf(editing) ?? picked ?? sendPicked, list: at(".pw-list"), side: at(".pw-side"), view: at(".pw-view"), frame: was?.showing ? was.frame : at(".pw-page") };
  draw();
  page.__place = now;
  const put = (sel, top) => { const e = page.querySelector(sel); if (e) e.scrollTop = top; };
  put(".pw-side", now.side);
  if (was?.key !== key) return;
  put(".pw-list", now.list);
  if (was.item === now.item) put(".pw-view", now.view);
  if (!showing) put(".pw-page", now.frame);
  const list = page.querySelector(".pw-list"), row = list?.querySelector("[aria-selected=true]");
  if (!wide() || !row) return;
  const l = list.getBoundingClientRect(), r = row.getBoundingClientRect();
  if (r.top < l.top) list.scrollTop -= l.top - r.top;
  else if (r.bottom > l.bottom) list.scrollTop += r.bottom - l.bottom;
}

// the page as it is opened: closed, its lock card; what cannot be read says so where the entries would be
function begin(page) {
  failed = null;
  redraw(page);
  const not = (e) => { if (data) return fail(e); failed = e; redraw(page); };
  ask({ do: "status" }).then((s) => {
    looksForLeaks = Boolean(s.leaks);
    // the Bitwarden apps are set up apart, in Passwords' settings, by those who want them
    if (s.open) return load(page).then(async () => { if (kind === "links") { sends = await ask({ do: "sends" }); redraw(page); } });
    unlockOver(page, !s.on);
  }).catch(not);
}

async function load(page) {
  linksWith({ invoke, fail, size, when, go });
  const d = await ask({ do: "items" });
  data = d;
  if (arrived && !editing && !sendEditing) { kind = "links"; sendPicked = arrived; }
  arrived = null;
  // Shared links are in the sidebar only where the link page exists
  linking = (await offered()).on;
  sends = await ask({ do: "sends" }).catch(() => null); // Shared links are not there yet: the view shows none
  if (kind === "links" && !sends?.available && !sendEditing) kind = "all";
  if (!picked && !editing) picked = first();
  redraw(page);
  await readDrafts(page);
  await readChecks(page);
  // behind everything else: a service or a box that does not answer keeps nothing waiting
  const now = await ask({ do: "sharedPlaces" }).then((l) => l ?? [], () => places);
  if (JSON.stringify(now) !== JSON.stringify(places)) { places = now; if (page.isConnected && !editing && !sendEditing) redraw(page); }
}

// ---- Sends: text shared by a link anyone can open ----
const DAYS = [[1, "1 day"], [2, "2 days"], [7, "7 days"], [14, "14 days"], [30, "30 days"]];

function sendsView(page) {
  if (sendEditing) return sendEditor(page, sendEditing);
  const x = sends?.sends.find((y) => y.id === sendPicked);
  if (!x) return el("div", { className: "empty", text: "" });
  const said = (label, value) => cf({ label, value, copy: "" });
  const rows = [x.address ? cf({ ...copying("Link", x.address), mono: true }) : said("Link", x.disabled ? "Turned off in the Bitwarden app" : "Ended: it opens for nobody")];
  if (x.type === 0 && x.text) rows.push(said("Text", x.text));
  if (x.type === 1) rows.push(said("File", x.fileName ?? ""));
  const on = (secs) => (secs > 0 ? when(secs, false) : ""), goes = on(Date.parse(x.deletionDate) / 1000), last = on(x.until);
  // an app may end the link before the day it is deleted
  if (last && last !== goes) rows.push(said("Last day", last));
  if (goes) rows.push(said("Deleted on", goes));
  if (x.maxAccessCount) rows.push(said("Opens", x.maxAccessCount === 1 ? "Once" : `${x.maxAccessCount} times in all`));
  if (x.hasPassword) rows.push(said("Password", "Asked for when it is opened"));
  if (x.notes) rows.push(said("Notes", x.notes));
  const lock = el("c-row", { icon: "padlock", title: "Password", action: x.hasPassword ? "Change" : "Set" });
  lock.onaction = async () => {
    try {
      const l = (await askLinks({ do: "list" })).links.find((y) => y.id === x.link);
      if (l) options(l, async () => { try { sends = await ask({ do: "sends" }); redraw(page); } catch (e) { fail(e); } });
    } catch (e) { fail(e); }
  };
  const del = el("c-row", { icon: "trash", title: "Delete", action: "Delete", danger: true, confirm: "Delete this shared link? It stops working." });
  del.onaction = async () => { try { await ask({ do: "sendDelete", id: x.id }); sendPicked = null; sends = await ask({ do: "sends" }); redraw(page); toast("Deleted"); } catch (e) { fail(e); } };
  return el("div", { className: "pw-item" }, toList(page, () => { sendPicked = null; }),
    el("div", { className: "pw-ihead" }, tile(x), el("div", { className: "pw-it" }, el("h1", { text: x.name }), el("span", { className: "pw-sub", text: "Anyone with the link can open it" })),
      x.type === 0 ? el("c-button", { label: "Edit", variant: "secondary", size: "small", onclick: () => { startSend({ id: x.id, name: x.name, text: x.text ?? "", notes: x.notes, deleteInDays: 7, maxAccessCount: x.maxAccessCount, hidden: x.hidden === true }); redraw(page); } }) : null),
    el("div", { className: "card pw-card" }, ...rows), el("div", { className: "rows" }, x.address ? lock : null, del));
}

function sendEditor(page, x) {
  const days = el("c-select", { label: "Deleted after", options: DAYS.map(([d, w]) => ({ value: String(d), label: w })), value: String(x.deleteInDays) });
  const goes = el("p", { className: "meta" });
  const tellDay = () => { goes.textContent = `Deleted on ${when(Date.now() / 1000 + x.deleteInDays * 86400, false)}, with its link`; };
  tellDay();
  days.addEventListener("change", (e) => { x.deleteInDays = Number(e.detail); tellDay(); tell(invoke, fail); });
  const card = el("div", { className: "card pw-form" },
    input("Text", x.text, (v) => { x.text = v; }, { lines: 4 }),
    days, goes,
    input("Most opens (optional)", x.maxAccessCount, (v) => { x.maxAccessCount = v ? Number(v) : null; }, { placeholder: "No limit", type: "number", min: 1, max: 10 }),
    sendPassword(x));
  const name = input("Name", x.name, (v) => { x.name = v; }, { placeholder: "Name" });
  name.classList.add("pw-name-input");
  return el("div", { className: "pw-item", oninput: () => tell(invoke, fail), onchange: () => tell(invoke, fail) },
    el("div", { className: "pw-ihead" }, tile(x), el("div", { className: "pw-it" }, name),
      el("c-button", { label: "Cancel", variant: "secondary", size: "small", onclick: async () => { if (!(await settleEdits())) return; endEdit("send"); redraw(page); } }),
      el("c-button", { label: "Save", size: "small", onclick: () => saveSend(page, x) })),
    card, el("p", { className: "meta", text: "The link holds the key after its #, which never reaches a server. Anyone with the whole link can read this until it is deleted." }));
}

// Passwords closed: Commonty's lock card over the page; Cancel goes Home. Where it was never opened
// on this device the same card sets it up, in one step: the PIN, then the list
function unlockOver(page, first = false) {
  document.querySelector(".locked.over")?.remove();
  const cancel = lockCancel(() => { veil.remove(); go("home"); });
  const veil = el("div", { className: "locked over", role: "dialog", ariaLabel: first ? "Set up Passwords" : "Unlock Passwords" }, lockCard({
    id: "passwords-open-pin",
    icon: "padlock",
    state: first ? "Set up Passwords" : "Passwords",
    action: first ? "Set up" : "Unlock",
    below: [cancel],
    unlock: (pin) => openWith(veil, cancel, { do: first ? "start" : "unlock", pin }, async (s) => {
      sayRenewed(s);
      await load(page);
    }),
  }));
  if (isOpen()) { escCancels(veil, cancel); document.body.append(veil); }
}

// the keys: / the search, n a new item, the arrows along the list, Enter opens the first, c and u copy the
// password and the username of the item shown. Only outside a field
async function keys(e) {
  if (e.metaKey || e.ctrlKey || e.altKey || document.querySelector(".locked.over")) return;
  const typing = /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName) || e.target.closest?.("c-field");
  const page = document.querySelector(".pw");
  if (!page || !data) return;
  if (e.key === "Escape" && typing) { e.target.blur?.(); return; }
  if (typing) return;
  const rows = kind === "links" ? [] : found();
  const at = rows.findIndex((r) => keyOf(r) === picked);
  const r = rows[at];
  if (e.key === "/") { e.preventDefault(); document.querySelector("#pw-search input")?.focus(); }
  else if (e.key === "n") await addNew(page);
  else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    if (!rows.length) return;
    e.preventDefault();
    if (!(await settleEdits())) return;
    picked = keyOf(rows[e.key === "ArrowDown" ? Math.min(rows.length - 1, at + 1) : Math.max(0, at < 0 ? 0 : at - 1)]);
    endEdit("item");
    redraw(page);
  } else if (e.key === "Enter" && !r && rows.length) { if (!(await settleEdits())) return; picked = keyOf(rows[0]); endEdit("item"); redraw(page); }
  else if (e.key === "c" && r?.login?.password) copy(r.login.password, "Password");
  else if (e.key === "u" && r?.login?.username) copy(r.login.username, "Username");
}

export const passwords = {
  settings: "passwordsSettings",
  frame: "app",
  service: "Passwords",
  render(p) {
    // a place can open one of its lists (`list`); a link being typed keeps its own
    if (["all", "links"].includes(p?.list) && !sendEditing) kind = p.list;
    const page = el("div", { className: "pw" });
    document.removeEventListener("keydown", keys);
    document.addEventListener("keydown", keys);
    begin(page);
    return page;
  },
  // another device changed the passwords (the change feed): read again and
  // drawn in place; an item or a Send being edited is left alone
  changed(services) {
    const page = document.querySelector(".pw");
    if (!services.includes("passwords") || !page || !data || editing || sendEditing) return;
    load(page).catch(fail);
  },
  // going to another screen keeps an entry or a Send being typed (it is asked about when it would be lost:
  // at a lock, a close or a quit, or closing it); everything else is dropped
  leave() { document.querySelector(".locked.over")?.remove(); data = checks = null; shown = new Set(); if (sendEditing?._typedPw) { sendEditing._typedPw = false; sendEditing._lostPw = true; } kind = sendEditing ? "links" : "all"; query = ""; picked = null; if (!sendEditing) sends = null; document.removeEventListener("keydown", keys); },
  holds,
  settleEdits,
  drop,
};

export const screens = { passwords, passwordsSettings };
// something in the shared folders is different
window.addEventListener("commonty-passwords-shared", () => passwords.changed(["passwords"]));
// a Bitwarden app made a Send: the link it shows opens nothing, so the one that does is shown here
let arrived = null;
window.addEventListener("commonty-passwords-send", (e) => {
  if (editing || sendEditing) { toast("The link is in Passwords, Shared links"); return; }
  arrived = e.detail.id;
  go("passwords");
});
window.addEventListener("commonty-passwords-closed", () => { data = checks = null; drop(); if (document.querySelector(".pw")) go("home"); });
