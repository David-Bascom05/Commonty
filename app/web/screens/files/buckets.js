// Buckets (docs/design/buckets.md): S3 storage for programs on this computer.
// A bucket is private until made public at a site; a key is made for one bucket and one kind of use, and
// its secret is shown once
"use strict";

import { el, icon } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";
import { invoke, go, fail, when } from "../../app.js";

const ask = (action) => invoke("buckets", { action });

const MAY = [
  { value: "read", label: "Read" },
  { value: "add", label: "Read and add" },
  { value: "change", label: "Read, add and replace" },
  { value: "everything", label: "Everything, delete too" },
];

const may = (actions) => MAY[[3, 4, 5, 6].indexOf(actions.length)]?.label ?? "";

// a key's row: what it may, when it was used, replaced or stopped in one press
export function keyRow(k, done, secret) {
  const used = k.last_used ? `used ${when(k.last_used)}` : "never used";
  const row = el("c-row", { icon: "key", title: k.name, action: "Stop", danger: true, action2: "Replace",
    confirm: `Programs using ${k.name} will stop working.`,
    meta: `${k.bucket ?? ""} · ${may(k.actions)} · ${used} · ends ${when(k.ends, false)}` });
  row.onaction = async () => { try { done(await ask({ do: "stop", id: k.id })); } catch (e) { fail(e); } };
  row.onaction2 = async () => { try { const v = await ask({ do: "replace", id: k.id }); done(v); secret?.(v.made); } catch (e) { fail(e); } };
  return row;
}

function secretCard(address, made) {
  const line = (label, value) => el("div", { className: "bucket-line" }, el("span", { text: label }), el("c-codebox", { value }));
  return el("div", { className: "card-in bucket-made" },
    line("Address", address), line("Access key", made.id), line("Secret, shown only now", made.secret));
}

// private: a site to make it public at. Public: where it is, what the box is
// set up with, and sending changes or taking it back
function publicCard(name, shown, done) {
  const publish = async (host, listing) => {
    try { done(await ask({ do: "publish", name, host, listing })); } catch (e) { fail(e); }
  };
  if (shown) {
    const row = el("c-row", { icon: "globe", title: `https://${shown.host}`, action: "Make private", danger: true,
      action2: "Send changes", confirm: "The site stops serving it. Copies already fetched stay.",
      meta: shown.listing ? "Anyone can fetch every file and list the names" : "Anyone with a file's address can fetch it" });
    row.onaction = async () => { try { done(await ask({ do: "unpublish", name })); } catch (e) { fail(e); } };
    row.onaction2 = () => publish(shown.host, shown.listing);
    return el("div", { className: "card-in" }, row,
      el("div", { className: "bucket-line" }, el("span", { text: "The box's setting" }),
        el("c-codebox", { value: JSON.stringify(shown.setup) })));
  }
  const host = el("c-field", { id: `site-${name}`, label: "Make public at", placeholder: "files.example.org", mono: true });
  const names = el("c-choice", { cols: 2, value: "no", ariaLabel: "Whether names are listed",
    options: [{ value: "no", label: "Names not listed" }, { value: "yes", label: "Names listed" }] });
  let listing = false;
  names.addEventListener("change", (e) => { listing = e.detail === "yes"; });
  return el("form", { className: "card-in", onsubmit: (e) => {
    e.preventDefault();
    const at = host.value.trim();
    confirmPopup({ title: `Make ${name} public?`, yes: "Make public",
      text: `Anyone with the address can fetch every file in it, and copies may stay after it is private again. ${at} is sent the way to read them: check that it is yours.`,
      onyes: () => publish(at, listing) });
  } }, host, names, el("c-button", { label: "Make public", type: "submit", variant: "secondary", size: "small" }));
}

// the questions of keys that ask first; unanswered for a day is a no
function waitingRows(waiting, done) {
  return (waiting ?? []).map((w) => {
    const row = el("c-row", { icon: "key", title: w.what, meta: `${w.key ?? ""} asks`,
      action: "Don't allow", action2: "Allow" });
    const answer = async (yes) => { try { done(await ask({ do: "answer", id: w.id, yes })); } catch (e) { fail(e); } };
    row.onaction = () => answer(false);
    row.onaction2 = () => answer(true);
    return row;
  });
}

function keyForm(bucket, done) {
  const name = el("c-field", { id: `key-name-${bucket}`, label: "What it is for", placeholder: "Backups" });
  const use = el("c-choice", { cols: 2, value: "read", ariaLabel: "What it may do", options: MAY });
  let chosen = "read";
  use.addEventListener("change", (e) => { chosen = e.detail; });
  const under = el("c-field", { id: `key-under-${bucket}`, label: "Only names starting with (empty: all)", mono: true });
  const first = el("c-choice", { cols: 2, value: "no", ariaLabel: "Before it replaces or deletes",
    options: [{ value: "no", label: "Never ask" }, { value: "yes", label: "Ask before replacing or deleting" }] });
  let asks = false;
  first.addEventListener("change", (e) => { asks = e.detail === "yes"; });
  const make = el("c-button", { label: "Make key", type: "submit", variant: "secondary", size: "small" });
  return el("form", { className: "card-in", onsubmit: async (e) => {
    e.preventDefault();
    try { done(await ask({ do: "key", bucket, name: name.value.trim(), under: under.value, may: chosen, asks })); }
    catch (err) { fail(err); }
  } }, name, use, first, under, make);
}

export const buckets = {
  frame: "app",
  service: "Files",
  render() {
    const page = el("div", { className: "files-page buckets" });
    // only the questions are drawn again while the screen stands, so nothing
    // being typed is lost
    const asked = el("div", { className: "card rows" });
    let drawn = "";
    const questions = (view) => {
      const now = JSON.stringify(view.waiting ?? []);
      if (now === drawn) return;
      drawn = now;
      asked.replaceChildren(...waitingRows(view.waiting, (v) => questions(v)));
      asked.hidden = !view.waiting?.length;
    };
    const again = setInterval(async () => {
      if (!page.isConnected) return clearInterval(again);
      try { questions(await ask({ do: "waiting" })); } catch { /* locked: the screen goes */ }
    }, 3000);
    const top = el("div", { className: "files-top" }, el("h1", {},
      el("button", { type: "button", className: "up", text: "Files", onclick: () => go("files") }),
      el("span", { className: "sep", text: "/" }), el("span", { text: "Buckets" })));
    const draw = (view) => {
      const newName = el("c-field", { id: "bucket-name", label: "New bucket", placeholder: "my-backups", mono: true });
      const add = el("form", { className: "card-in", onsubmit: async (e) => {
        e.preventDefault();
        try { draw(await ask({ do: "make", name: newName.value.trim() })); } catch (err) { fail(err); }
      } }, newName, el("c-button", { label: "Make bucket", type: "submit", size: "small" }));
      const sections = view.buckets.map((name) => {
        const keys = view.keys.filter((k) => k.bucket === name);
        const shown = view.public?.[name];
        const forget = el("c-row", { icon: "folder", title: name, badge: shown ? "Public" : "Private", action: "Remove",
          danger: true, confirm: "Its keys stop and it is no longer public. Its files are kept." });
        forget.onaction = async () => { try { draw(await ask({ do: "forget", name })); } catch (e) { fail(e); } };
        return el("section", { className: "sect" },
          el("div", { className: "card rows" }, forget, ...keys.map((k) => keyRow(k, draw))),
          keyForm(name, draw),
          publicCard(name, shown, draw));
      });
      drawn = "";
      questions(view);
      if (view.not_sent) fail(`Published, but ${view.not_sent}. Press Send changes once the box is set up.`);
      page.replaceChildren(
        top,
        el("div", { className: "card rows" }, el("c-row", { icon: "globe", title: view.address,
          meta: "S3 address on this computer. It answers while Commonty is unlocked." })),
        asked,
        ...(view.made ? [secretCard(view.address, view.made)] : []),
        ...sections, add);
    };
    // what could not be read is said on the page, with a way to ask again
    const read = () => ask({ do: "list" }).then(draw).catch((e) => {
      import("../../kit/empty.js");
      page.replaceChildren(top, el("c-empty", { failure: e, action: el("c-button", { label: "Try again", variant: "secondary", onclick: read }) }));
    });
    page.append(top);
    read();
    return page;
  },
  back() { return false; },
};
