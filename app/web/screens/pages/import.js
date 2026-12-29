// A folder brought in as pages, a file at a time: a bar at the side says how far it is,
// and at the end what did not come in and why. The app plans it and makes the pages
// (pages_import.rs); the same folder again adds only what is not here yet
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/button.js";
import "../../kit/iconbutton.js";
import { confirmPopup } from "../../kit/popup.js";

const FULL = "No room left in this space";
const MOST = 20_000_000, FILE_MOST = 100_000_000;
const count = (n, one, many = `${one}s`) => `${n.toLocaleString()} ${n === 1 ? one : many}`;

// The file a text at `from` means by `target`: beside it, from the top of the folder, or
// the only one of that name anywhere (as Obsidian writes them). `all`: the files' paths
export function placeOf(from, target, all) {
  const has = (parts) => {
    const out = [];
    for (const p of parts) if (p === "..") out.pop(); else if (p && p !== ".") out.push(p);
    const at = out.join("/");
    return all.includes(at) ? at : null;
  };
  const steps = target.split("/"), here = from.split("/").slice(0, -1);
  const named = all.filter((p) => p.endsWith(`/${steps.at(-1)}`));
  return has([...here, ...steps]) ?? has([from.split("/")[0], ...steps]) ?? (steps.length === 1 && named.length === 1 ? named[0] : null);
}

// What came in, and what did not under its reason: { head, groups: [{ why, names }] }
export function told({ made, had, out, stopped, full, left }) {
  const groups = new Map();
  for (const { path, why } of out) groups.set(why, [...(groups.get(why) ?? []), path]);
  const head = [made || !had ? `${count(made, "page")} came in.` : "", had ? `${count(had, "page")} ${had === 1 ? "was" : "were"} here already and ${had === 1 ? "stays as it is" : "stay as they are"}.` : "",
    full ? `This space is full, with ${count(left, "page")} to go.` : "",
    stopped ? `Stopped with ${count(left, "page")} to go. Import the folder again to go on.` : ""].filter(Boolean).join(" ");
  return { head, groups: [...groups].map(([why, names]) => ({ why, names })) };
}

// Whether all of it fits where only so many pages and files do (`plan.fits`, of a shared
// space): null, or what is said before any of it comes in
export function tooMany(plan, others) {
  const pages = plan.steps.length - (plan.had ?? 0), all = pages + others;
  if (plan.fits === undefined || all <= plan.fits) return null;
  const has = [count(pages, "page"), ...(others ? [`up to ${count(others, "picture or file", "pictures and files")}`] : [])].join(" and ");
  return `This space has room for about ${count(plan.fits, "more page or file", "more pages and files")}, and the folder has ${has}. What does not fit stays out and is listed.`;
}
const ask = (text) => new Promise((done) => { let yes = false; confirmPopup({ title: "Not all of it fits", text, yes: "Import what fits", danger: false, onyes: () => { yes = true; }, onclose: () => done(yes) }); });

// where one of a text's pictures or files is kept now, or null: { name, size }
async function keep(ask, base64, page, want, files, from, out, used) {
  if (used.room === 0) { out.push({ path: `${want.base64 ? want.name : want.path} in ${from}`, why: FULL }); return null; }
  if (want.base64) return ask({ do: "file_put", page, name: want.name, base64: want.base64 }).catch((e) => { out.push({ path: `${want.name} in ${from}`, why: String(e.message ?? e) }); return null; });
  const at = placeOf(from, want.path, [...files.keys()]);
  if (!at) { if (want.picture) out.push({ path: `${want.path} in ${from}`, why: "Not in the folder" }); return null; }
  used.add(at);
  const f = files.get(at);
  if (f.size > FILE_MOST) { out.push({ path: at, why: "Larger than 100 MB" }); return null; }
  try { return await ask({ do: "file_put", page, name: f.name, base64: await base64(f) }); } catch (e) { out.push({ path: at, why: String(e.message ?? e) }); return null; }
}

// its pictures first, then the page with them; `more`: what the app is asked for
export async function withPictures(ask, base64, more, files, from, out, used = new Set()) {
  const r = await ask(more);
  if (!r.wants) return r;
  const kept = {};
  for (const w of r.wants) { kept[w.at] = await keep(ask, base64, r.id, w, files, from, out, used); if (kept[w.at] && used.room) used.room--; }
  return ask({ ...more, page: more.page ?? r.id, files: kept });
}

// Files each made into a page of its own, a CSV into a table: the first of them, and what
// did not come in, in words
export async function bringFiles(list, section, { ask: run, base64 }) {
  let first = null;
  const said = [];
  for (const f of list) {
    const out = [];
    try {
      if (f.size > MOST) throw new Error("larger than 20 MB");
      const r = await withPictures(run, base64, { do: "import", section, name: f.name, markdown: await f.text() }, new Map(), f.name, out);
      first ??= r.id;
      if (out.length) said.push(`${f.name}: ${count(out.length, "picture")} did not come in, as a file beside the text comes in with its folder`);
      for (const note of r.notes ?? []) said.push(`${f.name}: ${note}`);
    } catch (e) { said.push(`${f.name} did not come in: ${String(e.message ?? e)}`); }
  }
  return { first, said: said.join(". ") };
}

export async function bringFolder(list, section, { ask: run, base64, open, fail }) {
  const files = new Map(list.map((f) => [f.webkitRelativePath || f.name, f]));
  let plan;
  try { plan = await run({ do: "import_plan", section, paths: [...files.keys()] }); } catch (e) { fail(e); return; }
  // (a page that was here keeps the pictures it has)
  const others = plan.had ? 0 : plan.out.filter((x) => !x.hidden).length, over = tooMany(plan, others);
  if (over && !(await ask(over))) {
    // (the page all of it was to stand in)
    if (plan.new) await run({ do: "delete_page", page: plan.top }).catch(fail);
    return;
  }
  let left = 0, stopped = false, full = false, locked = false, made = 0, had = 0, n = 0;
  const lock = () => { locked = true; };
  window.addEventListener("commonty-locked", lock);
  const body = el("div", { className: "pimport", role: "status" }), stop = el("c-button", { label: "Stop", variant: "quiet", onclick: () => { stopped = true; stop.disabled = true; } });
  const panel = el("aside", { className: "cpanel", ariaLabel: "Import" },
    el("div", { className: "chead" }, el("h2", { text: "Import" }), el("c-iconbutton", { icon: "x", size: "small", label: "Close import", onclick: () => panel.remove() })), body, stop);
  const show = () => { document.querySelector(".pages-screen .cpanel")?.remove(); document.querySelector(".pages-screen")?.append(panel); };
  show();
  const steps = plan.steps, out = [], used = Object.assign(new Set(), { room: plan.fits }), real = new Map(), total = steps.filter((s) => s.path).length;
  for (const s of steps) {
    if (stopped || locked) break;
    if (used.room === 0 && !full) full = true;
    if (full) { if (s.path) { n++; left++; out.push({ path: s.path, why: FULL }); } continue; }
    if (s.path) body.textContent = `${++n} of ${total}`;
    try {
      const f = s.path && files.get(s.path);
      if (f?.size > MOST) throw new Error("larger than 20 MB");
      const r = await withPictures(run, base64, { do: "import_page", ...s, parent: real.get(s.parent) ?? s.parent, ...(f ? { text: await f.text() } : {}) }, files, s.path ?? "", out, used);
      real.set(s.page, r.id);
      if (!r.had && used.room) used.room--;
      if (s.path) { if (r.had) had++; else made++; }
      for (const note of r.notes ?? []) out.push({ path: s.path, why: note });
    } catch (e) {
      const why = String(e.message ?? e);
      out.push({ path: s.path ?? s.title, why });
    }
  }
  window.removeEventListener("commonty-locked", lock);
  if (locked) { panel.remove(); return; }
  // (a page that was here is not read again, so what it shows is not known)
  const hidden = plan.out.filter((x) => x.hidden).length, rest = stopped || full ? [] : plan.out.filter((x) => !x.hidden && !used.has(x.path));
  if (!had) for (const x of rest) out.push({ path: x.path, why: "In no page, and not a page or a table itself" });
  const { head, groups } = told({ made, had, out, stopped, full, left: full ? left : total - n });
  const again = panel.isConnected || out.length;
  await open(plan.top);
  if (!again) return;
  stop.remove();
  const up = (t) => t[0].toUpperCase() + t.slice(1);
  body.replaceChildren(el("p", { text: head }), ...(out.length ? [el("h3", { text: "Did not come in" })] : []), ...groups.map(({ why, names }) => el("section", {}, el("b", { text: up(why) }), el("ul", {}, ...names.map((t) => el("li", { text: t }))))),
    ...(had && rest.length ? [el("p", { text: `${count(rest.length, "other file")} in the folder ${rest.length === 1 ? "was" : "were"} not looked at again: a page that was here keeps the pictures and files it has.` })] : []),
    ...(hidden ? [el("p", { text: `${count(hidden, "hidden file")} of other programs left out.` })] : []));
  show();
}
