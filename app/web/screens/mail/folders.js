// The person's own folders in Mail: in the column beside the list, as places
// to move mail to, and dragged onto.
"use strict";

import { el, icon } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { $, invoke, fail, toast } from "../../app.js";

const own = (name) => name.split("/").at(-1); // without those it is in
const deep = (name) => name.split("/").length - 1;
const inside = (name, of) => name === of || name.startsWith(`${of}/`);
const DEEPEST = 2; // folders.rs, DEEPEST: one deeper has none in it
export const ownName = own;

function ask(title, yes, value, keep) {
  const f = el("c-field", { label: "Name", value });
  const go = el("c-button", { label: yes, onclick: () => form.requestSubmit() });
  const form = el("form", { onsubmit: async (e) => {
    e.preventDefault();
    const name = f.value.trim();
    if (!name) return f.focus();
    go.busy = true;
    try { await keep(name); p.close(); } catch (why) { fail(why); } finally { go.busy = false; }
  } }, f);
  const p = popup({ title, className: "small", body: form, foot: [el("c-button", { variant: "quiet", label: "Cancel", onclick: () => p.close() }), go] });
  f.focus();
  f.input?.select();
}
const doing = (action) => invoke("mail", { action });

// asks for a new one's name; `then(folder)` once it is made
export const newFolder = (within, then) => ask(within ? `New folder in ${own(within)}` : "New folder", "Create", "", async (name) => {
  const { folder } = await doing({ do: "folderMake", name, within });
  then(folder);
});

// `all()`: the folders; `at()`: the one shown; `show(name)`, null for the
// inbox; `put(list, to, said)`; `place(e)`: where a message is; `load()`;
// `undoes(f)`: what Z takes back; `always(e)`: a filter for mail like it;
// `folded(part)`: whether that part of the column is folded away
export function folders({ all, at, show, put, place, load, undoes, always, folded }) {
  const make = (within = null, then = show) => newFolder(within, then);
  const rename = (folder) => ask("Rename folder", "Rename", own(folder), async (name) => {
    const { folder: now } = await doing({ do: "folderRename", folder, name });
    if (at() && inside(at(), folder)) show(now + at().slice(folder.length)); else load();
  });
  async function remove(folder) {
    try {
      const { folders: gone, was } = await doing({ do: "folderRemove", folder });
      if (at() && inside(at(), folder)) show(null); else load();
      const back = async () => {
        undoes(null, back);
        shut?.then((f) => f?.());
        try {
          // (the outer ones come first by name)
          for (const g of gone) await doing({ do: "folderMake", name: own(g), within: deep(g) ? g.slice(0, g.lastIndexOf("/")) : null });
          await doing({ do: "move", moves: was });
        } catch (e) { fail(e); }
        load();
      };
      undoes(back);
      const n = was.reduce((sum, m) => sum + m.ids.length, 0);
      const shut = toast(n ? `${own(folder)} deleted, its mail is in the inbox` : `${own(folder)} deleted`, "", back);
    } catch (e) { fail(e); }
  }
  const manage = (name) => [
    ...(deep(name) < DEEPEST ? [{ label: "New folder inside", icon: "plus", onpick: () => make(name) }] : []),
    { label: "Rename", icon: "pen", onpick: () => rename(name) },
    { label: "Delete", icon: "trash", danger: true, onpick: () => remove(name) },
  ];
  // drawn anew with the column: opened by the press, not kept with the button
  const opens = async (button, items, more) => {
    try { (await import("../../kit/menu.js")).menu(button, items, more); } catch (e) { fail(e); }
  };

  // in the column: each under the one it is in
  const column = (item, head) => [el("div", { className: "rule" }),
    el("div", { className: "head-row" }, head("Folders", all().reduce((sum, f) => sum + f.unread, 0)), el("c-iconbutton", { icon: "plus", label: "New folder", size: "small", onclick: () => make() })),
    ...all().filter(({ name }) => !folded("Folders") || at() === name).map(({ name, unread }) => {
      const row = item(own(name), "folder", at() === name, () => show(name), unread, "small");
      row.dataset.to = name;
      row.title = name;
      row.style.setProperty("--deep", deep(name));
      const more = el("c-iconbutton", { icon: "more", label: `${own(name)}: rename, delete`, size: "small", onclick: () => opens(more, manage(name), { label: own(name), align: "end" }) });
      const line = el("div", { className: "folder-line" }, row, more);
      line.addEventListener("contextmenu", (e) => { e.preventDefault(); opens(more, manage(name), { label: own(name), at: { x: e.clientX, y: e.clientY } }); });
      return line;
    })];

  // on a phone, in the menu over the list
  const listed = () => [{ heading: "Folders" },
    ...all().map(({ name, unread }) => ({ label: name.replaceAll("/", " / "), icon: "folder", ...(unread ? { hint: `${unread.toLocaleString()} unread` } : {}), checked: at() === name, onpick: () => show(name) })),
    { label: "New folder", icon: "plus", onpick: () => make() },
    ...(at() ? [{ label: `Rename ${own(at())}`, icon: "pen", onpick: () => rename(at()) }, { label: `Delete ${own(at())}`, icon: "trash", danger: true, onpick: () => remove(at()) }] : []), "-"];

  // where these messages can go: anywhere but where they all are. Typed into,
  // as folders can be many; a name there is none of makes one
  const moves = async (button, list, more = {}) => {
    const go = (to, said) => put(list, to, said), there = (to) => list.every((e) => place(e) === to);
    const made = async (name) => {
      try { const { folder } = await doing({ do: "folderMake", name, within: null }); go(folder, folder); } catch (e) { fail(e); }
    };
    const to = [
      ...(there("") ? [] : [{ label: "Inbox", icon: "inbox", value: () => go("", "the inbox") }]),
      ...(there(" archived") ? [] : [{ label: "Archive", icon: "box", value: () => go(" archived", "the archive") }]),
      ...all().filter((f) => !there(f.name)).map(({ name }) => ({ label: name.replaceAll("/", " / "), icon: "folder", value: () => go(name, own(name)) })),
      { label: "New folder", icon: "plus", value: () => make(null, (name) => go(name, name)) },
      ...(list.length === 1 ? [{ label: "Always, for mail like this", icon: "filter", value: () => always(list[0]) }] : []),
    ];
    try {
      const { picker } = await import("../../kit/picker.js");
      const says = (on) => { if ("popup" in button) button.expanded = on; else button.ariaExpanded = String(on); };
      if (picker(button, { ...more, label: "Move to", items: to, onpick: (does) => does(), onnew: made, onclose: () => says(false) })) says(true);
    } catch (e) { fail(e); }
  };

  // a row pressed and moved with the mouse takes its message along, or all
  // that are selected; let go over a place in the column, they are there.
  // (Not the window's own dragging, which the app keeps for files)
  function drags(row, of, drop) {
    row.addEventListener("pointerdown", (from) => {
      if (from.pointerType === "touch" || from.button !== 0) return;
      let ghost = null, over = null, list = null;
      const on = (to) => { if (over === to) return; over?.classList.remove("over"); over = to; over?.classList.add("over"); };
      const moved = (e) => {
        if (!ghost) {
          if (Math.hypot(e.clientX - from.clientX, e.clientY - from.clientY) < 8) return;
          list = of();
          if (!list.length) { end(); return; }
          ghost = el("div", { className: "mail-drag" }, icon("mail", 16), el("span", { text: list.length > 1 ? `${list.length} messages` : list[0].subject || "(no subject)" }));
          document.body.append(ghost);
          $("view").classList.add("dragging-mail");
        }
        ghost.style.transform = `translate(${e.clientX + 12}px, ${e.clientY + 12}px)`;
        on(document.elementFromPoint(e.clientX, e.clientY)?.closest(".folder[data-to]") ?? null);
      };
      const end = () => {
        removeEventListener("pointermove", moved);
        removeEventListener("pointerup", up);
        removeEventListener("pointercancel", end);
        removeEventListener("keydown", key, true);
        ghost?.remove();
        $("view").classList.remove("dragging-mail");
        on(null);
      };
      const up = () => {
        const to = over?.dataset.to, was = ghost;
        end();
        if (!was) return;
        // the press that ends it opens nothing
        const no = (e) => { e.stopPropagation(); e.preventDefault(); };
        addEventListener("click", no, { capture: true, once: true });
        setTimeout(() => removeEventListener("click", no, true));
        if (to !== undefined) drop(list, to);
      };
      const key = (e) => { if (e.key === "Escape" && ghost) { e.preventDefault(); e.stopPropagation(); end(); } };
      addEventListener("pointermove", moved);
      addEventListener("pointerup", up);
      addEventListener("pointercancel", end);
      addEventListener("keydown", key, true);
    });
  }
  return { column, listed, moves, drags, opens, always };
}
