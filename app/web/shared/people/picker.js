// Picking one person, wherever someone is added (docs/design/people.md): the
// person's friends first, then the others the place already knows (who plays on
// the same servers), and anyone else by their whole
// username. There is no list of all users to pick from, and typing part of a
// name offers nobody new.
//   const who = picker({ label: "Person", known: [{ id, name }], without: [id] });
// `value` and `onType(text)` keep what is typed when the page is drawn again.
//   const { id, name } = await who.pick();   // throws words to show
"use strict";

import "../../kit/field.js";
import { el } from "../../kit/dom.js";
import { avatar } from "./avatar.js";
import { invoke, status } from "../../app.js";

const people = (action) => invoke("people", { action });
// so many are offered before anything is typed
const MOST = 8;

export function picker({ id, label = "Person", known = [], without = [], autofocus = false, value = "", onType = () => {} }) {
  const out = new Set(without);
  let friends = [];
  // whoever this person blocked is offered nowhere; typed in full they are found
  let blocked = new Set();
  let picked = null;
  const field = el("c-field", { id, label, placeholder: "Their exact username", autofocus, value });
  const offers = el("div", { className: "people-offers", role: "group", ariaLabel: "People you know" });
  const box = el("div", { className: "people-picker" }, field, offers);
  const typed = () => field.value.trim().replace(/^@/u, "").toLowerCase();
  const all = () => {
    const seen = new Set(out);
    return [...friends.map((p) => ({ ...p, friend: true })), ...known.filter((p) => !blocked.has(p.id))]
      .filter((p) => p.name && !seen.has(p.id) && seen.add(p.id));
  };
  const draw = () => {
    const t = typed();
    const list = all().filter((p) => [p.name, p.face?.name ?? ""].some((n) => n.toLowerCase().includes(t)));
    offers.hidden = !list.length;
    offers.replaceChildren(...list.slice(0, MOST).map((p) => el("button", { // a person: face, name and tag
      type: "button", ariaPressed: String(picked?.id === p.id), dataset: { id: p.id },
      onclick: () => { picked = p; field.value = p.name; onType(p.name); draw(); },
    }, avatar(p),
    el("span", { className: "pname", text: p.name }), p.friend ? el("span", { className: "tag", text: p.face?.name || "Friend" }) : null)));
  };
  field.addEventListener("input", () => { picked = null; onType(field.value); draw(); });
  draw();
  // a guest has no friends and finds nobody (games.md, Guests)
  if (!status?.guest) people({ do: "list" }).then((l) => { friends = l.friends; blocked = new Set(l.blocked.map((p) => p.id)); draw(); }).catch(() => {}); // a username typed does without them

  box.pick = async () => {
    if (picked) return { id: picked.id, name: picked.name };
    const t = typed();
    if (!t) throw new Error("Choose someone, or type their exact username.");
    const one = all().find((p) => p.name.toLowerCase() === t);
    if (one) return { id: one.id, name: one.name };
    const p = await people({ do: "find", name: t });
    if (p.me) throw new Error("That is you.");
    if (out.has(p.id)) throw new Error(`${p.name} is in already.`);
    return { id: p.id, name: p.name };
  };
  return box;
}
