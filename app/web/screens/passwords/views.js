// What Passwords' screen names and offers, as plain data (David's feedback on 0.14: "Items, Sends and
// Emergency is not the best naming", "hard to tell which is selected", "with nothing in it yet, the
// entire UI is just blank"). The screen draws these; nothing here touches the page
"use strict";

const KINDS = [
  { key: "all", label: "All", icon: "all" },
  { key: "login", label: "Logins", icon: "password" },
  { key: "passkey", label: "Passkeys", icon: "passkey" },
  { key: "card", label: "Cards", icon: "card" },
  { key: "note", label: "Notes", icon: "file" },
  { key: "identity", label: "Identities", icon: "person" },
];

// the sidebar's sections for a c-sidenav: the kinds with their counts, then the folders (key
// "folder:<id>"), Weak or reused and Trash only when something is in it, and Shared links only where the link page exists
// (they come from the link service; until then no such name is on the screen). Emergency access is not a
// view: it is reached from Passwords' settings
export function sections({ counts = {}, folders = [], shared = [], weak = 0, leaks = false, trash = 0, links = null }) {
  const out = KINDS.map((k) => ({ ...k, count: counts[k.key] ?? 0 }));
  for (const f of folders) out.push({ key: `folder:${f.id}`, label: f.name, icon: "folder", count: f.count ?? 0, group: "Folders" });
  for (const f of shared) out.push({ key: `shared:${f.id}`, label: f.name, icon: "person", count: f.count ?? 0, group: "Shared folders" });
  if (weak > 0) out.push({ key: "weak", label: leaks ? "Need changing" : "Weak or reused", icon: "warn", count: weak });
  if (trash > 0) out.push({ key: "trash", label: "Trash", icon: "trash", count: trash });
  if (links !== null) out.push({ key: "links", label: "Shared links", icon: "upload", count: links, group: "Share" });
  return out;
}

// the first screen when Passwords holds nothing: three actions, each one a card with its one button,
// and a line for each thing Passwords does. `extension` says whether the Bitwarden apps are set up
export function firstScreen({ extension = false } = {}) {
  return {
    title: "Your passwords start here",
    lead: "Pick one. You can do the others any time.",
    actions: [
      { key: "add", title: "Add a login", text: "A name, a username and a password. Make a strong one for it if you like.", button: "Add a login" },
      { key: "import", title: "Import", formats: ["Chrome", "Firefox", "Safari", "Bitwarden", "1Password", "KeePass"], button: "Choose a file" },
      extension
        ? { key: "browser", title: "Fill in your browser", text: "The Bitwarden apps are set up on this device.", button: "Show the address" }
        : { key: "browser", title: "Fill in your browser", steps: ["Add the Bitwarden extension to your browser", "Choose your own server and paste this address", "Sign in with Commonty"], button: "Show me how" },
    ],
    abilities: ["Fills in logins in your browser and in the phone apps", "Makes a strong password for every site", "Keeps one-time codes, cards and notes with them"],
  };
}

// what the app found of one entry's password (checks.rs): short for the list, and in words with the
// others that have the same one. `names` gives an entry's name, or nothing for one no longer there
export function passwordCheck(checks, id, names) {
  const weak = Boolean(checks?.weak?.includes(id));
  const same = (checks?.reused?.find((g) => g.includes(id)) ?? []).filter((x) => x !== id).map(names).filter(Boolean);
  const leaked = Boolean(checks?.leaked?.includes(id));
  if (!weak && !same.length && !leaked) return null;
  const list = same.length > 3 ? `${same.slice(0, 3).join(", ")} and ${same.length - 3} more` : same.join(" and ").replace(/ and (?=.* and )/g, ", ");
  return { short: [leaked ? "Leaked" : null, weak ? "Weak" : null, same.length ? "Reused" : null].filter(Boolean).join(", "),
    text: [leaked ? "This password is in a known leak: choose another one." : null, weak ? "This password is easy to guess." : null, same.length ? `The same password is on ${list}.` : null].filter(Boolean).join(" ") };
}

// entries of a shared folder that are not in the list, and why
export const unreadLine = (n) => `${n === 1 ? "1 entry in this folder is" : `${n} entries in this folder are`} left out: ${n === 1 ? "it" : "they"} could not be read just now, or not by this version of the app.`;

// what goes with an entry into a shared folder, by name: whoever is in it can use each of them
export function movesAlong(r) {
  const l = r.login ?? {};
  const has = [l.password ? "password" : null, l.totp ? "one-time code" : null, l.fido2Credentials?.length ? "passkey" : null, (l.passwordHistory ?? r.passwordHistory)?.length ? "older passwords" : null].filter(Boolean);
  return has.length ? `with its ${has.join(", ").replace(/, (?=[^,]*$)/, " and ")}` : "with everything in it";
}

const WORD = { login: "login", passkey: "passkey", card: "card", note: "note", identity: "identity" };
const ADD = { login: "Add a login", passkey: "Add a login", card: "Add a card", note: "Add a note", identity: "Add an identity" };

// what is stored but not on this device yet, named: null with nothing away. `day` words a time
export function notHere(away, day) {
  if (!away?.length) return null;
  const names = away.map((a) => a.name ?? `${a.folder ? "a folder" : "one"} from ${day(a.at)}`);
  const some = names.length > 3 ? [...names.slice(0, 2), `${names.length - 2} more`] : names;
  const list = some.length > 1 ? `${some.slice(0, -1).join(", ")} and ${some.at(-1)}` : some[0];
  return `The newest of ${away.length === 1 ? "this is" : "these is"} not on this device yet: ${list}. It comes when Commonty's boxes answer.`;
}

// what the list says when it has no rows: one line and its one action, or null when there are rows
export function emptyList({ category, query = "", rows }) {
  if (rows > 0) return null;
  if (query.trim()) return { line: `Nothing matches “${query.trim()}”`, action: "Clear search", does: "clear" };
  if (category === "trash") return { line: "Trash is empty", action: null, does: null };
  if (category === "weak") return { line: "No passwords to change", action: null, does: null };
  if (category === "links") return { line: "No shared links yet", action: "Share a secret", does: "share" };
  if (category === "all") return { line: "Nothing here yet", action: "Add a login", does: "add" };
  if (/^(folder|shared):/.test(category ?? "")) return { line: "Nothing in this folder yet", action: "Add a login", does: "add" };
  const noun = WORD[category] ?? "item";
  return { line: `No ${noun}s yet`.replace("identitys", "identities"), action: ADD[category] ?? "Add a login", does: "add" };
}
