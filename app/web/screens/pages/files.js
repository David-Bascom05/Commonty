// Files put into a page from this device: their card, and the ways in. The app
// has the file whole before a block names it
"use strict";

const NAME = /^\.commonty\/pages\/[0-9a-f]{32}\/f\/[0-9a-f]{16}\/[^/]+$/;
export const isOwn = (name) => NAME.test(name ?? "");
export const ownName = (name) => name.slice(name.lastIndexOf("/") + 1);
export const DROP_MOST = 100_000_000;

// what a page shows of a file itself: a picture as it is, the others once they are played
const LOOKS = { image: /\.(png|jpe?g|gif|webp)$/i, video: /\.(mp4|m4v|mov|webm)$/i, audio: /\.(mp3|m4a|ogg|oga|opus|wav|flac)$/i };
export const lookOf = (name) => Object.keys(LOOKS).find((k) => LOOKS[k].test(name ?? "")) ?? "";

// what a card says of a file that cannot be opened here now
export const said = (f) => (f?.state === "coming" ? "Not on this device yet" : "");

// what stands under a file that could not be stored (`why`: what "files" says)
export const unstored = (f) => ({
  account: "Only on this device: your storage is full. Delete something in Files, or get more storage.",
  space: "Only on this device: this space has no room for more files. Delete something in it.",
  boxes: "Only on this device: your boxes are full. Make room on one, or add a box.",
  other: "Only on this device: it could not be stored. Keep Commonty open, it tries again by itself.",
}[f?.why] ?? "");

const list = (names) => (names.length > 1 ? `${names.slice(0, -1).join(", ")} and ${names.at(-1)}` : names[0]);
// What the others on a shared page do not see (`r`: what "files" says): one line each for what
// is still to be sent and for what no copy went along of
export function unseen(r) {
  const waits = (r?.files ?? []).filter((f) => f.waits), lost = waits.filter((f) => f.state === "coming").map((f) => ownName(f.name));
  const photos = (r?.loose ?? []).filter((l) => l.photo).length, own = (r?.loose ?? []).filter((l) => l.file).map((l) => ownName(l.file));
  const gone = [...(photos ? [photos === 1 ? "1 photo" : `${photos} photos`] : []), ...own, ...lost], soon = waits.filter((f) => f.state !== "coming").map((f) => ownName(f.name));
  const one = gone.length === 1 && photos < 2;
  return [
    ...(gone.length ? [`The others do not see ${list(gone)}: ${one ? "it" : "they"} could not be copied into this page. Remove ${one ? "it" : "them"} and add ${one ? "it" : "them"} again.`] : []),
    ...(soon.length ? [`The others do not see ${list(soon)} yet: ${soon.length === 1 ? "it is" : "they are"} still to be sent.`] : []),
  ];
}

// the edits that put `files` behind the block `after`: an empty line becomes the first of them.
// `column`: the one they stand in
export function putEdits(after, empty, files, id = () => `new-${crypto.randomUUID()}`, column = null) {
  const out = [];
  let last = after;
  files.forEach((f, i) => {
    if (!i && empty) out.push({ do: "set_text", block: after, text: "" }, { do: "set_type", block: after, type: "file" });
    else { const block = id(); out.push({ do: "add_block", after: last, new: block, type: "file" }); if (column) out.push({ do: "set_prop", block, key: "column", value: column }); last = block; }
    out.push({ do: "set_prop", block: last, key: "name", value: f.name }, { do: "set_prop", block: last, key: "size", value: f.size });
  });
  return out;
}

export const base64 = (file) => new Promise((done, not) => {
  const r = new FileReader();
  r.onload = () => done(r.result.slice(r.result.indexOf(",") + 1));
  r.onerror = () => not(r.error);
  r.readAsDataURL(file);
});

const bytes = (text) => Uint8Array.from(atob(text), (c) => c.charCodeAt(0));

export function files({ ask, fail, el, icon, size, open, put, remove }) {
  // what the open page shows, by the file's name: drawn again, a line has it at
  // once, and what plays plays on
  const seen = new Map();
  // why a file is only here, by its name: a card drawn again says it at once
  const whys = new Map();
  const under = (card, name) => {
    const text = whys.get(name) ?? "", had = card.querySelector(".funstored");
    if (!text) had?.remove(); else if (had) had.textContent = text; else card.append(el("p", { className: "funstored", role: "status", text }));
  };
  let at = null; // the page looked at: { page, body }
  const forget = () => {
    for (const s of seen.values()) if (s.address) URL.revokeObjectURL(s.address);
    seen.clear();
  };
  // a picture's address, for what shows it its own way; null where it is not to be had
  async function src(name) {
    if (!seen.has(name)) {
      const r = await ask({ do: "file_show", name }).catch(() => null); // what shows it does without
      if (r && !seen.has(name)) seen.set(name, { src: `data:${r.mime};base64,${r.base64}` });
    }
    return seen.get(name)?.src ?? null;
  }
  function picture(b, mirror, row) {
    const show = (src) => {
      row.classList.add("seen");
      row.prepend(el("button", { type: "button", className: "fshow", ariaLabel: `Open ${ownName(b.name)}`, onclick: () => open(b, mirror.id) }, el("img", { alt: b.alt ?? "", decoding: "async", src }))); // the whole picture opens it
    };
    const had = seen.get(b.name);
    if (had) { show(had.src); return; }
    ask({ do: "file_show", name: b.name }).then((r) => {
      const src = `data:${r.mime};base64,${r.base64}`;
      seen.set(b.name, { src });
      if (row.isConnected) show(src);
    }, () => null); // the card stays: opening it says why
  }
  function player(b, row, kind) {
    const show = (media) => { row.classList.add("seen"); row.prepend(media); };
    const had = seen.get(b.name);
    if (had) { show(had.media); return null; }
    const play = el("c-iconbutton", { icon: "play", size: "small", label: "Play", onclick: async () => {
      play.disabled = true;
      try {
        const r = await ask({ do: "file_show", name: b.name });
        const address = URL.createObjectURL(new Blob([bytes(r.base64)], { type: r.mime }));
        const media = el(kind, { className: "fplay", controls: true, autoplay: true, playsInline: true, src: address, ariaLabel: ownName(b.name) });
        media.addEventListener("error", () => {
          row.classList.remove("seen");
          media.remove();
          seen.delete(b.name);
          URL.revokeObjectURL(address);
          fail(`${ownName(b.name)} cannot be played on this device. Save it to open it in another app`);
        }, { once: true });
        if (!row.isConnected) { URL.revokeObjectURL(address); return; }
        seen.set(b.name, { media, address });
        show(media);
      } catch (e) { fail(e); } finally { play.disabled = false; }
    } });
    return play;
  }
  async function add(mirror, b, action = { do: "file_add" }) {
    let r;
    try { r = await ask({ ...action, page: mirror.id }); } catch (e) { fail(e); return; }
    if (r.files.length) await place(mirror, b, r.files);
    if (r.failed) fail(r.failed);
  }
  // `b`: the line "/file" was typed in, or the one pasted in; none for a drop
  function place(mirror, b, list) {
    const line = b ?? mirror.blocks.at(-1);
    const empty = Boolean(line) && line.type === "text" && (!line.text || line.text.startsWith("/"));
    // (the person writes on under them)
    if (b) mirror.v.under = list.at(-1).name;
    return put(mirror, putEdits(line?.id ?? null, empty, list, undefined, line && mirror.v.ed.columnOf(line, mirror)));
  }
  return {
    add,
    keep: put,
    forget,
    src,
    async paste(mirror, b, given) {
      const list = [];
      for (const f of given) {
        if (f.size > DROP_MOST) { fail(`${f.name} is more than 100 MB: add it with /file`); continue; }
        try { list.push(await ask({ do: "file_put", page: mirror.id, name: f.name, base64: await base64(f) })); } catch (e) { fail(e); break; }
      }
      if (list.length) await place(mirror, b, list);
    },
    card(b, mirror) {
      const name = ownName(b.name), kind = lookOf(b.name);
      const row = el("div", { className: `blk filecard${kind === "image" ? " pic" : ""}`, dataset: { id: b.id, own: b.name } },
        el("button", { type: "button", className: "fcard", ariaLabel: `Open ${name}`, onclick: () => open(b, mirror.id) }, // the whole card opens it
          icon({ video: "film", audio: "music" }[kind] ?? "file", 18), el("span", { className: "fname", text: name, title: name }),
          el("span", { className: "fmore", text: Number.isFinite(b.size) ? size(b.size) : "" })),
        el("c-button", { className: "fsave", variant: "quiet", label: "Save", onclick: () => ask({ do: "file_save", name: b.name }).catch(fail) }),
        el("c-iconbutton", { className: "dbx", size: "small", icon: "x", label: "Remove", onclick: () => remove(b, mirror) }));
      if (kind === "image") picture(b, mirror, row);
      const play = kind && kind !== "image" ? player(b, row, kind) : null;
      if (play) row.prepend(play);
      under(row, b.name);
      return row;
    },
    // the lines were drawn anew: a file that came in with them is looked at
    drawn() {
      if (at?.body.isConnected && [...at.body.querySelectorAll("[data-own]")].some((c) => !whys.has(c.dataset.own))) this.look(at.page, at.body);
    },
    // a file that is not to be had now is said on its card
    async look(page, body) {
      at = { page, body };
      const turn = this.turn = (this.turn ?? 0) + 1;
      if (!body.querySelector("[data-own], [data-photo], .filecard, .photocard")) { body.parentElement?.querySelector(":scope > .punseen")?.remove(); return; }
      const r = await ask({ do: "files", page }).catch(() => null); // the cards stay as they are: opening one says what is wrong
      if (!body.isConnected || turn !== this.turn) return;
      const says = unseen(r), was = body.parentElement.querySelector(":scope > .punseen"), text = says.join("\n");
      if (!says.length) was?.remove();
      else if (was) { if (was.textContent !== text) was.textContent = text; }
      else body.before(el("p", { className: "punseen", role: "status", text }));
      for (const f of r?.files ?? []) {
        whys.set(f.name, unstored(f));
        for (const card of body.querySelectorAll(`[data-own="${CSS.escape(f.name)}"]`)) under(card, f.name);
      }
      // (gone once it was sent)
      // (or named by a line that is not saved yet; one of another page's never is, so not for long)
      const known = new Set(r?.files.map((f) => f.name)), other = r && [...body.querySelectorAll("[data-own]")].some((c) => !known.has(c.dataset.own));
      this.tries = other ? (this.tries ?? 0) + 1 : 0;
      const unsaved = other && this.tries < 10;
      if (says.length || unsaved || r?.files.some((f) => f.why || f.goes)) { clearTimeout(this.t); this.t = setTimeout(() => { if (body.isConnected) this.look(page, body); }, unsaved ? 1000 : 5000); }
      for (const f of r?.files ?? []) {
        const why = said(f);
        if (!why) continue;
        for (const card of body.querySelectorAll(`[data-own="${CSS.escape(f.name)}"]`)) {
          card.querySelector(".fmore").textContent = why;
          for (const b of card.querySelectorAll(".fcard, c-button, c-iconbutton:not(.dbx)")) b.disabled = true;
        }
      }
    },
  };
}
