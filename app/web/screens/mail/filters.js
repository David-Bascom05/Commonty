// What is done with mail as it comes in: the window one filter is made in,
// with the mail here it would take, and their list in Mail's settings.
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { status, invoke, fail, toast } from "../../app.js";
import { newFolder } from "./folders.js";

const ask = (action) => invoke("mail", { action });
const mails = (n) => `${n.toLocaleString("en-US")} ${n === 1 ? "email" : "emails"}`;

// the folders and the person's addresses, as the list has them
async function known() {
  const l = await ask({ do: "list", filter: {}, limit: 1 });
  return { folders: l.folders.map((f) => f.name), addresses: l.addresses };
}

// what a filter asks for, and what it does, in words
const asks = (r) => [r.from && `From ${r.from}`, r.to && `To ${r.to}`, r.subject && `Subject has “${r.subject}”`, r.words && `Has “${r.words}”`, r.file && "Has a file"].filter(Boolean);
const does = (r) => [r.trash ? "Trash" : r.folder ? `Move to ${r.folder.replaceAll("/", " / ")}` : r.archive && "Archive", r.label && `Label ${r.label}`, r.read && "Mark read", r.notSpam && "Never in Spam"].filter(Boolean).join(", ");

// the window for one: `kept` { id, … } is changed, `from` begins a new one.
// `done(back)` once it is saved; `back` takes back what was done with the
// mail here, if anything was: null once it has been
export async function filterPopup({ kept = null, from = "", done = () => {} }) {
  let all;
  try { all = await known(); } catch (e) { return fail(e); }
  const was = kept ?? { from };
  const field = (label, value, more = {}) => el("c-field", { label, value: value ?? "", maxlength: 200, oninput: () => soon(), ...more });
  const sender = field("From", was.from, { placeholder: "A name, an address or @example.org" });
  const subject = field("Subject has", was.subject);
  const words = field("Has the words", was.words);
  const full = (a) => (a.includes("@") ? a : `${a}@${status.mailDomain ?? "commonty.org"}`);
  const own = [...new Set([...all.addresses, was.to].filter(Boolean))];
  const to = el("c-select", { label: "To", value: was.to ?? "", options: [{ value: "", label: "Any of my addresses" }, ...own.map((a) => ({ value: a, label: full(a) }))], onchange: () => soon() });
  const file = el("c-check", { label: "Has a file", checked: Boolean(was.file), onchange: () => soon() });

  // where it goes: one place
  let place = was.trash ? "trash" : was.folder ? `f:${was.folder}` : was.archive ? "archive" : "";
  const where = el("c-select", { label: "Put it in", value: place, options: [], onchange: (e) => {
    if (e.detail !== "+") { place = e.detail; return; }
    where.value = place; // until there is one
    newFolder(null, (name) => { all.folders = [...all.folders, name].sort(); place = `f:${name}`; places(); });
  } });
  const places = () => {
    where.options = [{ value: "", label: "The inbox" }, { value: "archive", label: "The archive" }, { value: "trash", label: "The Trash" },
      { title: "Folders", options: [...all.folders.map((f) => ({ value: `f:${f}`, label: f.replaceAll("/", " / ") })), { value: "+", label: "New folder…" }] }];
    where.value = place;
  };
  places();
  const label = el("c-field", { label: "Label", value: was.label ?? "", maxlength: 40, placeholder: "None" });
  const read = el("c-check", { label: "Mark read", checked: Boolean(was.read) });
  const notSpam = el("c-check", { label: "Never in Spam", checked: Boolean(was.notSpam), onchange: () => soon() });

  const now = () => ({ from: sender.value.trim() || null, to: to.value || null, subject: subject.value.trim() || null, words: words.value.trim() || null, file: file.checked,
    folder: place.startsWith("f:") ? place.slice(2) : null, archive: place === "archive", trash: place === "trash", label: label.value.trim() || null, read: read.checked, notSpam: notSpam.checked });

  // the mail here it takes, as it is typed
  // (it stands beside Save: under the mail it is about, it was out of sight)
  const found = el("div", { className: "filter-found", ariaLive: "polite" }), here = el("c-check", { className: "filter-here", label: "Also for the mail already here", hidden: true });
  let turn = 0, wait = 0;
  const soon = () => { clearTimeout(wait); wait = setTimeout(look, 250); };
  async function look() {
    const mine = ++turn, rule = now();
    if (!asks(rule).length) { found.replaceChildren(); here.hidden = true; return; }
    let l;
    // (a folder or a label not right yet is said when it is saved)
    try { l = await ask({ do: "ruleLook", rule: { ...rule, folder: null, label: null } }); }
    catch (e) { console.error("mail: which mail a filter takes", e); l = null; }
    if (mine !== turn) return;
    here.hidden = !l?.count;
    if (!l) { found.replaceChildren(); return; }
    const more = l.unsure ? `. ${mails(l.unsure)} not on this device may match too` : "";
    found.replaceChildren(el("div", { className: "filter-count", text: `${l.count ? `${mails(l.count)} here ${l.count === 1 ? "matches" : "match"}` : "No email here matches"}${more}` }),
      ...l.entries.map((e) => el("div", { className: "filter-hit" }, el("span", { className: "by", text: e.spoofed ? e.fromAddress : e.from || e.fromAddress || "unknown sender" }), el("span", { className: "what", text: e.subject || "(no subject)" }))));
  }

  const save = el("c-button", { label: "Save", onclick: () => form.requestSubmit() });
  const form = el("form", { className: "filter-form", onsubmit: async (e) => {
    e.preventDefault();
    const rule = now(), too = !here.hidden && here.checked;
    if (!asks(rule).length) return sender.focus();
    if (!does(rule)) return where.focus();
    save.busy = true;
    try {
      await ask({ do: "ruleSave", id: kept?.id ?? null, rule });
      const { count: n, run } = too ? await ask({ do: "ruleRun", rule }) : { count: 0 };
      p.close();
      // what it did with the mail here is taken back, the filter stays
      const back = async () => {
        shut?.then((f) => f?.());
        try { await ask({ do: "ruleUndo", run }); toast("The mail is back as it was, the filter is kept"); } catch (why) { fail(why); }
        done(null);
      };
      const shut = n ? toast(`Filter saved, done with ${mails(n)}`, "", back) : toast("Filter saved");
      done(n ? back : undefined);
    } catch (why) { fail(why); } finally { save.busy = false; }
  } },
  el("div", { className: "filter-part" }, el("h3", { text: "Mail that comes in" }), sender, to, subject, words, file),
  el("div", { className: "filter-part" }, el("h3", { text: "What is done with it" }), where, label, read, notSpam, found),
  // Enter in a field saves
  el("c-button", { type: "submit", label: "Save", hidden: true }));
  const p = popup({ title: kept ? "Filter" : "New filter", body: form, foot: [here, el("c-button", { variant: "quiet", label: "Cancel", onclick: () => p.close() }), save], onclose: () => { clearTimeout(wait); turn = -1; } });
  (from ? where : sender).focus();
  look();
}

// a sender as a filter names them; nothing for one nobody vouches for
export const senderOf = (e) => (e.member ? e.from : e.fromAddress) || "";

// in Mail's settings
export async function filterRows(again) {
  const rows = (await ask({ do: "rules" })).map((r) => {
    const { id, ...rule } = r, [first, ...more] = asks(r), then = does(r) || "Its folder is deleted";
    const remove = async () => {
      try {
        await ask({ do: "ruleRemove", id });
        again();
        toast("Filter deleted", "", async () => { try { await ask({ do: "ruleSave", id, rule }); } catch (e) { fail(e); } again(); });
      } catch (e) { fail(e); }
    };
    return el("c-row", { icon: "filter", title: first, meta: more.length ? `${more.join(", ")}: ${then}` : then, action: "Change", onaction: () => filterPopup({ kept: r, done: again }),
      action2: "Delete", onaction2: remove });
  });
  return [...rows, el("c-row", { icon: "plus", title: rows.length ? "Another filter" : "No filters yet", action: "New filter", onaction: () => filterPopup({ done: again }) })];
}
