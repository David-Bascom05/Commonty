// What people write in Projects (a description, a comment, an update): kept as
// Markdown and written in the editor every app shares, with its "/" menu
"use strict";

import { el } from "../../kit/dom.js";
import { invoke } from "../../app.js";
import { textEditor, textView } from "../../shared/editor/text.js";

const ask = (action) => invoke("projects", { action });

// descriptions with words in them that are not saved yet: each saves its own
const unsaved = new Set();
// Saved at once: before the page is drawn anew, left or locked, as an editor
// taken out of the page does not say that it was left. Done when they are kept
export const settle = () => Promise.all([...unsaved].map((save) => save()));
document.addEventListener("visibilitychange", () => { if (document.hidden) settle(); });

// the text being written in (what its editor has open, a link's window say,
// belongs to it), and who waits for it to be left
let writing = null;
export const writingIn = (root) => (writing?.el.isConnected && root.contains(writing.el) ? writing : null);
export function forgetWritten() { unsaved.clear(); writing = null; pictures.clear(); }

// ---- pictures ----
// One pasted into a text or chosen from this device is kept beside the texts
// (pictures.rs), and the text holds its address

const OURS = /^\.commonty\/projects\//;
const pictures = new Map(); // address -> what an <img> shows, for as long as the app is open
// (one of the web's is not fetched: whoever has it would learn who reads this)
function image(url) {
  if (!OURS.test(url)) return null;
  if (!pictures.has(url)) {
    const got = ask({ do: "pictureShow", name: url }).then((r) => `data:${r.mime};base64,${r.base64}`);
    pictures.set(url, got);
    got.catch(() => pictures.delete(url)); // not here yet: asked for again when it is next drawn
  }
  return pictures.get(url);
}

const base64 = (file) => new Promise((done, not) => {
  const r = new FileReader();
  r.onload = () => done(r.result.slice(r.result.indexOf(",") + 1));
  r.onerror = () => not(r.error);
  r.readAsDataURL(file);
});
const chosen = () => new Promise((done) => {
  // (never on the page: it opens the system's own window to choose)
  const f = el("input", { type: "file", accept: "image/png,image/jpeg,image/gif,image/webp", multiple: true });
  f.addEventListener("change", () => done([...f.files]));
  f.addEventListener("cancel", () => done([]));
  f.click();
});
const attach = (team) => async (only, given) => {
  const out = [];
  for (const f of given ?? await chosen()) {
    const { url } = await ask({ do: "picture", team: team(), base64: await base64(f) });
    out.push({ name: f.name.replace(/\.\w+$/, "") || "Picture", url, image: true });
  }
  return out;
};

// Whom "@" can name before the cursor, by any word of their name or by their
// account: { query, hits } as the editor takes them, or null
const AT = /(?:^|[^\p{L}\p{N}_.])@([\p{L}\p{N}._-]*(?: [\p{L}\p{N}._-]+)?)$/u;
const plain = (s) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
export function whom(people, text, at) {
  const said = AT.exec(text.slice(0, at))?.[1];
  if (said === undefined) return null;
  const q = plain(said);
  // one that is named already, and the next word
  if (q.includes(" ") && people.some((p) => plain(p.account) === q.split(" ")[0])) return null;
  const hits = people.filter((p) => plain(p.account).startsWith(q) || plain(p.name).startsWith(q) || plain(p.name).split(/\s+/u).some((w) => w.startsWith(q)));
  return { query: said, hits: hits.slice(0, 8).map((p) => ({ link: p.account, label: p.name, hint: `@${p.account}`, from: at - said.length - 1, to: at })) };
}

// Every long text of Projects is written in this: a new issue's and an issue's
// description, a comment, one changed, an update, a project's page. Gives the
// editor's { el, value, focus }. A key it has no use for goes on to the page
// (Ctrl Enter sends, Esc leaves). `people()`: whom "@" offers, where being
// named is told to them; `team()`: whose pictures those put into it are
export function longText({ cls, small = true, onleave, people, team, ...o }) {
  const me = { el: null, left: [] };
  const text = textEditor({ small, image, ...o, ...(team ? { attach: attach(team), takes: ["image"] } : {}), ...(people ? { offers: (words, at) => whom(people(), words, at), choose: (hit, put) => put(`@${hit.link} `) } : {}), onleave: (words) => {
    onleave?.(words);
    if (writing === me) writing = null;
    for (const f of me.left.splice(0)) f();
  } });
  me.el = text.el;
  text.el.addEventListener("focusin", () => { writing = me; });
  text.el.classList.add(...cls.split(" "));
  return text;
}

// `text` as it reads; `open(url)`: a link pressed; `people`: who is named in it
// by their name
export function written(text, { open, people = [] }) {
  const box = textView(text, { open, image });
  box.classList.add("pj-written");
  if (people.length && text.includes("@")) named(box, new Map(people.map((p) => [p.account.toLowerCase(), p])));
  return box;
}

// (as words.rs finds them: not inside a word or an address, nor in code)
function named(box, by) {
  const walk = document.createTreeWalker(box, NodeFilter.SHOW_TEXT), at = [];
  while (walk.nextNode()) if (walk.currentNode.data.includes("@") && !walk.currentNode.parentElement.closest("code, a")) at.push(walk.currentNode);
  for (const n of at) {
    const parts = n.data.split(/(?<![A-Za-z0-9_.])(@[A-Za-z0-9._-]+)/u);
    if (parts.length > 1) n.replaceWith(...parts.flatMap((w) => {
      const said = w.startsWith("@") ? w.slice(1).replace(/[.-]+$/u, "") : "", p = by.get(said.toLowerCase());
      return p ? [el("span", { className: "pj-at", text: `@${p.name}`, title: p.account }), w.slice(said.length + 1)] : [w];
    }));
  }
}

// a description: written where it stands, and saved when it is left
export function description({ text, cls = "", open, fail, save, people, team }) {
  let now = text;
  const keep = () => { unsaved.delete(keep); if (now === text) return null; text = now; return save(now); };
  const box = longText({ cls: `pj-desc ${cls}`.trim(), small: false, value: text, label: "Description", hint: "Add a description, or press / for commands", open, fail, people, team,
    onchange: (to) => { now = to; unsaved.add(keep); }, onleave: keep });
  box.el.addEventListener("keydown", (e) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); document.activeElement.blur(); } });
  return box.el;
}
