import test from "node:test";
import assert from "node:assert/strict";
import { sections, firstScreen, emptyList, notHere, passwordCheck, movesAlong, unreadLine } from "./views.js";

test("the sidebar names the kinds, with counts, and no tab says Items, Sends or Emergency", () => {
  const s = sections({ counts: { all: 9, login: 7, passkey: 2 }, folders: [{ id: "f1", name: "Family", count: 4 }], trash: 0, links: null });
  assert.deepEqual(s.slice(0, 6).map((x) => x.label), ["All", "Logins", "Passkeys", "Cards", "Notes", "Identities"]);
  assert.equal(s[0].count, 9);
  assert.equal(s.find((x) => x.key === "folder:f1").group, "Folders");
  const words = s.map((x) => x.label).join(" ");
  for (const gone of ["Items", "Sends", "Emergency"]) assert.ok(!words.includes(gone), gone);
});

test("Trash shows only when something is in it, and Shared links only where the link page is", () => {
  assert.ok(!sections({ trash: 0 }).some((x) => x.key === "trash"));
  assert.equal(sections({ trash: 2 }).find((x) => x.key === "trash").count, 2);
  assert.ok(!sections({}).some((x) => x.key === "links"));
  const l = sections({ links: 0 }).find((x) => x.key === "links");
  assert.deepEqual([l.label, l.count], ["Shared links", 0]);
});

test("a weak or reused password is said in words, with the others that have it", () => {
  const checks = { weak: ["a"], reused: [["a", "b"], ["c", "d", "e", "f", "g"]] };
  const names = (id) => ({ a: "Bank", b: "Shop", d: "Mail", e: "News", f: "Radio", g: "Trains" })[id];
  assert.deepEqual(passwordCheck(checks, "a", names), { short: "Weak, Reused", text: "This password is easy to guess. The same password is on Shop." });
  assert.equal(passwordCheck(checks, "c", names).text, "The same password is on Mail, News, Radio and 1 more.");
  assert.equal(passwordCheck({ reused: [["c", "d", "e", "f"]] }, "c", names).text, "The same password is on Mail, News and Radio.");
  assert.equal(passwordCheck(checks, "z", names), null);
  assert.equal(passwordCheck(null, "a", names), null);
  // the other one is gone since: nothing to say
  assert.equal(passwordCheck({ reused: [["a", "gone"]] }, "a", names), null);
  assert.deepEqual(passwordCheck({ leaked: ["b"] }, "b", names), { short: "Leaked", text: "This password is in a known leak: choose another one." });
  assert.equal(sections({ weak: 1, leaks: true }).find((x) => x.key === "weak").label, "Need changing");
  assert.ok(!sections({}).some((x) => x.key === "weak"));
  assert.equal(sections({ weak: 2 }).find((x) => x.key === "weak").count, 2);
});

test("the first screen offers three actions with a button each, and says what Passwords does", () => {
  const f = firstScreen();
  assert.deepEqual(f.actions.map((a) => a.key), ["add", "import", "browser"]);
  assert.ok(f.actions.every((a) => a.button && a.title));
  assert.deepEqual(f.actions[1].formats, ["Chrome", "Firefox", "Safari", "Bitwarden", "1Password", "KeePass"]);
  assert.equal(f.actions[2].steps.length, 3);
  assert.equal(f.abilities.length, 3);
  // set up already: no steps to follow again
  assert.equal(firstScreen({ extension: true }).actions[2].steps, undefined);
});

test("an empty list says one line and offers its one action", () => {
  assert.equal(emptyList({ category: "all", rows: 3 }), null);
  assert.deepEqual(emptyList({ category: "all", query: " zz ", rows: 0 }), { line: "Nothing matches “zz”", action: "Clear search", does: "clear" });
  assert.deepEqual(emptyList({ category: "card", rows: 0 }), { line: "No cards yet", action: "Add a card", does: "add" });
  assert.equal(emptyList({ category: "identity", rows: 0 }).line, "No identities yet");
  assert.equal(emptyList({ category: "trash", rows: 0 }).action, null);
  assert.equal(emptyList({ category: "folder:f1", rows: 0 }).line, "Nothing in this folder yet");
});

test("what goes along into a shared folder is named", () => {
  assert.equal(movesAlong({ login: { password: "p" } }), "with its password");
  assert.equal(movesAlong({ login: { password: "p", totp: "t", fido2Credentials: [{}] }, passwordHistory: [{}] }), "with its password, one-time code, passkey and older passwords");
  assert.equal(movesAlong({ type: 2, notes: "n" }), "with everything in it");
  assert.match(unreadLine(1), /^1 entry in this folder is left out: it /);
  assert.match(unreadLine(3), /^3 entries in this folder are left out: they /);
});

test("what is not on this device yet is named", () => {
  const day = () => "3 May";
  assert.equal(notHere([], day), null);
  assert.equal(notHere(undefined, day), null);
  assert.match(notHere([{ name: "Bank" }], day), /^The newest of this is not on this device yet: Bank\. /);
  assert.match(notHere([{ name: "Bank" }, { name: null, at: 1 }, { folder: true, name: null, at: 1 }], day), /: Bank, one from 3 May and a folder from 3 May\./);
  assert.match(notHere(["a", "b", "c", "d"].map((name) => ({ name })), day), /: a, b and 2 more\./);
});
