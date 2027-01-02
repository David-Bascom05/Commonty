// People (docs/design/photos-people.md): who is in the photos, a person's
// name and what else is said of them, and "Same person?", one pair or many
// at once. A person's photos are the timeline's view "person/<key>".
"use strict";

import "../../kit/button.js";
import "../../kit/field.js";
import "./parts.js";
import { iconButton } from "../../shared/photo/parts.js";
import { adopt } from "../../kit/style.js";
import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { invoke, go, fail, toast } from "../../app.js";
import { addAct } from "./acts.js";
import { ready, side, screenUrl, squarePicture, ownThumbs, again } from "./photos.js";
import { searched } from "./search.js";
import { penOf } from "./phone.js";

adopt("photos-people", `
.ph-people { display: grid; grid-template-columns: repeat(auto-fill, minmax(132px, 1fr)); gap: 24px 12px; padding: 4px 28px 28px 0; }
.ph-person { display: flex; flex-direction: column; align-items: center; gap: 2px; min-width: 0; padding: 8px 4px; border: 0; border-radius: var(--r-md); background: none; color: var(--ink); font: inherit; cursor: pointer; }
.ph-person:hover { background: var(--picked); }
.ph-person:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
.ph-person .name { max-width: 100%; margin-top: 8px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 600; }
.ph-person .name.none { color: var(--ink-3); font-weight: 400; }
.ph-person .n { font-size: var(--t-sm); color: var(--ink-3); font-variant-numeric: tabular-nums; }
.ph-face { flex: none; display: block; width: 104px; height: 104px; border-radius: 50%; overflow: hidden; background: var(--panel); }
.ph-face canvas { display: block; width: 100%; height: 100%; }
.ph-same { display: grid; grid-template-columns: repeat(auto-fill, minmax(290px, 1fr)); gap: 16px; padding: 4px 28px 28px 0; }
.ph-same > .empty { grid-column: 1 / -1; }
.ph-pair { display: flex; flex-direction: column; gap: 12px; padding: 12px 16px 16px; border: 1px solid var(--line); border-radius: var(--r-md); }
.ph-pair .two { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
.ph-pair .yes { display: flex; gap: 8px; }
.ph-pair .yes > * { flex: 1; }
.ph-who-name { font-size: inherit; }
.ph-who .ph-people { grid-template-columns: repeat(auto-fill, minmax(96px, 1fr)); gap: 8px; padding: 12px 0 0; }
.ph-who .ph-face { width: 72px; height: 72px; }
@media (max-width: 720px) {
  .ph-people { grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 16px 4px; padding: 4px 8px 24px; }
  .ph-person .ph-face { width: 88px; height: 88px; }
  .ph-same { grid-template-columns: minmax(0, 1fr); padding: 4px 12px 24px; }
}
`);

const ask = (action) => invoke("photos", { action });
const VIEW = "person/";
/** The key of whose photos a view is, or null */
export const personIn = (view) => (view.startsWith(VIEW) ? view.slice(VIEW.length) : null);
const counted = (n) => `${n.toLocaleString()} ${n === 1 ? "photo" : "photos"}`;
const open = (key) => go("photos", { view: VIEW + key });

// What of a picture `w` by `h` shows a face: a square round it with some
// room, moved inside the picture; the whole width of a narrow one
export function square(place, w, h) {
  const s = Math.min(w, h, Math.max(place.w * w, place.h * h) * 1.7);
  const at = (middle, most) => Math.min(Math.max(middle - s / 2, 0), most - s);
  return [at((place.x + place.w / 2) * w, w), at((place.y + place.h / 2) * h, h), s];
}
// A face out of its photo, once it is near the screen
function face(spot) {
  const box = el("span", { className: "ph-face", ariaHidden: "true" });
  if (spot) squarePicture(ownThumbs, box, screenUrl(spot.photo), (img) => {
    const px = Math.round(104 * Math.min(devicePixelRatio, 2)), c = el("canvas", { width: px, height: px });
    const [x, y, s] = square(spot.place, img.naturalWidth, img.naturalHeight), g = penOf(c);
    g.imageSmoothingQuality = "high";
    g.drawImage(img, x, y, s, s, 0, 0, px, px);
    box.replaceChildren(c);
  });
  return box;
}
const words = (c, none) => [el("span", { className: c.name ? "name" : "name none", text: c.name || none }), el("span", { className: "n", text: counted(c.count) })];
const card = (c, onclick, none = "Add a name") => el("button", { type: "button", className: "ph-person", ariaLabel: `${c.name || "No name"}, ${counted(c.count)}`, dataset: { key: c.key }, onclick }, // a whole face is the button: the kit has no tile
  face(c.cover), ...words(c, none));
const button = (label, onclick, more = {}) => el("c-button", { label, size: "small", variant: "secondary", onclick, ...more });
// a list of things to do; `items()` is asked as it opens
function menu(items) {
  const host = el("c-iconbutton", { label: "More", icon: "more", variant: "edge" });
  import("../../kit/menu.js").then((m) => m.menuButton(host, items, { label: "More" }), fail);
  return host;
}
const page = (head, body) => el("div", { className: "ph-page" }, side("people"), el("main", { className: "ph-main" }, head, body));

export const photoPeople = {
  frame: "app",
  service: "Photos",
  ...searched,
  render(p) {
    const hidden = Boolean(p?.hidden);
    const body = el("div"), tools = el("span", { className: "ph-people-tools" });
    const title = hidden ? "Hidden people" : "People";
    const off = () => body.replaceChildren(el("div", { className: "empty" }, "People is off", button("Settings", () => go("photosSettings"))));
    ready().then(() => ask({ do: "switches" })).then(async (lines) => {
      if (!lines.some((l) => l.key === "people" && l.on)) return off();
      const o = await ask({ do: "people", hidden });
      tools.replaceChildren(...[!hidden && o.questions ? button(`Same person? ${o.questions.toLocaleString()}`, () => go("photoSame")) : null,
        !hidden && o.hidden ? menu(() => [{ label: "Hidden people", icon: "lock", onpick: () => go("photoPeople", { hidden: true }) }]) : null].filter(Boolean));
      body.replaceChildren(o.people.length ? el("div", { className: "ph-people" }, ...o.people.map((c) => card(c, () => open(c.key), hidden ? "No name" : "Add a name")))
        : el("div", { className: "empty", text: hidden ? "Nobody is hidden" : "Nobody yet" }));
    }).catch(fail);
    return page(el("div", { className: "ph-head" }, hidden ? iconButton("People", "back", () => go("photoPeople")) : null, el("h1", { text: title }), el("span", { className: "grow" }), tools), body);
  },
};

// "Same person?": a pair at a time, or all that are ticked at once
export const photoSame = {
  frame: "app",
  service: "Photos",
  ...searched,
  render() {
    const grid = el("div", { className: "ph-same" }), ticked = new Set();
    let pairs = [], busy = false;
    const say = async (same, some) => {
      if (busy || !some.length) return;
      busy = true;
      show();
      try {
        const did = await ask({ do: "personSame", same, pairs: some.map((p) => [p.one.key, p.two.key]) });
        if (did.joined.length) toast(did.joined.length === 1 ? "Joined" : `${did.joined.length} joined`, "", () => ask({ do: "personUnjoin", was: did.joined.map((j) => j.was) }).then(read, fail));
        await read();
      } catch (e) { fail(e); }
      busy = false;
      show();
    };
    const all = el("c-button", { label: "Select all", size: "small", variant: "quiet", onclick: () => { const on = ticked.size < pairs.length; ticked.clear(); if (on) for (const p of pairs) ticked.add(p); for (const c of grid.querySelectorAll("c-check")) c.checked = on; show(); } });
    const chosen = () => pairs.filter((p) => ticked.has(p));
    const no = button("Different", () => say(false, chosen())), yes = button("Same person", () => say(true, chosen()), { variant: "primary" });
    const show = () => {
      const n = ticked.size ? ` (${ticked.size})` : "";
      no.label = `Different${n}`;
      yes.label = `Same person${n}`;
      no.disabled = yes.disabled = busy || !ticked.size;
      all.label = pairs.length && ticked.size === pairs.length ? "Select none" : "Select all";
      for (const b of [all, no, yes]) b.hidden = pairs.length < 2;
    };
    const read = async () => {
      pairs = await ask({ do: "peopleSame" });
      ticked.clear();
      grid.replaceChildren(...(pairs.length ? pairs.map((p) => el("div", { className: "ph-pair" },
        pairs.length > 1 ? el("c-check", { label: "Select", bare: true, onchange: (e) => { if (e.detail) ticked.add(p); else ticked.delete(p); show(); } }) : null,
        el("div", { className: "two" }, ...[p.one, p.two].map((c) => card(c, () => open(c.key), "No name"))),
        el("div", { className: "yes" }, button("Different", () => say(false, [p])), button("Same person", () => say(true, [p])))))
        : [el("div", { className: "empty", text: "No questions" })]));
      show();
    };
    show();
    ready().then(read).catch(fail);
    return page(el("div", { className: "ph-head" }, iconButton("People", "back", () => go("photoPeople")), el("h1", { text: "Same person?" }), el("span", { className: "grow" }), all, no, yes), grid);
  },
};

// Who it is: one of the people there are, or a new name. Null: not said
function choose(title, not, { fresh = false } = {}) {
  return new Promise((answer) => {
    const list = el("div", { className: "ph-people" });
    const done = (to) => { answer(to); p.close(); };
    const name = fresh ? el("c-field", { label: "Name", maxlength: 200 }) : null;
    const body = el("div", {}, name, list);
    const p = popup({ title, body, className: "ph-who", onclose: () => answer(null),
      foot: name ? el("c-button", { label: "Save", onclick: () => { if (name.value.trim()) done({ name: name.value.trim() }); else name.focus(); } }) : null });
    ask({ do: "people" }).then((o) => list.replaceChildren(...o.people.filter((c) => c.key !== not).map((c) => card(c, () => done({ to: c.key }), "No name"))), fail);
  });
}

// The name given is somebody's: are they one?
const sameAs = (name) => new Promise((answer) => {
  const p = popup({ title: `Is this the same ${name}?`, className: "small", body: null, onclose: () => answer(null),
    foot: [button("Somebody else", () => { answer(false); p.close(); }), button("Same person", () => { answer(true); p.close(); }, { variant: "primary" })] });
});

const unjoin = (joined, back) => toast("Joined", "", () => ask({ do: "personUnjoin", was: joined.map((j) => j.was) }).then(() => open(back), fail));

/** The head of a person's photos: their name to write, in the heading, and
 * what else is said of them. What stands in the head beside it */
export function personHead(key, heading) {
  const tools = el("span", { className: "ph-people-tools" });
  let now = null;
  const join = async (to) => {
    const did = await ask({ do: "personSame", same: true, pairs: [[to, key]] });
    open(did.joined[0]?.key ?? to);
    if (did.joined.length) unjoin(did.joined, key);
  };
  const field = el("c-inline-field", { label: "Name", placeholder: "Add a name", value: "" });
  field.addEventListener("change", async () => {
    const name = field.value.trim();
    if (!now || name === now.name) return;
    try {
      let did = await ask({ do: "personName", key, name });
      if (did.same) {
        const one = await sameAs(name);
        if (one) return await join(did.same);
        if (one === null) { field.value = now.name; return; }
        did = await ask({ do: "personName", key, name, other: true });
      }
      now.name = name;
      if (did.key !== key) open(did.key); // a name makes a person of a group
    } catch (e) { field.value = now.name; fail(e); }
  });
  heading.replaceChildren(field);
  ask({ do: "person", key }).then((c) => {
    now = c;
    field.value = c.name;
    tools.replaceChildren(menu(() => [
      { label: "Same person as…", icon: "merge", onpick: async () => { const who = await choose("Same person as", c.key); if (who) join(who.to).catch(fail); } },
      { label: c.hidden ? "Show in People" : "Hide from People", icon: "lock", onpick: () => ask({ do: "personHide", key, on: !c.hidden }).then(() => go("photoPeople"), fail) },
    ]));
  }, () => go("photoPeople")); // nobody there any more: put together anew
  return [iconButton("People", "back", () => go("photoPeople")), tools];
}

// of photos selected among a person's
const of = (view) => personIn(view);
addAct({ title: "Not this person", icon: "x", views: ["person"], does: async ({ ids, view }) => {
  const did = await ask({ do: "personNot", key: of(view), ids });
  toast(ids.length === 1 ? "Taken out" : `${ids.length.toLocaleString()} taken out`);
  if (did.key === of(view)) again(); else open(did.key);
} });
addAct({ title: "Somebody else…", icon: "person", views: ["person"], does: async ({ ids, view }) => {
  const who = await choose("Who is it?", of(view), { fresh: true });
  if (!who) return false;
  const did = await ask({ do: "personNot", key: of(view), ids, ...who });
  if (did.key === of(view)) again(); else open(did.key);
} });
addAct({ title: "Use as cover", icon: "photos", views: ["person"], most: 1, does: async ({ ids, view }) => {
  const did = await ask({ do: "personCover", key: of(view), id: ids[0] });
  toast("Cover changed");
  if (did.key !== of(view)) open(did.key);
} });

/** Who is in one photo, for its details; nothing where nobody is, or People is off */
export function peopleIn(id) {
  const box = el("div", { className: "ph-people ph-in" });
  ask({ do: "peopleIn", id }).then((l) => box.append(...l.map((c) => card(c, () => open(c.key)))), () => {}); // off, or not worked out yet: the details stand without it
  return box;
}
