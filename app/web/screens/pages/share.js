// Who has a page: the panel under "Share". A person is asked in by their username, those of
// one's own spaces offered as it is typed, to change the page or only to read it. Who has it is
// the access record's (docs/design/pages.md, Permissions and keys)
"use strict";

import { el, icon } from "../../kit/dom.js";
import "../../kit/field.js";
import "../../kit/select.js";
import "../../kit/pin.js";
import { named } from "./people.js";

const MAY = [{ value: "write", label: "Can edit" }, { value: "read", label: "Can view" }];

// `has`: what `people` answered. ask(action), known(): the people of one's spaces,
// needsPin(), copy(), done(answer, words): something changed, fail(e)
export function sharePanel(page, has, { ask, known, needsPin, copy, done, fail, note }) {
  const box = el("div", { className: "pshare" });
  const list = el("div", { className: "pwho" }), say = el("p", { className: "pshare-say", role: "alert", hidden: true });
  const pin = has.manage && needsPin() ? el("c-pin", { label: "Device PIN" }) : null;
  let busy = false;
  // one change at a time; what is wrong is said in the panel, where the name still stands
  const change = async (action, words, button) => {
    if (busy) return false;
    if (pin && !pin.complete) { pin.focus(); return false; }
    busy = true;
    say.hidden = true;
    if (button) button.busy = true;
    try {
      const now = await ask({ ...action, page, pin: pin?.value ?? null });
      has = now;
      draw();
      done(now, words);
      return true;
    } catch (e) {
      say.textContent = String(e?.message ?? e);
      say.hidden = false;
      draw();
      return false;
    } finally {
      busy = false;
      if (pin) pin.value = "";
      if (button) button.busy = false;
    }
  };
  const row = (p) => {
    const owner = p.rung === "owner";
    const may = owner || !has.manage ? el("span", { className: "pmay", text: owner ? "Owner" : MAY.find((m) => m.value === p.rung).label })
      : el("c-select", { bare: true, size: "small", label: `What ${p.name} may do`, options: [...MAY, { value: "none", label: "Remove" }], value: p.rung });
    may.addEventListener("change", (e) => {
      const to = e.detail;
      change(to === "none" ? { do: "unshare", person: p.key } : { do: "share", person: p.key, rung: to },
        to === "none" ? `${p.name} no longer has this page` : `${p.name} ${to === "read" ? "can view" : "can edit"} this page`);
    });
    return el("div", { className: "pone", dataset: { key: p.key } }, icon("person", 16), el("span", { className: "pname", text: p.me ? `${p.name} (you)` : p.name }), may);
  };
  const draw = () => list.replaceChildren(...has.people.map(row));
  draw();
  if (has.manage) {
    const offers = el("div", { className: "poffers", hidden: true });
    const name = el("c-field", { label: "Username", placeholder: "Username", autocomplete: "off" });
    const rung = el("c-select", { bare: true, label: "What they may do", options: MAY, value: "write" });
    const send = el("c-button", { label: "Invite", type: "submit" });
    let all = [];
    const offer = () => {
      const had = new Set(has.people.map((p) => p.key)), words = name.value.trim().replace(/^@/, "");
      const l = named(all.filter((p) => !p.me && !had.has(p.key)), words).filter((p) => p.name !== words);
      offers.replaceChildren(...l.map((p) => el("c-button", { label: p.name, icon: "person", variant: "quiet", size: "small", onclick: () => { name.value = p.name; offers.hidden = true; send.button?.focus(); } })));
      offers.hidden = !l.length;
    };
    known().then((l) => { all = l; offer(); }, () => {}); // only the offers are missing then: any name can be typed
    name.addEventListener("input", () => { say.hidden = true; offer(); });
    box.append(el("form", { className: "pinvite", onsubmit: async (e) => {
      e.preventDefault();
      const who = name.value.trim().replace(/^@/, "");
      if (!who) { name.focus(); return; }
      offers.hidden = true;
      if (await change({ do: "share", name: who, rung: rung.value }, `${who} ${rung.value === "read" ? "can view" : "can edit"} this page`, send)) { name.value = ""; offer(); }
    } }, el("div", { className: "pask" }, name, rung, send), offers, pin, say));
    if (note) box.append(el("p", { className: "pnote", text: note }));
  }
  if (has.space) box.append(el("p", { className: "pnote", text: `Everyone in ${has.space} has this page.` }));
  box.append(list, el("c-button", { className: "pcopy", label: "Copy link", icon: "clip", variant: "quiet", size: "small", onclick: () => copy().catch(fail) }));
  return box;
}
