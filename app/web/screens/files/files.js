// Files: what the account keeps, by name; a name's slashes are its folders.
// One file opens in the app, as text when it is text
"use strict";

import { el, icon } from "../../kit/dom.js";
import { rows } from "../../kit/rows.js";
import { invoke, go, fail, size, when } from "../../app.js";

// the entries directly in `folder` ("" for the top): folders first, by name
function inside(things, folder) {
  const pre = folder ? `${folder}/` : "";
  const folders = new Map();
  const files = [];
  for (const t of things) {
    if (!t.name.startsWith(pre)) continue;
    const rest = t.name.slice(pre.length);
    const cut = rest.indexOf("/");
    if (cut < 0) files.push(t);
    else {
      const name = rest.slice(0, cut);
      const f = folders.get(name) ?? { name, time: 0 };
      f.time = Math.max(f.time, t.time);
      folders.set(name, f);
    }
  }
  const order = new Intl.Collator();
  const byName = (a, b) => order.compare(a.name, b.name);
  return { folders: [...folders.values()].sort(byName), files: files.sort(byName) };
}

export const files = {
  frame: "app",
  service: "Files",
  render(p) {
    const folder = p.folder ?? "";
    const table = el("div", { className: "card ftable", dataset: { monty: "files.table" } });
    const find = el("input", { type: "search", ariaLabel: "Search files", placeholder: "Search", autocomplete: "off", dataset: { monty: "files.search" } });
    let things = [];
    const head = el("div", { className: "fhead" }, el("span", { text: "Name" }), el("span", { className: "when", text: "Changed" }), el("span", { text: "Size" }));
    const body = el("div");
    table.append(head, body);
    const row = ({ name, kind, time, sz, open }) => el("button", { type: "button", className: "frow", dataset: { id: name }, onclick: open },
      el("span", { className: "fname" }, icon(kind), el("span", { text: name, title: name })),
      el("span", { className: "when", text: time ? when(time, false) : "" }),
      el("span", { className: "fsize", text: sz }));
    const draw = () => {
      const q = find.value.trim().toLowerCase();
      const file = (t, name) => ({ name, kind: "file", time: t.time, sz: size(t.size), open: () => go("file", { name: t.name, namespace: t.namespace }) });
      let list;
      if (q) {
        list = things.filter((t) => t.name.toLowerCase().includes(q)).map((t) => file(t, t.name));
      } else {
        const here = inside(things, folder);
        list = [
          ...here.folders.map((f) => ({ name: f.name, kind: "folder", time: f.time, sz: "", open: () => go("files", { folder: folder ? `${folder}/${f.name}` : f.name }) })),
          ...here.files.map((t) => file(t, t.name.slice(folder ? folder.length + 1 : 0))),
        ];
      }
      if (!things.length) {
        table.replaceWith(empty);
        return;
      }
      empty.replaceWith(table);
      if (list.length) rows(body, list, row);
      else rows(body, [null], () => el("div", { className: "empty", text: "Nothing found" }));
    };
    const empty = el("div", { className: "no-files", dataset: { monty: "files.table" } }, icon("folder"), el("b", { text: "No files yet" }));
    find.addEventListener("input", draw);
    let asked = 0;
    const read = () => {
      const n = ++asked;
      invoke("list_things").then((t) => { if (n === asked) { things = t; draw(); } }).catch(fail);
    };
    read();
    // another device changed a file: drawn again in place, where the list was
    // scrolled to, with what is searched for
    files.changed = (services) => { if (services.includes("files")) read(); };
    const crumbs = [];
    if (folder) {
      const parts = folder.split("/");
      crumbs.push(el("button", { type: "button", className: "up", text: "Files", onclick: () => go("files") }));
      parts.forEach((part, i) => {
        crumbs.push(el("span", { className: "sep", text: "/" }));
        crumbs.push(i === parts.length - 1 ? el("span", { text: part })
          : el("button", { type: "button", className: "up", text: part, onclick: () => go("files", { folder: parts.slice(0, i + 1).join("/") }) }));
      });
    } else crumbs.push("Files");
    return el("div", { className: "files-page" },
      el("div", { className: "files-top" }, el("h1", {}, ...crumbs), el("label", { className: "find" }, icon("search"), find),
        ...(folder ? [] : [el("c-button", { label: "Buckets", variant: "secondary", size: "small", onclick: () => go("buckets") })])),
      table);
  },
  back() { return false; },
};

// one file: decrypted in the app and shown, as text when it is
export const file = {
  frame: "app",
  service: "Files",
  sub: true,
  render(p) {
    const name = p.name ?? "";
    const cut = name.lastIndexOf("/");
    const folder = cut > 0 ? name.slice(0, cut) : "";
    const up = () => go("files", { folder });
    const main = el("main");
    invoke("open_thing", { name, namespace: p.namespace ?? null }).then((v) => {
      main.replaceChildren(v.text !== null ? el("div", { className: "page", text: v.text })
        : el("div", { className: "opaque" }, icon("file"), el("span", { text: `${size(v.size)}, not text` })));
    }).catch((e) => { fail(e); up(); });
    this.up = up;
    return el("div", { className: "viewer" },
      el("div", { className: "viewer-bar" },
        el("button", { type: "button", className: "back-link", onclick: up }, icon("back"), el("span", { text: folder ? folder.slice(folder.lastIndexOf("/") + 1) : "Files" })),
        el("span", { className: "vname", text: name.slice(cut + 1), title: name.slice(cut + 1) }),
        el("span", { className: "fill" })),
      main);
  },
  back() { this.up?.(); return true; },
};
