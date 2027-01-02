// The one search's page (docs/design/search.md, One search): results as one
// types, grouped by app, the best group first; what may narrow them above
"use strict";

import { el, icon } from "../kit/dom.js";
import { adopt } from "../kit/style.js";
import { $, invoke, status, go, when, fail, hasScreen, asks } from "../app.js";
import { spaceList, pickSpace } from "../space.js";
import { appOn, built, byKey, catalog, inHomeOrder } from "../apps.js";
import { lineOf } from "../shared/file/found.js";
import { ask, findable, labelOf, ownView, turn } from "../one-search.js";
import { addChip, appsOf, goodness, inOrder, many, namedApp, said, same } from "../search-rules.js";

adopt("one-search", `
.results { flex: 1; padding: 32px 56px; display: flex; flex-direction: column; gap: 22px; }
.results h1 { font-size: 24px; font-weight: 700; }
.results h2 { font-size: 16px; font-weight: 700; }
.offers { display: flex; flex-wrap: wrap; gap: 8px; }
.offers:empty, .results .where:empty { display: none; }
.offers button { display: inline-flex; align-items: center; gap: 8px; min-height: 36px; max-width: 100%; padding: 0 14px; border: 1px solid var(--line); border-radius: 18px; background: none; color: var(--ink); font: inherit; font-size: var(--t-sm); cursor: pointer; }
.offers button:hover { background: var(--picked); }
.offers button:focus-visible, .shots button:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
.offers .t { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.offers .n { color: var(--ink-4); font-variant-numeric: tabular-nums; }
.results .groups { display: flex; flex-direction: column; gap: 22px; }
.results .add-friend { align-self: center; }
.shots { display: grid; grid-template-columns: repeat(auto-fill, minmax(132px, 1fr)); gap: 4px; }
.shots button { padding: 0; border: 0; background: var(--panel); aspect-ratio: 1; cursor: pointer; overflow: hidden; border-radius: 4px; }
.shots img { display: block; width: 100%; height: 100%; object-fit: cover; }
@media (max-width: 720px) { .results { padding: 20px 16px; } .offers { flex-wrap: nowrap; overflow-x: auto; scrollbar-width: none; margin: 0 -16px; padding: 0 16px; } .offers button { flex: none; min-height: 44px; border-radius: 22px; } .shots { grid-template-columns: repeat(3, 1fr); } }
`);

// of one app among others, and alone
const ROWS = 6, SHOTS = 24, ALONE = 200;
// groups wait this long for one another, so that the best is first
const TOGETHER = 60;

// People is no app to turn off, and has its name here alone
const PEOPLE = { key: "people", name: "People", icon: "person" };
const appOf = (key) => (key === "people" ? PEOPLE : byKey(key));

// The apps that have no Finder yet, asked as they were: each gives the same.
// `entered`: asked at Enter alone, as it asks a box
const older = {
  pages: { all: true, async find(q) {
    const r = await invoke("pages", { action: { do: "search", query: q } });
    return (r.hits ?? []).map((h) => ({ title: h.title || "Untitled", under: h.snippet, how: (h.title ?? "").toLowerCase().includes(q.toLowerCase()) ? "named" : "said", open: ["pages", { page: h.id }] }));
  } },
  games: { all: true, async find(q) {
    const f = await (await import("./games/games.js")).find(q);
    return [...f.servers, ...f.games].map((r) => ({ title: r.title, under: r.sub, how: "named", open: r.to }));
  } },
  people: { all: true, async find(q) {
    const is = { friend: "Your friend", asked: "Asked to be your friend", wants: "Asks to be your friend", blocked: "Blocked" };
    const name = q.replace(/^@/u, "").toLowerCase();
    const [l, one] = await Promise.all([invoke("people", { action: { do: "list" } }),
      invoke("people", { action: { do: "find", name, here: true } }).catch(() => null)]); // nobody has it: friends alone show
    // by the name they set and their username, as in Friends
    const found = l.friends.filter((f) => f.name && [f.name, f.face?.name ?? ""].some((n) => n.toLowerCase().includes(name))).map((f) => ({ ...f, state: "friend" }));
    if (one && !one.me && !found.some((f) => f.id === one.id)) found.unshift(one);
    return found.map((f) => {
      const state = is[f.state] ?? "Add as a friend";
      return { title: f.face?.name || f.name, under: f.face?.name ? `${f.name} · ${state}` : state, how: "named", person: true, open: ["friends", { find: f.name }] };
    });
  } },
  git: { entered: true, async find(q, space) {
    const r = await invoke("git", { space: space.id ?? "", action: { do: "search", q } });
    return (r.hits ?? []).map((h) => ({ title: h.name, under: h.description, at: h.updated, how: "named", open: ["git", { to: `/${encodeURIComponent(h.owner)}/${encodeURIComponent(h.name)}` }] }));
  } },
};

let page = null; // what is on the screen: { p, draw, stop }

export const search = {
  frame: "app",
  service: "Commonty",
  chips: (p) => (p.chips ?? []).map((c) => ({ label: labelOf(c) })),
  leave() { page?.stop.abort(); page = null; },
  // Enter: Git as well, which is asked on a box
  onSearch(q) { page?.now(q, true); },
  // a chip of the header taken off: the words stay
  off(i, text) { page?.narrow(page.p.chips.filter((_, n) => n !== i), text); },
  render(p) {
    p.chips ??= [];
    const stop = new AbortController(), header = $("header");
    const title = el("h1"), where = el("div", { className: "where" }), offers = el("div", { className: "offers", ariaLabel: "Narrow by", role: "group" }), groups = el("div", { className: "groups" });
    const results = el("div", { className: "results" }, title, where, offers, groups);
    let can = null, running = 0;

    const spaces = spaceList();
    // "all", or one space's id ("" for the person's own)
    const only = p.only ?? "all";
    const selected = spaces.length ? spaces.filter((s) => only === "all" || (s.id ?? "") === only) : [{ id: null, title: status.username, sections: ["mail", "files", "git"] }];
    if (spaces.length > 1) {
      where.append(el("c-tabs", { active: only, tabs: [{ key: "all", label: "Everywhere" }, ...spaces.map((s) => ({ key: s.id ?? "", label: s.title }))] }));
      where.firstChild.addEventListener("change", (e) => go("search", { ...p, only: e.detail }));
    }
    const mine = selected.find((s) => !s.id) ?? null;
    // the spaces an app is looked through in; an app that is off in none
    const inSpaces = (app) => {
      if (app === "people") return mine && asks !== null ? [mine] : [];
      if (!built().some((a) => a.key === app) || !hasScreen(byKey(app).screen)) return [];
      if (["files", "git"].includes(app)) return selected.filter((s) => s.sections.includes(app) && appOn(app, s));
      return mine && appOn(app, null) && (app !== "mail" || status.account) ? [mine] : [];
    };
    const all = () => [...new Set([...inHomeOrder(catalog).map((a) => a.key), "people"])].filter((a) => (can.includes(a) || older[a]) && inSpaces(a).length);

    const row = (app, space, h, q) => {
      const b = el("button", { type: "button", className: `hit${h.person ? " person" : ""}`, onclick: async () => { if (!h.person) await pickSpace(space.id); go(...h.open); } }, // a whole row, with its icon, line and day
        icon(app === "files" ? "file" : appOf(app).icon), el("span", { className: "what" }, el("b", { text: h.title, title: h.title }), el("span", { text: h.under ?? "", title: h.under ?? "" }),
          spaces.length > 1 && !h.person ? el("c-badge", { text: space.title, tone: "grey", className: "space-of" }) : null), el("span", { className: "at", text: h.at ? when(h.at, app === "mail") : "" }));
      if (h.line) { b.classList.add("said"); b.append(lineOf({ ...h.line, query: q })); }
      return b;
    };
    const shot = (h, url) => el("button", { type: "button", ariaLabel: h.title, title: [h.title, h.under].filter(Boolean).join(" · "), onclick: () => go(...h.open) }, // a picture is all there is to press
      el("img", { src: url(h.picture), alt: "", loading: "lazy", draggable: false, onerror: (e) => e.target.remove() }));

    const group = (g, alone, q) => {
      const name = appOf(g.app).name, shots = g.app === "photos";
      const shown = alone ? g.hits : g.hits.slice(0, shots ? SHOTS : ROWS);
      const total = many(g), rest = total > shown.length || g.more;
      // all of them: the app's own page, or with chips of its own this one
      const view = p.chips.some((c) => c.app === g.app && c.kind) ? null : ownView(g.app, q);
      const allOf = rest && (view || !alone) ? el("c-button", { label: ["Show all", ...(g.n === undefined ? [] : [said(total)])].join(" "), variant: "secondary", size: "small",
        onclick: () => (view ? go(...view) : narrow(addChip(p.chips, { app: g.app }))) }) : null;
      return el("section", { className: "sect", dataset: { app: g.app } }, el("div", { className: "sect-head" }, el("h2", { text: name }), allOf),
        shots ? el("div", { className: "shots" }, ...shown.map((h) => shot(h, g.url))) : el("div", { className: "card" }, ...shown.map((h) => row(g.app, h.space, h, q))));
    };

    const offer = (c, n) => el("button", { type: "button", onclick: () => narrow(addChip(p.chips, c)) }, // a chip to add: the kit's are those picked already
      icon(c.kind ? "filter" : appOf(c.app).icon, 16), el("span", { className: "t", text: c.kind ? labelOf(c) : appOf(c.app).name }), n ? el("span", { className: "n", text: n.toLocaleString() }) : null);

    async function draw(entered = false) {
      const q = (p.query ?? "").trim(), my = ++running, t = turn();
      title.textContent = q || p.chips.length ? `Results${q ? ` for “${q}”` : ""}` : "Search";
      can ??= await findable();
      if (my !== running || stop.signal.aborted) return;
      const chosen = appsOf(p.chips), every = all(), asked = every.filter((a) => !chosen || chosen.includes(a));
      if (!q && !p.chips.some((c) => c.kind)) {
        groups.replaceChildren();
        offers.replaceChildren(...every.filter((a) => !chosen?.includes(a)).map((a) => offer({ app: a })));
        return;
      }
      const alone = asked.length === 1, most = alone ? ALONE : 50;
      const got = new Map();
      let shown = [], waits = asked.length, began = false;
      const one = async (app) => {
        const answers = await Promise.allSettled(inSpaces(app).map(async (space) => {
          const f = can.includes(app) ? await ask(app, q, { chips: p.chips, space: space.id ?? "", most, turn: t })
            : q && !p.chips.some((c) => c.app === app && c.kind) && (entered || !older[app].entered) ? { hits: await older[app].find(q, space), chips: [] } : { hits: [], chips: [] };
          return { ...f, hits: f.hits.map((h) => ({ ...h, space })) };
        }));
        // a space that could not be read takes nothing from the others
        const parts = answers.filter((a) => a.status === "fulfilled").map((a) => a.value), bad = answers.find((a) => a.status === "rejected");
        if (bad && my === running) { console.info("search:", app, bad.reason); failed(app, bad.reason); }
        const known = parts.every((f) => f.n !== undefined);
        const g = { app, hits: parts.flatMap((f) => f.hits), chips: parts.flatMap((f) => f.chips ?? []), more: parts.some((f) => f.more), n: known ? parts.reduce((n, f) => n + f.n, 0) : undefined };
        if (app === "photos" && g.hits.length) { const ph = await import("./photos/photos.js"); await ph.ready(); g.url = ph.tileUrl; }
        g.good = goodness(g.hits, q);
        return g;
      };
      const show = () => {
        began = true;
        const there = [...got.values()].filter((g) => g.hits.length);
        const list = inOrder(there, shown, every);
        shown = list.map((g) => g.app);
        const top = results.parentElement?.scrollTop;
        groups.replaceChildren(...list.map((g) => group(g, alone, q)));
        if (!waits && !list.length) groups.append(el("div", { className: "empty", text: "Nothing found" }, chosen ? others(q, every.filter((a) => !chosen.includes(a)), t) : null));
        // and somebody who is no friend yet is added by username or link
        if (!waits && q && !list.length && asked.includes("people")) groups.append(el("c-button", { label: "Add a friend", variant: "secondary", size: "small", className: "add-friend", onclick: () => go("friends") }));
        if (top) results.parentElement.scrollTop = top;
        offers.replaceChildren(
          ...(chosen && p.chips.length === 1 && !p.chips[0].kind ? [] : list.filter((g) => !chosen?.includes(g.app)).map((g) => offer({ app: g.app }, many(g)))),
          ...list.flatMap((g) => g.chips.filter((c) => !p.chips.some((x) => same(x, { app: g.app, ...c }))).slice(0, alone ? 12 : 3).map((c) => offer({ app: g.app, kind: c.kind, value: c.value }, c.n))));
      };
      const late = setTimeout(() => { if (my === running && got.size) show(); else began = true; }, TOGETHER);
      for (const app of asked) {
        one(app).catch((e) => { if (my === running) { console.info("search:", app, e); failed(app, e); } return { app, hits: [], chips: [], good: 99 }; }).then((g) => {
          if (my !== running || stop.signal.aborted) return;
          waits--;
          got.set(app, g);
          if (!waits) clearTimeout(late);
          if (!waits || began) show();
        });
      }
      if (!asked.length) show();
    }
    // said once a page, not at every letter
    const wrong = new Set();
    const failed = (app, e) => { if (wrong.has(app)) return; wrong.add(app); fail(e); };
    // with none in the apps chosen: how many there are in the others
    const others = (q, apps, t) => {
      const b = el("c-button", { label: "", variant: "secondary", className: "elsewhere", hidden: true, onclick: () => narrow([]) });
      let n = 0;
      for (const a of apps.filter((x) => can.includes(x))) for (const s of inSpaces(a)) ask(a, q, { space: s.id ?? "", most: ALONE, turn: t }).then((f) => { n += many(f); b.label = `${said(n)} in other apps`; b.hidden = !n; }, (e) => console.info("search: elsewhere", a, e));
      return b;
    };

    const now = (q, entered) => { p.query = q; draw(entered).catch(fail); };
    const narrow = (chips, text = header.searchField.value) => {
      p.chips = chips;
      header.update({ chips: search.chips(p), query: text });
      header.type();
      now(text);
    };
    header.addEventListener("input", (e) => {
      if (e.target !== header.searchField) return;
      const named = !e.isComposing && e.data === " " && can && namedApp(e.target.value, all().map((a) => [a, appOf(a).name]));
      if (named) { narrow(addChip(p.chips, { app: named.app }), named.rest); return; }
      now(e.target.value);
    }, { signal: stop.signal });
    page = { p, stop, now, narrow };
    draw(p.entered).catch(fail);
    return results;
  },
};
