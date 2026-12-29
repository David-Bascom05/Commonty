// Where some words stand in a text now, `at` being where they stood: the nearest of the
// places they are at. null: they are not there
"use strict";

export function near(text, words, at) {
  if (!words) return null;
  let best = -1;
  for (let i = text.indexOf(words); i >= 0; i = text.indexOf(words, i + 1)) if (best < 0 || Math.abs(i - at) < Math.abs(best - at)) best = i;
  return best < 0 ? null : [best, best + words.length];
}

// where `words` stand in `text`, large and small letters alike: [[from, to], …]
export function places(text, words) {
  if (!words) return [];
  return [...text.matchAll(new RegExp(words.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "giu"))].map((m) => [m.index, m.index + m[0].length]);
}
// what a text has, for the page's menu: a sign of Chinese or Thai is no word, so the
// engine that knows them parts it
export function counted(text) {
  const parts = typeof Intl.Segmenter === "function" ? [...new Intl.Segmenter(undefined, { granularity: "word" }).segment(text)].filter((s) => s.isWordLike).length : text.split(/\s+/).filter(Boolean).length;
  return { words: parts, letters: [...text.replace(/\s/g, "")].length };
}
export const countSaid = ({ words, letters }) => `${words.toLocaleString()} ${words === 1 ? "word" : "words"}, ${letters.toLocaleString()} ${letters === 1 ? "character" : "characters"}`;
