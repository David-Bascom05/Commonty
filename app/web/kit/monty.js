// What a screen tells Monty (docs/design/monty.md, Registration; W2): control
// marks and the state hook. Nothing here talks to Monty: the shell asks, the
// page answers, and only with what its manifest's state schema lists.
"use strict";

// an id is `app.rest`, lowercase words joined by '.' and '-' (core/monty/api ids.rs)
const ID = /^[a-z][a-z0-9]*(-[a-z0-9]+)*(\.[a-z0-9]+(-[a-z0-9]+)*)+$/;
const MAX_ID = 64;

export function validId(id) {
  return typeof id === "string" && id.length <= MAX_ID && ID.test(id);
}

// mark an element as a published control: `data-monty="files.share-button"`.
// A routine can point at only these. A bad id throws at once, in the app's
// own tests, rather than quietly marking nothing.
export function mark(element, id) {
  if (!validId(id)) throw new Error(`not a Monty control id: ${id}`);
  element.dataset.monty = id;
  return element;
}

// the control marked with this id on the page, or null: what the app's own
// highlight code draws a box around. Of several, the first that is shown: a
// phone has the header's search behind a button
export function findControl(root, id) {
  if (!validId(id)) return null;
  const all = [...root.querySelectorAll("[data-monty]")].filter((e) => e.dataset.monty === id);
  return all.find((e) => e.getClientRects?.().length !== 0) ?? all[0] ?? null;
}

// every id marked on the page, for the app's test that they are all in the manifest
export function markedIds(root) {
  return [...root.querySelectorAll("[data-monty]")].map((e) => e.dataset.monty);
}

// the state hook. A screen registers one function; the shell asks for it when
// the member sends a message or opens the panel, never on a timer. A screen
// with nothing to share (Passwords, lock, unlock, sign-in) registers none.
let hook = null;
let asked = 0;
// what the open screen lets him do on it: `{ can: () => [action ids], do: async (action, args) => what to say }`.
// Nothing of it is saved by that, and the screen's own Undo takes each back
let lent = null;

export const monty = {
  // returns a function that takes the registration back off, for a screen
  // that is going away
  state(fn) {
    if (typeof fn !== "function") throw new Error("monty.state wants a function");
    hook = fn;
    return () => {
      if (hook === fn) hook = null;
    };
  },
  // the shell's side: the page's description, or null. The core drops fields
  // the schema does not list and enforces the caps; this only keeps a broken
  // screen from taking the panel down.
  ask() {
    asked += 1;
    if (!hook) return null;
    try {
      const s = hook();
      return s && typeof s === "object" ? s : null;
    } catch {
      return null;
    }
  },
  // the same way as `state`; only one screen is open
  hands(h) {
    lent = h;
    return () => { if (lent === h) lent = null; };
  },
  can: () => lent?.can() ?? [],
  async does(action, args) {
    if (!monty.can().includes(action)) throw new Error("That can't be done here");
    return lent.do(action, args);
  },
  // how many times it was asked, for tests
  get asked() {
    return asked;
  },
};

// what the corner sends with a message: the screen's own state when it
// registered one (Settings, Home and the screens that share state), else only
// where the member is. The shell asks when the member sends, never on a timer.
export function cornerState(fallback) {
  const s = monty.ask();
  return s && typeof s.app === "string" && typeof s.place === "string" ? s : fallback;
}
