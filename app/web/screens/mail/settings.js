// Mail's own settings page (docs/design/email.md), opened from Mail's menu and from
// Manage addresses under its folders: the member's addresses, the username and its
// aliases, each on or off, what is done with mail as it comes in, old mail out of files or another mailbox, what the messages opened on this device
// take, and letting them go.
"use strict";

import { el } from "../../kit/dom.js";
import { copyText } from "../../kit/failure.js";
import { popup } from "../../kit/popup.js";
import { invoke, fail, size, status, toast, when } from "../../app.js";
import { appSettings, block, section, toggle } from "../appsettings.js";
import { filterRows } from "./filters.js";
import { groupRows } from "./groups.js";
import { holidaySection } from "./holiday.js";

const ask = (action) => invoke("mail", { action });

const opened = async () => {
  const clear = el("c-button", { label: "Clear", size: "small", variant: "secondary", onclick: async () => {
    clear.disabled = true;
    try {
      await ask({ do: "clearOpened" });
      await say();
      toast("Opened emails cleared from this device");
    } catch (e) { fail(e); clear.disabled = false; }
  } });
  const row = el("c-row", { icon: "mail", title: "Opened emails", end: clear });
  const say = async () => {
    const has = (await ask({ do: "openedSize" })).size;
    row.meta = has ? `${size(has)}, to read without a connection` : "None on this device";
    clear.disabled = !has;
  };
  await say();
  return row;
};

const count = (n) => n.toLocaleString("en-US");

// where the other mailbox is, and its password: let go once it has let this in
function mailboxPopup(begun) {
  const typed = () => { password.error = null; };
  const address = el("c-field", { label: "Email address there", type: "email", autocomplete: "email", maxlength: 254, required: true, oninput: typed });
  const password = el("c-field", { label: "App password", line: "Made in that account's settings, mostly under Security", type: "password", maxlength: 500, required: true, oninput: typed });
  const server = el("c-field", { label: "IMAP server (optional)", placeholder: "Found from the address", maxlength: 253, oninput: typed });
  let open = true;
  const go = el("c-button", { label: "Bring in", onclick: () => form.requestSubmit() });
  const form = el("form", { className: "mailbox-form", onsubmit: async (e) => {
    e.preventDefault();
    if (go.busy || !address.value.trim() || !password.value) return;
    go.busy = true;
    try {
      let s = await ask({ do: "bringFrom", address: address.value, password: password.value, server: server.value.trim() || null });
      while (open && s.connecting) {
        await new Promise((r) => setTimeout(r, 300));
        s = await ask({ do: "oldState" });
      }
      if (!open) return;
      if (s.error && !s.new) { password.error = s.error; return; }
      p.close();
      begun(s);
    } catch (why) { password.error = why; } finally { go.busy = false; }
  } },
  address, password, server,
  // Enter in a field begins
  el("c-button", { type: "submit", label: "Bring in", hidden: true }));
  const p = popup({ title: "Another mailbox", body: form, foot: [el("c-button", { variant: "quiet", label: "Cancel", onclick: () => { if (go.busy) ask({ do: "stopOld" }).catch(fail); p.close(); } }), go], onclose: () => { open = false; password.value = ""; } });
  address.focus();
}

// old mail, out of another mailbox, and on a computer out of files (a phone's
// picker holds a file whole in memory): begun here, and going on behind the
// window
async function oldMail() {
  const box = el("c-row", { icon: "mail", title: "Another mailbox" });
  const files = /Android/.test(navigator.userAgent) ? null : el("c-row", { icon: "folder", title: "Files" });
  const states = async (ask) => { try { draw(await ask); } catch (e) { fail(e); } };
  const stop = () => states(ask({ do: "stopOld" }).then(() => ask({ do: "oldState" })));
  let timer = 0;
  const draw = (s) => {
    const came = [s.new && `${count(s.new)} added`, s.had && `${count(s.had)} here already`, s.leftOut && `${count(s.leftOut)} from Spam, Trash and Drafts left out`, s.notRead && `${count(s.notRead)} not readable`].filter(Boolean).join(", ");
    const how = s.running ? `${s.noRoom ? "Waiting for room on this device" : s.connecting ? "Connecting" : `${s.percent}% read`}${came ? `, ${came}` : ""}`
      : s.error ? `${s.error}${came ? `. ${came}` : ""}`
      : came ? `${s.stopped ? "Stopped" : "Done"}: ${came}`
      : s.from ? "Done: no email there" : "";
    for (const [row, mine, label, begin, says] of [[box, Boolean(s.from), "Connect", () => mailboxPopup(draw), "Gmail, or any other with IMAP"], [files, !s.from, "Choose files", () => states(ask({ do: "bringOld" })), "From Google Takeout, or any .mbox file"]]) {
      if (!row) continue;
      row.action = s.running ? (mine ? "Stop" : null) : label;
      row.onaction = s.running ? stop : begin;
      row.meta = (mine && how && (s.from ? `${s.from}: ${how}` : how)) || says;
    }
    clearTimeout(timer);
    if (s.running) timer = setTimeout(async () => { if (box.isConnected) await states(ask({ do: "oldState" })); }, 1000);
  };
  draw(await ask({ do: "oldState" }));
  return [box, files].filter(Boolean);
}

const inLine = (text) => text.split("\n").map((l) => l.trim()).filter(Boolean).join(", ");
function signaturePopup(text, done) {
  const words = el("c-field", { label: "Signature", lines: 5, maxlength: 2000, value: text });
  const save = el("c-button", { label: "Save", onclick: async () => {
    save.busy = true;
    try { await ask({ do: "signatureSave", text: words.value }); p.close(); done(); } catch (e) { fail(e); } finally { save.busy = false; }
  } });
  const p = popup({ title: "Signature", className: "small", body: words, foot: [el("c-button", { variant: "quiet", label: "Cancel", onclick: () => p.close() }), save] });
  words.focus();
}
// and what was written on two devices at once: the later one stands, the
// others are here until they are taken or deleted
async function signature() {
  const part = section("Signature");
  const does = (action, label, variant) => el("c-button", { label, size: "small", variant, onclick: () => ask(action).then(draw).catch(fail) });
  const draw = async () => {
    try {
      const s = await ask({ do: "signature" });
      part.lastChild.replaceChildren(
        el("c-row", { icon: "pen", title: s.text ? "Under new emails" : "No signature", meta: inLine(s.text), action: s.text ? "Edit" : "Write", onaction: () => signaturePopup(s.text, draw) }),
        ...s.copies.map((c) => el("c-row", { icon: "copy", title: `From another device, ${when(c.at)}`, meta: inLine(c.text),
          end: el("span", { className: "two-acts" }, does({ do: "signatureSave", text: c.text }, "Use", "secondary"), does({ do: "signatureDrop", text: c.text }, "Delete", "quiet")) })));
    } catch (e) { part.lastChild.replaceChildren(el("c-notice", { tone: "warn", failure: e })); }
  };
  await draw();
  return part;
}

const full = (name) => `${name}@${status.mailDomain}`;
// for the form of a shop
const copies = async (address) => toast(await copyText(address) ? "Address copied" : "Not copied", "");
const turn = async (name, on) => {
  try { await ask({ do: "switchAlias", name, on }); toast(on ? "Address on" : "Address off"); return on; }
  catch (e) { fail(e); return !on; }
};
// a new address: what is typed and four letters of its own, so that nobody guesses it
function makeForm(made) {
  const suffix = Array.from(crypto.getRandomValues(new Uint8Array(4)), (b) => "abcdefghjkmnpqrstvwxyz23456789"[b % 30]).join("");
  const problem = el("c-notice", { tone: "warn", hidden: true });
  const name = el("c-field", { id: "alias-name", label: "New address", placeholder: "shopping" });
  const make = el("form", { className: "addr-form", noValidate: true },
    name, el("span", { className: "suffix", text: `.${full(suffix)}` }), el("c-button", { label: "Make address", type: "submit" }), problem);
  make.addEventListener("submit", async (e) => {
    e.preventDefault();
    problem.hidden = true;
    const prefix = name.value.trim().toLowerCase();
    if (!/^[a-z0-9][a-z0-9-]{0,30}$/u.test(prefix)) { problem.text = "Letters, numbers and hyphens."; problem.hidden = false; return; }
    try {
      await ask({ do: "makeAlias", name: `${prefix}.${suffix}` });
      const address = full(`${prefix}.${suffix}`);
      toast(`${address} made`, "", [["Copy", () => copies(address)]]);
      make.replaceWith(makeForm(made));
      made();
    } catch (err) { problem.failure = err; problem.hidden = false; }
  });
  return make;
}
// the server is asked for them: with no connection the rest of the page stands
function addresses() {
  const part = section("Your addresses"), rows = part.lastChild;
  const problem = el("c-notice", { tone: "warn", hidden: true });
  const own = () => el("c-row", { icon: "at", title: full(status.username), badge: "Main" });
  const draw = async () => {
    problem.hidden = true;
    try { rows.replaceChildren(own(), ...(await ask({ do: "aliases" })).map((a) => el("c-row", { icon: "at", title: full(a.name), end: el("span", { className: "addr-acts" },
      el("c-iconbutton", { icon: "copy", label: `Copy ${full(a.name)}`, size: "small", onclick: () => copies(full(a.name)) }), toggle(full(a.name), a.on, (on) => turn(a.name, on))) }))); }
    catch (e) { rows.replaceChildren(own()); problem.failure = e; problem.hidden = false; }
  };
  rows.replaceChildren(own(), el("div", { className: "empty", text: "Loading…" }));
  part.append(problem);
  draw();
  return [part, block("New address", el("div", { className: "card" }, makeForm(draw)))];
}

// drawn again by themselves once one is changed
async function drawn(title, rows) {
  const part = section(title);
  const draw = async () => { try { part.lastChild.replaceChildren(...await rows(draw)); } catch (e) { fail(e); } };
  part.lastChild.replaceChildren(...await rows(draw));
  return part;
}

// one part that cannot be read says so in its place, and the others stand
async function stands(title, part) {
  try { return await part(); } catch (e) { return section(title, el("c-notice", { tone: "warn", failure: e })); }
}

export const mailSettings = appSettings({ app: "mail", label: "Mail", load: async () => [...addresses(), ...await Promise.all([
  stands("Filters", () => drawn("Filters", filterRows)),
  stands("Groups", () => drawn("Groups", groupRows)),
  stands("Signature", signature),
  stands("Holiday notice", () => holidaySection(section)),
  stands("Bring in old email", async () => section("Bring in old email", ...await oldMail())),
  stands("On this device", async () => section("On this device", await opened()))])] });

export const screens = { mailSettings };
