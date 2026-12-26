// The people "@" offers: those in an organisation or a family with the person,
// as Settings, Organisations reads them. Asked for once "@" is typed, not with
// every page that opens, and forgotten at the lock
"use strict";

// (`read(id)`: one space's record)
export function crowd(read) {
  let known = null, coming = null, life = 0;
  return {
    // null while nobody was asked for yet
    now: () => known,
    // the spaces that cannot be read now are left out, and asked again next time
    load(ids) {
      if (coming) return coming;
      const mine = life;
      let missed = false;
      coming = Promise.all(ids.map((id) => read(id).then((r) => r.people, () => { missed = true; return []; }))).then((all) => {
        if (mine !== life) return [];
        const by = new Map(all.flat().map((p) => [p.key, { key: p.key, name: p.username, me: p.me }]));
        known = [...by.values()].sort((a, b) => a.name.localeCompare(b.name));
        if (missed) coming = null;
        return known;
      });
      return coming;
    },
    forget() { life++; known = coming = null; },
  };
}

// those whose names begin with the words; the person's own last. No name has a space:
// behind one the question is over
export const named = (people, query, most = 5) => {
  const q = query.toLowerCase();
  return people.filter((p) => p.name.toLowerCase().startsWith(q)).sort((a, b) => Number(a.me) - Number(b.me)).slice(0, most);
};
