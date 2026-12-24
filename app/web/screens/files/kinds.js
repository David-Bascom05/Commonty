// What a file is, by its name, and the viewer that opens it: the one place
// that says so. A new viewer is its line here; its module gives
// `show(stage, name)` and may return its stop. A kind with none opens with
// the computer's own program
"use strict";

const shows = () => import("./shows.js");
const KINDS = [
  { kind: "picture", said: "Picture", icon: "photos", ends: "jpg jpeg png gif webp bmp avif heic svg", view: () => shows().then((m) => m.picture) },
  { kind: "video", said: "Video", icon: "film", ends: "mp4 mov m4v mkv webm avi", view: () => shows().then((m) => m.video) },
  { kind: "audio", said: "Audio", icon: "sound", ends: "mp3 m4a flac wav ogg opus aac", view: () => shows().then((m) => m.audio) },
  { kind: "markdown", said: "Markdown", icon: "file", ends: "md markdown", view: () => shows().then((m) => m.markdownText) },
  { kind: "code", said: "Code", icon: "code", ends: "js mjs ts rs py nix sh toml yaml yml json c h cpp hpp go java rb lua lean css html sql", view: () => shows().then((m) => m.code) },
  { kind: "text", said: "Text", icon: "file", ends: "txt log csv ini conf", view: () => shows().then((m) => m.text) },
  { kind: "pdf", said: "PDF", icon: "file", ends: "pdf" },
  { kind: "mail", said: "Mail", icon: "mail", ends: "eml" },
];
const OTHER = { kind: "other", said: "File", icon: "file" };
const LANGUAGE = { nix: "Nix", sh: "Shell", py: "Python", yaml: "YAML", yml: "YAML", toml: "TOML", rb: "Ruby", lean: "Lean", sql: "SQL", lua: "Lua" };
const byEnd = new Map(KINDS.flatMap((k) => k.ends.split(" ").map((x) => [x, k])));
const end = (name) => name.slice(name.lastIndexOf(".") + 1).toLowerCase();

const of = (name) => byEnd.get(end(name)) ?? OTHER;
export const kindOf = (name, words = false) => (words ? of(name).said : of(name).kind);
export const viewerOf = (name) => of(name).view;
export const isPicture = (name) => ["picture", "video"].includes(kindOf(name));
export const iconOf = (name) => of(name).icon;
export const languageOf = (name) => LANGUAGE[end(name)] ?? "";

// a file's bytes come from the `photo:` scheme under this unlocking's token
const scheme = (() => { try { return window.__TAURI__.core.convertFileSrc("", "photo"); } catch { return "photo://localhost/"; } })();
let token = "";
export function setToken(t) { token = t; }
// a file opened before any list was read asks for the token itself
export async function ready() { if (!token) token = (await window.__TAURI__.core.invoke("files", { action: { do: "session" } })).token; }
addEventListener("commonty-locked", () => { token = ""; });
export const pictureUrl = (name, whole) => `${scheme}${token}/${whole ? "fp" : "ft"}/${encodeURIComponent(name)}`;
export const videoUrl = (name) => `${scheme}${token}/fv/${encodeURIComponent(name)}`;
