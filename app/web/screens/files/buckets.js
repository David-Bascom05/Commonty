// Buckets (docs/design/buckets.md): S3 storage for programs on this computer.
// A bucket is private; a key is made for one bucket and one kind of use, and
// its secret is shown once
"use strict";

import { el, icon } from "../../kit/dom.js";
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
  const line = (label, text) => el("c-row", { icon: "key", title: label, meta: text });
  return el("div", { className: "card rows bucket-made" },
    line("Address", address), line("Access key", made.id), line("Secret, shown only now", made.secret),
    line("Region", "any, for example us-east-1"));
}

function keyForm(bucket, done) {
  const name = el("c-field", { id: `key-name-${bucket}`, label: "What it is for", placeholder: "Backups" });
  const use = el("c-choice", { cols: 2, value: "read", ariaLabel: "What it may do", options: MAY });
  let chosen = "read";
  use.addEventListener("change", (e) => { chosen = e.detail; });
  const under = el("c-field", { id: `key-under-${bucket}`, label: "Only names starting with (empty: all)", mono: true });
  const make = el("c-button", { label: "Make key", type: "submit", variant: "secondary", size: "small" });
  return el("form", { className: "card-in", onsubmit: async (e) => {
    e.preventDefault();
    try { done(await ask({ do: "key", bucket, name: name.value.trim(), under: under.value, may: chosen })); }
    catch (err) { fail(err); }
  } }, name, use, under, make);
}

export const buckets = {
  frame: "app",
  service: "Files",
  render() {
    const page = el("div", { className: "files-page buckets" });
    const draw = (view) => {
      const newName = el("c-field", { id: "bucket-name", label: "New bucket", placeholder: "my-backups", mono: true });
      const add = el("form", { className: "card-in", onsubmit: async (e) => {
        e.preventDefault();
        try { draw(await ask({ do: "make", name: newName.value.trim() })); } catch (err) { fail(err); }
      } }, newName, el("c-button", { label: "Make bucket", type: "submit", size: "small" }));
      const sections = view.buckets.map((name) => {
        const keys = view.keys.filter((k) => k.bucket === name);
        const forget = el("c-row", { icon: "folder", title: name, badge: "Private", action: "Remove", danger: true,
          confirm: "Its keys stop. Its files are kept." });
        forget.onaction = async () => { try { draw(await ask({ do: "forget", name })); } catch (e) { fail(e); } };
        return el("section", { className: "sect" },
          el("div", { className: "card rows" }, forget, ...keys.map((k) => keyRow(k, draw))),
          keyForm(name, draw));
      });
      page.replaceChildren(
        el("div", { className: "files-top" }, el("h1", {},
          el("button", { type: "button", className: "up", text: "Files", onclick: () => go("files") }),
          el("span", { className: "sep", text: "/" }), el("span", { text: "Buckets" }))),
        el("div", { className: "card rows" }, el("c-row", { icon: "globe", title: view.address,
          meta: "S3 address on this computer. It answers while Commonty is unlocked." })),
        ...(view.made ? [secretCard(view.address, view.made)] : []),
        ...sections, add);
    };
    page.replaceChildren(el("div", { className: "no-files" }, icon("folder"), el("b", { text: "Buckets" })));
    ask({ do: "list" }).then(draw).catch(fail);
    return page;
  },
  back() { return false; },
};
