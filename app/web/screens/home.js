// Home: a greeting, one search for everything, and the apps. And the
// search's results, mail and files together
"use strict";

import { el, icon } from "../kit/dom.js";
import { watchSizes } from "../kit/sizes.js";
import { invoke, status, go, when, fail, hasScreen, asks } from "../app.js";
import { currentSpace, inOrg, hasService, spaceList, pickSpace, invitations } from "../space.js";
import { built, appOn, catalog, inHomeOrder, setHomeOrder, friendsTile, inSpace, SPACE_APPS } from "../apps.js";
import { arrange } from "../kit/arrange.js";
import { lineOf, together } from "../shared/file/found.js";
import { shareState } from "./monty-w9.js";

function greeting() {
  const h = new Date().getHours();
  return h < 5 ? "Good evening" : h < 12 ? "Good morning" : h < 18 ? "Good afternoon" : "Good evening";
}

let unshare = null;

// the tiles in rows as even as their number allows, with none alone in the
// last one where that can be
function evenRows(apps) {
  const tiles = [...apps.querySelectorAll(".app")];
  if (!tiles.length || !apps.parentElement) return;
  const page = getComputedStyle(apps.parentElement);
  const room = apps.parentElement.clientWidth - parseFloat(page.paddingLeft) - parseFloat(page.paddingRight);
  const gap = parseFloat(getComputedStyle(apps).columnGap) || 0;
  const wide = Math.max(...tiles.map((t) => t.offsetWidth));
  const n = tiles.length;
  const most = Math.max(1, Math.min(n, Math.floor((room + gap) / (wide + gap))));
  const even = Math.ceil(n / Math.ceil(n / most));
  const tries = [];
  for (let c = even; c <= most; c++) tries.push(c);
  for (let c = even - 1; c > 1; c--) tries.push(c);
  const cols = tries.find((c) => n % c !== 1) ?? even;
  const max = `${Math.ceil(cols * wide + (cols - 1) * gap) + 1}px`;
  if (apps.style.maxWidth !== max) apps.style.maxWidth = max;
}
let rows = null;
// the page's Friends tile, drawn as Friends begins to work and as asks come
let friends = null;
window.addEventListener("commonty-friends", () => friends?.());

export const home = {
  frame: "app",
  service: "Commonty",
  search: false,
  leave() { unshare?.(); unshare = null; rows?.disconnect(); rows = null; friends = null; },
  render() {
    // what Monty may know of this page: Home, and the apps that are off
    unshare?.();
    unshare = shareState("home", "home.start", "Home", () => catalog.filter((a) => !appOn(a.key)).map((a) => a.key));
    // in an organisation's space: its services only (docs/design/app.md, Spaces)
    const org = inOrg();
    const words = "Search";
    const query = el("input", { type: "search", ariaLabel: words, placeholder: words, autocomplete: "off", autofocus: true,
      onkeydown: (e) => { if (e.key === "Enter" && query.value.trim()) go("search", { query: query.value.trim() }); } });
    const count = el("span", { className: "count", hidden: true });
    const app = (key, name, label, tile, to, ...extra) => {
      const b = el("button", { type: "button", className: "app", onclick: () => go(to), ariaKeyShortcuts: "Alt+ArrowLeft Alt+ArrowRight" },
        el("span", { className: `tile ${tile}` }, icon(name), ...extra), el("span", { text: label }));
      b.dataset.key = key;
      b.dataset.name = label;
      return b;
    };
    // the apps turned on (Settings, Apps) that this space has: Files, Git,
    // Movies and Music are a space's services, where the person has them, and its pages are
    // among its files; every other
    // app is the person's own and has nothing in an organisation's space
    const own = ["mail", "photos", "games", "computers", "music", "passwords", "translate"];
    const shown = inHomeOrder(built().filter((a) => hasScreen(a.screen) && appOn(a.key)
      && (org ? inSpace(a.key, currentSpace().sections)
        : (a.key === "pages" || !SPACE_APPS.includes(a.key) || hasService(a.key)) && (status.account || !own.includes(a.key)))));
    const apps = el("div", { className: "apps" },
      ...shown.map((a) => app(a.key, a.icon, a.name, a.tile, a.screen, ...(a.key === "mail" ? [count] : []))));
    const asking = el("span", { className: "count", hidden: true });
    const people = app(friendsTile.key, friendsTile.icon, friendsTile.name, friendsTile.tile, friendsTile.screen, asking);
    friends = () => {
      asking.textContent = String(asks);
      asking.hidden = !asks;
      asking.ariaLabel = `${asks} waiting`;
      // the person's own, in no organisation's space
      if (asks === null || org) { people.remove(); return; }
      if (people.parentNode) return;
      const after = inHomeOrder([...shown, friendsTile]);
      const next = after[after.indexOf(friendsTile) + 1];
      apps.insertBefore(people, next ? apps.querySelector(`[data-key=${next.key}]`) : apps.querySelector(":scope > .said"));
      evenRows(apps);
    };
    // arranged by hand: the apps not shown here keep their places
    arrange(apps, (keys) => {
      let i = 0;
      const all = inHomeOrder([...catalog, friendsTile]).map((a) => a.key);
      setHomeOrder(all.map((k) => (keys.includes(k) ? keys[i++] : k))).catch(fail);
    });
    friends();
    // the games library and its covers, read while Home is up, so Games opens drawn
    if (shown.some((a) => a.key === "games")) import("./games/games.js").then((g) => g.warm()).catch(() => {});
    // and Photos' first screen, so it opens drawn (photos.js, warm)
    if (shown.some((a) => a.key === "photos")) import("./photos/photos.js").then((p) => p.warm()).catch(() => {});
    if (shown.some((a) => a.key === "mail")) {
      invoke("mail", { action: { do: "list", filter: { unread: true } } })
        .then((l) => { count.textContent = String(l.unread); count.hidden = l.unread === 0; })
        .catch(() => {});
    }
    // a removal of one of the account's ways someone else asked: on every device
    const asked = (status.account?.removals ?? []).filter((r) => !r.byMe);
    const byRoot = asked.some((r) => r.asker === "root");
    const warn = asked.length
      ? el("c-notice", { tone: "warn", text: byRoot
        ? `Your recovery key asked to remove ${asked.filter((r) => r.asker === "root").map((r) => r.name).join(", ")}. If this wasn't you, replace the recovery key in Settings.`
        : `Removal of ${asked.map((r) => r.name).join(", ")} asked. If this wasn't you, see Settings, Removals waiting.` })
      : null;
    // a new recovery key another device asked for: on every device until it
    // takes over or is called off
    const ask = status.account?.rootAsk;
    const askNote = !warn && ask && !ask.byMe
      ? el("div", { className: "home-check" }, el("c-notice", { tone: "warn", text: `“${ask.by}” asked for a new recovery key. If this wasn't you, call it off.` }),
        el("c-button", { label: "Call off", variant: "secondary", size: "small", onclick: () => go("cancelAskRecovery") }))
      : null;
    // the recovery key asked for now and then: still at hand?
    const check = !warn && !askNote && status.account?.recoveryCheckDue
      ? el("div", { className: "home-check" }, el("c-notice", { text: "Check you still have your recovery key." }),
        el("c-button", { label: "Check", variant: "secondary", size: "small", onclick: () => go("checkRecovery") }))
      : null;
    // an organisation somebody invited or added this person to waits for their own yes
    const invite = !warn && !askNote ? invitations().find((i) => !i.accepted) : null;
    const added = invite ?? (!warn && !askNote ? spaceList().find((s) => s.asked) : null);
    const addedNote = added
      ? el("div", { className: "home-check" }, el("c-notice", { text: invite ? `${invite.by ?? "Somebody"} invites you to ${invite.title}.` : `You were added to ${added.title}. It waits for your answer.` }),
        el("c-button", { label: "Answer", variant: "secondary", size: "small", onclick: () => go("settings", { tab: "orgs" }) }))
      : null;
    // and so does a server somebody who is no friend invited them to: this
    // device is on none of those before a yes (games.md)
    const servers = el("div", { className: "home-check", hidden: true });
    let said = "";
    const waiting = (l) => {
      const words = l.length === 1 ? `${l[0].owner} invited you to the game server ${l[0].name}. It waits for your answer.` : `${l.length} game servers wait for your answer.`;
      servers.hidden = !l.length;
      if (l.length && words !== said) servers.replaceChildren(el("c-notice", { text: words }), el("c-button", { label: "Answer", variant: "secondary", size: "small", onclick: () => go("games") }));
      said = l.length ? words : "";
    };
    const lookServers = () => import("./games/games.js").then((g) => g.offered()).then((l) => { if (servers.isConnected) waiting(l); }).catch(() => {}) // asked again below; Games says what is wrong
      .finally(() => setTimeout(() => { if (servers.isConnected) lookServers(); }, 30000));
    if (!warn && !askNote && shown.some((a) => a.key === "games")) lookServers();
    // nothing of theirs is on a box yet (a first send refused, or no box
    // reached): said once it has lasted
    const unstored = el("div", { className: "home-check", hidden: !status.uploads?.unstored },
      el("c-notice", { tone: "warn", text: "Not stored on your boxes yet: your files are only on this device. Commonty keeps trying." }));
    const damaged = el("div", { className: "home-check", hidden: !status.uploads?.damaged },
      el("c-notice", { tone: "warn", text: `Some recent changes on this ${status.canScan ? "phone" : "computer"} may be damaged. Check what you edited last.` }));
    const look = () => setTimeout(() => {
      if (!unstored.isConnected) return;
      invoke("status").then((st) => { unstored.hidden = !st.uploads?.unstored; if (st.uploads?.waiting) look(); }, () => {});
    }, 5000);
    if (status.uploads?.waiting) look();
    const drawn = el("div", { className: "home-page" },
      unstored, damaged, warn, askNote, check, addedNote, servers,
      el("h1", { text: `${greeting()}, ${status.username ?? ""}` }),
      status.guest ? null : el("label", { className: "big-search" }, icon("search", 20), query),
      apps);
    rows?.disconnect();
    rows = watchSizes(() => evenRows(apps));
    // told by a line as wide as the page, whose size the rows never change
    const across = el("div", { className: "home-across" });
    drawn.append(across);
    rows.observe(across);
    return drawn;
  },
};

// Search looks in every space; each result says which, and a filter
// narrows to one (docs/design/app.md, Spaces)
export const search = {
  frame: "app",
  service: "Commonty",
  render(p) {
    const q = (p.query ?? "").trim();
    const spaces = spaceList();
    const own = spaces[0] ?? null;
    // "all", or one space's id ("" for the person's own)
    const only = p.only ?? "all";
    const filter = spaces.length > 1
      ? el("c-tabs", { className: "where", active: only, tabs: [{ key: "all", label: "Everywhere" }, ...spaces.map((s) => ({ key: s.id ?? "", label: s.title }))] })
      : null;
    filter?.addEventListener("change", (e) => go("search", { query: q, only: e.detail }));
    const page = (...parts) => el("div", { className: "results" }, el("h1", { text: `Results for “${q}”` }), filter, ...parts);
    const selected = spaces.length ? spaces.filter((s) => only === "all" || (s.id ?? "") === only)
      : [{ id: null, title: status.username, sections: ["mail", "files", "git"] }];
    // an app turned off is not searched (Settings, Apps)
    const looks = (space, key) => space.sections.includes(key) && appOn(key, space);
    const sections = new Map();
    const results = page();
    const list = (service) => {
      if (!sections.has(service)) {
        const body = el("div", { className: "card" });
        results.append(el("section", { className: "sect" }, el("h2", { text: service }), body));
        sections.set(service, body);
      }
      return sections.get(service);
    };
    const hit = (space, name, title, sub, at, onclick) => el("button", { type: "button", className: "hit", onclick },
      icon(name), el("span", { className: "what" }, el("b", { text: title, title }), el("span", { text: sub, title: sub }),
        space && spaces.length > 1 ? el("c-badge", { text: space.title, tone: "grey", className: "space-of" }) : null), el("span", { className: "at", text: at }));
    const show = (service, rows) => { if (rows.length) list(service).append(...rows); };
    const jobs = [];
    if (selected.some((s) => !s.id) && status.account && appOn("mail", null)) {
      list("Mail");
      jobs.push(invoke("mail", { action: { do: "list", filter: { text: q } } }).then((l) => {
        show("Mail", l.entries.slice(0, 50).map((m) => hit(own ?? selected[0], "mail", m.subject || "(no subject)",
          m.sent ? `To ${m.to}` : m.from || m.fromAddress, when(m.received), async () => {
            await pickSpace(null); go("mail", { open: m.id, query: q });
          })));
      }));
    }
    // Photos opens on all of them, so one line says how many
    if (selected.some((s) => !s.id) && appOn("photos", null)) {
      const view = `search/${q}`;
      jobs.push(invoke("photos", { action: { do: "open", view } }).then((o) => {
        const n = o.summary.reduce((sum, m) => sum + m.count, 0);
        if (n) show("Photos", [hit(own ?? selected[0], "photos", n === 1 ? "1 photo" : `${n.toLocaleString()} photos`, "", "", () => go("photos", { view, query: q }))]);
      }));
    }
    // films and shows of theirs and of the families they are in; an episode by its name
    for (const space of selected.filter((s) => (s.id ? looks(s, "movies") : appOn("movies", null)))) {
      jobs.push(invoke("movies", { action: { do: "find", space: space.id ?? null, query: q } }).then((answer) => {
        show("Movies", answer.hits.map((h) => {
          const v = h.video;
          return hit(space, "film", h.name, v ? [v.season && v.episode ? `S${v.season} E${v.episode}` : "", v.name].filter(Boolean).join(" · ")
            : [h.kind === "show" ? "Show" : "Film", h.year].filter(Boolean).join(" · "), "", async () => {
            await pickSpace(space.id); go("movies", { title: h.id, video: v?.id });
          });
        }));
      }));
    }
    // Pages looks through every page there is, of all spaces, at once
    if (selected.some((s) => !s.id) && appOn("pages", null)) {
      jobs.push(invoke("pages", { action: { do: "search", query: q } }).then((answer) => {
        show("Pages", (answer.hits ?? []).map((h) => hit(own ?? selected[0], "pages", h.title || "Untitled", h.snippet, "", () => go("pages", { page: h.id }))));
      }));
    }
    // Games is the person's own
    if (selected.some((s) => !s.id) && appOn("games", null)) {
      list("Games");
      jobs.push(import("./games/games.js").then((g) => g.find(q)).then((found) => {
        show("Games", [...found.servers, ...found.games].map((r) => hit(own ?? selected[0], "game", r.title, r.sub, "", async () => {
          await pickSpace(null); go(...r.to);
        })));
      }));
    }
    // friends by any part of their name, and whoever has this exact username
    if (selected.some((s) => !s.id) && asks !== null) {
      list("People");
      const said = { friend: "Your friend", asked: "Asked to be your friend", wants: "Asks to be your friend", blocked: "Blocked" };
      const name = q.replace(/^@/u, "").toLowerCase();
      // by the name they set and their username, as in Friends
      const person = (f) => {
        const is = said[f.state] ?? "Add as a friend";
        const h = hit(null, "person", f.face?.name || f.name, f.face?.name ? `${f.name} · ${is}` : is, "", () => go("friends", { find: f.name }));
        h.classList.add("person");
        return h;
      };
      jobs.push(Promise.all([invoke("people", { action: { do: "list" } }),
        invoke("people", { action: { do: "find", name, here: true } }).catch(() => null), // nobody has it: friends alone show
      ]).then(([l, one]) => {
        const found = l.friends.filter((f) => f.name && [f.name, f.face?.name ?? ""].some((n) => n.toLowerCase().includes(name)))
          .map((f) => ({ ...f, state: "friend" }));
        if (one && !one.me && !found.some((f) => f.id === one.id)) found.unshift(one);
        show("People", found.length ? found.map(person)
          : [hit(null, "person", "Add a friend", "By username or link", "", () => go("friends"))]);
      }));
    }
    for (const space of selected) {
      if (looks(space, "files")) {
        list("Files");
        const things = invoke("list_things", { space: space.id ?? "" });
        const rows = (some) => some.slice(0, 50).map((t) => {
          const cut = t.name.lastIndexOf("/");
          const row = hit(space, "file", (t.label ?? t.name).slice(cut + 1), cut > 0 ? t.name.slice(0, cut) : "Files", when(t.time, false), async () => {
            await pickSpace(space.id); go("file", { name: t.name, namespace: t.namespace, found: t.found });
          });
          if (t.found) { row.classList.add("said"); row.append(lineOf(t.found)); }
          return row;
        });
        // by name at once, and the person's own by what is in them once that is looked through
        let named = [];
        const first = things.then((l) => { named = rows(together(l, null, q)); show("Files", named); });
        jobs.push(first);
        if (!space.id) {
          jobs.push(Promise.all([things, invoke("files", { action: { do: "search", query: q } }), first]).then(([l, answer]) => {
            const all = rows(together(l, answer, q));
            // a row already there stays under the pointer, but for its line
            named.forEach((r, i) => { if (all[i].classList.contains("said")) r.replaceWith(all[i]); });
            show("Files", all.slice(named.length));
          }));
        }
      }
      if (looks(space, "git")) {
        if (only !== "all") list("Git");
        jobs.push(invoke("git", { space: space.id ?? "", action: { do: "search", q } }).then((answer) => {
          show("Git", (answer.hits ?? []).slice(0, 50).map((r) => hit(space, "git", r.name, r.description, when(r.updated), async () => {
            await pickSpace(space.id); go("git", { to: `/${encodeURIComponent(r.owner)}/${encodeURIComponent(r.name)}` });
          })));
        }));
      }
    }
    Promise.allSettled(jobs).then((answers) => {
      for (const answer of answers) if (answer.status === "rejected") fail(answer.reason);
      for (const body of sections.values()) if (!body.children.length) body.append(el("div", { className: "empty", text: "Nothing found" }));
    });
    return results;
  },
};
