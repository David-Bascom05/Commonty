// How well a name fits what was typed in Projects' finder (finder.js)
"use strict";

const plain = (s) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
export const wordsOf = (text) => plain(text).split(/\s+/).filter(Boolean);

/** How well `label` fits: 0 not at all, 1 somewhere in it, 2 each word starts
 *  one of its own, 3 it starts with what was typed */
export function fits(label, words) {
  const l = plain(label);
  if (!words.every((w) => l.includes(w))) return 0;
  if (l.startsWith(words.join(" "))) return 3;
  return words.every((w) => ` ${l}`.replace(/[^\p{L}\p{N}]/gu, " ").includes(` ${w}`)) ? 2 : 1;
}
