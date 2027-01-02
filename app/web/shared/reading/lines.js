// What over.js reckons about the lines read in a picture, with no page needed
"use strict";

/** A line cut where a word ends and where something that fits begins or ends:
 * [{ text, wide (its part of the line, 0 to 1), fit (its number, or -1) }] */
export function cut({ text, ends, fits = [] }) {
  const letters = Array.from(text), out = [];
  const at = (i) => fits.findIndex((f) => i >= f.from && i < f.to);
  const end = (i) => (i <= 0 ? 0 : ends[Math.min(i, ends.length) - 1] ?? 1);
  let from = 0;
  for (let i = 1; i <= letters.length; i++) {
    const word = letters[i - 1] === " " && letters[i] !== " ";
    if (i < letters.length && !word && at(i) === at(i - 1)) continue;
    out.push({ text: letters.slice(from, i).join(""), wide: Math.max(0, end(i) - end(from)), fit: at(from) });
    from = i;
  }
  return out;
}

/** What is taken, line by line, in the order it is read */
export function taken(parts) { return parts.map((p) => p.replace(/\s+$/, "")).filter(Boolean).join("\n"); }

/** A long line from a little before what was searched, where there is room for a part of it alone */
export function near(line, typed) {
  const low = line.toLowerCase(), at = typed.toLowerCase().split(/\s+/).filter(Boolean).map((w) => low.indexOf(w)).filter((i) => i >= 0);
  const from = at.length ? Math.min(...at) : 0;
  if (from < 12) return line;
  const word = line.lastIndexOf(" ", from - 4);
  return `… ${line.slice(word < 0 ? from : word + 1)}`;
}

/** A date as people say it, from 2026-03-14, 2026-03-14T18:30 or --03-14 */
export function dayOf(value) {
  const m = /^(?:(\d{4})|-)-(\d\d)-(\d\d)(?:T(\d\d):(\d\d))?$/.exec(value);
  if (!m) return value;
  const d = new Date(Number(m[1] ?? 2000), m[2] - 1, Number(m[3]), Number(m[4] ?? 0), Number(m[5] ?? 0));
  return d.toLocaleString(undefined, { ...(m[1] ? { year: "numeric", weekday: "short" } : {}), month: "long", day: "numeric", ...(m[4] ? { hour: "2-digit", minute: "2-digit" } : {}) });
}
