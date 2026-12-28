// One of the person's own files chosen for the PDF that is open: another PDF for
// its pages, or a picture for a page.
//
//   choosePdf(ask, onadd), choosePicture(ask, onadd)  ->  the popup
//   chooseFile(ask, onadd): any file, attached to this PDF as it is chosen
//   chooseOther(ask, onadd): a PDF to hold this one against, an earlier version of this one too
//
// - ask(action): the viewer's way to the `pdf` command
// - onadd: for a PDF, or a picture as a page, { name, session, pages, signed }: it is open, under a session of its own;
//   for a picture { picture, w, h }: which one it is until the PDF is saved, and its size in dots
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import "../../kit/row.js";
import { rows } from "../../kit/rows.js";

export function choosePdf(ask, onadd) {
  return choose({ title: "Add a PDF or a picture", search: "Search your PDFs and pictures", none: "No PDF or picture by that name", names: () => ask({ do: "addable", pictures: true }),
    add: (name) => ask({ do: "add", name }), onadd,
    // closed meanwhile: it is not wanted any more
    late: (got) => { ask({ do: "close", session: got.session }).catch(() => {}); } }); // it goes at a lock anyway
}

const when = (time) => new Date(time * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });

export function chooseOther(ask, onadd) {
  const past = new Map();  // what an earlier version is called here, and which it is
  return choose({ title: "Compare with", search: "Search your PDFs", none: "No PDF by that name", does: "Compare",
    names: async () => {
      const [versions, names] = await Promise.all([ask({ do: "past" }), ask({ do: "addable" })]);
      for (const { version, time } of versions) {
        const said = `This PDF on ${when(time)}`;
        past.set(past.has(said) ? `${said} (${version})` : said, version);
      }
      return [...past.keys(), ...names];
    },
    add: (name) => ask({ do: "add", read: true, ...(past.has(name) ? { version: past.get(name) } : { name }) }), onadd,
    late: (got) => { ask({ do: "close", session: got.session }).catch(() => {}); } }); // it goes at a lock anyway
}

export function chooseFile(ask, onadd) {
  return choose({ title: "Attach a file", search: "Search your files", none: "No file by that name", does: "Attach", names: () => ask({ do: "addable", any: true }),
    add: (name) => ask({ do: "attach", name }), onadd,
    late: onadd }); // closed meanwhile, it is attached all the same
}

export function choosePicture(ask, onadd) {
  return choose({ title: "Add a picture", search: "Search your pictures", none: "No JPEG or PNG picture by that name", names: () => ask({ do: "pictures" }),
    add: (name) => ask({ do: "picture", name }), onadd, elsewhere: () => ask({ do: "pickPicture" }) });
}

// `elsewhere`: the system's own dialog, for one that is not in Commonty; nothing: none was picked there
function choose({ title, search, none, names: ofAll, add: take, onadd, late = () => {}, elsewhere = null, does = "Add" }) {
  let names = null;
  let open = true;
  let busy = false;
  const find = el("c-field", { label: search, placeholder: search, bare: true, oninput: () => show() });
  const wrong = el("div", { className: "pdfv-refused" });
  const list = el("div", { className: "pdfv-pdfs" });
  const p = popup({ title, body: [find, wrong, list], onclose: () => { open = false; },
    foot: elsewhere ? [el("c-button", { label: "From this device", variant: "secondary", size: "tiny", onclick: () => add(elsewhere) })] : null });

  function show() {
    const q = find.value.trim().toLowerCase();
    const hits = (names ?? []).filter((n) => n.toLowerCase().includes(q));
    rows(list, hits, (n) => {
      const at = n.lastIndexOf("/") + 1;
      return el("c-row", { icon: "file", title: n.slice(at), meta: n.slice(0, Math.max(0, at - 1)), action: does, dataset: { id: n }, onaction: () => add(() => take(n), n) });
    });
    if (!hits.length) list.replaceChildren(el("p", { className: "pdfv-said", text: names ? none : "Looking…" }));
  }

  async function add(get, name) {
    if (busy) return;
    busy = true;
    wrong.replaceChildren();
    try {
      const got = await get();
      if (!open) { if (got) late({ ...got, name }); return; }
      if (got) { p.close(); onadd({ ...got, name }); }
    } catch (e) { wrong.replaceChildren(el("c-notice", { failure: e })); }
    finally { busy = false; }
  }

  show();
  ofAll().then((all) => { names = all; show(); }, (e) => { list.replaceChildren(); wrong.replaceChildren(el("c-notice", { failure: e })); });
  return p;
}
