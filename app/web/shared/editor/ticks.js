// The checklist marks of a Markdown text
"use strict";

const TASK = /^(?:[ \t]|> ?|(?:[-*+]|\d{1,9}[.)])[ \t]+)*(?:[-*+]|\d{1,9}[.)])[ \t]+\[(?=[ xX]\][ \t])/;
// where each checklist mark stands in `text`, in order; none inside code
export function tasks(text) {
  const out = [];
  let at = 0, fence = "";
  for (const line of text.split("\n")) {
    const f = /^\s*(`{3,}|~{3,})/.exec(line)?.[1];
    if (fence) { if (f?.startsWith(fence) && !line.trim().slice(f.length)) fence = ""; } else if (f) fence = f;
    else { const m = TASK.exec(line); if (m) out.push(at + m[0].length); }
    at += line.length + 1;
  }
  return out;
}
// `text` with its checklist's mark `n` the other way round
export function ticked(text, n) {
  const at = tasks(text)[n];
  return at === undefined ? text : text.slice(0, at) + (text[at] === " " ? "x" : " ") + text.slice(at + 1);
}
