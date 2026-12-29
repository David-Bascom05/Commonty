// Games (docs/design/games.md, The Games screen): the old Games page's look,
// in the app and instant. The library is part of the app (library.json), so
// the grid never waits on the network. A cover is Steam's, fetched by the app
// (games_covers.rs) while Home is up and kept on the device, or, where Steam
// has none, our own drawing (art/); until it is there, the game's name on a
// coloured tile. The servers list is drawn from the last answer and refreshed behind it
"use strict";

import { picker } from "../../shared/people/picker.js";
import { el, icon } from "../../kit/dom.js";
import { planned } from "./plan.js";
import { uses, why } from "./slow.js";
import { scheduleSection } from "./schedule.js";
import { networkSwitch } from "../settings/network.js";
import { invoke, go, fail, toast, status } from "../../app.js";

let library = null;
let byId = new Map();
let loading = null;
// the last answer for the servers, and for each server's page
let servers = null;
// what friends show, and which of one's own are shown (people.md); null while
// Friends does not work yet
let shows = null;
const pages = new Map();

// a lock: what was read of the person's servers and guests goes (the
// catalogue is the app's own and stays)
export function forgetSession() {
  sitting++; warming = null; held.clear(); came.clear(); servers = null; shows = null; pages.clear(); guestList = null; guestLists.clear(); modded.clear(); typed.clear(); history.clear(); asked = null;
}

export function loadLibrary() {
  if (library) return Promise.resolve(library);
  loading ??= fetch("screens/games/library.json").then((r) => r.json()).then((l) => {
    library = l;
    byId = new Map(l.map((g) => [g.id, g]));
    return l;
  });
  return loading;
}

const btn = (label, onclick, more) => el("c-button", { label, onclick, size: "tiny", variant: "secondary", ...more });
const main = (label, onclick, more) => btn(label, onclick, { variant: "primary", ...more });
const ask = (action) => invoke("games", { action });
const guests = (action) => invoke("guests", { action });
const people = (action) => invoke("people", { action });

// where the app answers `photo:` on this system (photo://localhost/ on Linux)
const pictures = (() => {
  try { return window.__TAURI__.core.convertFileSrc("", "photo"); } catch { return "photo://localhost/"; }
})();
// covers that came this session, and the first screens' kept decoded
const came = new Set();
const held = new Map();
const HELD = 40, AT_ONCE = 6;
let warming = null, sitting = 0;
const source = (g) => g.cover ? `${pictures}games/gc/${g.cover}` : `screens/games/art/${g.id}.svg`;

// every cover asked for ahead of the page that shows it, a few at a time: the
// app keeps them on the device
export function warm() {
  warming ??= loadLibrary().then(async (l) => {
    // the person's servers too, their covers first: they stand above the
    // library, and one that came later would push it down
    const mine = sitting;
    const theirs = people({ do: "servers" }).then((r) => { if (mine === sitting) shows ??= known(r); }).catch(() => {}); // the page asks again
    await ask({ do: "servers" }).then((s) => {
      if (mine !== sitting) return null;
      servers ??= s;
      return Promise.all([...s.mine, ...s.invited].map((x) => byId.get(x.game)).filter(Boolean)
        .map((g) => el("img", { alt: "", src: source(g) }).decode().then(() => came.add(g.id))));
    }).catch(() => {}); // the page asks again
    await theirs;
    // in the grid's order, so the first screenful is there first
    const all = l;
    let n = 0;
    const next = async () => {
      while (n < all.length) {
        const i = n++;
        const img = el("img", { alt: "", src: source(all[i]) });
        try {
          await img.decode();
          came.add(all[i].id);
          if (i < HELD) held.set(all[i].id, img);
        } catch { /* asked for again when it is shown */ }
      }
    };
    await Promise.all(Array.from({ length: AT_ONCE }, next));
  });
  return warming;
}
// the servers people who are no friends invited this person to, each waiting
// for a yes (Home says so)
export function offered() {
  const mine = sitting;
  return ask({ do: "servers" }).then((s) => {
    if (mine !== sitting) return [];
    servers = s;
    return s.offers ?? [];
  });
}
// commands sent this session, by server, and how many lines a console keeps
const history = new Map();
const KEPT_LINES = 5000;
const HUES = 8;
function hue(id) {
  let h = 2166136261;
  for (let i = 0; i < id.length; i++) h = Math.imul(h ^ id.charCodeAt(i), 16777619);
  return (h >>> 0) % HUES;
}

// `tile`: the grid's, which takes the picture decoded ahead as it is (one
// element is in one place, so only the grid may)
function cover(g, cls = "", tile = false, later = null) {
  // the name drawn by the style sheet, so the tile's text stays the caption's
  const box = el("div", { className: `cover ${cls}`, dataset: { hue: hue(g?.id ?? ""), name: g?.name ?? "" } });
  // a server whose game is not known yet: a drawing, never a bare colour
  if (!g) { box.append(icon("game")); return box; }
  // none waits until it is scrolled to (no tile blanks or pops in), and only
  // the first screens' are decoded ahead: all of them at once would stall.
  // Those below them are put in just after the page is drawn (`later`), so
  // that opening it asks for no more than it shows
  const put = (again = true) => {
    const ready = tile ? held.get(g.id) : null;
    const img = ready ?? el("img", { alt: "", decoding: "async", src: source(g) });
    if (came.has(g.id)) img.classList.add("in");
    if (!ready) {
      img.addEventListener("load", () => { came.add(g.id); img.classList.add("in"); }, { once: true });
      // asked for once more; after that its drawn name stays
      img.addEventListener("error", () => { came.delete(g.id); img.remove(); if (again) setTimeout(() => put(false), 1000); }, { once: true });
    }
    box.append(img);
  };
  if (later) later.push(() => put()); else put();
  return box;
}

const gb = (n) => `${Math.round(n / 1024 * 10) / 10} GB`;
const stateWord = (s) => el("span", { className: `state-word ${s.tone}`, role: "status", text: s.label });

function serverCard(s) {
  const g = byId.get(s.game);
  return el("button", { type: "button", className: "server", onclick: () => go("gameServer", { id: s.id }) },
    cover(g),
    el("span", { className: "who" },
      el("span", { className: "name", text: s.name }),
      el("span", { className: "game", text: g?.name ?? s.game }),
      stateWord(s.state),
      s.owner ? el("span", { className: "game", text: `${s.owner}'s` }) : null));
}

// an invitation from somebody who is no friend (games.md): asked about first
function offerRow(s, done) {
  return el("c-row", { icon: "game", title: s.name, meta: `${s.owner} invited you`, action: "Join",
    onaction: async () => { try { done(await ask({ do: "agree", id: s.id })); } catch (e) { fail(e); } } });
}

// a friend's server (games.md, Friends' servers): its name and game are all
// that is known until one is let in, and then it is among My servers
function friendCard(s, done) {
  const g = byId.get(s.game);
  const join = s.asked ? el("span", { className: "state-word working", role: "status", text: "Asked to join" })
    : btn("Join", async () => { try { done(await people({ do: "joinServer", id: s.id })); } catch (e) { fail(e); } });
  return el("div", { className: "server", dataset: { friend: s.id } }, cover(g),
    el("span", { className: "who" }, el("span", { className: "name", text: s.name }), el("span", { className: "game", text: g?.name ?? "" }),
      el("span", { className: "game", text: `${s.owner}'s` }), join,
      s.asked ? el("span", { className: "game", text: "Opens once their device is on", title: `One of ${s.owner}'s devices lets you in` }) : null));
}

// the owner's choice for this one server
function showRow(s) {
  const at = el("div", { className: "show-friends", hidden: true });
  const draw = () => {
    at.hidden = !shows;
    if (!shows) return;
    const on = el("c-toggle", { label: "Show to friends", checked: shows.mine.includes(s.name) });
    on.addEventListener("change", async (e) => {
      const mine = sitting;
      try {
        const r = await people({ do: "showServer", server: s.name, game: s.game, on: e.detail });
        if (mine === sitting) shows = known(r);
      } catch (x) { fail(x); }
      draw();
    });
    at.replaceChildren(el("c-row", { icon: "person", title: "Show to friends", meta: "They see its name and game, and can join", end: on }));
  };
  draw();
  const mine = sitting;
  people({ do: "servers" }).then((r) => { if (mine === sitting) { shows = known(r); draw(); } }).catch(() => {}); // no Friends here: the row stays away
  return at;
}
const known = (r) => (r.live ? r : null);

// a deleted server: back again, or gone for good
function trashRow(s, again) {
  const going = s.state.state === "purging";
  const row = el("c-row", { icon: "game", title: s.name, meta: going ? "Deleting" : byId.get(s.game)?.name ?? s.game,
    action: going ? "" : "Delete forever", danger: true, confirm: "Delete forever? Its world on the server is erased.",
    action2: going ? "" : "Restore" });
  row.onaction = () => ask({ do: "purge", id: s.id }).then(again, fail);
  row.onaction2 = () => ask({ do: "restore", id: s.id }).then(again, fail);
  return row;
}

// one setting, by the egg's rules: a choice list, yes and no, a number, a password
// (`made`: the server is there, and an empty password field leaves its own as it is)
function field(f, value, made) {
  const v = value ?? f.default;
  const same = { label: f.label, line: f.help, dataset: { set: f.var, ...(made && value === undefined ? { own: "1" } : {}) } };
  // newer than this server: its own files say it until one is picked
  const own = made && value === undefined;
  const word = (c) => ({ true: "yes", false: "no" })[c] ?? (f.world ? sentence(c) : c);
  if (f.world && !f.choices) return el("c-field", { ...same, type: "number", min: 1, value: own ? "" : v, placeholder: own ? "as it is now" : "" });
  if (f.choices) return el("c-select", { ...same, value: own && f.world ? "" : v,
    options: [...(own && f.world ? [{ value: "", label: "as it is now" }] : []), ...f.choices.map((c) => ({ value: c, label: word(c) }))] });
  if (f.kind === "bool") return el("c-select", { ...same, value: v === "1" || v === "true" ? "1" : "0", options: [{ value: "1", label: "yes" }, { value: "0", label: "no" }] });
  const secret = f.kind === "password";
  return el("c-field", { ...same, type: secret ? "password" : f.kind === "number" ? "number" : "text", value: secret ? "" : v,
    autocomplete: secret ? "new-password" : "off", maxlength: f.max_len,
    placeholder: secret ? (made ? "left empty: stays as it is" : f.required ? "required" : "left empty: one is made for you") : "" });
}

function formValues(root) {
  const out = {};
  for (const i of root.querySelectorAll("[data-set]")) {
    // an untouched password stays as it is; the rest go as shown
    if (i.type === "password" && !i.value) continue;
    // nor does one that says "as it is now"
    if (i.dataset.own && !i.value) continue;
    out[i.dataset.set] = i.value;
  }
  return out;
}

// `unset`: what a made server's box knows of and the server has no value for;
// a world setting its box does not know is not shown
function settingsFields(g, values, unset = []) {
  const all = g.settings.filter((s) => !s.world || !values || values[s.var] !== undefined || unset?.includes(s.var));
  const ours = all.filter((s) => s.ours && !s.world);
  const seen = new Set();
  const first = [...ours.filter((s) => !seen.has(s.ours) && seen.add(s.ours)), ...all.filter((s) => s.world)];
  const more = all.filter((s) => !first.includes(s));
  const grid = (list) => el("div", { className: "c-fields" }, ...list.map((f) => field(f, values?.[f.var], !!values)));
  return [grid(first), more.length ? el("details", {}, el("summary", { text: "More settings" }), grid(more)) : null];
}

// Search (home.js): the member's servers and the library's games by name
export async function find(q) {
  const s = q.trim().toLowerCase();
  const [list, library] = await Promise.all([ask({ do: "servers" }), loadLibrary()]);
  return {
    servers: [...list.mine, ...list.invited].filter((x) => x.name.toLowerCase().includes(s))
      .map((x) => ({ title: x.name, sub: byId.get(x.game)?.name ?? x.game, to: ["gameServer", { id: x.id }] })),
    games: library.filter((g) => g.name.toLowerCase().includes(s)).slice(0, 10)
      .map((g) => ({ title: g.name, sub: "Start a server", to: ["games", { open: g.id }] })),
  };
}

// the placement choice's line (docs/design/compute.md, Where things run)
const RUNS_ON = {
  any: "Your boxes first, then others",
  mine: "Only yours, up to a share of them",
};

// the game opened over the library: a ribbon the width of the window, the
// cover standing proud of it on the left, the settings scrolling inside it,
// Start at the far right
function ribbon(g, close) {
  const name = el("c-field", { label: "Name", className: "own-name", maxlength: 33, placeholder: g.id, autocomplete: "off",
    line: "What you and your friends see, in letters a to z and digits. Six characters of its own are put after it." });
  const fields = el("div", { className: "fields" }, el("div", { className: "c-fields" }, name), ...settingsFields(g));
  const where = el("c-select", { className: "where", bare: true, label: "Where it runs",
    options: [{ value: "any", label: "Any box" }, { value: "mine", label: "My hardware only" }] });
  // what the choice means, by what is chosen
  const runsOn = el("span", { className: "spec runs-on" });
  const say = () => { runsOn.textContent = RUNS_ON[where.value] ?? ""; };
  where.addEventListener("change", say);
  const start = el("c-button", { type: "submit", className: "start", label: "Start a server" });
  // why it was not made stays by the button, not in a passing word
  const refusal = el("p", { className: "spec refusal", role: "alert", hidden: true });
  const form = el("form", { className: "open", onsubmit: async (e) => {
    e.preventDefault();
    start.disabled = true;
    refusal.hidden = true;
    try {
      const s = await ask({ do: "create", game: g.id, name: name.value, settings: formValues(fields), placement: where.value });
      servers = null;
      go("gameServer", { id: s.id });
    } catch (err) { refusal.textContent = String(err?.message ?? err); refusal.hidden = false; start.disabled = false; }
  } },
    cover(g, "big"),
    el("div", { className: "body" },
      el("h2", { id: "game-name" }, g.name, g.wine ? el("span", { className: "tag", text: "Windows server, via Wine" }) : null),
      el("p", { className: "desc", tabIndex: 0, text: g.description }),
      fields),
    el("div", { className: "actions" }, start, refusal, where,
      el("span", { className: "spec", text: `${gb(g.memory_mib)} of memory, ${g.cores} cores` }),
      runsOn));
  queueMicrotask(say);
  // no fade over the last setting once it is in view
  const fade = () => fields.classList.toggle("end", fields.scrollTop + fields.clientHeight >= fields.scrollHeight - 2);
  fields.addEventListener("scroll", fade, { passive: true });
  fields.addEventListener("toggle", fade, true);
  queueMicrotask(fade);
  const veil = el("div", { className: "veil", onclick: close });
  const dialog = el("div", { className: "ribbon", role: "dialog", ariaModal: "true", ariaLabelledBy: "game-name" },
    el("button", { type: "button", className: "close", ariaLabel: "Close", onclick: close }, icon("x")), form);
  return [veil, dialog];
}

// a guest's Games: the servers they were invited to, and a link to open
// another (docs/design/games.md, Guests)
let guestList = null;
function guestGames(p) {
  const page = el("div", { className: "games-page" });
  const list = el("div", { className: "servers" });
  const card = (s) => el("button", { type: "button", className: "server", onclick: () => go("guestServer", { thing: s.thing }) },
    cover(null),
    el("span", { className: "who" }, el("span", { className: "name", text: s.name }), el("span", { className: "game", text: `${s.owner}'s` })));
  const draw = (l) => {
    guestList = l;
    list.replaceChildren(...l.map(card));
    if (!l.length) list.replaceChildren(el("c-empty", { icon: "game", title: "No servers yet" }));
  };
  const link = el("c-field", { bare: true, label: "Invite link", placeholder: "Paste an invite link" });
  link.value = p?.link ?? "";
  const add = el("form", { className: "row", onsubmit: async (e) => {
    e.preventDefault();
    if (!link.value.trim()) return;
    try { draw((await guests({ do: "open", link: link.value.trim() })).servers); link.value = ""; } catch (err) { fail(err); }
  } }, link, el("c-button", { type: "submit", label: "Add" }));
  if (guestList) draw(guestList);
  guests({ do: "servers" }).then((r) => { if (page.isConnected || !guestList) draw(r.servers); }).catch(() => {});
  page.append(el("div", { className: "gtop" }, el("h1", { text: "Games" })), el("section", { className: "mine" }, list), add, networkSwitch("Use your networks in every program"));
  return page;
}

export const games = {
  frame: "app",
  service: "Games",
  search: false,
  render(p) {
    if (status?.guest) return guestGames(p);
    const page = el("div", { className: "games-page" });
    const q = el("c-search", { className: "gsearch", label: library ? `Search ${library.length} games` : "Search games", autofocus: true });
    const grid = el("ul", { className: "ggrid" });
    const none = el("c-empty", { quiet: true, title: "No game by that name here", hidden: true });
    const mine = el("section", { className: "mine", hidden: true });
    const friends = el("section", { className: "mine friends-servers", hidden: true });
    let open = null;
    // what the game was opened from, which has the focus again after it
    let from = null;
    // blur what is on screen behind the open game, each piece by itself
    const soften = () => {
      // all read before any is changed: one by one, the page is laid out again
      // for every tile of the library
      const all = [...page.querySelectorAll(".gtop, .mine h2, .mine .server, .ggrid li")];
      const seen = all.map((n) => { const r = n.getBoundingClientRect(); return r.height > 0 && r.bottom > 0 && r.top < innerHeight; });
      all.forEach((n, i) => n.classList.toggle("soft", seen[i]));
    };
    // the library scrolled under the open game: what comes into view is blurred too
    const onScroll = (e) => { if (!open?.[1].contains(e.target)) soften(); };
    // the library stays where it was scrolled, on opening and on closing
    const close = () => {
      if (!open) return;
      open.forEach((n) => n.remove()); open = null;
      page.querySelectorAll(".soft").forEach((n) => n.classList.remove("soft"));
      page.classList.remove("veiled");
      document.removeEventListener("keydown", onKey);
      document.removeEventListener("scroll", onScroll, true);
      removeEventListener("resize", soften);
      (from?.isConnected ? from : q).focus({ preventScroll: true });
    };
    const onKey = (e) => { if (e.key === "Escape") close(); };
    const show = (g, tile = null) => {
      close();
      from = tile;
      open = ribbon(g, close);
      page.append(...open);
      page.classList.add("veiled");
      soften();
      addEventListener("resize", soften);
      document.addEventListener("scroll", onScroll, { capture: true, passive: true });
      document.addEventListener("keydown", onKey);
      (open[1].querySelector("input, select") ?? open[1].querySelector(".close")).focus({ preventScroll: true });
    };
    const tiles = [];
    const draw = (l) => {
      const later = [];
      for (const [i, g] of l.entries()) {
        const t = el("li", { dataset: { n: g.name.toLowerCase() } },
          el("button", { type: "button", className: "tile", onclick: (e) => show(g, e.currentTarget) }, cover(g, "", true, i < HELD ? null : later),
            el("span", { className: "t" }, el("span", { className: "n", text: g.name }), g.wine ? el("span", { className: "tag", text: "Wine" }) : null)));
        tiles.push(t);
      }
      grid.replaceChildren(...tiles);
      // the second frame, when the first screens are painted; or soon after
      // without one (a hidden window or a busy machine may draw none)
      let rest = false;
      const putRest = () => { if (!rest) { rest = true; later.forEach((put) => put()); } };
      requestAnimationFrame(() => requestAnimationFrame(putRest));
      setTimeout(putRest, 200);
      if (p.open && byId.get(p.open)) show(byId.get(p.open));
    };
    q.addEventListener("input", () => {
      const s = q.value.trim().toLowerCase();
      let n = 0;
      for (const t of tiles) { const hit = !s || t.dataset.n.includes(s); t.hidden = !hit; if (hit) n++; }
      none.hidden = n > 0;
    });
    const trash = el("details", { className: "trash", hidden: true });
    let again = null;
    const offers = el("section", { className: "offers", hidden: true });
    const drawOffers = (l) => {
      offers.hidden = !l.length;
      offers.replaceChildren(el("h2", { text: "Invitations" }), el("div", { className: "card" }, ...l.map((s) => offerRow(s, (now) => { servers = now; go("gameServer", { id: s.id }); }))));
    };
    const drawServers = (list) => {
      drawOffers(list.offers ?? []);
      const all = [...list.mine, ...list.invited];
      const gone = list.trash ?? [];
      mine.hidden = all.length + gone.length === 0;
      trash.hidden = gone.length === 0;
      trash.replaceChildren(el("summary", {}, icon("down", 14), el("span", { text: "Trash" }), el("span", { className: "count", text: String(gone.length) })),
        ...gone.map((s) => trashRow(s, () => again())));
      if (shows && !shows.theirs.length) drawFriends(shows);
      mine.replaceChildren(...(all.length ? [el("h2", { text: "My servers" }), el("div", { className: "servers" }, ...all.map(serverCard))] : []), trash);
      // each server's page read ahead, so opening one is instant
      for (const s of all) if (!pages.has(s.id)) ask({ do: "server", id: s.id }).then((v) => pages.set(s.id, v)).catch(() => {});
    };
    // none of a friend's to join: how to show one of one's own, once there is one
    const noneShown = () => `Your friends show no server to join now.${servers?.mine.length && !shows.mine.length ? " To show them yours, open it and turn on Show to friends." : ""}`;
    const drawFriends = (r) => {
      shows = known(r);
      friends.hidden = !shows;
      if (!shows) return;
      const all = shows.theirs;
      friends.replaceChildren(el("div", { className: "fhead" }, el("h2", { text: "Friends' servers" }), btn(shows.friends ? "Friends" : "Add a friend", () => go("friends"), { size: "small", icon: "team" })),
        all.length ? el("div", { className: "servers" }, ...all.map((s) => friendCard(s, drawFriends)))
          : el("p", { className: "none", text: shows.joined ? "You are on every server your friends show. They are among My servers." : shows.friends ? noneShown() : "Add a friend, and the servers they show you are here to join." }));
    };
    if (library) draw(library); else loadLibrary().then(draw);
    if (servers) drawServers(servers);
    if (shows) drawFriends(shows);
    // the last answer at once, a newer one behind it while the page is open
    let seen = "";
    let said = "";
    let next = null;
    again = () => {
      clearTimeout(next);
      if (!page.isConnected && seen) return;
      const mine = sitting;
      people({ do: "servers" }).then((r) => {
        if (mine !== sitting) return;
        const now = JSON.stringify(r);
        if (now !== said && page.isConnected) drawFriends(r);
        said = now;
      }).catch(() => {}); // My servers do without it
      ask({ do: "servers" }).then((l) => {
        servers = l;
        const now = JSON.stringify(l);
        if (now !== seen && page.isConnected) drawServers(l);
        seen = now;
      }).catch(() => {}).finally(() => { if (page.isConnected) { clearTimeout(next); next = setTimeout(again, 5000); } });
    };
    again();
    page.append(el("div", { className: "gtop" }, el("h1", { text: "Games" }), q),
      offers, mine, friends, el("section", {}, grid, none));
    return page;
  },
  leave() { document.querySelectorAll(".games-page .veil, .games-page .ribbon").forEach((n) => n.remove()); },
};

// A server's page: how to join, its state and Start/Stop, then its sections
const SECTIONS = [
  ["players", "Players"], ["settings", "Settings"], ["schedule", "Schedule"], ["chip", "Chip in"], ["worlds", "Worlds"],
  ["mods", "Mods"], ["console", "Console"],
];

function copyable(value, label, more) {
  const field = el("c-field", { mono: true, readonly: true, label, value, ...more });
  const copy = btn("Copy", async () => {
    const said = copy.querySelector("span");
    try { await navigator.clipboard.writeText(value); } catch { field.input.select(); return; }
    said.textContent = "Copied";
    setTimeout(() => { said.textContent = "Copy"; }, 1200);
  }, { size: null });
  return el("span", { className: "copy" }, field, copy);
}

const when = (at) => at ? new Date(at * 1000).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }) : "";
// a world's time as one looks for it: today's and yesterday's by that name
const day = (at) => {
  const d = new Date(at * 1000), back = new Date();
  const of = ["Today", "Yesterday"].find((_, i) => { if (i) back.setDate(back.getDate() - 1); return d.toDateString() === back.toDateString(); });
  return of ? `${of}, ${d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}` : when(at);
};
const size = (b) => b >= 1 << 30 ? `${(b / (1 << 30)).toFixed(1)} GB` : `${Math.max(1, Math.round(b / (1 << 20)))} MB`;

// an action whose button waits for it; `done` after it went through
function doing(label, action, done, quiet = true) {
  const b = (quiet ? btn : main)(label, async () => {
    b.disabled = true;
    try { const r = await ask(typeof action === "function" ? action() : action); done?.(r); } catch (e) { fail(e); } finally { b.disabled = false; }
  });
  return b;
}

// the one question open now, by its key: a redraw draws it open again
let asked = null;

// a destructive action confirmed in place
function confirmed(key, label, sure, action, done, no = "Keep it") {
  const wrap = el("span", { className: "row confirm" });
  const shut = () => { asked = null; wrap.replaceChildren(first); };
  const keep = btn(no, () => { shut(); first.focus(); });
  const go = btn(sure, async () => {
    if (typeof action === "function") { asked = null; action(); return; }
    go.disabled = true;
    try { const r = await ask(action); asked = null; done?.(r); } catch (err) { fail(err); } finally { go.disabled = false; }
  }, { variant: "danger" });
  const open = () => wrap.replaceChildren(go, keep);
  const first = btn(label, () => { asked = key; open(); keep.focus(); });
  if (asked === key) open(); else wrap.append(first);
  return wrap;
}

// each server's guests as last read, by server id
const guestLists = new Map();

// a server's thing as the guests command names it
const thingOf = (s) => (s.thing ? { thing: s.thing } : { name: s.name });

// a server on its way to end, by server id: the game waited for to say it
// saved, or the person asked, as it has not (docs/design/games.md)
const ending = new Map();
const HOW = { stop: ["Stop", "Stop anyway"], restart: ["Restart", "Restart anyway"], delete: ["Delete", "Delete anyway"], resize: ["Resize", "Resize anyway"], rebuild: ["Rebuild", "Rebuild anyway"] };

function redrawHead(id, again) {
  const at = [...document.querySelectorAll(".server-page .spanel")].find((p) => p.dataset.id === id);
  const s = pages.get(id);
  // with the network switch that stood there
  if (at && s) at.replaceWith(head(s, again, at.querySelector(".net")));
}

// `more`: the size a resize is to
async function end(s, what, again, anyway = false, more = {}) {
  const mine = { what, more, waits: true, anyway };
  ending.set(s.id, mine);
  redrawHead(s.id, again);
  try {
    const r = await ask({ ...more, do: what, id: s.id, anyway });
    const now = ending.get(s.id);
    // let go of meanwhile: the question stands, with what the game now says
    if (now !== mine) {
      if (now?.of === mine && (r.late || r.cut)) { now.late = r.late; now.cut = r.cut; redrawHead(s.id, again); }
      return;
    }
    if (r.unsaved) ending.set(s.id, { what, more, may: r.anyway, late: r.late, cut: r.cut }); else ending.delete(s.id);
  } catch (e) {
    if (ending.get(s.id) !== mine) return;
    ending.delete(s.id);
    fail(e);
  }
  redrawHead(s.id, again);
  if (!ending.has(s.id)) again();
}

// pressed on the server's panel: whoever is still playing is named first
function leave(s, what, again) {
  const now = pages.get(s.id) ?? s;
  if (!(now.on ?? now.online?.length)) return end(s, what, again);
  ending.set(s.id, { what, playing: true });
  redrawHead(s.id, again);
}

function playing(s) {
  const names = (s.online ?? []).slice(0, 3);
  const more = (s.on ?? names.length) - names.length;
  if (more > 0) names.push(names.length ? `${more} more` : more === 1 ? "1 player" : `${more} players`);
  const all = names.length > 1 ? `${names.slice(0, -1).join(", ")} and ${names.at(-1)}` : names[0];
  return names.length ? `${all} ${names.length > 1 || more > 1 ? "are" : "is"} playing now.` : "Nobody is playing any more.";
}

// in place of the buttons: what is waited for, or the question
function endingRow(s, again) {
  const e = ending.get(s.id);
  if (e.playing) {
    return el("div", { className: "ending on", role: "alert" }, el("p", {}, el("b", { text: playing(s) })),
      el("p", { className: "spec", text: e.what === "stop" ? "The world is saved, and the game ends for everybody on it." : "The world is saved, and everybody on it has to join again." }),
      el("div", { className: "row" }, btn(`${HOW[e.what][0]} it`, () => end(s, e.what, again), { variant: "danger" }),
        main("Keep it running", () => { ending.delete(s.id); redrawHead(s.id, again); })));
  }
  if (e.waits) {
    return el("div", { className: "ending", role: "status" }, el("p", { text: e.anyway ? "On its way…" : "Saving the world…" }),
      el("div", { className: "row" }, btn(HOW[e.what][0], undefined, { disabled: true }),
        e.anyway ? null : btn("Don't wait", async () => {
          try {
            const r = await ask({ do: "dont-wait", id: s.id });
            if (r.let && ending.get(s.id) === e) { ending.set(s.id, { what: e.what, more: e.more, may: s.can.delete, of: e }); redrawHead(s.id, again); }
          } catch (x) { fail(x); }
        })));
  }
  return el("div", { className: "ending", role: "alert" },
    el("p", {}, el("b", { text: e.late ? "The game has saved now, and stopped." : e.cut ? "The game did not stop by itself, so it was ended." : "The game has not confirmed that it saved." })),
    e.late ? null : el("p", { className: "spec", text: e.what === "delete" ? "If you delete it now, the last kept world is what stays." : "What was played since its last save may be lost." }),
    el("div", { className: "row" },
      e.may ? btn(HOW[e.what][e.late || e.cut ? 0 : 1], () => end(s, e.what, again, true, e.more)) : null,
      main(e.cut ? "Start it again" : "Keep it running", () => {
        ending.delete(s.id);
        redrawHead(s.id, again);
        ask({ do: "keep", id: s.id }).catch(fail);
      })));
}

// most games do not say who is on, which is not the same as nobody: then
// nothing is said of it. One that is only starting has nobody to tell of yet
const onNow = (s) => (s.online && (s.on ?? s.online.length) ? `On now (${s.on ?? s.online.length})` : s.online ? "Nobody on now"
  : s.state?.state !== "running" ? "Who is on shows here once it runs" : s.counts ? "The game has not answered who is on" : null);

function playersSection(s, again) {
  const can = s.can;
  const list = el("ul", { className: "plist" }, ...(s.online ?? []).map((n) => el("li", {}, el("span", { text: n }),
    can.kick ? doing("Kick", { do: "kick", id: s.id, name: n }, again) : null,
    can.ban ? confirmed(`${s.id} ban ${n}`, "Ban", `Ban ${n}`, { do: "ban", id: s.id, name: n }, again, "Don't ban") : null)));
  // what an owner has where the game itself throws nobody out
  const out = s.online?.length && can.invite && !can.kick && !can.ban
    ? el("p", { className: "spec no-kick", text: "This game has no kick here. Remove someone under Who can join, and they can't reach the server any more." }) : null;
  const say = el("c-field", { bare: true, label: "Say", placeholder: "Say something in the game" });
  say.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" || !say.value.trim()) return;
    const text = say.value; say.value = "";
    ask({ do: "say", id: s.id, text }).catch(fail);
  });
  // the owner's guests are read from their book below; anyone else sees the names alone
  const members = s.invited.filter((p) => !p.guest || !can.invite);
  const row = (p, remove) => el("li", {},
    el("span", { text: p.name }), el("span", { className: "kind", text: p.guest ? "guest" : p.manager ? "manager" : "member" }),
    can.invite && !p.guest && p.manager !== undefined ? btn(p.manager ? "Make member" : "Make manager", () => ask({ do: "manager", id: s.id, who: p.id, on: !p.manager }).then(again, fail)) : null,
    // taken off, and not yet by the server's own box: no more to press
    p.leaving ? el("span", { className: "kind leaving", role: "status", text: "Being removed: the server has not heard yet" }) : can.invite ? btn("Remove", remove) : null);
  const invited = el("ul", { className: "plist" }, ...members.map((p) => row(p, () => ask({ do: "revoke", id: s.id, who: p.id }).then(again, fail))));
  const empty = el("p", { className: "spec", text: "Only you, so far.", hidden: !can.invite || members.length > 0 });
  const drawGuests = (list) => {
    invited.querySelectorAll("li.guest").forEach((n) => n.remove());
    for (const g of list) {
      const li = row(g, () => guests({ do: "revoke", ...thingOf(s), guest: g.id }).then((r) => heard(r, 300), fail));
      li.classList.add("guest");
      invited.append(li);
    }
    empty.hidden = members.length + list.length > 0;
  };
  // a new list: whoever was on their way off and is on it no more is off,
  // by the word of the server's box; while one still is, it is looked at again
  let next = null;
  const heard = (r, wait = 2000) => {
    clearTimeout(next);
    for (const g of guestLists.get(s.id) ?? []) if (g.leaving && !r.guests.some((x) => x.id === g.id)) toast(`Removed ${g.name || g.username || "the guest"}`);
    guestLists.set(s.id, r.guests);
    drawGuests(r.guests);
    if (r.guests.some((g) => g.leaving)) next = setTimeout(() => { if (invited.isConnected) guests({ do: "told", ...thingOf(s) }).catch(() => r).then((x) => heard(x)); }, wait); // no answer: as before, and asked again
  };
  // the last list at once, so a redraw never drops the guests for a moment
  if (guestLists.has(s.id)) drawGuests(guestLists.get(s.id));
  if (can.invite) guests({ do: "list", ...thingOf(s) }).then((r) => heard(r)).catch(() => {});
  // a link just made, shown until the page is left: the section may be drawn
  // anew while it is on its way, so it is kept beside it
  const link = el("div", { className: "invite-link" });
  link.show = () => { const l = links.get(s.id); if (l) link.replaceChildren(el("p", { className: "spec", text: "Works once, for 7 days." }), copyable(l, "Invite link", { bare: true })); };
  link.show();
  const invite = (name) => ask({ do: "invite", id: s.id, who: name }).then(() => { typed.delete(s.id); again(); });
  // friends, who was met on other servers, or an exact username: no screen
  // lists the members
  const who = can.invite && s.known ? picker({ people, id: "game-who", label: "Invite someone", known: s.known, without: members.map((p) => p.id), value: typed.get(s.id) ?? "", onType: (t) => typed.set(s.id, t) }) : null;
  return el("div", {},
    !s.unheard && onNow(s) ? el("h3", { text: onNow(s) }) : null, list, out,
    can.say && s.state.state === "running" ? el("div", { className: "cmdline" }, say) : null,
    // who else may join another's server is not told to everyone on it
    ...(can.invite || members.length ? [el("h3", { text: "Who can join" }), invited, empty] : []),
    can.delete ? showRow(s) : null,
    who ? el("form", { className: "addmember", onsubmit: async (e) => {
      e.preventDefault();
      try { await invite((await who.pick()).name); } catch (err) { fail(err); }
    } }, who, main("Invite", undefined, { type: "submit" })) : null,
    can.invite && s.guestsClosed ? el("p", { className: "spec guests-closed", text: s.guestsClosed }) : null,
    can.invite && !s.guestsClosed ? btn("Invite a guest", async () => {
      try { const r = await guests({ do: "invite", ...thingOf(s) }); if (link.isConnected || document.querySelector(`.spanel[data-id="${s.id}"]`)) { links.set(s.id, r.link); document.querySelector(".server-page .invite-link")?.show(); } } catch (e) { fail(e); }
    }) : null, link);
}

// cores, memory and disk, the owner's to change; the disk only grows
function sizeForm(s, g, again) {
  const now = s.size;
  const pick = (label, all, value, word) => el("c-select", { bare: true, size: "small", label, value: String(value),
    options: [...new Set([...all, value])].sort((a, b) => a - b).map((n) => ({ value: String(n), label: word(n) })) });
  const cores = pick("Cores", [1, 2, 4, 6, 8].filter((n) => n >= g.cores), now.cores, (n) => (n === 1 ? "1 core" : `${n} cores`));
  const mem = pick("Memory", [2048, 4096, 6144, 8192, 12288, 16384].filter((n) => n >= g.memory_mib), now.memory_mib, gb);
  const disk = el("c-field", { bare: true, type: "number", min: now.disk_gib, max: 16384, value: now.disk_gib, className: "mins", label: "Disk in GB" });
  const running = s.state.state === "running";
  return el("form", { className: "panel-form size-form", onsubmit: async (e) => {
    e.preventDefault();
    const to = { cores: Number(cores.value), memoryMib: Number(mem.value), diskGib: Number(disk.value) };
    // one that runs ends first, as at a restart
    if (running) { document.querySelector(".server-page .spanel")?.scrollIntoView({ block: "nearest" }); end(s, "resize", again, false, to); return; }
    try {
      await ask({ ...to, do: "resize", id: s.id });
      toast("Resized: it starts at this size");
      again();
    } catch (err) { fail(err); }
  } }, el("h3", { text: "Size" }),
  el("div", { className: "row" }, cores, mem, el("div", { className: "check" }, el("span", { text: "Disk" }), disk, el("span", { text: "GB" }))),
  el("p", { className: "spec", text: "The disk can grow, never shrink." }),
  main(running ? "Resize and restart" : "Resize", undefined, { type: "submit" }));
}

function settingsSection(s, again) {
  const g = byId.get(s.game);
  if (!g || !s.can.settings) return el("p", { className: "spec", text: "Only the server's owner and managers change its settings." });
  if (s.moving) return el("p", { className: "spec", dataset: { waits: "move" }, text: "Its settings can be changed once it has moved." });
  // no form of the game's own defaults in their place: Save would send those
  if (!s.settings) {
    return el("div", { dataset: { waits: "settings" } }, el("p", { className: "spec", text: "The server's settings show here once its box answers." }),
      s.size ? sizeForm(s, g, again) : null, moveForm(s, again));
  }
  const box = el("div", { className: "fields" }, ...settingsFields(g, s.settings, s.unset));
  const auto = el("c-check", { label: "Stop when nobody has played for", checked: s.autoStop });
  const after = el("c-field", { bare: true, type: "number", min: 1, max: 1440, value: s.autoStopMins, className: "mins", label: "Minutes" });
  const every = el("c-field", { bare: true, type: "number", min: 5, max: 1440, value: s.backupMins, className: "mins", label: "Minutes between backups" });
  const update = el("c-check", { label: "Update the game on each start", checked: s.updateOnStart });
  const running = s.state.state === "running";
  const secrets = (s.secrets ?? []).map((x) => copyable(x.value, x.label, { type: "password" }));
  const form = el("form", { className: "panel-form", onsubmit: async (e) => {
    e.preventDefault();
    try {
      const r = await ask({ do: "configure", id: s.id, settings: formValues(box), autoStop: auto.checked, autoStopMins: Number(after.value),
        backupMins: Number(every.value), updateOnStart: update.checked });
      toast(r.restart ? "Saved: the server restarts, world kept" : "Saved");
      // one that was picked is the server's now, and no more "as it is now"
      for (const i of box.querySelectorAll("[data-own]")) if (i.value) { delete i.dataset.own; i.querySelector("option[value='']")?.remove(); }
      if (r.restart) { document.querySelector(".server-page .spanel")?.scrollIntoView({ block: "nearest" }); end(s, "restart", again); } else again();
    } catch (err) { fail(err); }
  } }, box,
  el("div", { className: "check" }, auto, after, el("span", { text: "minutes" })),
  running && !s.online && !s.unheard ? el("p", { className: "spec uncounted", text: `The game ${s.counts ? "has not answered" : "does not say"} who is playing, so the server does not stop by itself now.` }) : null,
  el("div", { className: "check" }, el("span", { text: "Back the world up every" }), every, el("span", { text: "minutes" })),
  update,
  secrets.length ? el("div", { className: "secrets" }, el("h3", { text: "Passwords" }), ...secrets) : null,
  main(running ? "Save and restart" : "Save", undefined, { type: "submit" }));
  return s.size ? el("div", {}, form, sizeForm(s, g, again), moveForm(s, again)) : form;
}

function chipSection(s, again) {
  const c = s.chips;
  const head = c.total ? `${gb(s.needs.memory_mib)} needed · ${gb(c.total.memory_mib)} chipped in${s.fits ? "" : " · short"}` : `${gb(s.needs.memory_mib)} needed`;
  const mem = el("c-select", { bare: true, size: "small", label: "Memory to give", options: [1024, 2048, 4096].map((m) => ({ value: String(m), label: gb(m) })) });
  const cores = el("c-select", { bare: true, size: "small", label: "Cores to give", options: [0, 1, 2].map((n) => ({ value: String(n), label: n === 1 ? "1 core" : `${n} cores` })) });
  return el("div", {},
    el("p", { text: head }),
    c.list ? (c.list.length ? el("ul", { className: "plist" }, ...c.list.map((x) => el("li", {}, el("span", { text: x.name }),
      el("span", { className: "kind", text: `${gb(x.memory_mib)}${x.cores ? `, ${x.cores} cores` : ""}` })))) : el("p", { className: "spec", text: "Nobody has chipped in." })) : null,
    c.given ? el("p", { className: "spec", text: `You gave ${gb(c.given.memory_mib)}${c.given.cores ? `, ${c.given.cores} cores` : ""}.` }) : null,
    s.can.chipIn ? el("div", { className: "row" }, mem, cores,
      doing("Chip in", () => ({ do: "chipIn", id: s.id, memoryMib: Number(mem.value), cores: Number(cores.value) }), again, false),
      c.mine ? doing("Take back mine", { do: "takeBack", id: s.id }, again) : null)
      : (s.owner ? el("p", { className: "spec", text: "Members chip in; guests join." }) : null));
}

function worldRow(s, w, again, from) {
  return el("li", {}, el("span", { text: day(w.at) }), el("span", { className: "kind", text: size(w.bytes) + (w.without_mods ? ", without mods" : "") }),
    !s.can.rollBack ? null : confirmed(`${s.id} world ${w.from ?? ""} ${w.version ?? w.save}`, from ? "Put on this server" : "Roll back to this", "Roll back", w.version ? { do: "rollBack", id: s.id, version: w.version, from: w.from } : { do: "rollBack", id: s.id, save: w.save }, () => { toast("Rolling back: the server restarts with that world"); again(); }),
    w.version ? doing("Download", { do: "download", id: s.id, name: s.name, version: w.version, from: w.from }) : null);
}

function worldsSection(s, again) {
  const w = s.worlds ?? { kept: [], others: [] };
  return el("div", {},
    el("div", { className: "row" }, s.can.backUp ? doing("Back up now", { do: "backupNow", id: s.id }, () => { toast("Backing up"); again(); }, false) : null),
    s.worldFiles ? worldDrop(s, again) : null,
    s.rolling ? el("p", { className: "spec", text: "Putting the world back…" }) : null,
    s.rollFailed ? el("p", { className: "spec", text: `Roll back failed: ${s.rollFailed}` }) : null,
    s.backupFailed ? el("p", { className: "spec", text: `The last backup was not kept: ${s.backupFailed}` }) : null,
    s.backupTooLarge ? el("p", { className: "spec", text: `The last backup is ${size(s.backupTooLarge)}, too large to keep in your storage: at most 2 GB fits. It is on the server only.` }) : null,
    w.kept.length || !(s.unheard && s.owner) ? el("h3", { text: "Kept" }) : null,
    w.kept.length ? el("ul", { className: "plist" }, ...w.kept.map((x) => worldRow(s, x, again))) : s.unheard && s.owner ? null : el("p", { className: "spec", text: "None yet." }),
    s.backups?.length ? el("h3", { text: "On the server" }) : null,
    s.backups?.length ? el("ul", { className: "plist" }, ...[...s.backups].reverse().map((b) => worldRow(s, b, again))) : null,
    ...w.others.flatMap((o) => [el("h3", { text: o.away ? `From ${o.name}, whose box does not answer` : `From ${o.name}, deleted` }), el("ul", { className: "plist" }, ...o.worlds.map((x) => worldRow(s, x, again, true)))]));
}

// what a server's Worlds is adding or asking about, by server id
const worldsAdded = new Map();

function worldDrop(s, again) {
  const words = el("p", { className: "spec world-files", text: `${s.worldFiles}${s.can.upload ? " Up to 2 GB. The world the server has now is kept." : ""}` });
  const head = el("h3", { text: "Bring a world you have" });
  if (!s.can.upload) return el("div", {}, head, words);
  const kept = worldsAdded.get(s.id) ?? {};
  worldsAdded.set(s.id, kept);
  return el("div", {}, head, words, dropZone(s, kept, {
    words: "Drop the world here: its folder, its files or a zip",
    picks: [["Choose files", { do: "upload" }], ["Choose a folder", { do: "upload", folder: true }]],
    dropped: "worldDropped",
    ask: (name) => `Put ${name} on this server? It restarts, and the world it has now is kept.`, yes: "Put it on", no: "Not now",
    took: (r) => { if (r?.rolling) { toast("Putting it on: the server restarts with that world"); again(); } },
  }));
}

// what was searched, found and is to be restarted for on a server's Mods, by
// server id: the section is drawn again whenever its box says something new
const modded = new Map();
// a username being typed, by server id: the page is drawn again under it
const typed = new Map();
// a guest link just made, by server
const links = new Map();

// what those who play need of a server's mods, as the catalogue has it
const modsForPlayers = (needs, game) => el("p", { className: "spec", text: {
  same: `Everyone who plays needs these mods on their own computer too, at the same versions.${game === "satisfactory" ? " Satisfactory Mod Manager puts them in." : ""}`,
  some: "Players may need some of these too: each mod's own page says which.",
  none: "Only the server needs these. Players install nothing.",
  sent: "The server sends these to those who join. Players install nothing by hand.",
}[needs] });

// a mod's name with its version, and its page where the app knows one
const modName = (m) => [el("span", { text: m.version ? `${m.name} ${m.version}` : m.title ?? m.name }),
  m.page ? btn("Its page", () => { ask({ do: "modPage", url: m.page }).catch(fail); }) : null];

// a code with which a player's mod manager gets these mods; one made before a
// change is not shown any more
function packCode(s, kept) {
  const mods = JSON.stringify(s.mods);
  const root = el("div", { className: "pack-code" });
  const show = () => root.replaceChildren(kept.pack?.mods === mods
    ? el("div", {},
      copyable(kept.pack.code, "Code"),
      el("p", { className: "spec", text: `In r2modman or Thunderstore Mod Manager: Import, From code. It brings these mods at these versions, and BepInEx.${kept.pack.byHand.length ? ` Not in the code: ${kept.pack.byHand.join(", ")}.` : ""}` }))
    : btn("Make a pack code", async () => {
      try { kept.pack = { mods, ...await ask({ do: "modCode", id: s.id }) }; show(); } catch (e) { fail(e); }
    }));
  show();
  return root;
}

// the mods or worlds tab that takes what is dropped on the window (lib.rs
// keeps the paths; the page only hears that something came)
let modZone = null;
window.addEventListener("commonty-drop", (e) => { if (modZone?.isConnected) modZone.took(e.detail); });

const modDrop = (s, g, kept, changed) => dropZone(s, kept, {
  words: g.modFolders ? "Drop a mod here: its file, zip or folder" : "Drop a mod's file here",
  picks: [["Choose files", { do: "modPick" }], ...g.modFolders ? [["Choose a folder", { do: "modPick", folder: true }]] : []],
  dropped: "modDropped",
  // one of its id is there that was put in the folder by hand: theirs to say
  ask: (name) => `${name} is on this server already and was not added here. Replace it?`, yes: "Replace", no: "Keep it",
  took: (r) => {
    if (r?.leftOut) toast(`${r.leftOut} file${r.leftOut === 1 ? "" : "s"} in it ${r.leftOut === 1 ? "is" : "are"} no mod of this game and stayed out`);
    if (r?.restart) kept.added?.();
  },
}, changed);

function dropZone(s, kept, on, changed) {
  const said = el("span", { className: "grow", text: on.words });
  const add = async (action) => {
    if (kept.adding) return;
    kept.adding = true;
    zone.busy();
    try {
      const r = await ask({ id: s.id, ...action });
      kept.asked = r?.ask ?? "";
      on.took(r);
    } catch (err) { fail(err); } finally { kept.adding = false; if (modZone?.isConnected) { modZone.busy(); modZone.asks(); } }
  };
  const zone = el("div", { className: "mod-drop" }, said,
    ...on.picks.map(([label, action]) => btn(label, () => add(action))));
  zone.busy = () => { said.textContent = kept.adding ? "Adding…" : on.words; for (const b of zone.querySelectorAll("c-button")) b.disabled = kept.adding; };
  zone.took = (what) => { zone.classList.toggle("over", what === true); if (what === "dropped") add({ do: on.dropped }); };
  const asked = el("div", { className: "row mod-asked", role: "alert" });
  const showAsked = () => {
    asked.hidden = !kept.asked;
    asked.replaceChildren(...(kept.asked ? [
      el("span", { text: on.ask(kept.asked) }),
      main(on.yes, () => { kept.asked = ""; showAsked(); add({ do: on.dropped, over: true }); }),
      btn(on.no, () => { kept.asked = ""; showAsked(); })] : []));
  };
  zone.asks = showAsked;
  showAsked();
  kept.added = changed;
  modZone = zone;
  if (kept.adding) zone.busy();
  return el("div", {}, zone, asked);
}

// a mod its game's server fetches itself, by its id or its page's address
const MOD_IDS = {
  steam: "A mod's Steam Workshop address or id",
  curseforge: "A mod's CurseForge project id",
  modio: "A mod's mod.io id",
  reforger: "A mod's Workshop address or id",
};
function modById(s, g, kept, changed) {
  const field = el("c-field", { bare: true, label: MOD_IDS[g.modSite], placeholder: MOD_IDS[g.modSite], value: kept.q });
  field.addEventListener("input", () => { kept.q = field.value; });
  const add = main("Add", async () => {
    if (!field.value.trim()) return;
    try {
      await ask({ do: "modAdd", id: s.id, mod: field.value });
      kept.q = "";
      field.value = "";
      changed();
    } catch (e) { fail(e); }
  });
  field.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); add.click(); } });
  return el("div", { className: "addmember mod-id" }, field, add);
}

function modsSection(s, again) {
  const g = byId.get(s.game);
  // which game it runs is its box's to say
  if (!g) return el("p", { className: "spec", text: "The server's mods show here once its box answers." });
  if (!g.mods) return el("p", { className: "spec", text: g.noMods ? `This game's server takes no mods. ${g.noMods}` : g.modSay ?? "Mods can't be added here yet: Commonty does not know how this game's server loads them." });
  if (s.modsOlder) return el("div", {},
    s.rebuildFailed ? el("p", { className: "spec", text: `Rebuild failed: ${s.rebuildFailed}` }) : null,
    el("p", { className: "spec", text: !s.renew ? "This server was made before mods for this game. They come with a new server, once its box is up to date."
      : `A rebuild brings mods to this server. Its world, settings and backups stay.${s.can.delete ? "" : " Its owner can do that here."}` }),
    s.renew && s.can.delete ? el("div", { className: "row" }, main("Rebuild", () => end(s, "rebuild", again))) : null);
  const kept = modded.get(s.id) ?? { q: "", found: [], restart: false };
  modded.set(s.id, kept);
  const results = el("ul", { className: "plist" });
  const running = s.state.state === "running";
  // one that is off has it with its next start
  if (["stopped", "asleep", "down"].includes(s.state.state)) kept.restart = false;
  const restart = el("div", { className: "row restart", hidden: !kept.restart },
    el("span", { text: g.mods === "ids" ? "Restart the server to use the change: it fetches new mods as it starts." : "Restart the server to use the change." }),
    main("Restart", () => { kept.restart = false; restart.hidden = true; end(s, "restart", again); document.querySelector(".server-page .spanel")?.scrollIntoView({ block: "nearest" }); }));
  const changed = () => { if (running) { kept.restart = true; restart.hidden = false; } again(); };
  const q = el("c-search", { label: `Search ${g.mods === "modrinth" ? "Modrinth" : g.mods === "thunderstore" ? "Thunderstore" : g.mods === "ficsit" ? "ficsit.app" : g.modFound === "vintage-story" ? "Vintage Story's mod site" : "mods"}`, value: kept.q });
  q.addEventListener("input", () => { kept.q = q.value; });
  const showFound = () => results.replaceChildren(...kept.found.map((m) => el("li", {}, el("span", { text: m.name }), el("span", { className: "kind", text: m.summary ?? "" }),
    doing("Add", { do: "modInstall", id: s.id, mod: m }, changed))));
  kept.show = showFound;
  showFound();
  q.addEventListener("enter", async () => {
    try {
      kept.found = await ask({ do: "modSearch", id: s.id, q: q.value });
      kept.show();
    } catch (err) { fail(err); }
  });
  // which have a newer version: asked behind the page once the box has said
  // its mods, anew when they change, and each hour the page stays open
  const rows = el("ul", { className: "plist" });
  const sources = ["modrinth", "thunderstore", "ficsit"];
  const has = JSON.stringify(s.mods.map((m) => [m.name, m.version]));
  if (s.can.modsNow && s.mods.length && sources.includes(g.mods) && (kept.has !== has || Date.now() > kept.next)) {
    kept.has = has; kept.next = Date.now() + 3600e3;
    ask({ do: "modNewer", id: s.id }).then((r) => { if (kept.has === has) { kept.newer = r.newer; kept.mark(); } })
      .catch(() => { kept.next = Date.now() + 300e3; }); // its source is away: the mods stay as they are, and it is asked again
  }
  const update = (n) => doing("Update", { do: "modInstall", id: s.id, mod: n }, (r) => {
    kept.newer = kept.newer.filter((x) => x.project !== n.project);
    toast(`Updated: ${[...(r.updated ?? []), ...(r.installed ?? [])].map((f) => f.replace(/\.zip$/, "")).join(", ")}`);
    changed();
  });
  const names = s.mods.map((m) => m.name);
  const earlier = (i) => doing("Earlier", { do: "modOrder", id: s.id, names: names.with(i, names[i - 1]).with(i - 1, names[i]) }, changed);
  // drawn once more when the source has answered, and nothing else of the tab
  const row = (m, i) => {
    const n = s.can.modsNow ? kept.newer?.find((x) => x.name === m.name) : null;
    return el("li", {}, ...modName(m), ...(n ? [el("span", { className: "kind newer", text: `${n.version} is out` }), update(n)] : []),
      s.can.modsNow && g.modOrdered && i ? earlier(i) : null,
      s.can.modsNow ? doing(m.on ? "Turn off" : "Turn on", { do: "modSwitch", id: s.id, name: m.name, on: !m.on }, changed) : el("span", { className: "kind", text: m.on ? "" : "off" }),
      s.can.modsNow ? doing("Remove", { do: "modRemove", id: s.id, name: m.name }, changed) : null,
      m.parts ? el("ul", { className: "plist parts" }, ...m.parts.map((p) => el("li", {}, el("span", { text: p.name }),
        s.can.modsNow ? doing(p.on ? "Turn off" : "Turn on", { do: "modSwitch", id: s.id, name: `${m.name}/${p.name}`, on: !p.on }, changed) : el("span", { className: "kind", text: p.on ? "" : "off" })))) : null);
  };
  kept.mark = () => rows.replaceChildren(...s.mods.map(row));
  kept.mark();
  return el("div", {},
    g.modSay ? el("p", { className: "spec", text: g.modSay }) : null,
    s.can.mods && !s.can.modsNow ? el("p", { className: "spec", text: "Mods can be changed while the server is up." }) : null,
    !s.can.modsNow || g.mods === "files" && !g.modFound ? null : g.mods === "ids" ? modById(s, g, kept, changed) : q, s.can.modsNow ? results : null, s.can.modsNow && s.can.modFiles ? modDrop(s, g, kept, changed) : null, s.can.modsNow ? restart : null,
    s.unheard && !s.mods.length ? null : el("h3", { text: s.can.mods || g.modded === "none" ? "On this server" : "Install these to play" }),
    s.mods.length ? modsForPlayers(g.modded, g.id) : null,
    s.can.modCode && s.mods.length ? packCode(s, kept) : null,
    rows);
}

const sentence = (t) => `${String(t).slice(0, 1).toUpperCase()}${String(t).slice(1)}`;

function consoleSection(s) {
  const place = el("div", { className: "screen" });
  const note = el("p", { className: "term-note", role: "status" });
  const off = () => ["stopped", "asleep", "down", "trash"].includes((pages.get(s.id) ?? s).state.state);
  const wait = (text) => { note.textContent = text; note.hidden = !text; };
  wait(off() ? "The server is off. Its console starts with it." : "Waiting for the server's box to answer…");
  let next = 0;
  let boot = false;
  let alive = true;
  let view = null;
  // what is shown, to lay out again when the width changes
  let kept = [];
  const show = (lines) => view.write(new TextEncoder().encode(lines.map((l) => `${l}\x1b[0m\r\n`).join("")));
  const CLEAR = "\x1bc\x1b[3J";
  const again = () => show(kept.length ? [CLEAR + kept[0], ...kept.slice(1)] : []);
  const start = async () => {
    try {
      const { Terminal } = await import("../../shared/terminal/view.js");
      if (!alive) return;
      view = new Terminal({ label: "Console", resized: again });
      place.append(view.el);
      view.fit();
      tick();
    } catch (e) { fail(e); }
  };
  const tick = async () => {
    if (!alive || !box.isConnected) return;
    try {
      const r = await ask({ do: "console", id: s.id, after: next });
      if (!alive) return;
      // a server started again counts its lines from the beginning, and so
      // does its game after what its system printed as it started
      const other = !!r.boot !== boot;
      boot = !!r.boot;
      cmd.hidden = boot;
      if (r.next < next || other) { kept = []; next = 0; await view.write(new TextEncoder().encode(CLEAR)); } else {
        const lines = r.lines.map(([, line]) => line);
        kept = [...kept, ...lines].slice(-KEPT_LINES);
        next = r.next;
        if (lines.length) await show(lines);
      }
      wait(kept.length ? "" : boot ? "The server is starting. What its system prints shows here." : "Nothing printed yet. Lines show here as the game prints them.");
    } catch (e) {
      // what was printed stays
      wait(off() ? "The server is off. Its console starts with it." : `${sentence(e?.message ?? e)}. Trying again.`);
    }
    setTimeout(tick, 1000);
  };
  const past = history.get(s.id) ?? [];
  history.set(s.id, past);
  let at = past.length;
  const line = el("c-field", { bare: true, mono: true, label: "Command", placeholder: "A command for the game" });
  line.addEventListener("keydown", (e) => {
    if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault();
      at = Math.max(0, Math.min(past.length, at + (e.key === "ArrowUp" ? -1 : 1)));
      line.value = past[at] ?? "";
      return;
    }
    if (e.key !== "Enter" || !line.value.trim()) return;
    const c = line.value; line.value = "";
    if (past[past.length - 1] !== c) past.push(c);
    at = past.length;
    ask({ do: "command", id: s.id, line: c }).catch(fail);
  });
  // the whole terminal in view, the command line with it
  queueMicrotask(() => { box.scrollIntoView({ block: "nearest" }); if (matchMedia("(pointer: fine)").matches) type(); start(); });
  const all = btn("Copy all", async () => {
    try { await navigator.clipboard.writeText(view?.text() ?? ""); toast("Console copied"); } catch { view?.all(); view?.focus(); }
  });
  // one black screen, the command typed on its last line; a click anywhere in
  // it types there, unless it marked text to copy, and so does a letter
  const cmd = el("div", { className: "cmdline" }, el("span", { text: ">", ariaHidden: "true" }), line);
  const term = el("div", { className: "term", onclick: () => { if (!view?.pick) type(); } }, place, note, cmd);
  place.addEventListener("keydown", (e) => { if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) type(); });
  const type = () => line.querySelector("input")?.focus({ preventScroll: true });
  const box = el("div", {}, term, el("div", { className: "row" }, all));
  box.stop = () => { alive = false; view?.close(); };
  return box;
}

// a server that was stopped is not woken by joining: who can start it, in place of Join
const stopped = (owner, up) => el("p", { className: "spec stopped", text: up ? `Stopped. ${owner} or a manager can start it.` : `Stopped. Only ${owner} can start it.` });

// a server that was started and whose system never answered
const lasted = (n) => (n < 120 ? `${n} minutes` : n < 2880 ? `${Math.floor(n / 60)} hours` : `${Math.floor(n / 1440)} days`);
const notUp = (s) => el("p", { className: "spec not-up", role: "status", text: `${s.name} did not come up. Its system has not answered in the ${lasted(s.silent)} since it was started.${s.can.delete ? "" : ` Only ${s.owner} can start it again.`}` });
const showConsole = () => { [...document.querySelectorAll(".server-page c-tabs button")].find((b) => b.textContent === "Console")?.click(); };

// what a running server uses, asked every ten seconds while it is on the page,
// by server id. A box from before this is asked once an hour
const using = new Map();
function usesRow(s) {
  if (s.state.state !== "running" || !s.can.console) { using.delete(s.id); return null; }
  let u = using.get(s.id);
  if (!u) using.set(s.id, u = { next: 0, row: el("div", { className: "uses", hidden: true }) });
  const look = async () => {
    if (!u.row.isConnected || using.get(s.id) !== u) { u.looks = false; return; }
    if (Date.now() >= u.next && !document.hidden) {
      u.next = Date.now() + 10e3;
      try {
        const v = await ask({ do: "uses", id: s.id });
        const text = uses(v);
        u.row.hidden = !text;
        u.row.replaceChildren(...[text, ...why(v)].map((t) => el("p", { className: "spec", text: t })));
      } catch (e) {
        if (String(e?.message ?? e).includes("not something")) u.next = Date.now() + 3600e3;
      }
    }
    setTimeout(look, 1000);
  };
  // once the row is on the page
  if (!u.looks) { u.looks = true; setTimeout(look); }
  return u.row;
}

// the panel at the top: the server, how to join it, Start and Stop
function head(s, again, net) {
  const g = byId.get(s.game);
  // the password players type, where the owner sees it: it goes to a friend with the address
  const asks = g?.settings.find((f) => f.ours === "password")?.label;
  const password = asks && s.secrets?.find((x) => x.label === asks)?.value;
  const addr = s.port ? `${s.address}:${s.port}` : s.address;
  const st = s.state.state;
  const up = ["running", "starting", "unheard", "silent"].includes(st);
  const owner = s.can.delete;
  const join = s.can.join && ["asleep", "unknown"].includes(st)
    ? doing("Join", { do: "join", id: s.id }, () => { toast("Waking it: the game connects once it is up"); again(); }, !owner) : null;
  const actions = st === "trash"
    ? [doing("Restore", { do: "restore", id: s.id }, again, false), confirmed(`${s.id} purge`, "Delete forever", "Delete forever", { do: "purge", id: s.id }, () => go("games"))]
    : [
      s.can.startStop ? (up ? btn("Stop", () => leave(s, "stop", again)) : s.can.start ? doing("Start", { do: "start", id: s.id }, again, false) : null) : null,
      st === "silent" && owner ? main("Try again", () => end(s, "restart", again)) : null,
      st === "silent" && s.can.console ? btn("Show its console", () => showConsole()) : null,
      s.can.startStop && st === "running" ? btn("Restart", () => leave(s, "restart", again)) : null,
      join,
      owner ? confirmed(`${s.id} delete`, "Delete", "Delete it", () => end(s, "delete", again)) : null,
    ];
  return el("div", { className: "spanel", dataset: { id: s.id } }, cover(g),
    el("div", { className: "body" },
      el("h2", { text: s.name }),
      el("p", { className: "desc" }, stateWord(s.state), ...[g?.name ?? s.game, s.owner && `${s.owner}'s`].filter(Boolean).map((x) => ` · ${x}`)),
      st === "silent" ? notUp(s) : null,
      s.state.why ? el("p", { className: "spec", text: `What went wrong: ${s.state.why}` }) : null,
      planned(s) ? el("p", { className: "spec planned", text: planned(s) }) : null,
      movingRow(s, again),
      usesRow(s),
      copyable(addr, "Address"),
      password ? copyable(password, "Password players type", { type: "password" }) : null,
      el("p", { className: "spec", text: `Needs the Commonty app's network on. ${g?.join ?? "Paste the address where the game asks for a server."}` }),
      s.can.join ? net : null,
      s.owner && st === "stopped" && !s.can.start ? stopped(s.owner, s.can.up) : null,
      ending.has(s.id) ? endingRow(s, again) : el("div", { className: "row" }, ...actions)));
}

const MOVES = {
  stopping: () => "Stopping it and taking its world out of the old box.",
  stopped: (b) => `Making room on ${b}.`, making: (b) => `Making room on ${b}.`,
  filling: (b) => `Installing the game on ${b} and putting the world there, by way of your storage. Keep the app open.`,
  checking: (b) => `${b} checks that the whole world is there.`, checked: (b) => `${b} has the whole world. It starts there now.`,
};

// how far a move to another box is, or why the last one ended
function movingRow(s, again) {
  if (!s.moving) return s.moveFailed ? el("p", { className: "spec", role: "status", text: `It did not move, and is where it was: ${s.moveFailed}` }) : null;
  const m = s.moving;
  return el("div", { className: "ending", role: "status" }, el("p", { text: (MOVES[m.step] ?? MOVES.making)(m.box || "the new box") }),
    m.said ? el("p", { className: "spec", text: `Not there yet: ${m.said}` }) : el("p", { className: "spec", text: "It is off until it has moved. The old box keeps its copy." }),
    el("div", { className: "row" },
      m.said ? doing("Try again", { do: "moveAgain", id: s.id }, again) : null,
      ["checking", "checked"].includes(m.step) ? null : doing("Keep it on its old box", { do: "moveStay", id: s.id }, again)));
}

// the owner moves the server to a box with room, or reads why it cannot now
function moveForm(s, again) {
  if (!s.moveTo) return null;
  const where = s.moveTo.box ? `${s.moveTo.box}${s.moveTo.ours ? ", yours," : ""}` : null;
  return el("div", { className: "panel-form move-form" }, el("h3", { text: "Move to another box" }),
    el("p", { className: "spec", text: where ? `${where} has room for it. Its world, settings and mods go along and its address stays. It is off meanwhile, and this app must stay open.` : `Not now: ${s.moveTo.no}.` }),
    where ? confirmed(`${s.id} move`, "Move it", "Move it now", { do: "move", id: s.id }, () => { document.querySelector(".server-page .spanel")?.scrollIntoView({ block: "nearest" }); again(); }) : null,
    s.left?.length ? el("p", { className: "spec", text: `${s.left.map((l) => l.box).join(", ")} keeps the copy from before the move for 30 days, and until a newer backup is in your storage.` }) : null);
}

// said once for the whole page, whatever the tab: what is shown is what the
// box last said, and what needs no box works as ever
function unheard(s, again) {
  const why = s.why?.includes("by that node") ? "its box does not have this server" : s.why ?? "its box has not answered";
  return el("div", { className: "unheard", role: "status", hidden: !s.unheard },
    s.unheard ? el("p", { className: "spec", text: `${why[0].toUpperCase()}${why.slice(1)}.${s.settings ? " This page shows what it said last." : ""}` }) : null,
    s.unheard ? btn("Try again", () => ask({ do: "server", id: s.id, again: true }).then(again, fail)) : null,
    s.unheard && s.fromBackup ? el("div", { className: "from-backup" },
      el("p", { className: "spec", text: `If its box does not come back, a new server can start from the last backup, of ${when(s.fromBackup)}. Missing there: what was played after that, passwords this device has not seen, and who was invited.` }),
      confirmed(`${s.id} again`, "Start a new server from it", "Start it", { do: "fromBackup", id: s.id }, (r) => { toast("Starting: the backup goes on it once the game is installed", "long"); go("gameServer", { id: r.id }); })) : null);
}

// the tabs this person's place has
const sections = (s) => SECTIONS.filter(([k]) => (k !== "console" || s.can.console) && (k !== "worlds" || s.can.worlds) && (k !== "schedule" || s.can.schedule));

function serverPage(s, again, tab, pick, net) {
  const bodies = { players: playersSection, settings: settingsSection, schedule: scheduleSection, chip: chipSection, worlds: worldsSection, mods: modsSection, console: consoleSection };
  const shown = sections(s);
  if (!shown.some(([k]) => k === tab)) tab = "players";
  const tabs = el("c-tabs", { tabs: shown.map(([key, label]) => ({ key, label })), active: tab });
  const body = el("div", { className: "gsection", dataset: { tab } }, bodies[tab](s, again));
  tabs.addEventListener("change", (e) => { body.firstChild?.stop?.(); pick(e.detail); body.dataset.tab = e.detail; body.replaceChildren(bodies[e.detail](pages.get(s.id) ?? s, again)); });
  const page = el("div", { className: "server-page" },
    btn("Games", () => go("games"), { className: "back", icon: "back" }),
    head(s, again, net), unheard(s, again), tabs, body);
  page.sections = String(shown);
  // a newer word: the panel at once, the section unless it is being typed in
  page.update = (n) => {
    page.querySelector(".spanel").replaceWith(head(n, again, net));
    page.querySelector(".unheard").replaceWith(unheard(n, again));
    const t = body.dataset.tab;
    const a = document.activeElement;
    const busy = body.contains(a) && a.matches("input, select, textarea");
    // a guest link just made stays until the page is left
    const linkShown = body.querySelector(".invite-link .copy");
    if (t === "console" || (t === "schedule" && !(n.plan && body.querySelector("[data-waits]"))) || (t === "settings" && !n.moving && !(n.settings && body.querySelector("[data-waits]"))) || busy || linkShown) return;
    body.replaceChildren(bodies[t](n, again));
  };
  return page;
}

export const gameServer = {
  frame: "app",
  service: "Games",
  search: false,
  render(p) {
    const root = el("div", { className: "games-page" });
    let tab = p.tab ?? "players";
    // the switch no game reaches a server without, while it is off here
    const net = el("div", { className: "net", hidden: true });
    invoke("network", { action: { do: "status" } }).then((n) => {
      if (!n.system) { net.append(networkSwitch("Use your networks in every program")); net.hidden = false; }
    }).catch(() => {}); // Settings, Network says what is wrong with it
    const pick = (t) => { tab = t; };
    let seen = "";
    let drawn = null;
    const draw = (s) => {
      const now = JSON.stringify(s);
      if (now === seen) return;
      seen = now;
      // made a manager, or no longer one: other tabs, so the page anew
      if (drawn?.isConnected && drawn.sections === String(sections(s))) { drawn.update(s); return; }
      root.querySelector(".gsection")?.firstChild?.stop?.();
      drawn = serverPage(s, refresh, tab, pick, net);
      root.replaceChildren(drawn);
    };
    let timer = null;
    // the page from the last word at once; the box asked again behind it
    const refresh = () => {
      clearTimeout(timer);
      return ask({ do: "server", id: p.id }).then((s) => { pages.set(p.id, s); if (root.isConnected || !drawn) draw(s); }).catch(fail)
        .finally(() => { if (root.isConnected || !drawn) timer = setTimeout(refresh, 2000); });
    };
    const known = pages.get(p.id) ?? (servers && [...servers.mine, ...servers.invited].find((x) => x.id === p.id));
    const ready = () => {
      if (known?.can) draw(known);
      else if (known) root.replaceChildren(el("div", { className: "server-page" }, el("div", { className: "spanel" }, cover(byId.get(known.game)),
        el("div", { className: "body" }, el("h2", { text: known.name }), el("p", { className: "desc" }, stateWord(known.state))))));
      refresh();
    };
    if (library) ready(); else loadLibrary().then(ready);
    return root;
  },
  leave() { asked = null; links.clear(); document.querySelector(".gsection")?.firstChild?.stop?.(); },
};

// A guest's server page: its address and Join, whether it is up, who plays
// and which mods to install; no settings, console or logs
export const guestServer = {
  frame: "app",
  service: "Games",
  search: false,
  render(p) {
    const root = el("div", { className: "games-page" });
    // kept over a redraw, a question open in it too
    const net = networkSwitch("Use your networks in every program");
    const draw = (s) => {
      const join = main("Join", async () => {
        try { await guests({ do: "join", thing: p.thing }); toast(`Start the game and join ${s.address}`, "long"); } catch (e) { fail(e); }
      });
      root.replaceChildren(el("div", { className: "server-page" },
        btn("Games", () => go("games"), { className: "back", icon: "back" }),
        el("div", { className: "spanel" }, cover(null),
          el("div", { className: "body" },
            el("h2", { text: s.name }),
            el("p", { className: "desc" }, s.state ? stateWord(s.state) : "", `${s.state ? " · " : ""}${s.owner}'s`),
            copyable(s.address, "Address"),
            planned(s) ? el("p", { className: "spec planned", text: planned(s) }) : null,
            s.state?.state === "stopped" ? stopped(s.owner, s.up) : null,
            el("p", { className: "spec", text: "Needs this device on the server's network." }),
            net,
            el("div", { className: "row" }, ["stopped", "failed", "down", "silent"].includes(s.state?.state) ? null : join,
              btn("Leave", async () => {
                try { guestList = (await guests({ do: "leave", thing: p.thing })).servers; go("games"); } catch (e) { fail(e); }
              })))),
        el("div", { className: "gsection" },
          s.unheard && ["running", "unknown"].includes(s.state.state) ? el("p", { className: "spec", text: "Its box has not answered." }) : onNow(s) ? el("h3", { text: onNow(s) }) : null,
          el("ul", { className: "plist" }, ...(s.online ?? []).map((n) => el("li", {}, el("span", { text: n })))),
          s.mods?.length && s.modded !== "none" ? el("h3", { text: "Install these to play" }) : null,
          s.mods?.length && s.modded ? modsForPlayers(s.modded, s.game) : null,
          el("ul", { className: "plist" }, ...(s.mods ?? []).map((m) => el("li", {}, ...modName(m), el("span", { className: "kind", text: m.on === false ? "off" : "" })))))));
    };
    const known = guestList?.find((x) => x.thing === p.thing);
    if (known) draw(known);
    guests({ do: "server", thing: p.thing }).then(draw).catch(fail);
    return root;
  },
};
