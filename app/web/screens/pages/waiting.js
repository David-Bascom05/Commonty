// A page that is to be shared, while a page in it is not read on this device yet: asked for
// again until all of it is here, then shared. It goes on with its panel closed, and ends at a lock
"use strict";

// what `waits` of an answer says to a person
export function waitSaid({ title, pages, away }) {
  const name = `“${title || "Untitled"}”`, what = pages > 1 ? `${name} and ${pages - 1} more` : name, have = pages > 1 ? "have" : "has";
  return away ? `Your boxes do not answer. Sharing when ${what} ${have} loaded` : `Sharing when ${what} ${have} loaded`;
}

// ask(action), done(page, answer, words), fail(e, who): not shared after all
export function waiting({ ask, done, fail, every = 1500, later = (f, ms) => setTimeout(f, ms) }) {
  const all = new Map(); // by page and person
  const watchers = new Set();
  const news = () => { for (const f of [...watchers]) if (f() === false) watchers.delete(f); };
  const look = async (key) => {
    const w = all.get(key);
    if (!w) return;
    try {
      let now = await ask({ do: "share_ready", page: w.page });
      if (all.get(key) !== w) return;
      if (!now.waits) now = await ask(w.action);
      if (all.get(key) !== w) return;
      if (!now.waits) { all.delete(key); news(); done(w.page, now, w.words); return; }
      w.waits = now.waits;
      news();
      later(() => look(key), every);
    } catch (e) {
      if (all.get(key) !== w) return;
      all.delete(key);
      news();
      fail(e, w.who);
    }
  };
  return {
    begin(page, who, action, words, waits) {
      const key = `${page} ${who}`, w = { page, who, action, words, waits };
      all.set(key, w);
      news();
      later(() => look(key), every);
    },
    of: (page) => [...all.values()].filter((w) => w.page === page).map(({ who, waits }) => ({ who, said: waitSaid(waits) })),
    stop(page, who) { all.delete(`${page} ${who}`); news(); },
    // f() at each change, until it answers false
    watch(f) { watchers.add(f); },
    forget() { all.clear(); watchers.clear(); },
  };
}
