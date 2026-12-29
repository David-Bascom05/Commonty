// Unfinished entries, as the screen takes them back (docs/design/passwords.md, An unfinished entry): the
// drafts the app kept over a lock, set against the entries there are now
"use strict";

export const blank = () => ({ type: 1, name: "", login: { username: "", password: "", uris: [] } });

// the name a new entry's draft is kept under: its own, so that no other new entry's draft is touched
export const newName = () => (globalThis.crypto?.randomUUID?.() ?? `n${Date.now()}-${Math.random().toString(36).slice(2)}`);

// What an entry is told by, everywhere on the screen and as its draft's name: its id, and in a shared folder the
// folder before it, for other people choose the ids of theirs. Null for a new one, which has none yet
export const keyOf = (r) => (r?.id ? (r._shared ? `${r._shared.folder}-${r.id}` : r.id) : null);

// A draft of an entry that is there is that entry, changed: it is compared with the entry as it is now. A draft
// of an entry another device deleted is not lost: it comes back as a new entry (what was typed is kept, saving
// makes a new one) under the draft's own name. One typed in a shared folder goes on there; a folder the person
// may no longer write to (or is not in) leaves it to them as an entry of their own. Newest first, each as { name, item, base, gone }
export function reconcile(drafts, items, folders = []) {
  return drafts.map(({ name, item: kept }) => {
    const { _shared: was, ...typed } = kept;
    const f = was && folders.find((x) => x.id === was.folder && x.write);
    const item = f ? { ...typed, _shared: { folder: f.id, name: f.name, account: f.accountName ?? f.account, write: true } } : typed;
    if (was && !f) {
      const { id, revisionDate, version, ...rest } = item;
      return { name, item: { ...rest, _gone: "folder" }, base: blank(), gone: true };
    }
    if (item.id === undefined || item.id === null) return { name, item, base: blank(), gone: false };
    const now = items.find((r) => keyOf(r) === keyOf(item));
    if (now) return { name, item, base: now, gone: false };
    const { id, revisionDate, version, ...rest } = item;
    return { name, item: { ...rest, _gone: true }, base: blank(), gone: true };
  });
}

// what is sent to be kept: the entry as typed, without what the screen adds to it but which shared folder it is of
export function toKeep(r) {
  const { _shared, editable, _gone, ...plain } = r;
  return _shared ? { ...plain, _shared: { folder: _shared.folder } } : plain;
}

// the calls that keep, read and drop drafts, one after another: a drop never overtakes the keep before it. The
// first of them goes out at once (a lock does not wait); `done` is over when none is on its way
export function inOrder() {
  let last = null;
  return {
    run(call) {
      const p = last ? last.then(call, call) : call();
      const heard = p.catch(() => {}); // the caller holds `p` and hears its error
      const over = heard.then(() => { if (last === over) last = null; });
      last = over;
      return p;
    },
    done: async () => { while (last) await last; },
  };
}
