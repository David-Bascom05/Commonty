// A formula while it is typed: where cells go into it, its brackets, and which
// cells of it are fixed. What it means only the app knows (core/sheets).
"use strict";

/// Whether cells may be put into a formula at `i`: after a sign, a comma or an opening bracket, and not within words in quotes
export function takes(text, i) {
  const before = text.slice(0, i);
  return /^[=+-]/.test(text) && before.split('"').length % 2 === 1 && /[=(,+\-*/^&<>:;{]\s*$/.test(before);
}
/// The brackets left open at a formula's end, closed, as Excel does it
export function closed(text) {
  if (!text.startsWith("=")) return text;
  let open = 0;
  const bare = text.replace(/"[^"]*"|'[^']*'/g, "");
  if (/["']/.test(bare)) return text;
  for (const c of bare) { if (c === "(") open++; else if (c === ")" && --open < 0) return text; }
  return text + ")".repeat(open);
}
/// The cells named at `i` of a formula, fixed by one more way: A1, $A$1, A$1, $A1. [from, to, instead], or null
export function fixes(text, i) {
  for (const m of text.matchAll(/"[^"]*"|(?<![\w.$])\$?[A-Za-z]{1,3}\$?\d{1,7}(?::\$?[A-Za-z]{1,3}\$?\d{1,7})?(?![\w.(!])/g)) {
    if (m[0][0] === '"' || i < m.index || i > m.index + m[0].length) continue;
    const [, a, b] = /^(\$?)[A-Za-z]+(\$?)/.exec(m[0]), [c, r] = a && b ? ["", "$"] : b ? ["$", ""] : a ? ["", ""] : ["$", "$"];
    return [m.index, m.index + m[0].length, m[0].replace(/\$?([A-Za-z]+)\$?(\d+)/g, (_, l, n) => `${c}${l}${r}${n}`)];
  }
  return null;
}
