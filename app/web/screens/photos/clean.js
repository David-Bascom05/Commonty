// Clean up (docs/design/photos-similar.md): what there is of each kind and how
// much space it takes, and one kind as a long list with what goes of each
// group marked beforehand. Nothing goes before the one button on that page is
// pressed, which says how many photos and how much space it is.
"use strict";

import "../../kit/button.js";
import { el, icon } from "../../kit/dom.js";
import { invoke, go, fail, toast, size as bytes } from "../../app.js";
import { iconButton as act } from "../../shared/photo/parts.js";
import { forgetMonths, ready, side } from "./photos.js";
import { heading as monthName } from "./said.js";
import { approve, giving, went } from "./approving.js";
import { approval, arranged, choosing, freed, said } from "./choices.js";
import { groupList } from "./grouplist.js";
import { many } from "./many.js";

const ask = (what, more = {}) => invoke("photos", { action: { do: what, ...more } });
// facts of so many in one request (photos_compare.rs)
const AT_ONCE = 1000;
const n = (x, one, more = `${one}s`) => `${x.toLocaleString()} ${x === 1 ? one : more}`;
const KINDS = {
  // what programs on this computer proposed, and no one approved yet
  proposed: { label: "Proposed", icon: "terminal", none: "Nothing proposed" },
  copies: { label: "Copies", icon: "copy", none: "No copies" },
  series: { label: "Series", icon: "queue", none: "No series" },
  edited: { label: "Edited copies", icon: "adjust", none: "No edited copies" },
  blurred: { label: "Blurred", icon: "blur", loose: true, none: "No blurred photos" },
  clutter: { label: "Clutter", icon: "box", loose: true, none: "No clutter" },
  videos: { label: "Large videos", icon: "film", loose: true, none: "No large videos" },
};

// the kind looked at last, as it was left for Compare. Gone at a lock
let left = null;
export const forgetClean = () => { left = null; };

// `kind`: none, and it is the page of all kinds. `album`: of that album alone
export const photoClean = {
  frame: "app",
  service: "Photos",
  sub: true,
  render(p) {
    const out = () => (p.album ? go("photoAlbum", { album: p.album }) : p.kind ? go("photoClean", {}) : go("photos", {}));
    this.back = () => { out(); return true; };
    const main = el("main", { className: "ph-main" }, p.kind ? oneKind(p, out) : kinds());
    return el("div", { className: `ph-page ${p.kind ? "ph-timeline" : "ph-full"}` }, side("clean"), main);
  },
};

function kinds() {
  left = null;
  const note = el("span", { className: "ph-note", role: "status", text: "Loading" }), list = el("div", { className: "ph-kinds" });
  ready().then(() => ask("clean")).then(({ kinds: all, left: more }) => {
    note.textContent = more ? `${n(more, "photo")} not looked at yet` : "";
    list.replaceChildren(...all.map((k) => {
      const is = KINDS[k.key], groups = is.loose ? "" : n(k.sets, "group");
      return el("button", { type: "button", className: "ph-kind", disabled: !k.sets, dataset: { kind: k.key }, onclick: () => go("photoClean", { kind: k.key }) }, // a whole line is the button: the kit has none
        icon(is.icon, 20), el("span", { className: "name", text: is.label }),
        el("span", { className: "much", text: k.sets ? [groups, n(k.photos, k.key === "videos" ? "video" : "photo")].filter(Boolean).join(" · ") : "None" }),
        el("span", { className: "space", text: k.sets && k.space ? bytes(k.space) : "" }));
    }));
  }).catch((e) => { note.textContent = ""; fail(e); });
  return [el("div", { className: "ph-head" }, el("h1", { text: "Clean up" }), note), list];
}

function oneKind(p, out) {
  const is = KINDS[p.kind], album = p.album;
  const title = el("h1", { text: is.label }), note = el("span", { className: "ph-note", role: "status", text: "Loading" });
  const undo = act("Undo", "undo", () => { if (at?.choices.undo()) draw(); }, { key: "U", className: "ph-plain" });
  const each = el("c-button", { label: "One by one", size: "small", variant: "secondary", onclick: () => compare(0) });
  const other = p.kind === "clutter" ? el("c-button", { label: "", size: "small", onclick: () => archive() }) : null;
  const button = el("c-button", { label: "", size: "small", variant: other ? "secondary" : "primary", onclick: () => trash() });
  const gives = giving();
  const body = el("div", { className: "ph-clean-body" });
  const controls = [undo, is.loose ? null : each, button, other].filter(Boolean);
  const keys = (k) => {
    if (!title.isConnected) { document.removeEventListener("keydown", keys); return; }
    if (k.target.closest?.("input[type=text], textarea, .c-veil") || k.altKey || k.shiftKey) return;
    if (k.key.toLowerCase() === "u" && !k.ctrlKey && !k.metaKey || k.key.toLowerCase() === "z" && (k.ctrlKey || k.metaKey)) { k.preventDefault(); if (at?.choices.undo()) draw(); }
  };
  document.addEventListener("keydown", keys);

  let at = null, list = null, busy = false;
  const mine = () => `${p.kind} ${album ?? ""}`;
  // those an approval of all is given to, one of which all is kept too: it
  // was gone through then
  const approved = () => at.groups.map((_, i) => i).filter((i) => at.groups[i].in && (!is.loose && !album || at.choices.going(i).length));
  const kept = (i) => { const go = new Set(at.choices.going(i)); return at.groups[i].ids.filter((id) => !go.has(id)); };

  async function load() {
    const was = left?.of === mine() ? said(left.groups, left.choices) : undefined;
    try {
      await ready();
      const r = await ask("cleanSets", { kind: p.kind, album });
      const groups = arranged(r.sets, is.loose, was), ids = groups.flatMap((g) => g.ids), facts = new Map();
      // one gone through in Compare was looked at
      for (const g of groups) if (left?.of === mine() && left.seen.has(g.ids.join())) g.in = true;
      for (let i = 0; i < ids.length; i += AT_ONCE) for (const f of await ask("compare", { ids: ids.slice(i, i + AT_ONCE) })) facts.set(f.id, f);
      // what left meanwhile is in no group
      const there = groups.filter((g) => g.ids.every((id) => facts.has(id)));
      if (title.isConnected) show({ groups: there, facts, more: r.more });
    } catch (e) { note.textContent = ""; fail(e); }
  }
  function show({ groups, facts, more }) {
    at = { groups, facts, more, choices: choosing(groups) };
    left = { of: mine(), groups, choices: at.choices, seen: left?.of === mine() ? left.seen : new Set() };
    const unsure = groups.findIndex((g) => g.sure === false);
    list = groupList({
      groups, choices: at.choices, facts, which: groups.map((_, i) => i), changed: () => draw(),
      open: compare, opens: is.loose ? "Look" : "Compare", icons: album ? "x" : p.kind === "clutter" ? "check" : "trash",
      title: (i) => (i !== unsure ? null : p.kind === "proposed" ? "Proposed by programs on this computer" : "Less sure: look at these first"),
      name: is.loose ? (i) => (!groups[i].first ? null : p.kind === "videos" ? n(groups.reduce((s, g) => s + g.ids.length, 0), "video") : monthOf(facts.get(groups[i].ids[0]))) : undefined,
      turnIn: is.loose ? null : (i, on) => { groups[i].in = on; },
      all: is.loose ? turnMonth : null,
      tag: (id) => tagOf(facts.get(id)),
    });
    list.root.classList.toggle("keeps", p.kind === "clutter");
    body.replaceChildren(groups.length ? list.root : el("p", { className: "ph-empty", text: is.none }));
    draw();
  }
  const monthOf = (f) => { const d = new Date((f.taken + f.offset * 60) * 1000); return monthName(d.getUTCFullYear() * 100 + d.getUTCMonth() + 1); };
  const tagOf = (f) => (!f ? "" : p.kind === "edited" ? (f.edit ? "Edited" : "Original") : ["copies", "videos"].includes(p.kind) ? bytes(f.bytes) : "");
  function turnMonth(i) {
    const set = at.groups.map((g, j) => [g.set, j]).filter(([s]) => s === at.groups[i].set).map(([, j]) => j);
    at.choices.turnAll(set, set.some((j) => at.choices.going(j).length < at.groups[j].ids.length));
  }
  function draw() {
    const which = approved(), ids = which.flatMap((i) => at.choices.going(i));
    const free = bytes(freed(ids, at.facts)), some = at.groups.length > 0;
    note.textContent = [ids.length ? `${n(ids.length, p.kind === "videos" ? "video" : "photo")} · ${free}` : "", at.more ? `${n(at.more, "more group")} after these` : ""].filter(Boolean).join(" · ");
    const say = (b, label) => { if (b.label !== label) b.label = label; };
    say(button, album ? (ids.length ? `Take ${ids.length.toLocaleString()} out of the album` : "Take out of the album")
      : is.loose ? "Move to Trash" : which.length ? `Approve ${n(which.length, "group")}` : "Approve");
    if (other) { say(other, ids.length ? `Archive ${ids.length.toLocaleString()}` : "Archive"); other.disabled = busy || !ids.length; }
    button.disabled = busy || !which.length;
    undo.disabled = busy || !at.choices.marked;
    for (const c of controls) c.hidden = !some;
    gives.draw(at.choices, at.groups, at.facts, is.loose || album ? [] : which);
    list.draw();
  }

  // gone through beside each other, from this group on; what is said there is approved there
  function compare(from) {
    const { groups } = at;
    const some = is.loose ? groups.filter((g) => g.set === groups[from].set) : groups.slice(from);
    for (const g of some.slice(0, is.loose ? 0 : 1)) left.seen.add(g.ids.join());
    go("photoCompare", { groups: some.map(({ ids, best, loose, least }) => ({ ids, best, loose, least, clean: !loose && !album })), back: ["photoClean", { kind: p.kind, album }], shows: is.loose ? 1 : undefined });
  }

  // what was done is no longer in the list
  function without(ids, done, again) {
    const gone = new Set(ids);
    if (again || at.more) { left = { ...left, groups: at.groups, choices: at.choices }; return load(); }
    const was = said(at.groups, at.choices), over = new Set(done);
    const groups = at.groups.map((g, i) => ({ ...g, go: at.choices.going(i).filter((id) => !gone.has(id)), ids: is.loose ? g.ids.filter((id) => !gone.has(id)) : g.ids })).filter((g, i) => (is.loose ? g.ids.length : !over.has(i)));
    if (is.loose) for (let i = groups.length - 1; i >= 0; i--) groups[i].first = groups[i - 1]?.set !== groups[i].set;
    if (was.size) show({ groups, facts: at.facts, more: 0 });
    return Promise.resolve();
  }
  const back = (f) => () => f().then(() => { forgetMonths(); toast("Undone"); if (title.isConnected) { left = null; load(); } }, fail);
  async function working(f) {
    if (busy) return;
    busy = true;
    button.busy = true;
    draw();
    try { await f(); } catch (e) { fail(e); } finally { busy = false; button.busy = false; if (title.isConnected) draw(); }
  }
  const trash = () => working(async () => {
    const which = approved(), ids = which.flatMap((i) => at.choices.going(i));
    if (album) return takeOut(which, ids);
    const groups = approval(at.choices, at.groups, at.facts, which.filter((i) => at.choices.going(i).length), gives.wanted);
    const r = await approve(groups, (so) => { if (so) note.textContent = `${so.toLocaleString()} of ${ids.length.toLocaleString()}`; });
    forgetMonths();
    const through = is.loose || r.stopped ? [] : which.filter((i) => !r.changed.includes(i)).map(kept);
    await went(through);
    const undone = back(async () => { await r.undo(); await went(through, false); });
    if (r.went.length) toast(`${n(r.went.length, "photo")} in Trash`, "long", undone);
    else if (through.length) toast("All kept", "", undone);
    if (r.stopped) fail(r.stopped);
    if (r.changed.length) toast(`${n(r.changed.length, is.loose ? "photo" : "group")} changed meanwhile. Look again`, "long");
    if (title.isConnected) await without(r.went, which, Boolean(r.changed.length || r.stopped));
  });
  const archive = () => working(async () => {
    const ids = approved().flatMap((i) => at.choices.going(i)), { facts } = at;
    const did = many("archive", ids, { on: true, undone: () => { forgetMonths(); if (title.isConnected) { left = null; load(); } } });
    await without(ids, [], false); // gone from the page at once
    const done = new Set(await did);
    forgetMonths();
    if (ids.some((id) => !done.has(id) && facts.has(id)) && title.isConnected) await load();
  });
  async function takeOut(which, ids) {
    const a = await ask("album", { album });
    await ask("albumRemove", { album, ids });
    toast(`${n(ids.length, "photo")} taken out of the album`, "long", back(async () => {
      await ask("albumAdd", { album, ids });
      if (a.manual) await ask("albumOrder", { album, ids: a.entries.map((e) => e.id) });
    }));
    await without(ids, which, false);
  }

  load();
  return [el("div", { className: "ph-head ph-clean-head" }, act("Back", "back", out, { className: "ph-plain" }), title, note, el("span", { className: "grow" }), ...controls), gives.root, body];
}
