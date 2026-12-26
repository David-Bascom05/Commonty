// Files: what the account keeps, by name; a name's slashes are its folders.
// One file opens in the app, as text when it is text
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, go, fail, size, when, status } from "../../app.js";
export { filesSettings } from "./settings.js";
import { mountPdf } from "../../shared/pdf/pdf.js";

// where the `pdf:` scheme answers on this system (pdf://localhost/ on Linux and Mac, http://pdf.localhost/ on Windows and Android)
function pdfBase() {
  try { return window.__TAURI__.core.convertFileSrc("", "pdf"); } catch { return "pdf://localhost/"; }
}

// what this screen is made of beside what every screen has, asked for as it opens
const parts = () => Promise.all([import("../../kit/table.js"), import("../../kit/search.js")]);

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
    const find = el("c-search", { label: "Search", dataset: { monty: "files.search" }, oninput: () => draw() });
    let things = [];
    const table = el("c-table", { className: "card", label: "Files", none: "Nothing found", picks: true, key: (r) => r.name, dataset: { monty: "files.table" }, onpick: (e) => e.detail.open(), columns: [
      { label: "Name", cell: (r) => el("span", { className: "fname" }, icon(r.kind), el("span", { text: r.name, title: r.name })) },
      { label: "Changed", width: "140px", wide: true, cell: (r) => (r.time ? when(r.time, false) : "") },
      { label: "Size", width: "100px", narrow: "64px", align: "end", cell: (r) => r.sz },
    ] });
    const empty = el("c-empty", { icon: "folder", title: "No files yet", dataset: { monty: "files.table" } });
    const draw = () => {
      if (!things.length) {
        table.replaceWith(empty);
        return;
      }
      empty.replaceWith(table);
      const q = find.value.trim().toLowerCase();
      const file = (t, name) => ({ name, kind: "file", time: t.time, sz: size(t.size), open: () => go("file", { name: t.name, namespace: t.namespace }) });
      if (q) {
        table.items = things.filter((t) => t.name.toLowerCase().includes(q)).map((t) => file(t, t.name));
      } else {
        const here = inside(things, folder);
        table.items = [
          ...here.folders.map((f) => ({ name: f.name, kind: "folder", time: f.time, sz: "", open: () => go("files", { folder: folder ? `${folder}/${f.name}` : f.name }) })),
          ...here.files.map((t) => file(t, t.name.slice(folder ? folder.length + 1 : 0))),
        ];
      }
    };
    let asked = 0;
    const read = () => {
      const n = ++asked;
      Promise.all([invoke("list_things"), parts()]).then(([t]) => { if (n === asked) { things = t; draw(); } }).catch(fail);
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
      el("div", { className: "files-top" }, el("h1", {}, ...crumbs), find,
        ...(folder ? [] : [el("c-button", { label: "Buckets", variant: "secondary", size: "small", onclick: () => go("buckets") }),
          status.filesFolder ? el("c-button", { label: "Files settings", variant: "secondary", size: "small", onclick: () => go("filesSettings") }) : null])),
      table);
  },
  back() { return false; },
};

// the PDF shown, if one is
let shown = null;

// one file: decrypted in the app and shown, as text when it is
export const file = {
  frame: "app",
  service: "Files",
  sub: true,
  render(p) {
    const name = p.name ?? "";
    const cut = name.lastIndexOf("/");
    const folder = cut > 0 ? name.slice(0, cut) : "";
    // a file of a page goes back to the page
    const up = () => (p.page ? go("pages", { page: p.page }) : go("files", { folder }));
    const main = el("main");
    const card = () => invoke("open_thing", { name, namespace: p.namespace ?? null }).then((v) => {
      main.replaceChildren(v.text !== null ? el("div", { className: "page", text: v.text })
        : el("div", { className: "opaque" }, icon("file"), el("span", { text: `${size(v.size)}, not text` })));
    }).catch((e) => { fail(e); up(); });
    // a PDF is shown by the shared viewer; one that cannot be shown is its file card
    if (/\.pdf$/i.test(name) && !p.namespace) {
      invoke("open_pdf", { name }).then((session) => {
        // left while it was opened: nothing is to hold it
        if (!main.isConnected) { invoke("pdf", { action: { do: "close", session } }).catch(() => {}); return; } // the lock drops one that could not be closed
        shown = mountPdf(main, {
          arrange: !p.page, session, title: name.slice(cut + 1), onClose: up,
          call: (action) => invoke("pdf", { action }),
          tileUrl: (s, page, scale) => `${pdfBase()}${s}/${page}/${scale}`,
        });
      }).catch(() => card());
    } else card();
    this.up = up;
    return el("div", { className: "viewer" },
      el("div", { className: "viewer-bar" },
        el("button", { type: "button", className: "back-link", onclick: up }, icon("back"), el("span", { text: p.page ? "Page" : folder ? folder.slice(folder.lastIndexOf("/") + 1) : "Files" })),
        el("span", { className: "vname", text: name.slice(cut + 1), title: name.slice(cut + 1) }),
        el("span", { className: "fill" })),
      main);
  },
  back() { this.up?.(); return true; },
  // pages changed and not saved: asked about before the screen is left
  unsaved: () => Boolean(shown?.holds()),
  leave() { shown?.close(); shown = null; },
};
