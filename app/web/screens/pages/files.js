// Files put into a page from this device: their card, and the ways in. The app
// has the file whole before a block names it
"use strict";

const NAME = /^\.commonty\/pages\/[0-9a-f]{32}\/f\/[0-9a-f]{16}\/[^/]+$/;
export const isOwn = (name) => NAME.test(name ?? "");
export const ownName = (name) => name.slice(name.lastIndexOf("/") + 1);
export const DROP_MOST = 100_000_000;

// what a card says of a file that cannot be opened here now
export const said = (f) => (f?.state === "coming" ? "Not on this device yet" : "");

// the edits that put `files` behind the block `after`: an empty line becomes the first of them
export function putEdits(after, empty, files, id = () => `new-${crypto.randomUUID()}`) {
  const out = [];
  let last = after;
  files.forEach((f, i) => {
    if (!i && empty) out.push({ do: "set_text", block: after, text: "" }, { do: "set_type", block: after, type: "file" });
    else { const block = id(); out.push({ do: "add_block", after: last, new: block, type: "file" }); last = block; }
    out.push({ do: "set_prop", block: last, key: "name", value: f.name }, { do: "set_prop", block: last, key: "size", value: f.size });
  });
  return out;
}

const base64 = (file) => new Promise((done, not) => {
  const r = new FileReader();
  r.onload = () => done(r.result.slice(r.result.indexOf(",") + 1));
  r.onerror = () => not(r.error);
  r.readAsDataURL(file);
});

export function files({ ask, fail, el, icon, size, open, put, remove }) {
  async function add(mirror, b, action = { do: "file_add" }) {
    let r;
    try { r = await ask({ ...action, page: mirror.id }); } catch (e) { fail(e); return; }
    if (r.files.length) await place(mirror, b, r.files);
    if (r.failed) fail(r.failed);
  }
  // `b`: the line "/file" was typed in, or the one pasted in; none for a drop
  function place(mirror, b, list) {
    const at = b ?? mirror.blocks.at(-1);
    const empty = Boolean(at) && at.type === "text" && (!at.text || at.text.startsWith("/"));
    return put(mirror, putEdits(at?.id ?? null, empty, list));
  }
  return {
    add,
    async paste(mirror, b, given) {
      const list = [];
      for (const f of given) {
        if (f.size > DROP_MOST) { fail(`${f.name} is more than 100 MB: add it with /file`); continue; }
        try { list.push(await ask({ do: "file_put", page: mirror.id, name: f.name, base64: await base64(f) })); } catch (e) { fail(e); break; }
      }
      if (list.length) await place(mirror, b, list);
    },
    card(b, mirror) {
      const name = ownName(b.name);
      return el("div", { className: "blk filecard", dataset: { id: b.id, own: b.name } },
        el("button", { type: "button", className: "fcard", ariaLabel: `Open ${name}`, onclick: () => open(b, mirror.id) }, // the whole card opens it
          icon("file", 18), el("span", { className: "fname", text: name, title: name }),
          el("span", { className: "fmore", text: Number.isFinite(b.size) ? size(b.size) : "" })),
        el("c-button", { variant: "quiet", label: "Save", onclick: () => ask({ do: "file_save", name: b.name }).catch(fail) }),
        el("c-iconbutton", { className: "dbx", size: "small", icon: "x", label: "Remove", onclick: () => remove(b, mirror) }));
    },
    // a file that is not to be had now is said on its card
    async look(page, body) {
      if (!body.querySelector("[data-own]")) return;
      const r = await ask({ do: "files", page }).catch(() => null); // the cards stay as they are: opening one says what is wrong
      for (const f of r?.files ?? []) {
        const why = said(f);
        if (!why) continue;
        for (const card of body.querySelectorAll(`[data-own="${CSS.escape(f.name)}"]`)) {
          card.querySelector(".fmore").textContent = why;
          for (const b of card.querySelectorAll(".fcard, c-button")) b.disabled = true;
        }
      }
    },
  };
}
