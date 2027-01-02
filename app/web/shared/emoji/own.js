// The person's own emoji, in any app: the list and the pictures as this device
// has them, and the panel to make one, name it anew or take it away
// (docs/design/app.md, Emoji)
"use strict";

import { el } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";

adopt("own-emoji", `
.ownemoji { display: inline-block; width: 1.35em; height: 1.35em; vertical-align: -.3em; object-fit: contain; }
.emoown { width: min(460px, 84vw); }
.emonew > span:empty { display: none; }
.emohead { display: flex; align-items: center; gap: var(--s2); margin-bottom: var(--s3); }
.emohead h3 { margin: 0; font-size: 14px; }
.emolist { display: flex; flex-direction: column; gap: var(--s2); max-height: 40vh; overflow-y: auto; }
.emorow { display: flex; align-items: center; gap: var(--s3); }
.emorow c-field { flex: 1; min-width: 0; }
.emorow .ownemoji, .emonew .ownemoji { width: 32px; height: 32px; flex-shrink: 0; }
.emonew { display: flex; flex-wrap: wrap; align-items: flex-end; gap: var(--s3); margin-bottom: var(--s4); }
.emonew c-field { flex: 1 1 160px; min-width: 0; }
`);

const ask = (action) => window.__TAURI__.core.invoke("emoji", { action });

// [{ id, name, by }], read once and again when another device changed it
let list = null;
export function ownEmoji() {
  list ??= ask({ do: "list" }).then((r) => Object.assign(r.emoji, { toCome: r.toCome })).catch((e) => { list = null; throw e; });
  return list;
}

// id -> its picture as an address, or null where it cannot be read now. Those
// asked for in one go are read in one go; those only on the boxes after the rest
const pictures = new Map();
let asked = null;
export function picture(id) {
  if (!pictures.has(id)) pictures.set(id, (asked ??= gather()).add(id));
  return pictures.get(id);
}
function gather() {
  const ids = [];
  const all = Promise.resolve().then(async () => {
    asked = null;
    const out = {}, later = {};
    for (let i = 0; i < ids.length; i += 200) {
      const r = await ask({ do: "pictures", ids: ids.slice(i, i + 200) }), toCome = r.toCome ?? [];
      Object.assign(out, r.pictures);
      const rest = toCome.length ? ask({ do: "pictures", ids: toCome, wait: true }) : null;
      for (const id of toCome) later[id] = rest.then((x) => x.pictures[id]);
    }
    return (id) => out[id] ?? later[id];
  });
  return { add: (id) => { ids.push(id); return all.then((p) => p(id)).then((b) => (b ? `data:image/png;base64,${b}` : null)).then((src) => { if (!src) pictures.delete(id); return src; }, (e) => { pictures.delete(id); throw e; }); } };
}

function forget() { list = null; pictures.clear(); }
window.addEventListener("commonty-changed", (e) => { if ((e.detail?.services ?? []).includes("emoji")) forget(); });
// another person, or nobody: what was read is not theirs
window.addEventListener("commonty-account", forget);

export const drawn = (name, src) => el("img", { className: "ownemoji", src, alt: `:${name}:`, title: name, draggable: false });

// one drawn: its name until the picture is there, and where there is none
export function ownImage({ id, name }) {
  const at = el("span", { text: `:${name}:` });
  picture(id).then((src) => { if (src) at.replaceWith(drawn(name, src)); }, () => {}); // without a picture the name is shown
  return el("span", {}, at);
}

// a picture of any size and kind as a small PNG, whole, in the middle
const SIDE = 128;
export async function small(file) {
  const src = await new Promise((done, not) => { const r = new FileReader(); r.onload = () => done(r.result); r.onerror = () => not(r.error); r.readAsDataURL(file); });
  const img = el("img", { src });
  try { await img.decode(); } catch { throw new Error("This picture cannot be read"); }
  const [w, h] = [img.naturalWidth || SIDE, img.naturalHeight || SIDE], by = SIDE / Math.max(w, h);
  const on = el("canvas", { width: SIDE, height: SIDE }), to = on.getContext("2d");
  to.imageSmoothingQuality = "high";
  to.drawImage(img, (SIDE - w * by) / 2, (SIDE - h * by) / 2, w * by, h * by);
  return on.toDataURL("image/png");
}

// a file's name as an emoji's, to begin with
export const nameOf = (file) => file.replace(/\.[^.]*$/, "").toLowerCase().replace(/[^\p{L}\p{N}]+/gu, "_").replace(/^_+|_+$/g, "").slice(0, 32);

// the panel at `at`, where the picker was: made here, named anew, taken away.
// Answers when it is closed: whether the person goes back to the picker
export async function manage(at) {
  const [{ confirmPopup }, { popover }] = await Promise.all([import("../../kit/popup.js"), import("../../kit/popover.js"), import("../../kit/late.js")]);
  let src = null;
  const seen = el("span", {}), name = el("c-field", { label: "Name", placeholder: "party_cat", maxlength: 32 });
  // the system's own chooser, never seen itself: the button under it asks for it
  const file = el("input", { type: "file", hidden: true, accept: "image/*", ariaLabel: "Picture", onchange: async () => { // no part of the kit asks for a file
    const f = file.files[0];
    file.value = "";
    if (!f) return;
    name.error = null;
    try {
      src = await small(f);
      seen.replaceChildren(el("img", { className: "ownemoji", src, alt: "" }));
      if (!name.value.trim()) name.value = nameOf(f.name);
      add.disabled = false;
      name.focus();
    } catch (e) { name.error = e; }
  } });
  const take = async () => {
    add.disabled = true;
    try {
      await ask({ do: "add", name: name.value, base64: src.slice(src.indexOf(",") + 1) });
      src = null; name.value = ""; name.error = null; seen.replaceChildren();
      await draw();
    } catch (e) { name.error = e; add.disabled = false; }
  };
  const add = el("c-button", { label: "Add", disabled: true, onclick: take });
  name.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.isComposing && !add.disabled) { e.preventDefault(); take(); } });
  const rows = el("div", { className: "emolist" });
  const row = (e) => {
    const field = el("c-field", { label: `Name of ${e.name}`, bare: true, maxlength: 32, value: e.name });
    field.addEventListener("change", async () => {
      if (field.value === e.name) return;
      try { e.name = field.value = (await ask({ do: "rename", id: e.id, name: field.value })).name; field.error = null; list = null; } catch (x) { field.error = x; }
    });
    return el("div", { className: "emorow" }, ownImage(e), field, el("c-iconbutton", { icon: "trash", label: `Remove ${e.name}`, onclick: () => confirmPopup({ title: `Remove :${e.name}:?`, yes: "Remove", text: "It goes from this list on all your devices. Pages that use it keep their picture.",
      onyes: () => ask({ do: "remove", id: e.id }).then(draw).catch((x) => { field.error = x; }) }) }));
  };
  const draw = async () => {
    list = null;
    const all = await ownEmoji();
    rows.replaceChildren(...(all.length ? all.map(row) : [el("p", { className: "sub-note", text: all.toCome ? "Your emoji are still being fetched" : "None yet. Any picture can be an emoji, in every app and on all your devices." })]));
  };
  await draw();
  const changed = (e) => { if ((e.detail?.services ?? []).includes("emoji") && !rows.contains(document.activeElement)) draw().catch(() => {}); }; // the rows shown stay as they are, and the next change draws them
  window.addEventListener("commonty-changed", changed);
  return new Promise((done) => {
    let back = false;
    const p = popover(at, { label: "Your emoji", keep: true, onclose: () => { window.removeEventListener("commonty-changed", changed); done(back); }, body: el("div", { className: "emoown" },
      el("div", { className: "emohead" }, el("c-iconbutton", { icon: "back", label: "Back to the emoji", onclick: () => { back = true; p.close(); } }), el("h3", { text: "Your emoji" })),
      el("div", { className: "emonew" }, seen, el("c-button", { variant: "secondary", icon: "photos", label: "Choose a picture", onclick: () => file.click() }), file, name, add), rows) });
  });
}
