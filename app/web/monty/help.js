"use strict";

// The guide that answers a question put to Monty (docs/design/monty.md, The
// guides in the panel): found here by its words, so it is there at once, with
// or without a model, and nothing in it is made up. No page elements here, so
// the tests use it too

// a page's words without its marks
const plain = (body) => body.replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1").replace(/^[#>]+ |^```.*$|\*\*|`/gm, "");

// words a question is built with, which say nothing of what it is about
// (and who is meant: a guide is about sharing, not about a mother)
const PLAIN = new Set(("mum mom dad mother father wife husband " +
  "a an and any are as at be been before but by can could did do does doing for from get gets give go going got had happen happens has have he help her him his how i if in into is it its " +
  "just know let like make made many may me mean mine more most much must my need new of off on one or our ours out please really s she should show so some something t tell than that the their them then " +
  "there these they thing things this those to too up us use used using want was way we were what when where which who why will with without work working works would you your yours commonty monty app apps").split(" "));
// how a question begins; anything else said is a place to go or a task
const ASKS = /^(how|what|why|which|when|where|can|could|do|does|is|are|will|should|help|explain|teach)\b|\?\s*$/i;

// one form for a word's endings: albums, sharing and shared meet album and share
const stem = (w) => (w.length > 3 ? w.replace(/ies$/, "y").replace(/(ing|ed|es|s|e)$/, "") : w).replace(/(.)\1$/, "$1");
const wordsOf = (text) => text.toLowerCase().replace(/['’]/g, "").split(/[^\p{L}\p{N}]+/u).filter((w) => w.length > 1 && !PLAIN.has(w)).map(stem);

// what each page is about: its title most, then its app and what it says of itself, then its headings, and least what is written on it
function about(pages) {
  const of = [...pages.values()].map((p) => {
    const at = new Map();
    const put = (text, worth) => { for (const w of wordsOf(text)) at.set(w, Math.max(at.get(w) ?? 0, worth)); };
    put(plain(p.body), 0.35);
    put(p.body.split("\n").filter((l) => /^#{2,3} /.test(l)).join(" "), 0.6);
    put(p.description, 0.8);
    put(p.id, 0.9);
    put(p.title, 1);
    return { id: p.id, title: p.title, at, named: new Set(wordsOf(p.title)) };
  });
  const pagesWith = new Map();
  for (const p of of) for (const w of p.at.keys()) pagesWith.set(w, (pagesWith.get(w) ?? 0) + 1);
  return { of, rare: (w) => Math.log(1 + of.length / (pagesWith.get(w) ?? 0.5)) };
}

// "this" is what is on the screen, which no guide knows
const HERE = /\bthis\b/i;

// at most two guides, the likeliest first; none when a word of the question
// that matters is in no guide: it is about something else
export function helps(pages, question, most = 2) {
  if (!ASKS.test(question.trim()) || HERE.test(question)) return [];
  const asked = [...new Set(wordsOf(question))];
  if (!asked.length) return [];
  const { of, rare } = about(pages);
  const all = asked.reduce((n, w) => n + rare(w), 0);
  // of two alike, the one whose whole title was asked for
  const whole = (p) => (p.named.size ? 0.2 * [...p.named].filter((w) => asked.includes(w)).length / p.named.size : 0);
  const found = of.map((p) => ({ id: p.id, title: p.title, worth: asked.reduce((n, w) => n + rare(w) * (p.at.get(w) ?? 0), 0) / all + whole(p) }))
    .filter((p) => p.worth >= 0.6).sort((a, b) => b.worth - a.worth);
  return found.filter((p) => p.worth >= found[0].worth * 0.85).slice(0, most).map(({ id, title }) => ({ id, title }));
}
