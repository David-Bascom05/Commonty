// The window's edits on their way to the app, in the order they were made. The
// app takes them, or says that it cannot now (they stay here and go again), that
// its disk has not got them yet (it holds them: only writing is asked for again,
// never the edit), or that one of them can never be taken (that one is set aside
// with its text). While it cannot, it keeps a copy of all that waits here on its
// disk if it says so (`hold`), and puts that in itself should the window end.
// A lock empties all of it
"use strict";
import { change } from "./take.js";

const EVERY = 3000;
const MOST = 500;

// whether what makes `now` of `was` touches what the waiting edit changed
function goesOn(last, was, now) {
  if (last.was === undefined || was !== last.edit.text) return false;
  const a = change(last.was, was), b = change(was, now);
  return b.from <= a.to + a.by && b.to >= a.from;
}

// whether a text was typed on what was set aside: then it has those words too.
// One typed on the block as it was drawn again has not
const typedOn = (a, edit, was) => edit.do === "set_text" && a.block === edit.block && a.text === was;

// `ask` sends one command, `show` is told how things stand whenever that changes
export function sender(ask, show, later = setTimeout) {
  let queue = [], going = 0, running = null, timer = null, unwritten = null, why = "", aside = [], life = 0, made = 0, held = -1;
  // everything that waits is on the app's disk too
  const kept = () => held === made;
  const state = () => ({ waiting: queue.length, unwritten: unwritten !== null, why, aside, ...(queue.length && kept() && { kept: true }) });
  let told = JSON.stringify(state());
  const tell = () => { const now = JSON.stringify(state()); if (now !== told) { told = now; show(state()); } };
  const empty = () => { life++; running = null; going = 0; queue = []; aside = []; unwritten = null; why = ""; held = -1; };
  async function run() {
    while (queue.length || unwritten !== null) {
      const page = queue[0]?.page ?? unwritten;
      const on = queue[0]?.on;
      let end = queue.findIndex((q) => q.page !== page || q.on !== on);
      if (end < 0) end = queue.length;
      going = Math.min(end, MOST);
      const mine = life;
      let r;
      try { r = await ask({ do: "edit", page, on, each: true, edits: queue.slice(0, going).map((q) => q.edit) }); } catch (e) {
        if (String(e) === "locked") { empty(); break; }
        r = { wait: String(e) };
      } finally { if (mine === life) going = 0; }
      // emptied meanwhile: the answer is about edits that are no longer here, and
      // what was made since goes by itself
      if (mine !== life) return;
      if (r.wait) {
        why = r.wait;
        if (r.hold) {
          const all = made;
          const now = await ask({ do: "hold", edits: queue.map((q) => ({ page: q.page, edit: q.edit })) }).catch((e) => String(e) === "locked" ? null : {});
          if (mine !== life) return;
          if (!now) { empty(); break; }
          held = now.kept ? all : -1;
        }
        break;
      }
      for (const { edit, was } of queue.splice(0, r.done)) aside = aside.filter((a) => !typedOn(a, edit, was));
      unwritten = r.unwritten ? page : null;
      why = r.unwritten ?? "";
      if (r.why) {
        const { edit, was } = queue.shift();
        aside = [...aside.filter((a) => !typedOn(a, edit, was)), { block: edit.block, text: edit.text ?? edit.title ?? "", why: r.why }];
      }
      if (unwritten !== null && !queue.length) break;
    }
    if ((queue.length || unwritten !== null) && timer === null) timer = later(() => { timer = null; flush(); }, EVERY);
    tell();
  }
  function flush() {
    if (!running) {
      const mine = run().finally(() => { if (running === mine) running = null; });
      running = mine;
    }
    return running;
  }
  return {
    flush,
    // `on`: as what the page was drawn when the person did it; `was`: a block's text before it
    push(page, edit, on, was) {
      made++;
      const last = queue.length > going ? queue.at(-1) : null;
      const same = last?.page === page && last.on === on && edit.do === "set_text" && last.edit.do === "set_text" && last.edit.block === edit.block;
      // typing on at one place while nothing is taken: the newest text is enough. At
      // another place it is an edit of its own: as one, the text between was written anew
      if (same && goesOn(last, was, edit.text)) last.edit = edit;
      else queue.push({ page, edit, on, was });
    },
    pages: () => [...new Set(queue.map((q) => q.page))],
    waits: (page) => queue.some((q) => q.page === page),
    // how many were made in this window: whether the person went on meanwhile
    made: () => made,
    pending: () => queue.length > 0 || unwritten !== null,
    // whether a lock takes something with it that no page has
    holds: () => (queue.length > 0 && !kept()) || unwritten !== null || aside.length > 0,
    drop() { aside = []; tell(); },
    // at a lock: nothing a person wrote stays in the window
    empty() { empty(); tell(); },
  };
}

// what the line above the page says, or nothing. `held`: why the app takes no
// edit now, when it does not
export function unsaved({ waiting, unwritten, why, kept }, held) {
  const after = "If you lock or close the app before that, it is gone.";
  const stop = (t) => t.replace(/[.\s]*$/, ".");
  if (unwritten) return `Not saved yet: this device's disk does not take it. Free some space, and it is saved by itself. ${after}`;
  if (waiting && kept) return `Not in your pages yet: this device cannot change them now. ${stop(why || held)} What you type is kept on this device and goes into them by itself as soon as it can.`;
  if (waiting) return `Not saved: this device cannot change pages now. ${stop(why || held)} What you type is kept in this window and saved by itself as soon as it can be. ${after}`;
  return held ? `This device cannot change pages now. ${stop(held)}` : "";
}
