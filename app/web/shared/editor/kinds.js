// The commands of the "/" menu, the kinds a line can be among them: what each is
// found by, and the Markdown typed for it
"use strict";

import { inDays, say } from "./dates.js";

// `sign` or `icon`: its symbol; `keys`: what does it without the menu; `group`: whose
// first it is. One that `writes` is no kind: it puts words in the line. One that
// `does` acts on the line, or on the page. `quiet`: only shown when asked for
// (`means`: the day those words carry, where the text can)
const day = (by) => ({ writes: () => say(inDays(by)), means: () => inDays(by) });
const KIND = [
  { group: "Text", type: "text", label: "Text", sign: "T", hint: "", words: "plain paragraph normal" },
  { type: "h1", label: "Heading 1", sign: "H1", hint: "# ", words: "h1 title big header toggle" },
  { type: "h2", label: "Heading 2", sign: "H2", hint: "## ", words: "h2 title subtitle header section toggle" },
  { type: "h3", label: "Heading 3", sign: "H3", hint: "### ", words: "h3 title subtitle header section toggle" },
  { type: "todo", label: "Checkbox", icon: "check", hint: "[] ", words: "check to-do todo task tick checklist list" },
  { type: "bullet", label: "Bulleted list", sign: "•", hint: "- ", words: "bullets points unordered ul" },
  { type: "number", label: "Numbered list", sign: "1.", hint: "1. ", words: "ordered steps ol 1" },
  { type: "toggle", label: "Toggle", sign: "▸", hint: "> ", words: "fold collapse details expand hide list" },
  { type: "quote", label: "Quote", sign: "”", hint: "\" ", words: "citation blockquote" },
  { type: "callout", label: "Callout", icon: "info", hint: "", words: "note tip info warning box aside" },
  { type: "code", label: "Code", icon: "code", hint: "```", words: "snippet monospace program" },
  { type: "divider", label: "Divider", sign: "—", hint: "---", words: "line rule separator hr horizontal" },
  { type: "toc", label: "Contents", icon: "menu", hint: "", words: "table of contents outline toc index" },
  { type: "path", quiet: true, label: "Breadcrumb", icon: "folder", hint: "", words: "bread crumb path where parents" },
  { type: "synced", quiet: true, label: "Synced block", icon: "again", hint: "", words: "sync same copy mirror repeat several places" },
  { type: "columns", form: 2, label: "Columns", sign: "▥", hint: "", words: "2 two side by side layout split" },
  { type: "columns", form: 3, quiet: true, label: "3 columns", sign: "▥", hint: "", words: "three columns side by side layout split" },
  { type: "columns", form: 4, quiet: true, label: "4 columns", sign: "▥", hint: "", words: "four columns side by side layout split" },
  { group: "Tables", type: "table", label: "Table", sign: "⊞", hint: "", words: "grid rows columns cells simple" },
  { type: "database", label: "Database", icon: "all", hint: "", words: "table spreadsheet rows columns inline view" },
  { type: "database", form: "page", quiet: true, label: "Database on a page of its own", icon: "all", hint: "", words: "full page table view" },
  { type: "database", form: "board", label: "Board", icon: "all", hint: "", words: "kanban cards lanes status database view" },
  { type: "database", form: "calendar", label: "Calendar", icon: "clock", hint: "", words: "month date schedule database view" },
  { type: "database", form: "gallery", label: "Gallery", icon: "photos", hint: "", words: "cards pictures grid database view" },
  { type: "database", form: "list", label: "List", icon: "menu", hint: "", words: "database view" },
  { type: "database", form: "timeline", label: "Timeline", icon: "clock", hint: "", words: "gantt schedule plan roadmap database view" },
  { group: "Pages and links", type: "page", label: "Page", icon: "file", hint: "", words: "subpage sub-page new inside" },
  { type: "link", label: "Link to a page", icon: "at", hint: "@", words: "page mention at insert embed reference", writes: () => "@" },
  { does: "web", label: "Web link", icon: "globe", words: "url website address bookmark insert href http" },
  { does: "preview", quiet: true, label: "Show preview", icon: "globe", words: "bookmark website card web link url" },
  { does: "live", quiet: true, label: "Embed", icon: "globe", words: "embed website live frame youtube vimeo google maps map figma spotify url" },
  { type: "button", label: "Button", icon: "plus", hint: "", words: "add lines repeat press action template" },
  { does: "template", label: "Template", icon: "clip", words: "ready-made boilerplate meeting notes week plan recipe trip project" },
  { does: "show", quiet: true, label: "Show an existing table", icon: "all", words: "linked view of database source same elsewhere" },
  { group: "Photos and files", type: "attach", only: "image", label: "Photo from this device", icon: "photos", hint: "", words: "image picture pic img upload insert" },
  { does: "webpicture", quiet: true, label: "Picture from a web address", icon: "globe", words: "image photo img pic url link address embed" },
  { type: "photo", label: "Photo from Photos", icon: "photos", hint: "", words: "image picture pic img insert" },
  { type: "attach", only: "video", quiet: true, label: "Video", icon: "film", hint: "", words: "film movie clip mp4 upload" },
  { type: "attach", only: "audio", quiet: true, label: "Sound", icon: "sound", hint: "", words: "audio music recording voice mp3 upload" },
  { type: "attach", only: "pdf", quiet: true, label: "PDF", icon: "file", hint: "", words: "document upload" },
  { type: "attach", label: "File from this device", icon: "upload", hint: "", words: "attachment attach document upload computer insert" },
  { type: "file", label: "File from Files", icon: "folder", hint: "", words: "attachment document insert embed" },
  { group: "In the text", type: "today", label: "Today's date", icon: "clock", hint: "", words: "date day now time", ...day(0) },
  { type: "today", quiet: true, label: "Tomorrow's date", icon: "clock", hint: "", words: "date", ...day(1) },
  { type: "today", quiet: true, label: "Yesterday's date", icon: "clock", hint: "", words: "date", ...day(-1) },
  { type: "today", quiet: true, label: "The time now", icon: "clock", hint: "", words: "time now clock", writes: () => new Date().toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" }) },
  { does: "person", label: "Person", icon: "person", hint: "@", words: "mention someone people name member at" },
  { does: "remind", label: "Reminder", icon: "bell", words: "remind alarm due deadline date or day time" },
  { type: "emoji", label: "Emoji", sign: "☺", hint: ":", words: "smiley icon symbol face", writes: () => "" },
];

const letters = (t) => t.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");

// what a line with words can become, and stay a line
export const LINES = KIND.filter((k) => ["text", "h1", "h2", "h3", "todo", "bullet", "number", "toggle", "quote", "callout", "code"].includes(k.type));
// the same, and the colours, as commands
export const TURNS = LINES.map(({ group, words, ...k }) => ({ ...k, hint: "", does: "become" }));
export const COLOURS = [["color", ""], ["highlight", " behind"]].flatMap(([key, behind]) => ["", "Grey", "Brown", "Orange", "Yellow", "Green", "Blue", "Purple", "Pink", "Red"]
  .map((name) => ({ does: "tone", key, tone: name.toLowerCase(), sign: "A", label: name ? name + behind : behind ? "Nothing behind" : "No colour",
    words: `${behind ? "background highlight marker" : "text colour color"}${name === "Grey" ? " gray" : ""}${name ? "" : " default none remove"}` })));

export const KINDS = [...KIND,
  { group: "This line", does: "turn", label: "Turn into", icon: "redo", words: "change convert become make" },
  { does: "colour", label: "Colour", icon: "tone", words: "color text background highlight" },
  { does: "copy", label: "Duplicate", icon: "copy", keys: "Ctrl D", words: "copy clone repeat" },
  { does: "up", quiet: true, label: "Move up", sign: "↑", keys: "Ctrl Shift ↑", words: "" },
  { does: "down", quiet: true, label: "Move down", sign: "↓", keys: "Ctrl Shift ↓", words: "" },
  { does: "moveout", quiet: true, label: "Move to another page", icon: "folder", words: "send transfer" },
  { does: "comment", label: "Comment", icon: "comment", words: "discuss remark feedback reply" },
  { does: "delete", label: "Delete", icon: "trash", words: "remove erase trash" },
  ...TURNS.map((k) => ({ ...k, quiet: true, whole: true, label: `Turn into ${k.label.replace(/^./, (c) => c.toLowerCase())}`, words: "" })),
  ...COLOURS.map((k) => ({ ...k, quiet: true })),
  { does: "history", quiet: true, label: "History of this page", icon: "clock", words: "versions restore" },
  { does: "export", quiet: true, label: "Export this page", icon: "file", words: "save download pdf markdown html print" },
  { does: "address", quiet: true, label: "Copy this page's link", icon: "clip", words: "share" },
];

// the commands a table's cell takes: words, and how they look
export const inCell = (k) => Boolean(k.writes) || ["web", "tone", "colour", "remind", "person"].includes(k.does);

// the commands for what is typed behind "/": the one named just so, then those
// whose name begins so (a database's forms once they are written out), then those
// known by another word, then those that have each of several words
export function found(query) {
  const q = letters(query);
  if (!q) return KINDS.filter((k) => !k.quiet);
  const of = (t) => t.toLowerCase().split(/\s+/).map(letters);
  const starts = (t) => of(t).some((w) => w.startsWith(q)) || letters(t).startsWith(q);
  const asked = of(query).filter(Boolean), each = (k) => asked.length > 1 && asked.every((a) => of(`${k.label} ${k.words}`).some((w) => w.startsWith(a)));
  const open = KINDS.filter((k) => !k.quiet), quiet = q.length > 1 ? KINDS.filter((k) => k.quiet) : [];
  const is = (k) => !k.whole && of(`${k.label} ${k.words}`).includes(q);
  const by = [open.filter((k) => letters(k.label) === q), quiet.filter((k) => letters(k.label) === q), open.filter((k) => !k.form && starts(k.label)), open.filter(is), quiet.filter(is), open.filter((k) => starts(k.label)), open.filter((k) => starts(k.words)), open.filter(each),
    quiet.filter((k) => (k.whole ? letters(k.label).startsWith(q) : starts(k.label))), quiet.filter((k) => starts(k.words)), quiet.filter(each)];
  return [...new Set(by.flat())];
}

// the commands with those used last before them, `used` their names, the last first
export function withUsed(list, used) {
  const last = used.map((l) => KINDS.find((k) => k.label === l)).filter((k) => k && (k.type || k.does)).slice(0, 4);
  return [...last.map(({ group, ...k }, i) => (i ? k : { ...k, group: "Used last" })), ...list];
}

// "## title" typed at the start of a block: its kind and what is left. `has(k)`:
// whether the text can have it; one without toggles has a quote for ">", as Markdown
export function shortcut(text, has = () => true) {
  if (text.startsWith("> ") && !has({ type: "toggle" })) return { type: "quote", rest: text.slice(2) };
  for (const k of KIND) {
    if (!k.type || !k.hint || k.type === "divider" || k.writes) continue;
    if (text.startsWith(k.hint) && (k.type !== "code" || text === k.hint)) return { type: k.type, rest: text.slice(k.hint.length) };
  }
  if (/^\[ \] /.test(text)) return { type: "todo", rest: text.slice(4) };
  if (/^[*+] /.test(text)) return { type: "bullet", rest: text.slice(2) };
  const number = /^(?:\d+|a|i)\. /.exec(text)?.[0];
  if (number) return { type: "number", rest: text.slice(number.length) };
  if (text === "---") return { type: "divider", rest: "" };
  return null;
}

// the word or words behind a "/" right before the cursor, within a line or before its words
export function commandAsked(text, at) {
  const m = /(?:^|[\s(])\/((?:[^\s/]+ )*[^\s/]*)$/.exec(text.slice(0, at));
  // (behind a space it may be a text that goes on)
  if (!m || m[1].length > 30 || m[1].endsWith(" ")) return null;
  return { from: at - m[1].length - 1, to: at, query: m[1] };
}

// the word behind a ":" right before the cursor, for an emoji
export function emojiAsked(text, at) {
  const m = /(?:^|[\s(]):(\p{L}[\p{L}\p{N}_-]{1,30})$/u.exec(text.slice(0, at));
  return m ? { from: at - m[1].length - 1, to: at, query: m[1].replace(/[_-]/g, " ") } : null;
}
