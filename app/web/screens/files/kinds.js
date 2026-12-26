// What a file is, by its name, and the viewer that opens it: the one place
// that says so. A new viewer is its line here; its module gives
// `show(stage, t, cannot)` and may return its stop
"use strict";

import { kindOf as previewOf } from "../../shared/preview/preview.js";

const shows = () => import("./shows.js");
const KINDS = [
  { kind: "picture", said: "Picture", icon: "photos", ends: "jpg jpeg png gif webp heic", drawn: "jpg jpeg png gif webp", view: () => shows().then((m) => m.picture) },
  { kind: "video", said: "Video", icon: "film", ends: "mp4 mov m4v mkv webm avi", view: () => shows().then((m) => m.video) },
  { kind: "audio", said: "Audio", icon: "sound", ends: "mp3 m4a flac wav ogg opus aac", view: () => shows().then((m) => m.audio) },
  { kind: "markdown", said: "Markdown", icon: "file", ends: "md markdown", view: () => shows().then((m) => m.markdownText) },
  { kind: "code", said: "Code", icon: "code", ends: "js mjs ts rs py nix sh toml yaml yml json c h cpp hpp go java rb lua lean css html sql", view: () => shows().then((m) => m.code) },
  { kind: "text", said: "Text", icon: "file", ends: "txt log ini conf", view: () => shows().then((m) => m.text) },
  { kind: "pdf", said: "PDF", icon: "file", ends: "pdf", full: true, view: () => import("./pdf.js").then((m) => m.pdf) },
  { kind: "mail", said: "Mail", icon: "mail", ends: "eml" },
];
// what the viewers every app shares open (shared/preview): one that comes there
// opens here too, and has its words here
const previewed = () => import("./previews.js").then((m) => m.previewed);
const shared = (kind, said, icon) => ({ kind, said, icon, full: true, view: previewed });
const MODEL = shared("model", "3D model", "cube"), DRAWING = shared("drawing", "Drawing", "pen"), TABLE = shared("table", "Table", "grid"), PICTURE = shared("picture", "Picture", "photos");
const PREVIEWS = { stl: MODEL, "3mf": MODEL, obj: MODEL, urdf: MODEL, step: MODEL, fg: MODEL, csv: TABLE, tsv: TABLE, svg: PICTURE, image: PICTURE };
// a name that says nothing: text when it is text
const OTHER = { kind: "other", said: "File", icon: "file", view: () => shows().then((m) => m.text) };
const LANGUAGE = { nix: "Nix", sh: "Shell", py: "Python", yaml: "YAML", yml: "YAML", toml: "TOML", rb: "Ruby", lean: "Lean", sql: "SQL", lua: "Lua" };
const byEnd = new Map(KINDS.flatMap((k) => k.ends.split(" ").map((x) => [x, k])));
const end = (name) => name.slice(name.lastIndexOf(".") + 1).toLowerCase();

const of = (name) => {
  const preview = byEnd.has(end(name)) ? null : previewOf(name);
  return byEnd.get(end(name)) ?? (preview ? PREVIEWS[preview] ?? DRAWING : OTHER);
};
export const kindOf = (name, words = false) => (words ? of(name).said : of(name).kind);
/// Whether a small picture of it can be drawn
export const isDrawn = (name) => (of(name).drawn ?? "").split(" ").includes(end(name));
/// Whether its viewer has the whole room: nothing of Files stands over it
export const isFull = (name) => of(name).full === true;
export const viewerOf = (name) => of(name).view;
export const iconOf = (name) => of(name).icon;
export const languageOf = (name) => LANGUAGE[end(name)] ?? "";
