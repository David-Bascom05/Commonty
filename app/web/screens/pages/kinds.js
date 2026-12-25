// The kinds a line can be: what the "/" menu offers and finds them by, and
// the Markdown typed for each
"use strict";

export const KINDS = [
  { type: "text", label: "Text", hint: "", words: "plain paragraph normal" },
  { type: "h1", label: "Heading 1", hint: "# ", words: "h1 title big header" },
  { type: "h2", label: "Heading 2", hint: "## ", words: "h2 title subtitle header section" },
  { type: "h3", label: "Heading 3", hint: "### ", words: "h3 title subtitle header section" },
  { type: "todo", label: "Checkbox", hint: "[] ", words: "check to-do todo task tick checklist list" },
  { type: "bullet", label: "Bulleted list", hint: "- ", words: "bullets points unordered ul" },
  { type: "number", label: "Numbered list", hint: "1. ", words: "ordered steps ol 1" },
  { type: "toggle", label: "Toggle", hint: "", words: "fold collapse details expand list" },
  { type: "quote", label: "Quote", hint: "> ", words: "citation blockquote" },
  { type: "callout", label: "Callout", hint: "", words: "note tip info warning box aside" },
  { type: "code", label: "Code", hint: "```", words: "snippet monospace program" },
  { type: "page", label: "Page", hint: "", words: "subpage sub-page new inside" },
  { type: "divider", label: "Divider", hint: "---", words: "line rule separator hr horizontal" },
  { type: "table", label: "Table", hint: "", words: "grid rows columns cells simple" },
  { type: "database", label: "Database", hint: "", words: "table spreadsheet board calendar" },
  { type: "toc", label: "Contents", hint: "", words: "table of contents outline toc index" },
  // (one that `writes` is no kind: it puts words in the line)
  { type: "today", label: "Today's date", hint: "", words: "date day now time", writes: () => new Date().toLocaleDateString(undefined, { day: "numeric", month: "long", year: "numeric" }) },
  { type: "emoji", label: "Emoji", hint: ":", words: "smiley icon symbol face", writes: () => "" },
  { type: "attach", only: "image", label: "Photo from this device", hint: "", words: "image picture pic img upload" },
  { type: "photo", label: "Photo from Photos", hint: "", words: "image picture pic img" },
  { type: "attach", only: "video", label: "Video", hint: "", words: "film movie clip mp4 upload" },
  { type: "attach", only: "audio", label: "Sound", hint: "", words: "audio music recording voice mp3 upload" },
  { type: "attach", only: "pdf", label: "PDF", hint: "", words: "document upload" },
  { type: "attach", label: "File from this device", hint: "", words: "attachment attach document upload computer" },
  { type: "link", label: "Link to a page", hint: "@", words: "page mention at", writes: () => "@" },
  { type: "file", label: "File from Files", hint: "", words: "insert embed" },
];

const letters = (t) => t.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");

// what a line with words can become, and stay a line
export const LINES = KINDS.filter((k) => ["text", "h1", "h2", "h3", "todo", "bullet", "number", "toggle", "quote", "callout", "code"].includes(k.type));

// the kinds for what is typed behind "/": those named so first, then those
// known by another word
export function found(query) {
  const q = letters(query);
  if (!q) return KINDS;
  const starts = (t) => t.toLowerCase().split(/\s+/).some((w) => letters(w).startsWith(q)) || letters(t).startsWith(q);
  const by = [KINDS.filter((k) => starts(k.label)), KINDS.filter((k) => starts(k.words))];
  return [...new Set(by.flat())];
}

// "## title" typed at the start of a block: its kind and what is left
export function shortcut(text) {
  for (const k of KINDS) {
    if (!k.hint || k.type === "divider" || k.writes) continue;
    if (text.startsWith(k.hint) && (k.type !== "code" || text === k.hint)) return { type: k.type, rest: text.slice(k.hint.length) };
  }
  if (/^\[ \] /.test(text)) return { type: "todo", rest: text.slice(4) };
  if (/^\d+\. /.test(text)) return { type: "number", rest: text.replace(/^\d+\. /, "") };
  if (text === "---") return { type: "divider", rest: "" };
  return null;
}
