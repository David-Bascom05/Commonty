// Files: what the account keeps, by name; a name's slashes are its folders.
// One file opens in the app, as text when it is text
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, go, fail, size, when, status } from "../../app.js";
import { bucketThings } from "../../shared/buckets/things.js";
export { filesSettings } from "./settings.js";

// what this screen is made of beside what every screen has, asked for as it opens
const parts = () => Promise.all([import("../../kit/table.js"), import("../../kit/search.js")]);

const BUCKET_HITS = 200;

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
    // a bucket is a folder of its own, its objects' slashes folders in it
    const bucket = p.bucket ?? null;
    const at = (f) => go("files", { folder: f, ...(bucket ? { bucket } : {}) });
    const bucketed = (action) => invoke("buckets", { action });
    let buckets = [];
    const find = el("c-search", { label: "Search", dataset: { monty: "files.search" }, oninput: () => draw() });
    let things = [];
    let listed = false;
    // the buckets' objects: read at the first search, kept while the screen stands
    let inBuckets = null;
    let asked_buckets = false;
    let unsearched = false;
    // what a search has not looked in yet, or could not
    const note = el("c-empty", { quiet: true, hidden: true });
    const tell = (words) => { note.hidden = !words; if (words) note.title = words; };
    const table = el("c-table", { className: "card", label: "Files", none: "Nothing found", picks: true, key: (r) => r.id ?? r.name, dataset: { monty: "files.table" }, onpick: (e) => e.detail.open(), columns: [
      { label: "Name", cell: (r) => el("span", { className: "fname" }, icon(r.kind), el("span", { text: r.name, title: r.name })) },
      { label: "Changed", width: "140px", wide: true, cell: (r) => (r.time ? when(r.time, false) : "") },
      { label: "Size", width: "100px", narrow: "64px", align: "end", cell: (r) => r.sz },
    ] });
    const empty = el("c-empty", { icon: "folder", title: "No files yet", dataset: { monty: "files.table" } });
    const draw = () => {
      const q = find.value.trim().toLowerCase();
      // from the top of Files, a search looks in the buckets too
      const top = Boolean(q) && !bucket && !folder && Boolean(status.account);
      if (top && !asked_buckets) {
        asked_buckets = true;
        Promise.all([bucketThings(false), parts()]).then(([t]) => { inBuckets = t; draw(); })
          .catch((e) => { unsearched = true; inBuckets = []; fail(e); draw(); });
      }
      const looking = !q ? "" : !listed || (top && !inBuckets) ? "Still looking…" : top && unsearched ? "Buckets could not be searched" : "";
      tell(looking);
      // the bucket names may come after an empty listing was drawn
      if (!q && !things.length && !buckets.length) {
        table.replaceWith(empty);
        return;
      }
      empty.replaceWith(table);
      const file = (t, name) => ({ name, kind: "file", time: t.time, sz: size(t.size), open: () => go("file", { name: t.name, namespace: t.namespace, bucket }) });
      if (q) {
        const found = (t) => (t.low ??= t.name.toLowerCase()).includes(q);
        // a bucket holds what programs write, often tens of thousands: a
        // letter draws the first matches only, and says how many are left
        const hits = ((top && inBuckets) || []).filter(found);
        if (!looking && hits.length > BUCKET_HITS) tell(`and ${hits.length - BUCKET_HITS} more in buckets`);
        table.items = [
          ...things.filter(found).map((t) => file(t, t.name)),
          ...hits.slice(0, BUCKET_HITS).map((t) => ({ id: `bucket:${t.bucket}/${t.name}`, name: `${t.bucket}/${t.name}`, kind: "file", time: t.time, sz: size(t.size), open: () => go("file", { name: t.name, bucket: t.bucket }) })),
        ];
      } else {
        const here = inside(things, folder);
        table.items = [
          ...(folder || bucket ? [] : buckets.map((b) => ({ id: `bucket:${b}`, name: b, kind: "folder", time: 0, sz: "Bucket", open: () => go("files", { bucket: b, folder: "" }) }))),
          ...here.folders.map((f) => ({ name: f.name, kind: "folder", time: f.time, sz: "", open: () => at(folder ? `${folder}/${f.name}` : f.name) })),
          ...here.files.map((t) => file(t, t.name.slice(folder ? folder.length + 1 : 0))),
        ];
      }
    };
    let asked = 0;
    const read = () => {
      const n = ++asked;
      Promise.all([bucket ? bucketed({ do: "files", name: bucket }) : invoke("list_things"), parts()]).then(([t]) => { if (n === asked) { things = t; listed = true; draw(); } }).catch(fail);
      if (!bucket && !folder) Promise.all([bucketed({ do: "names" }), parts()]).then(([b]) => { if (n === asked && b.length) { buckets = b; draw(); } }).catch(() => {}); // the files show without the buckets
    };
    read();
    // another device changed a file: drawn again in place, where the list was
    // scrolled to, with what is searched for
    files.changed = (services) => { if (services.includes("files")) read(); };
    const crumbs = [];
    if (folder || bucket) {
      const parts = folder ? folder.split("/") : [];
      crumbs.push(el("button", { type: "button", className: "up", text: "Files", onclick: () => go("files") }));
      const names = bucket ? [bucket, ...parts] : parts;
      names.forEach((part, i) => {
        crumbs.push(el("span", { className: "sep", text: "/" }));
        crumbs.push(i === names.length - 1 ? el("span", { text: part })
          : el("button", { type: "button", className: "up", text: part, onclick: () => at(parts.slice(0, bucket ? i : i + 1).join("/")) }));
      });
    } else crumbs.push("Files");
    return el("div", { className: "files-page" },
      el("div", { className: "files-top" }, el("h1", {}, ...crumbs), find,
        ...(folder || bucket ? [] : [el("c-button", { label: "Buckets", variant: "secondary", size: "small", onclick: () => go("buckets") }),
          status.filesFolder ? el("c-button", { label: "Files settings", variant: "secondary", size: "small", onclick: () => go("filesSettings") }) : null])),
      table, note);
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
    // a file of a page goes back to the page
    const up = () => (p.page ? go("pages", { page: p.page }) : go("files", { folder, ...(p.bucket ? { bucket: p.bucket } : {}) }));
    const main = el("main");
    (p.bucket ? invoke("buckets", { action: { do: "open", name: p.bucket, file: name } })
      : invoke("open_thing", { name, namespace: p.namespace ?? null })).then((v) => {
      main.replaceChildren(v.text !== null ? el("div", { className: "page", text: v.text })
        : el("div", { className: "opaque" }, icon("file"), el("span", { text: `${size(v.size)}, not text` })));
    }).catch((e) => { fail(e); up(); });
    this.up = up;
    return el("div", { className: "viewer" },
      el("div", { className: "viewer-bar" },
        el("button", { type: "button", className: "back-link", onclick: up }, icon("back"), el("span", { text: p.page ? "Page" : folder ? folder.slice(folder.lastIndexOf("/") + 1) : p.bucket ?? "Files" })),
        el("span", { className: "vname", text: name.slice(cut + 1), title: name.slice(cut + 1) }),
        el("span", { className: "fill" })),
      main);
  },
  back() { this.up?.(); return true; },
};
