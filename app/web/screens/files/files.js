// Files: what the account keeps, by name; a name's slashes are its folders.
// One file opens in the app, as text when it is text
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, go, fail, size, when } from "../../app.js";
import { mountPdf } from "../../shared/pdf/pdf.js";

// where the `pdf:` scheme answers on this system (pdf://localhost/ on Linux and Mac, http://pdf.localhost/ on Windows and Android)
function pdfBase() {
  try { return window.__TAURI__.core.convertFileSrc("", "pdf"); } catch { return "pdf://localhost/"; }
}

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
  const byName = (a, b) => a.name.localeCompare(b.name);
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
    const row = (name, kind, time, sz, onclick) => el("button", { type: "button", className: "frow", onclick },
      el("span", { className: "fname" }, icon(kind), el("span", { text: name, title: name })),
      el("span", { className: "when", text: time ? when(time, false) : "" }),
      el("span", { className: "fsize", text: sz }));
    const draw = () => {
      const q = find.value.trim().toLowerCase();
      let rows;
      if (q) {
        rows = things.filter((t) => t.name.toLowerCase().includes(q))
          .map((t) => row(t.name, "file", t.time, size(t.size), () => go("file", { name: t.name, namespace: t.namespace })));
      } else {
        const here = inside(things, folder);
        rows = [
          ...here.folders.map((f) => row(f.name, "folder", f.time, "", () => go("files", { folder: folder ? `${folder}/${f.name}` : f.name }))),
          ...here.files.map((t) => row(t.name.slice(folder ? folder.length + 1 : 0), "file", t.time, size(t.size), () => go("file", { name: t.name, namespace: t.namespace }))),
        ];
      }
      if (!things.length) {
        table.replaceWith(empty);
        return;
      }
      table.replaceChildren(el("div", { className: "fhead" }, el("span", { text: "Name" }), el("span", { className: "when", text: "Changed" }), el("span", { text: "Size" })),
        ...(rows.length ? rows : [el("div", { className: "empty", text: "Nothing found" })]));
    };
    const empty = el("div", { className: "no-files", dataset: { monty: "files.table" } }, icon("folder"), el("b", { text: "No files yet" }));
    find.addEventListener("input", draw);
    invoke("list_things").then((t) => { things = t; draw(); }).catch(fail);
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
    const up = () => go("files", { folder });
    const main = el("main");
    const card = () => invoke("open_thing", { name, namespace: p.namespace ?? null }).then((v) => {
      main.replaceChildren(v.text !== null ? el("div", { className: "page", text: v.text })
        : el("div", { className: "opaque" }, icon("file"), el("span", { text: `${size(v.size)}, not text` })));
    }).catch((e) => { fail(e); up(); });
    // a PDF is shown by the shared viewer; one that cannot be shown is its file card
    if (/\.pdf$/i.test(name) && !p.namespace) {
      invoke("open_pdf", { name }).then((session) => {
        // left while it was opened: nothing is to hold it
        if (!main.isConnected) { invoke("pdf", { action: { do: "close", session } }).catch(() => {}); return; }
        shown = mountPdf(main, {
          arrange: true, session, title: name.slice(cut + 1), onClose: up,
          call: (action) => invoke("pdf", { action }),
          tileUrl: (s, page, scale) => `${pdfBase()}${s}/${page}/${scale}`,
        });
      }).catch(() => card());
    } else card();
    this.up = up;
    return el("div", { className: "viewer" },
      el("div", { className: "viewer-bar" },
        el("button", { type: "button", className: "back-link", onclick: up }, icon("back"), el("span", { text: folder ? folder.slice(folder.lastIndexOf("/") + 1) : "Files" })),
        el("span", { className: "vname", text: name.slice(cut + 1), title: name.slice(cut + 1) }),
        el("span", { className: "fill" })),
      main);
  },
  back() { this.up?.(); return true; },
  // pages changed and not saved: asked about before the screen is left
  holds: () => Boolean(shown?.holds()),
  leave() { shown?.close(); shown = null; },
};
