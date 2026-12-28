// Spaces (docs/design/app.md, Spaces): the person's own things, or one
// organisation's. The header's switcher picks one; Home, Files, Git and
// Search then show only that space's things and the services the person has
// there. The last one is remembered on this device (the `space` setting)
"use strict";

import { invoke, isOpen, status, settingsWrite } from "./app.js";

let spaces = null;
let invited = [];
let picked;
const watchers = new Set();

// own space first, then each organisation by place
const colours = ["green", "navy", "amber", "teal", "plum"];

export function spaceList() {
  return (spaces ?? []).map((s, i) => ({ ...s, colour: colours[i % colours.length] }));
}

// the organisations this person is invited to, and not in yet
export function invitations() { return invited; }

// the current space; none while the list is not read, or with nothing but one's own
export function currentSpace() {
  const list = spaceList();
  const id = picked !== undefined ? picked : status?.settings?.space ?? null;
  return list.find((s) => s.id === id) ?? list[0] ?? null;
}

// an organisation's space, not the person's own
export function inOrg() {
  return Boolean(currentSpace()?.id);
}

// whether the current space has this service
export function hasService(s) {
  const c = currentSpace();
  return !c || c.sections.includes(s);
}

export function onSpaces(fn) { watchers.add(fn); }

export async function loadSpaces() {
  if (!isOpen() || !status.account || !status.organisations) return;
  try {
    const r = await invoke("org", { action: { do: "spaces" } });
    const was = JSON.stringify([spaces, invited, currentSpace()?.id]);
    spaces = r.spaces;
    invited = r.invited ?? [];
    picked ??= r.current;
    if (JSON.stringify([spaces, invited, currentSpace()?.id]) !== was) for (const f of watchers) f();
  } catch { /* the switcher shows once the list is read */ }
}

export async function pickSpace(id) {
  picked = id;
  try { await settingsWrite(() => invoke("set_setting", { name: "space", value: id })); } catch { /* kept for this run */ }
}
