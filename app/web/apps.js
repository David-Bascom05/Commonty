// Apps (docs/design/app.md, Apps): every app the window knows, and which are
// on. The person's choice is the account's (the app keeps it in the
// account's storage, every device follows); an organisation may hide apps in
// its space too. Home, Search and the screens ask here; Settings, Apps
// changes it, at once here and behind in the app
"use strict";

import { invoke, status } from "./app.js";
import { currentSpace } from "./space.js";

// `service`: the screens' header name; `section`: the space service it is;
// `background`: what stops on the person's devices when it is off
export const catalog = [
  { key: "mail", name: "Mail", icon: "mail", tile: "", screen: "mail", service: "Mail",
    about: "Your email, with an address for every site", background: "New-mail notifications stop on your devices." },
  { key: "files", name: "Files", icon: "folder", tile: "files", screen: "files", service: "Files", section: "files",
    about: "Your files, kept on your boxes" },
  { key: "photos", name: "Photos", icon: "photos", tile: "photos", screen: "photos", service: "Photos", section: "photos",
    about: "Your photos and videos, backed up and in albums" },
  { key: "git", name: "Git", icon: "branch", tile: "git", screen: "git", service: "Git", section: "git",
    about: "Code, repositories and pull requests" },
  { key: "games", name: "Games", icon: "game", tile: "games", screen: "games", service: "Games",
    about: "Game servers for you and your friends" },
  { key: "computers", name: "Computers", icon: "laptop", tile: "computers", screen: "computers", service: "Computers",
    about: "Computers on your boxes, reached from anywhere" },
  { key: "sites", name: "Sites", icon: "globe", tile: "sites", screen: "sites", service: "Sites",
    about: "Websites served from your boxes" },
];

export const byKey = (key) => catalog.find((a) => a.key === key);

// the apps this build has, as the app says
export function built() {
  const has = status?.apps ?? [];
  return catalog.filter((a) => has.includes(a.key));
}

// the person's choices changed here, until the app has them
const pending = new Map();
// an organisation's, by its id, read behind
const spaces = new Map();
const watchers = new Set();

export function onApps(fn) { watchers.add(fn); }
function changed() { for (const f of watchers) f(); }

const choices = () => ({ ...status?.settings?.apps, ...Object.fromEntries(pending) });
const now = () => Math.floor(Date.now() / 1000);

// on for the person
export function mineOn(key) { return choices()[key]?.on !== false; }

// on in an organisation's space, as the organisation chose
export function spaceOn(id, key) { return spaces.get(id)?.[key]?.on !== false; }

// on here: for the person and, in an organisation's space, there too
export function appOn(key, space = currentSpace()) {
  if (!mineOn(key)) return false;
  return !space?.id || spaceOn(space.id, key);
}

// the screen's app, by its header name: a screen of an app turned off is not shown
export function screenOn(service) {
  const a = catalog.find((x) => x.service === service);
  return !a || appOn(a.key);
}

// The person turns one on or off: here at once, then the app keeps it
export async function setMine(key, on) {
  const choice = { on, at: now() };
  pending.set(key, choice);
  changed();
  try {
    const r = await invoke("apps", { action: { do: "set", app: key, on } });
    if (status?.settings) status.settings.apps = r.apps;
  } finally {
    // a later change of the same app waits for its own answer
    if (pending.get(key) === choice) pending.delete(key);
    changed();
  }
}

// An organisation's choice for its space, by someone who manages it
export async function setSpace(id, key, on) {
  const was = spaces.get(id) ?? {};
  spaces.set(id, { ...was, [key]: { on, at: now() } });
  changed();
  try {
    const r = await invoke("apps", { action: { do: "setSpace", space: id, app: key, on } });
    spaces.set(id, r.apps);
  } catch (e) {
    spaces.set(id, was);
    throw e;
  } finally {
    changed();
  }
}

// each organisation's choice, read behind; Home is drawn again if one hides something
export function loadSpaceApps(list) {
  for (const s of list) {
    if (!s.id) continue;
    invoke("apps", { action: { do: "space", space: s.id } }).then((r) => {
      if (JSON.stringify(spaces.get(s.id) ?? {}) === JSON.stringify(r.apps)) return;
      spaces.set(s.id, r.apps);
      changed();
    }).catch(() => { /* shown as on until it is read */ });
  }
}

// what is still running for each app: { key: [{ id, name }] }
export async function running() {
  return (await invoke("apps", { action: { do: "read" } })).running ?? {};
}

export async function stop(key, ids) {
  return invoke("apps", { action: { do: "stop", app: key, ids } });
}

// the device's copy changed (another device's choice came with a sync)
export function settingsChanged(before, after) {
  if (JSON.stringify(before ?? {}) !== JSON.stringify(after ?? {})) changed();
}
