// What the 3D viewer says of a model and of a change to it.
"use strict";

const length = (v) => (v >= 1000 ? v.toFixed(0) : v >= 100 ? v.toFixed(1) : v >= 0.1 || v === 0 ? v.toFixed(2) : v.toPrecision(2)).replace(/(\.\d*?)0+$/, "$1").replace(/\.$/, "");
export const sizes = ({ min, max }) => `${min.map((v, k) => length(Math.round((max[k] - v) * 1e5) / 1e5)).join(" × ")} mm`;

// What is said of a change, only as far as it was looked at
export function told({ same, changed, names, count, colours, near, some }) {
  if (same) return same === "file" ? "The same file" : "Nothing drawn has changed";
  const list = (all) => all.map((s, i) => (i ? s[0].toLowerCase() + s.slice(1) : s)).join(", "), more = [colours && "Colours changed", names && "Names changed", count && !changed && "Number of parts changed"].filter(Boolean);
  if (changed) return list(more);
  // up, never down: a limit is not said finer than it is
  const up = (v) => { const by = 10 ** (1 - Math.floor(Math.log10(v))); return length(Math.ceil(v * by - 1e-6) / by); };
  return list([...more, some ? "The shapes differ by too little to show" : near ? `No difference above ${up(near)} mm` : "No difference in shape found"]);
}
