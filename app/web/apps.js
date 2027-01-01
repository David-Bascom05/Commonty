// Apps (docs/design/app.md, Apps): every app the window knows, and which are
// on. The choice is the account's (the app keeps it in the account's
// storage, every device follows). Home, Search and the screens ask here;
// Settings, Apps changes it, at once here and behind in the app
"use strict";

import { invoke, status, settingsWrite } from "./app.js";
import { currentSpace, loadSpaces, spaceList } from "./space.js";

// `service`: the screens' header name;
// `background`: what stops on the person's devices when it is off
export const catalog = [
  { key: "mail", name: "Mail", icon: "mail", tile: "", screen: "mail", service: "Mail",
    about: "Your email, with an address for every site", background: "New-mail notifications stop on your devices." },
  { key: "files", name: "Files", icon: "folder", tile: "files", screen: "files", service: "Files",
    about: "Your files, kept on your boxes" },
  { key: "photos", name: "Photos", icon: "photos", tile: "photos", screen: "photos", service: "Photos",
    about: "Your photos and videos, backed up and in albums" },
  { key: "movies", name: "Movies", icon: "film", tile: "movies", screen: "movies", service: "Movies",
    about: "Your films and shows, on every device and your TV" },
  { key: "music", name: "Music", icon: "music", tile: "music", screen: "music", service: "Music",
    about: "Your songs, kept on your boxes, playing on every device" },
  { key: "pages", name: "Pages", icon: "file", tile: "pages", screen: "pages", service: "Pages",
    about: "Notes, documents and databases, in pages that nest" },
  { key: "git", name: "Git", icon: "branch", tile: "git", screen: "git", service: "Git",
    about: "Code, repositories and pull requests" },
  { key: "projects", name: "Projects", icon: "issue", tile: "projects", screen: "projects", service: "Projects",
    about: "Issues, boards and plans for any team" },
  { key: "dictation", name: "Dictation", icon: "mic", tile: "dictation", screen: "dictation", service: "Dictation",
    about: "Speak instead of typing, record meetings, keep your notes" },
  { key: "ai", name: "AI", icon: "spark", tile: "ai", screen: "ai", service: "AI",
    // always on Home: turned on, and off, in the app itself
    always: true, about: "Chat with a model on this device or your own keys" },
  { key: "games", name: "Games", icon: "game", tile: "games", screen: "games", service: "Games",
    about: "Game servers for you and your friends" },
  { key: "computers", name: "Computers", icon: "laptop", tile: "computers", screen: "computers", service: "Computers",
    about: "Computers on your boxes, reached from anywhere" },
  { key: "sites", name: "Sites", icon: "globe", tile: "sites", screen: "sites", service: "Sites",
    about: "Websites served from your boxes" },
  { key: "passwords", name: "Passwords", icon: "padlock", tile: "passwords", screen: "passwords", service: "Passwords",
    about: "Your passwords, filled in by the Bitwarden apps" },
  { key: "translate", name: "Translate", icon: "translate", tile: "translate", screen: "translate", service: "Translate",
    about: "Two people, two languages, on this phone" },
];

export const byKey = (key) => catalog.find((a) => a.key === key);

// the apps this build has, as the app says
export function built() {
  const has = status?.apps ?? [];
  return catalog.filter((a) => has.includes(a.key));
}

// the person's choices changed here, until the app has them
const pending = new Map();
const watchers = new Set();

export function onApps(fn) { watchers.add(fn); }
function changed() { for (const f of watchers) f(); }

const choices = () => ({ ...status?.settings?.apps, ...Object.fromEntries(pending) });
const now = () => Math.floor(Date.now() / 1000);

// on for the person, on every device of the account
export function mineOn(key) { return Boolean(byKey(key)?.always) || choices()[key]?.on !== false; }

// An organisation's hidden apps (its signed settings, changed by whoever
// manages it), as changed here until the app has them, by its id
const hiding = new Map();
// (as the space is now: a page drawn before the last change still has the older one)
export function hiddenIn(space) {
  if (!space?.id) return [];
  return hiding.get(space.id) ?? (spaceList().find((s) => s.id === space.id) ?? space).hidden ?? [];
}

// The apps an organisation's space shows, and those of them it may hide (the users service's list)
export const SPACE_APPS = ["files", "git", "movies", "music", "pages", "photos"];
export const HIDES = ["files", "git", "movies", "pages", "photos"];
// whether a space has one: by its service, and its pages are among its files
export const inSpace = (key, sections) => SPACE_APPS.includes(key) && sections.includes(key === "pages" ? "files" : key);

// on here: for the person and, in an organisation's space, there too
export function appOn(key, space = currentSpace()) {
  return mineOn(key) && !hiddenIn(space).includes(key);
}

// An organisation hides one of its space's apps, or shows it again, for
// everyone in it: here at once, then in its record
export async function setHidden(space, key, hidden) {
  const list = hiddenIn(space).filter((k) => k !== key).concat(hidden ? [key] : []);
  hiding.set(space.id, list);
  changed();
  try {
    await settingsWrite(() => invoke("org", { action: { do: "hide", id: space.id, apps: list } }));
    await loadSpaces();
  } finally {
    if (hiding.get(space.id) === list) hiding.delete(space.id);
    changed();
  }
}

// the screen's app, by its header name: a screen of an app turned off is not shown
export function screenOn(service) {
  // a guest's account has Games and nothing else (docs/design/games.md, Guests)
  if (status?.guest) return ["Games", "Commonty", "Docs"].includes(service);
  const a = catalog.find((x) => x.service === service);
  return !a || appOn(a.key);
}

// The person turns one on or off: here at once, then the app keeps it
export async function setMine(key, on) {
  const choice = { on, at: now() };
  pending.set(key, choice);
  changed();
  try {
    const r = await settingsWrite(() => invoke("apps", { action: { do: "set", app: key, on } }));
    if (status?.settings) status.settings.apps = r.apps;
  } finally {
    // a later change of the same app waits for its own answer
    if (pending.get(key) === choice) pending.delete(key);
    changed();
  }
}


// On Home beside the apps, and no app to turn off: Friends, once it works
// (docs/design/people.md). After Games until the person puts it elsewhere
export const friendsTile = { key: "friends", name: "Friends", icon: "team", tile: "friends-tile", screen: "friends" };
const place = (a) => (a === friendsTile ? catalog.findIndex((x) => x.key === "games") + 0.5 : catalog.indexOf(a));

// Home's order, the person's (dragged on Home, kept on every device): the
// apps they arranged first, then the rest in the catalog's order
let arranging = null;

export function inHomeOrder(apps) {
  const keys = arranging ?? status?.settings?.homeOrder?.keys ?? [];
  const at = (a) => { const i = keys.indexOf(a.key); return i < 0 ? keys.length + place(a) : i; };
  return [...apps].sort((a, b) => at(a) - at(b));
}

// Home arranged: here at once, then the app keeps it. Home is not drawn
// again for it: it already shows the order
export async function setHomeOrder(keys) {
  const mine = [...keys];
  arranging = mine;
  try {
    const r = await settingsWrite(() => invoke("apps", { action: { do: "order", keys: mine } }));
    if (status?.settings) status.settings.homeOrder = r.homeOrder;
  } finally {
    if (arranging === mine) arranging = null;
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
