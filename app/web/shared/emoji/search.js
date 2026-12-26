// Finding an emoji in list.js by what the person types
"use strict";

// the emoji for what is searched: every word of it begins one of theirs. Whole
// words come first: the emoji of just that name, then names that begin with it
export function search(groups, query) {
  const qs = query.toLowerCase().split(/\s+/).filter(Boolean);
  const all = groups.flatMap(([, list]) => list.map(([emoji, words]) => [emoji, words, ` ${words.replace(",", " , ")} `]));
  const every = (text, end) => qs.every((q) => text.includes(` ${q}${end}`));
  const rank = ([, , text]) => {
    const name = text.split(",")[0];
    if (name.trim() === qs.join(" ")) return 0;
    if (name.startsWith(` ${qs[0]} `) && every(name, " ")) return 1;
    return every(name, " ") ? 2 : every(text, " ") ? 3 : every(name, "") ? 4 : every(text, "") ? 5 : 6;
  };
  const by = [[], [], [], [], [], [], []];
  for (const one of all) by[rank(one)].push(one);
  return by.slice(0, 6).flat();
}
