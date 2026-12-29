// A project's guests (docs/design/projects.md, A guest on one project): who
// outside its team was given it, and adding or taking out one. Nothing is
// kept here but what was last read, until the next lock
"use strict";

import { el, icon } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { invoke, status, toast } from "../../app.js";
import { face } from "./symbols.js";

const read = new Map(); // by project: { guests, space, at, can }
export function forgetGuests() { read.clear(); }

const names = (g) => g.map((x) => x.name).join(", ");

// The button among a project's properties: its guests' faces, or a symbol to
// add the first. Nothing where a guest cannot be: a team that is the person's
// own. `kit`: projects.js's ask, draw and fail
export function guestsButton(p, m, kit) {
  if (!m.space || !["manage", "owner"].includes(m.rung)) return null;
  const at = read.get(p.id);
  if (!at) kit.ask({ do: "guests", project: p.id }).then((a) => { read.set(p.id, a); kit.draw(); }, kit.fail);
  if (at && !at.can) return null;
  const g = at?.guests ?? [], few = g.slice(0, 4);
  const words = g.length ? `Guests: ${names(g)}` : "Add a guest";
  return el("button", { type: "button", className: "pj-sym pj-guests", dataset: { prop: "Guests" }, ariaLabel: words, ariaHasPopup: "dialog", title: words, onclick: () => open(p, kit) }, // not the kit's: one of a row of symbols
    ...(few.length ? few.map((x) => face(x.name)) : [icon("invite", 14), el("span", { className: "w", text: "Guests" })]),
    g.length > few.length ? el("span", { className: "w", text: `+${g.length - few.length}` }) : null);
}

function open(p, kit) {
  const list = el("div", { className: "pj-guest-list" });
  const name = el("c-field", { label: "Username", placeholder: "ravi", autofocus: true });
  const pin = status?.needsPin ? el("c-pin", { label: "Device PIN" }) : null;
  const add = el("c-button", { label: "Add guest", type: "submit" });
  const form = el("form", { className: "pj-guest-add", onsubmit: (e) => { e.preventDefault(); doing(put); } },
    el("p", { className: "pj-quiet", text: `Guests read “${p.name}”, comment and make issues in it. They see nothing else of the team.` }), name, pin);
  const pop = popup({ title: "Guests", className: "small", body: el("div", { className: "pj-create-body" }, list, form), foot: add });
  add.addEventListener("click", () => form.requestSubmit());

  // the PIN goes with one change, and is asked for again with the next
  const take = () => {
    if (!pin) return null;
    if (!pin.complete) { pin.focus(); return undefined; }
    const typed = pin.value;
    pin.value = "";
    return typed;
  };
  let busy = false;
  async function doing(what) {
    if (busy) return;
    busy = add.disabled = true;
    try { await what(); } catch (e) { kit.fail(e); } finally { busy = add.disabled = false; }
  }
  const act = async (action) => {
    const v = await invoke("org", { action: { ...action, id: read.get(p.id).space } });
    if (v.syncError) toast(`Your change was saved. Shared items are still synchronising: ${v.syncError}`);
    return v;
  };
  async function put() {
    const who = name.value.trim().toLowerCase().replace(/^@/, "");
    if (!who) { name.focus(); return; }
    const typed = take();
    if (typed === undefined) return;
    // the project's own place, made with the first guest
    const at = await kit.ask({ do: "guests", project: p.id, make: true });
    read.set(p.id, at);
    const here = (await act({ do: "read" })).people.find((x) => x.username === who);
    if (here?.role) { toast(`${who} is in this space already, and sees the whole team`, "error"); return; }
    // someone with another project's grant is in the record by their key
    await act({ ...(here ? { do: "grant", who: { person: here.key } } : { do: "add", username: who }), rung: "write", at: at.at, pin: typed });
    read.get(p.id).guests = [...at.guests.filter((x) => x.name !== who), { key: here?.key ?? null, name: who }];
    name.value = "";
    toast(`${who} is a guest on ${p.name}`);
    again();
  }
  async function out(g) {
    const typed = take();
    if (typed === undefined) return;
    const at = read.get(p.id);
    const key = g.key ?? (await act({ do: "read" })).people.find((x) => x.username === g.name)?.key;
    await act({ do: "ungrant", who: { person: key }, at: at.at, pin: typed });
    at.guests = at.guests.filter((x) => x.name !== g.name);
    toast(`${g.name} no longer has ${p.name}`);
    again();
  }
  function draw() {
    list.replaceChildren(...(read.get(p.id)?.guests ?? []).map((g) => el("div", { className: "pj-guest" }, face(g.name), el("span", { className: "name", text: g.name }),
      el("c-iconbutton", { icon: "x", label: `Take ${g.name} out`, size: "small", onclick: () => doing(() => out(g)) }))));
  }
  function again() { draw(); kit.draw(); if (pop.el.isConnected) name.focus(); }
  draw();
}
