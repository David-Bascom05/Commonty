// Where some words stand in a text now, `at` being where they stood: the nearest of the
// places they are at. null: they are not there
"use strict";

export function near(text, words, at) {
  if (!words) return null;
  let best = -1;
  for (let i = text.indexOf(words); i >= 0; i = text.indexOf(words, i + 1)) if (best < 0 || Math.abs(i - at) < Math.abs(best - at)) best = i;
  return best < 0 ? null : [best, best + words.length];
}
