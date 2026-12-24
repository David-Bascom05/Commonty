// Finding an icon in emoji.js by what the person types
"use strict";

// the emoji for what is searched: every word of it begins one of theirs. Whole
// words come first, and the emoji of just that name before any other
export function search(groups, query) {
  const qs = query.toLowerCase().split(/\s+/).filter(Boolean);
  const all = groups.flatMap(([, list]) => list.map(([emoji, words]) => [emoji, words, ` ${words.replace(",", " , ")} `]));
  const every = (text, end) => qs.every((q) => text.includes(` ${q}${end}`));
  const rank = ([, , text]) => {
    const name = text.split(",")[0];
    if (name.trim() === qs.join(" ")) return 0;
    return every(name, " ") ? 1 : every(text, " ") ? 2 : every(name, "") ? 3 : every(text, "") ? 4 : 5;
  };
  const by = [[], [], [], [], [], []];
  for (const one of all) by[rank(one)].push(one);
  return by.slice(0, 5).flat();
}
