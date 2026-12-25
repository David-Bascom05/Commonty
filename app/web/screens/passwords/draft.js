// Unfinished entries, as the screen takes them back (docs/design/passwords.md, An unfinished entry): the
// drafts the app kept over a lock, set against the entries there are now
"use strict";

export const blank = () => ({ type: 1, name: "", login: { username: "", password: "", uris: [] } });

// A draft of an entry that is there is that entry, changed: it is compared with the entry as it is now. A draft
// of an entry another device deleted is not lost: it comes back as a new entry (what was typed is kept, saving
// makes a new one), and `_was` keeps the draft's own name so that it is dropped when this one is. Newest first
export function reconcile(drafts, items) {
  const there = new Map(items.map((r) => [r.id, r]));
  return drafts.map((d) => {
    if (d.id === undefined || d.id === null) return { item: d, base: blank(), gone: false };
    const now = there.get(d.id);
    if (now) return { item: d, base: now, gone: false };
    const { id, revisionDate, ...rest } = d;
    return { item: { ...rest, _was: id, _gone: true }, base: blank(), gone: true };
  });
}

// what is sent to be kept: the entry as typed, without what the screen adds to it
export function toKeep(r) {
  const { _shared, editable, _gone, _was, ...plain } = r;
  if (_shared) return null;
  if (_was) plain.id = _was;
  return plain;
}

// the name a draft is dropped by: the entry's id, none for a new entry
export const draftName = (r) => r._was ?? r.id ?? null;
