// The window's edits on their way to the app, in the order they were made. The
// app takes them, or says that it cannot now (they stay here and go again), that
// its disk has not got them yet (it holds them: only writing is asked for again,
// never the edit), or that one of them can never be taken (that one is set aside
// with its text). A lock empties all of it
"use strict";

const EVERY = 3000;
const MOST = 500;

// `ask` sends one command, `show` is told how things stand whenever that changes
export function sender(ask, show, later = setTimeout) {
  let queue = [], going = 0, running = null, timer = null, unwritten = null, why = "", aside = [], life = 0, made = 0;
  const state = () => ({ waiting: queue.length, unwritten: unwritten !== null, why, aside });
  let told = JSON.stringify(state());
  const tell = () => { const now = JSON.stringify(state()); if (now !== told) { told = now; show(state()); } };
  const empty = () => { life++; queue = []; aside = []; unwritten = null; why = ""; };
  async function run() {
    while (queue.length || unwritten !== null) {
      const page = queue[0]?.page ?? unwritten;
      let end = queue.findIndex((q) => q.page !== page);
      if (end < 0) end = queue.length;
      going = Math.min(end, MOST);
      const mine = life;
      let r;
      try { r = await ask({ do: "edit", page, each: true, edits: queue.slice(0, going).map((q) => q.edit) }); } catch (e) {
        if (String(e) === "locked") { empty(); break; }
        r = { wait: String(e) };
      } finally { going = 0; }
      // emptied meanwhile: the answer is about edits that are no longer here
      if (mine !== life) continue;
      if (r.wait) { why = r.wait; break; }
      for (const { edit } of queue.splice(0, r.done)) if (edit.do === "set_text") aside = aside.filter((a) => a.block !== edit.block);
      unwritten = r.unwritten ? page : null;
      why = r.unwritten ?? "";
      if (r.why) {
        const { edit } = queue.shift();
        // a block's newest text is enough here too
        aside = [...aside.filter((a) => edit.do !== "set_text" || a.block !== edit.block), { block: edit.block, text: edit.text ?? edit.title ?? "", why: r.why }];
      }
      if (unwritten !== null && !queue.length) break;
    }
    if ((queue.length || unwritten !== null) && timer === null) timer = later(() => { timer = null; flush(); }, EVERY);
    tell();
  }
  function flush() { return running ??= run().finally(() => { running = null; }); }
  return {
    flush,
    push(page, edit) {
      made++;
      const last = queue.length > going ? queue.at(-1) : null;
      // typing on while nothing is taken: the newest text is enough, with the text the first was made on
      if (last?.page === page && edit.do === "set_text" && last.edit.do === "set_text" && last.edit.block === edit.block) last.edit = { ...edit, was: last.edit.was };
      else queue.push({ page, edit });
    },
    waits: (page) => queue.some((q) => q.page === page),
    // how many were made in this window: whether the person went on meanwhile
    made: () => made,
    pending: () => queue.length > 0 || unwritten !== null,
    drop() { aside = []; tell(); },
    // at a lock: nothing a person wrote stays in the window
    empty() { empty(); tell(); },
  };
}

// what the line above the page says, or nothing. `held`: why the app takes no
// edit now, when it does not
export function unsaved({ waiting, unwritten, why }, held) {
  const after = "If you lock or close the app before that, it is gone.";
  const stop = (t) => t.replace(/[.\s]*$/, ".");
  if (unwritten) return `Not saved yet: this device's disk does not take it. Free some space, and it is saved by itself. ${after}`;
  if (waiting) return `Not saved: this device cannot change pages now. ${stop(why || held)} What you type is kept in this window and saved by itself as soon as it can be. ${after}`;
  return held ? `This device cannot change pages now. ${stop(held)}` : "";
}
