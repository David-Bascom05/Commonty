// What the window holds that is typed and not saved yet. The app asks about it
// before it locks, closes or quits (leaving.rs): a screen says what it holds
// with hold(), and tell() lets the app know when that changes
"use strict";

const sources = new Map();
let told = false;

export const hold = (name, holds) => { sources.set(name, holds); };
export const holdsAny = () => [...sources.values()].some((holds) => holds());
export function tell(invoke, fail) {
  const now = holdsAny();
  if (now !== told) invoke("leave", { holds: told = now }).catch(fail);
}
