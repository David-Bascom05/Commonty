// The window's edits on their way to the app, in the order they were made. The
// app takes them, or says that it cannot now (they stay here and go again), that
// its disk has not got them yet (it holds them: only writing is asked for again,
// never the edit), or that one of them can never be taken (that one is set aside
// with its text). A lock empties all of it
"use strict";
import { change } from "../../shared/editor/take.js";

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
  let queue = [], going = 0, running = null, timer = null, unwritten = null, why = "", aside = [], life = 0, made = 0, lost = false;
  const state = () => ({ waiting: queue.length, unwritten: unwritten !== null, why, aside });
  let told = JSON.stringify(state());
  const tell = () => { const now = JSON.stringify(state()); if (now !== told) { told = now; show(state()); } };
  const empty = () => { lost ||= queue.length > 0 || unwritten !== null || aside.length > 0; life++; running = null; going = 0; queue = []; aside = []; unwritten = null; why = ""; };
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
      if (r.wait) { why = r.wait; break; }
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
    // `on`: as what the page was drawn when the person did it; `was`: a block's text before it;
    // `apart`: never one with the edit before it (in a line with marks it says which letter is new)
    push(page, edit, on, was, apart = false) {
      made++;
      const last = queue.length > going ? queue.at(-1) : null;
      const same = last?.page === page && last.on === on && edit.do === "set_text" && last.edit.do === "set_text" && last.edit.block === edit.block && last.edit.step === edit.step;
      // typing on at one place while nothing is taken: the newest text is enough. At
      // another place it is an edit of its own: as one, the text between was written anew
      if (same && !apart && goesOn(last, was, edit.text)) last.edit = edit;
      else queue.push({ page, edit, on, was });
    },
    pages: () => [...new Set(queue.map((q) => q.page))],
    waits: (page) => queue.some((q) => q.page === page),
    // how many were made in this window: whether the person went on meanwhile
    made: () => made,
    pending: () => queue.length > 0 || unwritten !== null,
    // whether a lock takes something with it that no page has
    holds: () => queue.length > 0 || unwritten !== null || aside.length > 0,
    drop() { aside = []; tell(); },
    // at a lock: nothing a person wrote stays in the window
    empty() { empty(); tell(); },
    // whether that took something with it that no page may have; asked once
    lost() { const was = lost; lost = false; return was; },
  };
}

// what the line above a shared page says of words that do not go out: since when, and whether there is no room for them
export function onlyHere(here) {
  if (!here) return "";
  const since = new Date(here.since), today = since.toDateString() === new Date().toDateString();
  const at = since.toLocaleString(undefined, { ...(today ? {} : { day: "numeric", month: "short" }), hour: "2-digit", minute: "2-digit" });
  return here.full ? `This space has no room for more changes. What you have written here since ${at} is kept on this device, and the others do not see it.`
    : `What you have written here since ${at} is only on this device so far. The others see it as soon as it can be sent.`;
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
