// A text broken into lines of a width, as mail is, put together again: what is
// one sentence is translated as one (translate.js)
"use strict";

// a line that is full goes on in the next one, unless that begins something
export function paragraphs(text) {
  const out = [];
  let full = false;
  for (const line of text.replace(/\r/g, "").split("\n")) {
    const goes = full && line.trim() && !/^\s*([-*•>]|\d+[.)])\s|^\s{2,}|^>/.test(line);
    if (goes) out[out.length - 1] = `${out[out.length - 1].trimEnd()} ${line.trim()}`; else out.push(line);
    full = line.length >= 60 && !/^>/.test(line);
  }
  return out;
}
