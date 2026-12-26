import test from "node:test";
import assert from "node:assert/strict";
import { reconcile, toKeep, blank, newName, inOrder } from "./draft.js";

const entry = { id: "a1", type: 1, name: "Mail", revisionDate: "2026-12-20T10:00:00Z", login: { username: "ana", password: "old" } };

test("a draft of an entry that is there is compared with that entry; a new entry's with a blank", () => {
  const out = reconcile([{ name: "a1", item: { ...entry, login: { username: "ana", password: "new" } } }, { name: "n-1", item: { type: 1, name: "Typed", login: {} } }], [entry]);
  assert.equal(out[0].base, entry);
  assert.equal(out[0].gone, false);
  assert.deepEqual(out[1].base, blank());
  assert.equal(out[1].item.id, undefined);
  assert.equal(out[1].name, "n-1");
});

test("a draft of an entry another device deleted comes back as a new entry and is not lost", () => {
  const [d] = reconcile([{ name: "a1", item: { ...entry, name: "Mail, changed" } }], []);
  assert.equal(d.gone, true);
  assert.equal(d.item.id, undefined);
  assert.equal(d.item.revisionDate, undefined);
  assert.equal(d.item.name, "Mail, changed");
  assert.equal(d.item.login.password, "old");
  assert.equal(d.name, "a1", "dropped under its own name");
});

test("what is kept carries none of what the screen adds, and a shared entry is not kept", () => {
  assert.equal(toKeep({ ...entry, editable: true, _gone: true }).editable, undefined);
  assert.equal(toKeep({ ...entry, editable: true, _gone: true })._gone, undefined);
  assert.equal(toKeep({ ...entry, _shared: { folder: "f" } }), null);
});

test("each new entry has a name of its own", () => {
  assert.notEqual(newName(), newName());
  assert.match(newName(), /^[A-Za-z0-9-]{1,64}$/);
});

test("a drop never overtakes the keep before it, and nothing goes on before both are over", async () => {
  const kept = new Set(), q = inOrder();
  const soon = (ms, f) => new Promise((r) => setTimeout(() => { f(); r(); }, ms));
  let out = false;
  q.run(() => { out = true; return soon(30, () => kept.add("a")); });
  assert.equal(out, true, "the first goes out at once");
  q.run(() => Promise.reject(new Error("refused"))).catch(() => {});
  q.run(() => soon(1, () => kept.delete("a")));
  await q.done();
  assert.equal(kept.size, 0);
  await q.done();
  out = false;
  q.run(() => { out = true; return Promise.resolve(); });
  assert.equal(out, true, "and at once again when none is on its way");
});
