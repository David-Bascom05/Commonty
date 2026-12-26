// Where one came from: each page left is kept with its scroll place and what
// was typed in its filters, and Back returns to it as it was. Tabs and
// states are in the address already
"use strict";

const MOST = 50;
const TRIES = 40;
const FILTERS = 'input[type="search"]';

export function trail() {
  const steps = [];
  let returning = null;
  let replacing = false;
  return {
    get length() { return steps.length; },
    replacing() { replacing = true; },
    // the address to go back to, if any; the next arrival there restores it
    back() {
      returning = steps.pop() ?? null;
      return returning?.href ?? null;
    },
    // called before the page at `to` is drawn, with the one being left
    // (`page`, still on screen); the step to restore, when returning
    arrive(from, to, page) {
      const step = returning?.href === to ? returning : null;
      const swap = replacing;
      returning = null;
      replacing = false;
      // Git was left for another app: a new walk begins
      if (!page?.isConnected) { if (!step) steps.length = 0; return step; }
      if (!step && !swap && from !== to) {
        steps.push({ href: from, top: page.parentElement?.scrollTop ?? 0,
          typed: [...page.querySelectorAll(FILTERS)].filter((i) => i.value).map((i) => [i.ariaLabel, i.value]) });
        if (steps.length > MOST) steps.shift();
      }
      return step;
    },
    // the filters and the scroll place, once the page has them to take
    restore({ top, typed }, page) {
      const left = new Map(typed);
      let tries = 0;
      const look = () => {
        const shown = page();
        if (!shown?.isConnected) return;
        for (const input of shown.querySelectorAll(FILTERS)) {
          if (!left.has(input.ariaLabel)) continue;
          input.value = left.get(input.ariaLabel);
          left.delete(input.ariaLabel);
          input.dispatchEvent(new Event("input", { bubbles: true }));
        }
        const view = shown.parentElement;
        const reached = !top || view.scrollHeight - view.clientHeight >= top;
        if (reached && top) view.scrollTop = top;
        if ((!reached || left.size) && ++tries < TRIES) setTimeout(look, 25);
      };
      setTimeout(look, 0);
    },
  };
}
