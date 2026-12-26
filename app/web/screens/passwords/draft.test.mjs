import test from "node:test";
import assert from "node:assert/strict";
import { reconcile, toKeep, draftName, blank } from "./draft.js";

const entry = { id: "a1", type: 1, name: "Mail", revisionDate: "2026-12-20T10:00:00Z", login: { username: "ana", password: "old" } };

test("a draft of an entry that is there is compared with that entry; a new entry's with a blank", () => {
  const out = reconcile([{ ...entry, login: { username: "ana", password: "new" } }, { type: 1, name: "Typed", login: {} }], [entry]);
  assert.equal(out[0].base, entry);
  assert.equal(out[0].gone, false);
  assert.deepEqual(out[1].base, blank());
  assert.equal(out[1].item.id, undefined);
});

test("a draft of an entry another device deleted comes back as a new entry and is not lost", () => {
  const [d] = reconcile([{ ...entry, name: "Mail, changed" }], []);
  assert.equal(d.gone, true);
  assert.equal(d.item.id, undefined);
  assert.equal(d.item.revisionDate, undefined);
  assert.equal(d.item.name, "Mail, changed");
  assert.equal(d.item._was, "a1");
  assert.equal(d.item.login.password, "old");
  assert.equal(draftName(d.item), "a1", "dropped under its own name");
  assert.equal(toKeep(d.item).id, "a1", "kept under its own name again, not as the new entry's");
});

test("what is kept carries none of what the screen adds, and a shared entry is not kept", () => {
  assert.equal(toKeep({ ...entry, editable: true, _gone: true }).editable, undefined);
  assert.equal(toKeep({ ...entry, _shared: { folder: "f" } }), null);
  assert.equal(draftName({ type: 1 }), null);
});
