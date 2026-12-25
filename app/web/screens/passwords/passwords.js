// Passwords (docs/design/passwords.md, The Passwords screen; David's design
// of 2026-12-20, layout A): the left pane is its navigation (the category
// picker and the items), the right pane the item, its fields as label-over-
// value rows in a card. Opening it while Passwords is closed shows
// Commonty's own lock card over the page. The outer frame is drawn in one
// place (frame()), so the navigation can change shape without touching the
// views
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, fail, toast, go, take } from "../../app.js";
import { lockCard } from "../signin/signin.js";
import { passwordsSettings } from "./settings.js";
import { popup } from "../../kit/popup.js";
import { hold, tell } from "../../leaving.js";
import { reconcile, toKeep, newName } from "./draft.js";

const ask = (action) => invoke("passwords", { action });

// what the screen holds while open: drawn from it at once, refreshed behind
let data = null;
let kind = "all";
let picked = null;
let editing = null;
let shown = new Set();
// the tabs of the left pane (David's design): the items, Sends, Emergency access
let tab = "items";
let sends = null;
let sendPicked = null;
let sendEditing = null;
let emergency = null;
// what an entry or a Send being typed was when it was opened: a change from it is unsaved
let editBase = null;
let sendBase = null;
// unfinished entries kept over a lock (draft.js, draft.rs): the ones read back and not open, newest first; the write
// that is waiting; and whether they were read yet since the unlock
let drafts = [];
let draftTimer = 0;
let draftsRead = false;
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
const startEditing = (r, name) => { editing = r; editBase = snap(r); editName = name ?? r.id ?? newName(); editWrote = false; };
const startSend = (x) => { sendEditing = x; sendBase = snap(x); };
// the one place an edit ends: what was typed and what it is compared with are let go together
function endEdit(which = "both", locking = false) {
  if (which !== "send") {
    // saved, discarded or trashed: the draft this edit wrote or opened goes (no other); at a lock it stays
    if (editing && editWrote && !locking) dropDraft(editName);
    editing = null; editBase = null; editName = null; editWrote = false;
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
  data = null; kind = "all"; picked = null; shown = new Set(); tab = "items";
  sends = null; sendPicked = null; emergency = null;
  drafts = []; draftsRead = false;
  endEdit("both", true);
}

const KINDS = [
  { key: "all", label: "All items", test: () => true },
  { key: "login", label: "Logins", test: (r) => r.type === 1 },
  { key: "card", label: "Cards", test: (r) => r.type === 3 },
  { key: "note", label: "Notes", test: (r) => r.type === 2 },
  { key: "identity", label: "Identities", test: (r) => r.type === 4 },
  { key: "passkey", label: "Passkeys", test: (r) => (r.login?.fido2Credentials ?? []).length > 0 },
];
const TYPE_WORD = { 1: "Login", 2: "Note", 3: "Card", 4: "Identity", 5: "SSH key" };
const TILES = ["#1D4470", "#1D5C42", "#8F3215", "#6B4510", "#2E6F8E", "#5B3E96", "#16304F"];
const tileColour = (name) => TILES[[...(name || "?")].reduce((a, c) => a + c.charCodeAt(0), 0) % TILES.length];
const tile = (r, big) => el("span", { className: `pw-tile${big ? " big" : ""}`, style: `background:${tileColour(r.name)}`, text: (r.name || "?").slice(0, 1).toUpperCase(), ariaHidden: "true" });

// ---- TOTP (RFC 6238), shown live: the key never leaves the page's memory ----
function base32(s) {
  const a = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
  const clean = s.replace(/[\s=-]/g, "").toUpperCase();
  let bits = 0, value = 0;
  const out = [];
  for (const c of clean) {
    const v = a.indexOf(c);
    if (v < 0) return null;
    value = (value << 5) | v;
    bits += 5;
    if (bits >= 8) { out.push((value >>> (bits - 8)) & 255); bits -= 8; }
  }
  return new Uint8Array(out);
}

function totpParams(t) {
  if (!t) return null;
  if (t.startsWith("otpauth://")) {
    const u = new URL(t);
    return { secret: u.searchParams.get("secret") ?? "", digits: Number(u.searchParams.get("digits") ?? 6), period: Number(u.searchParams.get("period") ?? 30) };
  }
  return { secret: t, digits: 6, period: 30 };
}

async function totp(t, now = Date.now()) {
  const p = totpParams(t);
  const key = p && base32(p.secret);
  if (!key?.length) return null;
  const counter = Math.floor(now / 1000 / p.period);
  const msg = new ArrayBuffer(8);
  new DataView(msg).setUint32(4, counter);
  new DataView(msg).setUint32(0, Math.floor(counter / 2 ** 32));
  const k = await crypto.subtle.importKey("raw", key, { name: "HMAC", hash: "SHA-1" }, false, ["sign"]);
  const h = new Uint8Array(await crypto.subtle.sign("HMAC", k, msg));
  const o = h[h.length - 1] & 15;
  const n = ((h[o] & 127) << 24 | h[o + 1] << 16 | h[o + 2] << 8 | h[o + 3]) % 10 ** p.digits;
  return { code: String(n).padStart(p.digits, "0"), left: p.period - (Math.floor(now / 1000) % p.period), period: p.period };
}

// a password's strength in a word, by its length and kinds of characters
function strength(pw) {
  if (!pw) return null;
  const sets = [/[a-z]/, /[A-Z]/, /\d/, /[^A-Za-z0-9]/].filter((r) => r.test(pw)).length;
  const score = pw.length * (sets + 1);
  return score >= 80 ? ["Strong", "green"] : score >= 40 ? ["Fair", "amber"] : ["Weak", "red"];
}

function generate(length = 20) {
  const a = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%^&*-_=+";
  const r = crypto.getRandomValues(new Uint32Array(length));
  return [...r].map((x) => a[x % a.length]).join("");
}

async function copy(text, what) {
  try { await navigator.clipboard.writeText(text); toast(`${what} copied`); }
  catch { toast(`${what} could not be copied`, "error"); }
}

const pill = (label, onclick) => el("button", { type: "button", className: "pw-pill", text: label, onclick });

// one field: its label over its value, its actions to the right
function field(label, value, ...actions) {
  return el("div", { className: "pw-field" },
    el("div", { className: "pw-fv" }, el("span", { className: "pw-label", text: label }), value),
    el("div", { className: "pw-acts" }, ...actions.filter(Boolean)));
}

// ---- the frame: navigation left, the view right (one place to reshape) ----
function frame(nav, view) {
  return el("div", { className: "pw-page" }, el("aside", { className: "pw-nav" }, ...nav), el("section", { className: "pw-view" }, view));
}

// every item the member can see: their own, and those of folders shared with them
const everyItem = () => [...(data?.items ?? []), ...(data?.shared ?? []).flatMap((f) => f.items.map((r) => ({ ...r, editable: f.write, _shared: { folder: f.id, name: f.name, account: f.account, write: f.write } })))];

const tabs = (page) => el("div", { className: "pw-tabs", role: "tablist" }, ...[["items", "Items"], ["sends", "Sends"], ["emergency", "Emergency"]].map(([k, label]) =>
  el("button", { type: "button", role: "tab", className: `pw-tab${tab === k ? " on" : ""}`, ariaSelected: String(tab === k), text: label,
    onclick: async () => { if (!(await settleEdits())) return; tab = k; endEdit(); redraw(page); try { if (k === "sends") sends = await ask({ do: "sends" }); if (k === "emergency") emergency = await ask({ do: "emergency" }); } catch (e) { fail(e); } redraw(page); } })));

function navPane(page) {
  if (tab === "sends") return sendsNav(page);
  if (tab === "emergency") return [tabs(page), el("div", { className: "pw-list" }), el("button", { type: "button", className: "pw-settings link", text: "Passwords settings", onclick: () => go("passwordsSettings") })];
  const items = everyItem().filter((r) => !r.deletedDate);
  const counts = Object.fromEntries(KINDS.map((k) => [k.key, items.filter(k.test).length]));
  const picker = el("div", { className: "pw-kinds", role: "tablist" }, ...KINDS.filter((k) => k.key === "all" || counts[k.key]).map((k) =>
    el("button", { type: "button", role: "tab", className: `pw-kind${kind === k.key ? " on" : ""}`, ariaSelected: String(kind === k.key),
      text: k.key === "all" ? `${k.label} · ${counts.all}` : k.label, onclick: () => { kind = k.key; redraw(page); } })));
  const add = el("c-button", { label: "New item", size: "small", onclick: async () => { if (!(await settleEdits())) return; startEditing({ type: 1, name: "", login: { username: "", password: "", uris: [] } }); picked = null; redraw(page); } });
  const list = el("div", { className: "pw-list" });
  const shownItems = items.filter(KINDS.find((k) => k.key === kind).test).sort((a, b) => a.name.localeCompare(b.name));
  if (!data) list.append(el("div", { className: "empty", text: "" }));
  else if (!shownItems.length) list.append(el("div", { className: "empty", text: items.length ? "None here" : "No passwords yet" }));
  for (const d of drafts) {
    list.append(el("button", { type: "button", className: "pw-row pw-unfinished", onclick: async () => { if (!(await settleEdits())) return; openDraft(d); redraw(page); } }, // a row like the entries' rows below
      tile(d.item),
      el("span", { className: "pw-rt" }, el("span", { className: "pw-rn", text: d.item.name || "New item" }), el("span", { className: "pw-ru", text: "Not saved yet" })),
      el("c-badge", { text: "Unfinished", tone: "amber" })));
  }
  for (const r of shownItems) {
    const row = el("button", { type: "button", className: `pw-row${picked === r.id && !editing ? " on" : ""}`, onclick: async () => { if (!(await settleEdits())) return; picked = r.id; endEdit("item"); shown = new Set(); redraw(page); } },
      tile(r),
      el("span", { className: "pw-rt" }, el("span", { className: "pw-rn", text: r.name }), el("span", { className: "pw-ru", text: [r._shared ? `Shared · ${r._shared.name}` : null, r.login?.username || TYPE_WORD[r.type] || ""].filter(Boolean).join(" · ") })));
    if (!r.editable) row.append(el("c-badge", { text: "Conflict", tone: "amber" }));
    list.append(row);
  }
  const settings = el("button", { type: "button", className: "pw-settings link", text: "Passwords settings", onclick: () => go("passwordsSettings") });
  return [tabs(page), el("div", { className: "pw-head" }, picker, add), list, settings];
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
    const got = await ask({ do: "attachmentGet", id: r.id, attachment: att.id });
    const bin = Uint8Array.from(atob(got.data), (c) => c.charCodeAt(0));
    const url = URL.createObjectURL(new Blob([bin], { type: "application/octet-stream" }));
    const a = el("a", { href: url, download: got.name });
    document.body.append(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 10000);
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
        el("c-button", { label: "Save", onclick: () => end("save") }),
        el("c-button", { label: "Discard", variant: "secondary", onclick: () => end("discard") }),
        el("c-button", { label: "Keep editing", variant: "secondary", onclick: () => end("keep") })),
      onclose: () => end("keep") });
  });
  return asking;
}

// before what is typed would be lost: true when it may go on (saved, discarded, or nothing to lose)
export async function settleEdits() {
  const what = dirtyItem() ? "entry" : dirtySend() ? "Send" : null;
  if (!what) return true;
  const answer = await question(what);
  if (answer === "keep") return false;
  if (answer === "discard") {
    endEdit(what === "entry" ? "item" : "send");
    redraw(here());
  } else if (!(await (what === "entry" ? saveEntry(here(), editing) : saveSend(here(), sendEditing)))) return false;
  return settleEdits();
}

// the lock, or Passwords closing by itself: it cannot ask, so what was typed is dropped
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
  ask({ do: "draftKeep", name: editName, item: plain }).catch(() => {}); // locked meanwhile: what was kept before is what stays
}
// the draft of this name is removed (the entry it belongs to is saved, discarded or trashed)
function dropDraft(name) {
  clearTimeout(draftTimer);
  draftTimer = 0;
  if (name === editName) editWrote = false;
  ask({ do: "draftDrop", name }).catch(() => {}); // locked: it stays, and comes back as an Unfinished row where it can be discarded
}
// after an unlock: what was typed is back where it was, with "Not saved yet"; more than one is listed as Unfinished
async function readDrafts(page) {
  let found;
  try { found = (await ask({ do: "draftRead" })).drafts ?? []; } catch { return; }
  const list = reconcile(found, everyItem());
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
    saved = _shared ? await ask({ do: "sharedSave", folder: _shared.folder, item: plain }) : await ask({ do: "save", item: plain, revisionDate: plain.revisionDate ?? null });
  } catch (e) { fail(e); return false; }
  picked = saved.id;
  if (editing === r && snap(r) !== snap(sent)) {
    // typed while it saved: the editor goes on from what was saved; the draft it had is the saved one's, a new one follows
    dropDraft(editName);
    r.id = saved.id;
    delete r._was; delete r._gone;
    r.revisionDate = saved.revisionDate ?? r.revisionDate;
    editBase = snap({ ...sent, id: r.id, revisionDate: r.revisionDate });
  } else if (editing === r) endEdit("item");
  toast("Saved");
  try { await load(page); } catch (e) { fail(e); }
  return true;
}

// a Send's password is a secret field: it is only taken, straight into the call, never read into the
// screen's state. The state knows only that one was typed (and, once the screen was left, lost)
function sendPassword(x) {
  const f = el("c-field", { id: "send-password", label: "", type: "password", placeholder: x._lostPw ? "Type the password again: it is not kept when you leave" : "Asked for when it is opened (optional)" });
  f.addEventListener("input", () => { x._typedPw = true; x._lostPw = false; });
  return f;
}

function saveSend(page, x) {
  return (saving.send ??= doSaveSend(page, x).finally(() => { saving.send = null; }));
}

async function doSaveSend(page, x) {
  if (!x.name.trim() || !x.text.trim()) { toast("Give it a name and a text", "error"); return false; }
  // the screen was left after a password was typed: it is gone, and a Send meant to have one is not saved without it
  if ((x._lostPw || x._typedPw) && !document.getElementById("send-password")) { toast("Open Passwords to save this Send: its password has to be typed again", "error"); return false; }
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

// ---- the item ----
function detail(page, r) {
  const login = r.login ?? {};
  const pw = login.password ?? "";
  const reveal = shown.has("pw");
  const s = strength(pw);
  const rows = [];
  if (login.username) rows.push(field("username", el("span", { className: "pw-value", text: login.username }), pill("Copy", () => copy(login.username, "Username"))));
  if (pw) rows.push(field("password",
    el("span", { className: "pw-value mono", text: reveal ? pw : "•".repeat(Math.min(pw.length, 16)) }, s ? el("c-badge", { text: s[0], tone: s[1] }) : null),
    pill(reveal ? "Hide" : "Reveal", () => { reveal ? shown.delete("pw") : shown.add("pw"); redraw(page); }),
    pill("Copy", () => copy(pw, "Password"))));
  if (login.totp) {
    const code = el("span", { className: "pw-value mono pw-totp", text: "······" });
    const ring = el("span", { className: "pw-ring" });
    const tick = async () => {
      if (!code.isConnected) return;
      const t = await totp(login.totp).catch(() => null);
      if (!t) { code.textContent = "Not a valid key"; return; }
      code.textContent = `${t.code.slice(0, 3)} ${t.code.slice(3)}`;
      ring.style.setProperty("--p", `${(t.left / t.period) * 100}%`);
      setTimeout(tick, 1000);
    };
    // the first read waits for the code to be on the page: the item is built before it is drawn
    let tries = 0;
    const begin = () => { if (code.isConnected) tick(); else if (++tries < 120) requestAnimationFrame(begin); };
    begin();
    rows.push(field("one-time password", el("span", { className: "pw-otp" }, code, ring), pill("Copy", () => copy(code.textContent.replace(" ", ""), "Code"))));
  }
  for (const p of login.fido2Credentials ?? []) rows.push(field("passkey", el("span", { className: "pw-value", text: `Saved on this item · ${p.rpId ?? ""}` })));
  if (r.type === 3 && r.card) {
    if (r.card.number) rows.push(field("number", el("span", { className: "pw-value mono", text: shown.has("cn") ? r.card.number : `•••• ${r.card.number.slice(-4)}` }), pill(shown.has("cn") ? "Hide" : "Reveal", () => { shown.has("cn") ? shown.delete("cn") : shown.add("cn"); redraw(page); }), pill("Copy", () => copy(r.card.number, "Number"))));
    if (r.card.expMonth || r.card.expYear) rows.push(field("expires", el("span", { className: "pw-value", text: `${r.card.expMonth ?? ""}/${r.card.expYear ?? ""}` })));
    if (r.card.code) rows.push(field("security code", el("span", { className: "pw-value mono", text: shown.has("cc") ? r.card.code : "•••" }), pill(shown.has("cc") ? "Hide" : "Reveal", () => { shown.has("cc") ? shown.delete("cc") : shown.add("cc"); redraw(page); })));
  }
  const more = [];
  for (const u of login.uris ?? []) {
    if (u.uri) more.push(field("website", el("span", { className: "pw-value", text: u.uri }), /^https?:\/\//.test(u.uri) ? pill("Open", () => ask({ do: "openSite", url: u.uri }).catch(fail)) : null));
  }
  if (r.notes) more.push(field("notes", el("span", { className: "pw-value pw-notes", text: r.notes })));
  for (const f of r.fields ?? []) if (f.name) more.push(field(f.name, el("span", { className: "pw-value", text: f.type === 1 ? "••••••" : f.value ?? "" }), pill("Copy", () => copy(f.value ?? "", f.name))));
  for (const att of r.commontyAttachments ?? []) {
    more.push(field("attachment", el("span", { className: "pw-value", text: `${att.fileName} · ${sizeWords(att.size)}` }),
      pill("Save", () => saveAttachment(r, att)),
      r.editable && !r._shared ? pill("Remove", async () => { try { await ask({ do: "attachmentDelete", id: r.id, attachment: att.id }); await load(page); toast("Removed"); } catch (e) { fail(e); } }) : null));
  }
  const attach = r.editable && !r._shared ? el("label", { className: "pw-pill pw-attach" }, "Attach a file",
    el("input", { type: "file", hidden: true, onchange: async (e) => {
      const f = e.target.files?.[0];
      if (!f) return;
      if (f.size > 50 * 1024 * 1024) { toast("Files are at most 50 MB", "error"); return; }
      try { await ask({ do: "attachmentAdd", id: r.id, name: f.name, data: await fileB64(f) }); await load(page); toast("Attached"); } catch (err) { fail(err); }
    } })) : null;
  const folder = r._shared ? `Shared by ${r._shared.account}${r._shared.write ? "" : " · view only"}` : data.folders.find((f) => f.id === r.folderId)?.name;
  const edited = r.revisionDate ? new Date(r.revisionDate).toLocaleDateString(undefined, { day: "numeric", month: "short" }) : "";
  const history = (login.passwordHistory ?? r.passwordHistory ?? []).length;
  return el("div", { className: "pw-item" },
    el("div", { className: "pw-ihead" }, tile(r, true),
      el("div", { className: "pw-it" }, el("h1", { text: r.name }), el("span", { className: "pw-sub", text: [TYPE_WORD[r.type], folder].filter(Boolean).join(" · ") })),
      attach,
      r.editable ? el("c-button", { label: "Edit", size: "small", onclick: () => { const d = drafts.find((x) => x.item.id === r.id); if (d) openDraft(d); else startEditing(structuredClone(r)); redraw(page); } }) : null),
    rows.length ? el("div", { className: "card pw-card" }, ...rows) : null,
    more.length ? el("div", { className: "card pw-card" }, ...more) : null,
    el("div", { className: "pw-foot" }, edited ? `Edited ${edited}` : "", history ? ` · ${history} older password${history > 1 ? "s" : ""}` : ""));
}

// ---- new and edit: the same field cards, with inputs ----
function editor(page, r) {
  const login = (r.login ??= { username: "", password: "", uris: [] });
  const input = (value, onput, opts = {}) => el("input", { className: `pw-input${opts.mono ? " mono" : ""}`, value: value ?? "", placeholder: opts.placeholder ?? "", type: "text", autocomplete: "off", spellcheck: false, oninput: (e) => onput(e.target.value) });
  const name = input(r.name, (v) => { r.name = v; }, { placeholder: "Name" });
  name.classList.add("pw-name-input");
  const pwInput = input(login.password, (v) => { login.password = v; tag.replaceChildren(...badge(v)); }, { mono: true });
  const badge = (v) => { const s = strength(v); return s ? [el("c-badge", { text: s[0], tone: s[1] })] : []; };
  const tag = el("span", {}, ...badge(login.password));
  const uri = (login.uris ??= [])[0]?.uri ?? "";
  const folders = r._shared ? el("span", { className: "pw-value", text: `Shared · ${r._shared.name}` }) : el("select", { className: "pw-input", onchange: (e) => { r.folderId = e.target.value || null; } },
    el("option", { value: "", text: "None", selected: !r.folderId }), ...data.folders.map((f) => el("option", { value: f.id, text: f.name, selected: r.folderId === f.id })));
  const card1 = el("div", { className: "card pw-card" },
    field("username", input(login.username, (v) => { login.username = v; })),
    field("password", el("span", { className: "pw-inrow" }, pwInput, tag), pill("New", () => { login.password = generate(); pwInput.value = login.password; tag.replaceChildren(...badge(login.password)); })),
    field("one-time password key", input(login.totp, (v) => { login.totp = v || null; }, { mono: true })),
    field("website", input(uri, (v) => { login.uris = v ? [{ uri: v, match: null }] : []; }, { placeholder: "https://" })));
  const notes = el("textarea", { className: "pw-input pw-textarea", value: r.notes ?? "", oninput: (e) => { r.notes = e.target.value || null; } });
  const card2 = el("div", { className: "card pw-card" }, field("folder", folders), field("notes", notes));
  const save = () => saveEntry(page, r);
  const trash = r.id ? el("c-row", { icon: "trash", title: r._shared ? "Delete from the shared folder" : "Move to Trash", action: r._shared ? "Delete" : "Move to Trash", danger: true, confirm: r._shared ? "Delete it for everyone the folder is shared with?" : "Move to Trash?" }) : null;
  if (trash) trash.onaction = async () => {
    try { if (r._shared) await ask({ do: "sharedDelete", folder: r._shared.folder, id: r.id }); else await ask({ do: "trash", id: r.id, on: true }); endEdit("item"); picked = null; await load(page); toast(r._shared ? "Deleted" : "Moved to Trash"); }
    catch (e) { fail(e); }
  };
  const unsaved = el("span", { className: "pw-unsaved", text: "Not saved yet", hidden: !dirtyItem() });
  const typed = () => { tell(invoke, fail); unsaved.hidden = !dirtyItem(); keepDraft(); };
  return el("div", { className: "pw-item", oninput: typed, onchange: typed },
    r._gone ? el("div", { className: "pw-note", text: "This entry was deleted on another device. Saving makes it a new one." }) : null,
    el("div", { className: "pw-ihead" }, tile(r, true), el("div", { className: "pw-it" }, name, unsaved),
      el("c-button", { label: "Cancel", variant: "secondary", size: "small", onclick: async () => { if (!(await settleEdits())) return; endEdit("item"); redraw(page); } }),
      el("c-button", { label: "Save", size: "small", onclick: save })),
    card1, card2, trash ? el("div", { className: "card rows" }, trash) : null);
}

function viewPane(page) {
  if (tab === "sends") return sendsView(page);
  if (tab === "emergency") return emergencyView(page);
  if (editing) return data ? editor(page, editing) : el("div", { className: "empty", text: "" });
  const r = everyItem().find((x) => x.id === picked);
  if (r) return detail(page, r);
  return el("div", { className: "empty", text: "" });
}

function redraw(page) {
  tell(invoke, fail);
  if (!page || (!page.isConnected && page.__drawn)) return;
  page.__drawn = true;
  page.replaceChildren(frame(navPane(page), viewPane(page)));
}

async function load(page) {
  const d = await ask({ do: "items" });
  data = d;
  if (!picked && !editing) picked = [...everyItem()].filter((r) => !r.deletedDate).sort((a, b) => a.name.localeCompare(b.name))[0]?.id ?? null;
  redraw(page);
  await readDrafts(page);
}

// ---- Sends: text shared by a link anyone can open ----
const DAYS = [[1, "1 day"], [2, "2 days"], [7, "7 days"], [14, "14 days"], [30, "30 days"]];

function sendsNav(page) {
  const list = el("div", { className: "pw-list" });
  const add = el("c-button", { label: "New Send", size: "small", onclick: async () => { if (!(await settleEdits())) return; startSend({ name: "", text: "", deleteInDays: 7, maxAccessCount: null, hidden: false }); sendPicked = null; redraw(page); } });
  if (!sends) list.append(el("div", { className: "empty", text: "" }));
  else if (!sends.available) list.append(el("div", { className: "empty", text: "Sends need Commonty's link page, which this device does not have yet" }));
  else if (!sends.sends.length) list.append(el("div", { className: "empty", text: "No Sends yet" }));
  for (const x of sends?.sends ?? []) {
    list.append(el("button", { type: "button", className: `pw-row${sendPicked === x.id && !sendEditing ? " on" : ""}`, onclick: async () => { if (!(await settleEdits())) return; sendPicked = x.id; endEdit("send"); redraw(page); } },
      tile(x),
      el("span", { className: "pw-rt" }, el("span", { className: "pw-rn", text: x.name }), el("span", { className: "pw-ru", text: x.type === 1 ? "File" : "Text" }))));
  }
  return [tabs(page), el("div", { className: "pw-head" }, sends?.available ? add : null), list, el("button", { type: "button", className: "pw-settings link", text: "Passwords settings", onclick: () => go("passwordsSettings") })];
}

function sendsView(page) {
  if (sendEditing) return sendEditor(page, sendEditing);
  const x = sends?.sends.find((y) => y.id === sendPicked);
  if (!x) return el("div", { className: "empty", text: "" });
  const rows = [field("link", el("span", { className: "pw-value mono", text: x.link ?? "" }), pill("Copy", () => copy(x.link, "Link")))];
  if (x.type === 0 && x.text) rows.push(field("text", el("span", { className: "pw-value pw-notes", text: x.text })));
  if (x.type === 1) rows.push(field("file", el("span", { className: "pw-value", text: x.fileName ?? "" })));
  const more = [];
  const day = (iso) => iso ? new Date(iso).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" }) : "";
  more.push(field("deleted on", el("span", { className: "pw-value", text: day(x.deletionDate) })));
  more.push(field("opened", el("span", { className: "pw-value", text: `${x.accessCount ?? 0}${x.maxAccessCount ? ` of ${x.maxAccessCount}` : ""} times` })));
  if (x.hasPassword) more.push(field("password", el("span", { className: "pw-value", text: "Asked for when it is opened" })));
  if (x.notes) more.push(field("notes", el("span", { className: "pw-value pw-notes", text: x.notes })));
  const del = el("c-row", { icon: "trash", title: "Delete", action: "Delete", danger: true, confirm: "Delete this Send? Its link stops working." });
  del.onaction = async () => { try { await ask({ do: "sendDelete", id: x.id }); sendPicked = null; sends = await ask({ do: "sends" }); redraw(page); toast("Deleted"); } catch (e) { fail(e); } };
  return el("div", { className: "pw-item" },
    el("div", { className: "pw-ihead" }, tile(x, true), el("div", { className: "pw-it" }, el("h1", { text: x.name }), el("span", { className: "pw-sub", text: "Send · anyone with the link" })),
      x.type === 0 ? el("c-button", { label: "Edit", size: "small", onclick: () => { startSend({ id: x.id, name: x.name, text: x.text ?? "", notes: x.notes, deleteInDays: 7, maxAccessCount: x.maxAccessCount, hidden: false }); redraw(page); } }) : null),
    el("div", { className: "card pw-card" }, ...rows), el("div", { className: "card pw-card" }, ...more), el("div", { className: "card rows" }, del));
}

function sendEditor(page, x) {
  const input = (value, onput, opts = {}) => el("input", { className: `pw-input${opts.mono ? " mono" : ""}`, value: value ?? "", placeholder: opts.placeholder ?? "", type: opts.type ?? "text", autocomplete: "off", spellcheck: false, oninput: (e) => onput(e.target.value) });
  const text = el("textarea", { className: "pw-input pw-textarea", value: x.text ?? "", oninput: (e) => { x.text = e.target.value; } });
  const days = el("select", { className: "pw-input", onchange: (e) => { x.deleteInDays = Number(e.target.value); } }, ...DAYS.map(([d, w]) => el("option", { value: String(d), text: w, selected: x.deleteInDays === d })));
  const card = el("div", { className: "card pw-card" },
    field("text", text),
    field("deleted after", days),
    field("most opens", input(x.maxAccessCount ?? "", (v) => { x.maxAccessCount = v ? Number(v) : null; }, { placeholder: "No limit", type: "number" })),
    field("password", sendPassword(x)));
  const save = () => saveSend(page, x);
  const name = input(x.name, (v) => { x.name = v; }, { placeholder: "Name" });
  name.classList.add("pw-name-input");
  return el("div", { className: "pw-item", oninput: () => tell(invoke, fail), onchange: () => tell(invoke, fail) },
    el("div", { className: "pw-ihead" }, tile({ name: x.name || "S" }, true), el("div", { className: "pw-it" }, name),
      el("c-button", { label: "Cancel", variant: "secondary", size: "small", onclick: async () => { if (!(await settleEdits())) return; endEdit("send"); redraw(page); } }),
      el("c-button", { label: "Save", size: "small", onclick: save })),
    card, el("p", { className: "meta", text: "The link holds the key after its #, which never reaches a server. Anyone with the whole link can read this until it is deleted." }));
}

// ---- Emergency access: who may ask, and the requests to refuse ----
function emergencyView(page) {
  if (!emergency) return el("div", { className: "empty", text: "" });
  if (!emergency.available) return el("div", { className: "pw-item" }, el("div", { className: "pw-ihead" }, el("div", { className: "pw-it" }, el("h1", { text: "Emergency access" }))),
    el("div", { className: "empty", text: "Emergency access needs the boxes and Commonty's account service, which this device does not reach yet" }));
  const parts = [el("div", { className: "pw-ihead" }, el("div", { className: "pw-it" }, el("h1", { text: "Emergency access" }), el("span", { className: "pw-sub", text: "Someone you trust may see your passwords after a wait you choose, unless you refuse" })))];
  if (emergency.requests.length) {
    parts.push(el("div", { className: "card rows" }, ...emergency.requests.map((q) => {
      const r = el("c-row", { icon: "warn", title: `${q.grantee} asked for emergency access to your passwords`, meta: new Date(q.at).toLocaleString(), action: "Refuse", danger: true });
      r.onaction = async () => { try { await ask({ do: "emergencyRefuse", id: q.grant }); emergency = await ask({ do: "emergency" }); redraw(page); toast("Refused"); } catch (e) { fail(e); } };
      return r;
    })));
  }
  const waitDays = (g) => `${g.waitDays} day${g.waitDays > 1 ? "s" : ""}`;
  parts.push(el("div", { className: "card rows" }, ...(emergency.grants.length ? emergency.grants.map((g) => {
    const r = el("c-row", { icon: "person", title: g.grantee, meta: `May view after a wait of ${waitDays(g)}`, action: "End", danger: true, confirm: `End ${g.grantee}'s access? What they were given of your passwords stops working.` });
    r.onaction = async () => { try { await ask({ do: "emergencyEnd", id: g.id }); emergency = await ask({ do: "emergency" }); redraw(page); toast("Ended"); } catch (e) { fail(e); } };
    return r;
  }) : [el("div", { className: "empty", text: "Nobody has emergency access" })])));
  let who = "";
  let wait = emergency.defaultWait;
  const whoIn = el("input", { className: "pw-input", placeholder: "Their username", autocomplete: "off", spellcheck: false, oninput: (e) => { who = e.target.value.trim(); } });
  const waitIn = el("select", { className: "pw-input", onchange: (e) => { wait = Number(e.target.value); } }, ...[1, 3, 7, 14, 30, 90].map((d) => el("option", { value: String(d), text: `${d} day${d > 1 ? "s" : ""}`, selected: d === wait })));
  parts.push(el("div", { className: "card pw-card" }, field("who", whoIn), field("wait", waitIn),
    el("div", { className: "pw-acts" }, el("c-button", { label: "Give access", size: "small", onclick: async () => {
      if (!who) { toast("Say who", "error"); return; }
      try { await ask({ do: "emergencyGrant", grantee: who, waitDays: wait }); emergency = await ask({ do: "emergency" }); redraw(page); toast("Access given, after the wait"); } catch (e) { fail(e); }
    } }))));
  parts.push(el("p", { className: "meta", text: "They can view and copy, not change. Skipping the wait would take them together with a box and Commonty's account service; neither alone can." }));
  return el("div", { className: "pw-item" }, ...parts);
}

// Passwords closed: Commonty's lock card over the page; Cancel goes Home. Where it was never opened
// on this device the same card sets it up, in one step: the PIN, then the list
function unlockOver(page, first = false) {
  document.querySelector(".locked.over")?.remove();
  const veil = el("div", { className: "locked over", role: "dialog", ariaLabel: first ? "Set up Passwords" : "Unlock Passwords" }, lockCard({
    id: "passwords-open-pin",
    state: first ? "Set up Passwords" : "Passwords",
    action: first ? "Set up" : "Unlock",
    below: [el("button", { type: "button", className: "link", text: "Cancel", onclick: () => { veil.remove(); go("home"); } })],
    unlock: async (pin) => {
      await ask({ do: first ? "start" : "unlock", pin });
      veil.remove();
      await load(page);
    },
  }));
  document.body.append(veil);
}

export const passwords = {
  frame: "app",
  service: "Passwords",
  render() {
    const page = el("div", { className: "pw" });
    redraw(page);
    ask({ do: "status" }).then((s) => {
      // the Bitwarden apps are set up apart, in Passwords' settings, by those who want them
      if (s.open) load(page).then(async () => { if (tab === "sends") { sends = await ask({ do: "sends" }); redraw(page); } }).catch(fail);
      else unlockOver(page, !s.on);
    }).catch(fail);
    return page;
  },
  // another device changed the passwords (the change feed): read again and
  // drawn in place; an item or a Send being edited is left alone
  changed(services) {
    const page = document.querySelector(".pw");
    if (!services.includes("passwords") || !page || !data || editing || sendEditing || tab !== "items") return;
    load(page).catch(fail);
  },
  // going to another screen keeps an entry or a Send being typed (it is asked about when it would be lost:
  // at a lock, a close or a quit, or closing it); everything else is dropped
  leave() { document.querySelector(".locked.over")?.remove(); data = null; shown = new Set(); if (sendEditing?._typedPw) { sendEditing._typedPw = false; sendEditing._lostPw = true; } tab = sendEditing ? "sends" : "items"; if (!sendEditing) sends = null; emergency = null; },
  holds,
  settleEdits,
  drop,
};

export const screens = { passwords, passwordsSettings };
window.addEventListener("commonty-passwords-closed", () => { data = null; drop(); if (document.querySelector(".pw")) go("home"); });
