// Folders shared in an organisation or a family (passwords.md, Sharing): a new one, who sees it, and an
// entry put into one. The app says where one can be made: the button is there as soon as it says so
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, toast, take, status } from "../../app.js";
import { popup } from "../../kit/popup.js";
import { failure, keep } from "../../kit/failure.js";
import { movesAlong } from "./views.js";
import "../../kit/field.js";
import "../../kit/row.js";

const ask = (action) => invoke("passwords", { action });
const button = (label, onclick, variant = "primary") => el("c-button", { label, variant, onclick });
// one press at a time; what failed is said, and the popup stays as it was
const once = (b, f) => { b.addEventListener("click", async () => { if (b.disabled) return; b.disabled = true; try { await f(); } catch (e) { fail(e); } finally { b.disabled = false; } }); return b; };

// a name, and where: everybody there who may see such folders sees it
export function newFolder(places, done) {
  const name = el("c-field", { label: "Name", placeholder: "Household" });
  const where = el("c-select", { label: "Shared in", options: places.map((p) => ({ value: p.id, label: p.title })), value: places[0].id });
  const p = popup({ title: "New shared folder", className: "small",
    body: el("div", { className: "pw-sharing" }, name, where, el("p", { className: "c-popup-text", text: "Everyone there sees what is in it. You can add others afterwards." })),
    foot: [button("Cancel", () => p.close(), "quiet"), once(el("c-button", { label: "Create" }), async () => {
      if (!name.value.trim()) { toast("Give it a name", "error"); return; }
      const made = await ask({ do: "sharedNew", org: where.value, name: name.value.trim() });
      p.close();
      await done(made.id);
    })] });
}

const may = (rung) => (rung === "write" ? "Can view and change" : "Can view");

// who sees a folder, and adding or taking off somebody: each asks for the PIN again
export function people(folder) {
  const body = el("div", { className: "pw-sharing" }, el("c-empty", { quiet: true, title: "Looking up who sees it" }));
  const p = popup({ title: `People in ${folder.name}`, body });
  const pin = (id) => (status?.needsPin ? el("c-pin", { id, label: "Device PIN" }) : null);
  const send = async (what, person, id, rung, name) => {
    const v = await ask({ do: what, folder: folder.id, person, rung, pin: status?.needsPin ? take(id) : null });
    // made: why the people could not be read again is for Recent errors, and they are shown as they are now
    if (v.unkept) keep(failure(v.unkept));
    if (what === "sharedUninvite") off.push(name);
    draw(v.members ? v : changed(what, person, rung));
  };
  // whoever was taken off keeps what they saw: those passwords are changed where they are used
  const off = [];
  const change = () => el("div", { className: "pw-off" },
    el("c-notice", { tone: "warn", text: `${off.join(" and ")} could see ${folder.items.length === 1 ? "this entry" : "these entries"}, and may have kept ${folder.items.length === 1 ? "it" : "them"}. Change the passwords where they are used:` }),
    el("div", { className: "rows" }, ...folder.items.map((r) => el("c-row", { title: r.name, meta: r.login?.username || "" }))));
  let last;
  const changed = (what, person, rung) => {
    const x = [...last.members, ...last.others].find((m) => m.key === person);
    const others = last.others.filter((m) => m !== x), members = last.members.filter((m) => m !== x);
    return what === "sharedInvite" ? { ...last, others, members: [...members, { ...x, rung, invited: true, canRemove: true }] } : { ...last, members, others: [...others, { key: person, username: x.username }] };
  };
  const draw = (v) => {
    last = v;
    const row = (x) => {
      const r = el("c-row", { icon: "person", title: x.me ? `${x.username} (you)` : x.username, meta: `${may(x.rung)} · ${x.invited ? "added to this folder" : `in ${folder.accountName}`}`, action: x.canRemove ? "Remove" : undefined });
      r.onaction = () => {
        const line = el("div", { className: "pw-line" }, pin("folder-pin-off"), button("Keep", () => line.replaceWith(row(x)), "quiet"), once(el("c-button", { label: `Remove ${x.username}`, variant: "danger" }), () => send("sharedUninvite", x.key, "folder-pin-off", undefined, x.username)));
        r.replaceWith(line);
      };
      return r;
    };
    const who = el("c-select", { label: "Person", options: v.others.map((o) => ({ value: o.key, label: o.username })), value: v.others[0]?.key });
    const rung = el("c-select", { label: "They", options: [{ value: "read", label: may("read") }, { value: "write", label: may("write") }], value: "read" });
    body.replaceChildren(...[off.length && folder.items.length ? change() : null, ...v.members.map(row),
      v.canManage && v.others.length ? el("div", { className: "pw-sharing-add" }, who, rung, pin("folder-pin"), once(el("c-button", { label: "Add" }), () => send("sharedInvite", who.value, "folder-pin", rung.value))) : null].filter(Boolean));
  };
  ask({ do: "sharedPeople", folder: folder.id }).then(draw).catch((e) => body.replaceChildren(el("c-empty", { failure: e })));
}

// an entry of one's own put into a shared folder: from then on it is everybody's there
export function moveInto(item, folders, done) {
  const to = el("c-select", { label: "Folder", options: folders.map((f) => ({ value: f.id, label: f.name })), value: folders[0].id });
  const p = popup({ title: `Share ${item.name}`, className: "small",
    body: el("div", { className: "pw-sharing" }, to, el("p", { className: "c-popup-text", text: `Everyone in the folder sees it, ${movesAlong(item)}, and can use them. It moves there from your own entries.` })),
    foot: [button("Cancel", () => p.close(), "quiet"), once(el("c-button", { label: "Move it there" }), async () => {
      await ask({ do: "sharedMove", id: item.id, folder: to.value });
      p.close();
      await done(to.value);
    })] });
}
