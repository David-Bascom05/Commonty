// The page's past: when it changed, by day; how it looked then, with what was
// new then marked; and putting it back
"use strict";

import { depths, numbers } from "./nest.js";

const same = (a, b) => ["type", "text", "checked", "name", "photo", "page", "title", "tone", "icon"].every((k) => (a[k] ?? "") === (b[k] ?? "")) && JSON.stringify([a.spans, a.table?.rows.map((r) => r.cells.map((c) => c.text))]) === JSON.stringify([b.spans, b.table?.rows.map((r) => r.cells.map((c) => c.text))]);

// The lines of `now`, each with how it differs from `was`: "new", "changed", "gone"
// (one of `was`, where it stood) or "". Without `was` nothing is said to differ
export function changes(now, was) {
  if (!was) return now.map((b) => ({ b, how: "" }));
  const before = new Map(was.map((b) => [b.id, b])), here = new Set(now.map((b) => b.id));
  const gone = (after) => {
    const out = [];
    for (let i = after === null ? 0 : was.findIndex((b) => b.id === after) + 1; i < was.length && !here.has(was[i].id); i++) if (was[i].text || was[i].type !== "text") out.push({ b: was[i], how: "gone" });
    return out;
  };
  return [...gone(null), ...now.flatMap((b) => {
    const old = before.get(b.id);
    if (!old) return [{ b, how: b.text || b.type !== "text" ? "new" : "" }];
    return [{ b, how: same(b, old) ? "" : "changed" }, ...gone(b.id)];
  })];
}

// the times under their day, the newest first: [{ day, list: [{ v, i }] }]
export function days(versions, dayOf) {
  const out = [];
  versions.forEach((v, i) => {
    const day = dayOf(v.at);
    if (out.at(-1)?.day !== day) out.push({ day, list: [] });
    out.at(-1).list.push({ v, i });
  });
  return out;
}

const dayName = (secs) => {
  const d = new Date(secs * 1000), at = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime(), ago = Math.round((at(new Date()) - at(d)) / 86_400_000);
  return ago === 0 ? "Today" : ago === 1 ? "Yesterday" : d.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long", ...(d.getFullYear() === new Date().getFullYear() ? {} : { year: "numeric" }) });
};
const clock = (secs) => new Date(secs * 1000).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
const SAID = { new: "New", changed: "Changed", gone: "Taken out" };

// painted(b): a line's words with their looks; then(): the page was put back
export async function history(page, { ask, fail, el, icon, popup, painted, then }) {
  let versions;
  try { ({ versions } = await ask({ do: "history", page })); } catch (e) { fail(e); return; }
  // (the page as it was does not change: read once)
  const read = new Map();
  const at = (v) => { const k = `${v.peer} ${v.counter}`; if (!read.has(k)) read.set(k, ask({ do: "history_view", page, peer: v.peer, counter: v.counter }).catch((e) => { read.delete(k); throw e; })); return read.get(k); };
  const words = (b) => el("div", { className: "words" }, ...painted(b));
  const mark = (b, n) => ({ bullet: "•", number: `${n}.`, todo: b.checked ? "☑" : "☐", toggle: "▾", file: null, photo: null, page: null }[b.type]);
  const lineEl = ({ b, how }, depth, n) => {
    const m = mark(b, n);
    const inside = b.type === "divider" ? [el("hr")]
      : b.type === "table" ? [el("div", { className: "scroll" }, el("table", {}, ...b.table.rows.map((r) => el("tr", {}, ...r.cells.map((c) => el("td", {}, ...painted(c)))))))]
        : b.type === "file" ? [icon("file", 16), el("span", { text: (b.name ?? "No file").split("/").at(-1) })]
          : b.type === "photo" ? [icon("photos", 16), el("span", { text: "A photo" })]
            : b.type === "page" ? [icon(b.kind === "database" ? "all" : "file", 16), el("b", { text: b.title || "Untitled" })]
              : b.type === "toc" ? [el("span", { className: "note", text: "Contents" })]
                : [m === undefined || m === null ? null : el("span", { className: "mark", text: m, ariaHidden: "true" }), b.type === "callout" && b.icon ? el("span", { text: b.icon }) : null, words(b)];
    return el("div", { className: `hblock ${b.type}${b.type === "callout" ? ` bg-${b.tone || "grey"}` : ""}${b.type === "todo" && b.checked ? " done" : ""} ${how}`, title: SAID[how] ?? "", style: `--in:${depth}` }, how ? el("span", { className: "said", text: `${SAID[how]}: ` }) : null, ...inside);
  };
  const preview = el("div", { className: "hpreview", tabIndex: 0, role: "region", ariaLabel: "The page then" });
  const list = el("div", { className: "hlist", role: "group", ariaLabel: "Times" });
  let chosen = null;
  const back = el("button", { type: "button", className: "c-btn primary", text: "Put the page back to this", disabled: true, onclick: async () => {
    back.disabled = true;
    try { await ask({ do: "history_restore", page, peer: chosen.peer, counter: chosen.counter }); p.close(); then(); } catch (e) { fail(e); back.disabled = false; }
  } });
  const show = async (i) => {
    const v = versions[i];
    chosen = v;
    for (const b of list.querySelectorAll(".hitem")) b.ariaPressed = String(b.dataset.at === String(i));
    try {
      const [now, was] = await Promise.all([at(v), versions[i + 1] ? at(versions[i + 1]) : null]);
      if (chosen !== v) return;
      const all = changes(now.blocks, was?.blocks), lines = all.map((x) => x.b), d = depths(lines), n = numbers(lines.map((b, j) => (all[j].how === "gone" ? { type: "" } : b)), d);
      back.disabled = false;
      preview.scrollTop = 0;
      preview.replaceChildren(...(all.length ? all.map((x, j) => lineEl(x, d[j], n[j])) : [el("div", { className: "empty", text: "The page was empty" })]));
    } catch (e) { fail(e); }
  };
  list.replaceChildren(...(versions.length ? days(versions, dayName).flatMap(({ day, list: of }) => [el("h3", { text: day }), ...of.map(({ v, i }) => el("button", { type: "button", className: "hitem", ariaPressed: "false", dataset: { at: String(i) }, onclick: () => show(i) },
    el("b", { text: clock(v.at) }), el("span", { text: i ? `${v.count} change${v.count === 1 ? "" : "s"}` : "The page now" })))]) : [el("div", { className: "empty", text: "No history yet" })]));
  const p = popup({ title: "Page history", className: "pages-pop phistory", body: el("div", { className: "hwrap" }, list, preview),
    foot: [versions.length > 1 ? el("p", { className: "hkey" }, el("i", { className: "new" }), "New or changed then", el("i", { className: "gone" }), "Taken out then") : null, el("button", { type: "button", className: "c-btn quiet", text: "Close", onclick: () => p.close() }), back].filter(Boolean) });
  // the page now, at once: nothing to pick before there is something to see
  if (versions.length) await show(0);
}
