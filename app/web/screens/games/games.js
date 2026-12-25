// Games (docs/design/games.md, The Games screen): the old Games page's look,
// in the app and instant. The library is part of the app (library.json), so
// the grid never waits on the network: each game is its name on a coloured
// tile until its cover, fetched from Steam by the app (games_covers.rs), fades in
// over it. The servers list is drawn from the last answer and refreshed behind it
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, go, fail, toast, status } from "../../app.js";

let library = null;
let byId = new Map();
let loading = null;
// the last answer for the servers, and for each server's page
let servers = null;
const pages = new Map();
// a server whose box cannot run it: the move offered until answered
const offers = new Map();

// a lock: what was read of the person's servers and guests goes (the
// catalogue is the app's own and stays)
export function forgetSession() {
  servers = null; pages.clear(); offers.clear(); guestList = null; guestLists.clear(); modded.clear(); came.clear(); drawnAt = 0; asked = null;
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

const ask = (action) => invoke("games", { action });
const guests = (action) => invoke("guests", { action });

// where the app answers `photo:` on this system (photo://localhost/ on Linux)
const pictures = (() => {
  try { return window.__TAURI__.core.convertFileSrc("", "photo"); } catch { return "photo://localhost/"; }
})();
// covers that came this session, and when the screen was last drawn: a
// cover there within a moment of it (kept on the device) is shown at once,
// one that comes later fades in
const came = new Set();
let drawnAt = 0;
const HUES = 8;
function hue(id) {
  let h = 2166136261;
  for (let i = 0; i < id.length; i++) h = Math.imul(h ^ id.charCodeAt(i), 16777619);
  return (h >>> 0) % HUES;
}

function cover(g, cls = "") {
  // the name drawn by the style sheet, so the tile's text stays the caption's
  const box = el("div", { className: `cover ${cls}`, dataset: { hue: hue(g?.id ?? ""), name: g?.name ?? "" } });
  if (!g?.cover) return box;
  const img = el("img", { alt: "", decoding: "async", loading: "lazy", src: `${pictures}games/gc/${g.cover}` });
  if (came.has(g.cover)) img.classList.add("now");
  img.addEventListener("load", () => {
    if (performance.now() - drawnAt < 100) img.classList.add("now");
    came.add(g.cover);
    img.classList.add("in");
  }, { once: true });
  img.addEventListener("error", () => img.remove(), { once: true });
  box.append(img);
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

// one setting, by the egg's rules: a choice list, yes and no, a number, a password
function field(f, value) {
  const v = value ?? f.default;
  const id = `set-${f.var}`;
  let input;
  if (f.choices) {
    input = el("select", { id, name: f.var }, ...f.choices.map((c) => el("option", { value: c, text: c, selected: c === v })));
  } else if (f.kind === "bool") {
    input = el("select", { id, name: f.var }, el("option", { value: "1", text: "yes", selected: v === "1" || v === "true" }),
      el("option", { value: "0", text: "no", selected: !(v === "1" || v === "true") }));
  } else {
    const secret = f.kind === "password";
    input = el("input", { id, name: f.var, type: secret ? "password" : f.kind === "number" ? "number" : "text",
      value: secret ? "" : v, autocomplete: secret ? "new-password" : "off",
      placeholder: secret ? (f.required ? "required" : "left empty: one is made for you") : "" });
    if (f.max_len) input.maxLength = f.max_len;
  }
  return el("label", { className: "gfield", htmlFor: id }, el("span", { className: "lab", text: f.label }),
    f.help ? el("small", { text: f.help }) : null, input);
}

function formValues(root) {
  const out = {};
  for (const i of root.querySelectorAll("input[name], select[name]")) {
    // an untouched password stays as it is; the rest go as shown
    if (i.type === "password" && !i.value) continue;
    out[i.name] = i.value;
  }
  return out;
}

function settingsFields(g, values) {
  const ours = g.settings.filter((s) => s.ours);
  const seen = new Set();
  const first = ours.filter((s) => !seen.has(s.ours) && seen.add(s.ours));
  const more = g.settings.filter((s) => !first.includes(s));
  return [
    ...first.map((f) => field(f, values?.[f.var])),
    more.length ? el("details", {}, el("summary", { text: "More settings" }), ...more.map((f) => field(f, values?.[f.var]))) : null,
  ];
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

// the game opened over the library: a ribbon the width of the window, the
// cover standing proud of it on the left, the settings scrolling inside it,
// Start at the far right
function ribbon(g, close) {
  const fields = el("div", { className: "fields" }, ...settingsFields(g));
  const where = el("select", { className: "where", ariaLabel: "Where it runs" },
    el("option", { value: "any", text: "Any box" }), el("option", { value: "mine", text: "My hardware only" }));
  const start = el("button", { type: "submit", className: "start", text: "Start a server" });
  // said before anything is made: no box has room for this game
  const short = el("span", { className: "spec short", role: "status", hidden: true });
  let room = {};
  const fits = () => {
    const why = room[where.value];
    short.textContent = why ?? "";
    short.hidden = !why;
    start.disabled = Boolean(why);
  };
  where.addEventListener("change", fits);
  ask({ do: "room", game: g.id }).then((r) => { room = r; fits(); }).catch(() => {});
  const form = el("form", { className: "open", onsubmit: async (e) => {
    e.preventDefault();
    start.disabled = true;
    try {
      const s = await ask({ do: "create", game: g.id, settings: formValues(fields), placement: where.value });
      servers = null;
      go("gameServer", { id: s.id });
    } catch (err) { fail(err); start.disabled = false; fits(); }
  } },
    cover(g, "big"),
    el("div", { className: "body" },
      el("h2", { id: "game-name" }, g.name, g.wine ? el("span", { className: "tag", text: "Windows server, via Wine" }) : null),
      el("p", { className: "desc", tabIndex: 0, text: g.description }),
      fields),
    el("div", { className: "actions" }, start, where,
      el("span", { className: "spec", text: `${gb(g.memory_mib)} of memory, ${g.cores} cores` }),
      el("span", { className: `spec fit ${g.free ? "free" : ""}`, text: g.free ? "Fits the free allowance" : "Runs on your hardware, or with chip-ins" }),
      short));
  const veil = el("div", { className: "veil", onclick: close });
  const dialog = el("div", { className: "ribbon", role: "dialog", ariaModal: "true", ariaLabelledBy: "game-name" },
    el("button", { type: "button", className: "close", ariaLabel: "Close", onclick: close }, icon("x")), form);
  return [veil, dialog];
}

// a guest's Games: the servers they were invited to, and a link to open
// another (docs/design/games.md, Guests)
let guestList = null;
function guestGames() {
  const page = el("div", { className: "games-page" });
  const list = el("div", { className: "servers" });
  const card = (s) => el("button", { type: "button", className: "server", onclick: () => go("guestServer", { thing: s.thing }) },
    cover(null),
    el("span", { className: "who" }, el("span", { className: "name", text: s.name }), el("span", { className: "game", text: `${s.owner}'s` })));
  const draw = (l) => {
    guestList = l;
    list.replaceChildren(...l.map(card));
    if (!l.length) list.replaceChildren(el("p", { className: "empty", text: "No servers yet." }));
  };
  const link = el("input", { type: "text", placeholder: "Paste an invite link", ariaLabel: "Invite link", autocomplete: "off" });
  const add = el("form", { className: "row", onsubmit: async (e) => {
    e.preventDefault();
    if (!link.value.trim()) return;
    try { draw((await guests({ do: "open", link: link.value.trim() })).servers); link.value = ""; } catch (err) { fail(err); }
  } }, link, el("button", { type: "submit", text: "Add" }));
  if (guestList) draw(guestList);
  guests({ do: "servers" }).then((r) => { if (page.isConnected || !guestList) draw(r.servers); }).catch(() => {});
  page.append(el("div", { className: "gtop" }, el("h1", { text: "Games" })), el("section", { className: "mine" }, list), add);
  return page;
}

export const games = {
  frame: "app",
  service: "Games",
  search: false,
  render(p) {
    if (status?.guest) return guestGames();
    drawnAt = performance.now();
    const page = el("div", { className: "games-page" });
    const q = el("input", { type: "search", className: "gsearch", placeholder: "Search games", ariaLabel: "Search games", autocomplete: "off", autofocus: true });
    const grid = el("ul", { className: "ggrid" });
    const none = el("p", { className: "empty", text: "No game by that name here.", hidden: true });
    const mine = el("section", { className: "mine", hidden: true });
    let open = null;
    const close = () => { open?.forEach((n) => n.remove()); open = null; page.classList.remove("veiled"); document.removeEventListener("keydown", onKey); q.focus(); };
    const onKey = (e) => { if (e.key === "Escape") close(); };
    const show = (g) => {
      close();
      open = ribbon(g, close);
      page.append(...open);
      page.classList.add("veiled");
      document.addEventListener("keydown", onKey);
      (open[1].querySelector("input, select") ?? open[1].querySelector(".close")).focus();
    };
    const tiles = [];
    const draw = (l) => {
      for (const g of l) {
        const t = el("li", { dataset: { n: g.name.toLowerCase() } },
          el("button", { type: "button", className: "tile", onclick: () => show(g) }, cover(g),
            el("span", { className: "t" }, el("span", { className: "n", text: g.name }), g.wine ? el("span", { className: "tag", text: "Wine" }) : null)));
        tiles.push(t);
      }
      grid.replaceChildren(...tiles);
      q.placeholder = `Search ${l.length} games`;
      if (p.open && byId.get(p.open)) show(byId.get(p.open));
    };
    q.addEventListener("input", () => {
      const s = q.value.trim().toLowerCase();
      let n = 0;
      for (const t of tiles) { const hit = !s || t.dataset.n.includes(s); t.hidden = !hit; if (hit) n++; }
      none.hidden = n > 0;
    });
    const drawServers = (list) => {
      const all = [...list.mine, ...list.invited];
      const unheard = !list.listed && list.failed ? el("p", { className: "spec", role: "status", text: `Your servers could not be listed: ${list.failed}` }) : null;
      mine.hidden = all.length === 0 && !unheard;
      mine.replaceChildren(...[el("h2", { text: "My servers" }), unheard, el("div", { className: "servers" }, ...all.map(serverCard))].filter(Boolean));
      // each server's page read ahead, so opening one is instant
      for (const s of all) if (!pages.has(s.id)) ask({ do: "server", id: s.id }).then((v) => pages.set(s.id, v)).catch(() => {});
    };
    if (library) draw(library); else loadLibrary().then(draw);
    if (servers) drawServers(servers);
    // the last answer at once, a newer one behind it while the page is open
    let seen = "";
    const again = () => {
      if (!page.isConnected && seen) return;
      ask({ do: "servers" }).then((l) => {
        servers = l;
        const now = JSON.stringify(l);
        if (now !== seen && page.isConnected) drawServers(l);
        seen = now;
      }).catch(() => {}).finally(() => { if (page.isConnected) setTimeout(again, 5000); });
    };
    again();
    page.append(el("div", { className: "gtop" }, el("h1", { text: "Games" }), el("label", { className: "gsearch-wrap" }, icon("search"), q)),
      mine, el("section", {}, grid, none));
    return page;
  },
  leave() { document.querySelectorAll(".games-page .veil, .games-page .ribbon").forEach((n) => n.remove()); },
};

// A server's page: how to join, its state and Start/Stop, then its sections
const SECTIONS = [
  ["players", "Players"], ["settings", "Settings"], ["chip", "Chip in"], ["worlds", "Worlds"],
  ["mods", "Mods"], ["console", "Console"],
];

function copyable(value, secret = false) {
  const input = el("input", { type: secret ? "password" : "text", readOnly: true, value, size: Math.min(40, Math.max(12, value.length)) });
  return el("span", { className: "copy" }, input, el("button", { type: "button", className: "quiet", text: "Copy", onclick: async (e) => {
    try { await navigator.clipboard.writeText(value); } catch { input.select(); }
    e.target.textContent = "Copied";
    setTimeout(() => { e.target.textContent = "Copy"; }, 1200);
  } }));
}

const when = (at) => at ? new Date(at * 1000).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }) : "";
const size = (b) => b >= 1 << 30 ? `${(b / (1 << 30)).toFixed(1)} GB` : `${Math.max(1, Math.round(b / (1 << 20)))} MB`;

// an action whose button waits for it; `done` after it went through
function doing(label, action, done, quiet = true) {
  const b = el("button", { type: "button", className: quiet ? "quiet" : "", text: label });
  b.onclick = async () => {
    b.disabled = true;
    try { const r = await ask(typeof action === "function" ? action() : action); done?.(r); } catch (e) { fail(e); } finally { b.disabled = false; }
  };
  return b;
}

// the one question open now, by its key: a redraw draws it open again
let asked = null;

// a destructive action confirmed in place
function confirmed(key, label, sure, action, done) {
  const wrap = el("span", { className: "row confirm" });
  const first = el("button", { type: "button", className: "quiet", text: label, onclick: () => { asked = key; open(); } });
  const open = () => wrap.replaceChildren(
    typeof action === "function"
      ? el("button", { type: "button", text: sure, onclick: () => { asked = null; action(); } })
      : doing(sure, () => { asked = null; return action; }, done, false),
    el("button", { type: "button", className: "quiet", text: "Keep it", onclick: () => { asked = null; wrap.replaceChildren(first); } }));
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
const HOW = { stop: ["Stop", "Stop anyway"], restart: ["Restart", "Restart anyway"], delete: ["Delete", "Delete anyway"], resize: ["Resize", "Resize anyway"] };

function redrawHead(id, again) {
  const at = [...document.querySelectorAll(".server-page .spanel")].find((p) => p.dataset.id === id);
  const s = pages.get(id);
  if (at && s) at.replaceWith(head(s, again));
}

// true once it is done; `more` is what the ask carries besides (a size)
async function end(s, what, again, anyway = false, more = {}) {
  const mine = { what, waits: true, anyway, more };
  ending.set(s.id, mine);
  redrawHead(s.id, again);
  try {
    const r = await ask({ do: what, id: s.id, anyway, ...more });
    const now = ending.get(s.id);
    // let go of meanwhile: the question stands, with what the game now says
    if (now !== mine) {
      if (now?.of === mine && r.late) { now.late = true; redrawHead(s.id, again); }
      return;
    }
    if (r.unsaved) ending.set(s.id, { what, may: r.anyway, late: r.late, more }); else ending.delete(s.id);
  } catch (e) {
    if (ending.get(s.id) !== mine) return;
    ending.delete(s.id);
    fail(e);
    redrawHead(s.id, again);
    again();
    return false;
  }
  const done = !ending.has(s.id);
  redrawHead(s.id, again);
  if (done) again();
  return done;
}

// in place of the buttons: what is waited for, or the question
function endingRow(s, again) {
  const e = ending.get(s.id);
  if (e.waits) {
    return el("div", { className: "ending", role: "status" }, el("p", { text: e.anyway ? "On its way…" : "Saving the world…" }),
      el("div", { className: "row" }, el("button", { type: "button", className: "quiet", disabled: true, text: HOW[e.what][0] }),
        e.anyway ? null : el("button", { type: "button", className: "quiet", text: "Don't wait", onclick: async () => {
          try {
            const r = await ask({ do: "dont-wait", id: s.id });
            if (r.let && ending.get(s.id) === e) { ending.set(s.id, { what: e.what, may: s.can.delete, of: e, more: e.more }); redrawHead(s.id, again); }
          } catch (x) { fail(x); }
        } })));
  }
  return el("div", { className: "ending", role: "alert" },
    el("p", {}, el("b", { text: e.late ? "The game has saved now, and stopped." : "The game has not confirmed that it saved." })),
    e.late ? null : el("p", { className: "spec", text: e.what === "delete" ? "If you delete it now, the last kept world is what stays." : "What was played since its last save may be lost." }),
    el("div", { className: "row" },
      e.may ? el("button", { type: "button", className: "quiet", text: HOW[e.what][e.late ? 0 : 1], onclick: () => end(s, e.what, again, true, e.more) }) : null,
      el("button", { type: "button", text: "Keep it running", onclick: () => {
        ending.delete(s.id);
        redrawHead(s.id, again);
        ask({ do: "keep", id: s.id }).catch(fail);
      } })));
}

function playersSection(s, again) {
  const can = s.can;
  const list = el("ul", { className: "plist" }, ...(s.online ?? []).map((n) => el("li", {}, el("span", { text: n }),
    can.kick ? doing("Kick", { do: "kick", id: s.id, name: n }, again) : null,
    can.ban ? doing("Ban", { do: "ban", id: s.id, name: n }, again) : null)));
  const say = el("input", { type: "text", placeholder: "Say something in the game", ariaLabel: "Say" });
  say.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" || !say.value.trim()) return;
    const text = say.value; say.value = "";
    ask({ do: "say", id: s.id, text }).catch(fail);
  });
  const members = s.invited.filter((p) => !p.guest);
  const row = (p, remove) => el("li", {},
    el("span", { text: p.name }), el("span", { className: "kind", text: p.guest ? "guest" : p.manager ? "manager" : "member" }),
    can.invite && !p.guest && p.manager !== undefined ? el("button", { type: "button", className: "quiet", text: p.manager ? "Make member" : "Make manager", onclick: () => ask({ do: "manager", id: s.id, who: p.id, on: !p.manager }).then(again, fail) }) : null,
    can.invite ? el("button", { type: "button", className: "quiet", text: "Remove", onclick: remove }) : null);
  const invited = el("ul", { className: "plist" }, ...members.map((p) => row(p, () => ask({ do: "revoke", id: s.id, who: p.id }).then(again, fail))));
  const empty = el("p", { className: "spec", text: "Only you, so far.", hidden: members.length > 0 });
  const drawGuests = (list) => {
    invited.querySelectorAll("li.guest").forEach((n) => n.remove());
    for (const g of list) {
      const li = row(g, () => guests({ do: "revoke", ...thingOf(s), guest: g.id }).then((r) => { guestLists.set(s.id, r.guests); drawGuests(r.guests); }, fail));
      li.classList.add("guest");
      invited.append(li);
    }
    empty.hidden = members.length + list.length > 0;
  };
  // the last list at once, so a redraw never drops the guests for a moment
  if (guestLists.has(s.id)) drawGuests(guestLists.get(s.id));
  if (can.invite) guests({ do: "list", ...thingOf(s) }).then((r) => { guestLists.set(s.id, r.guests); drawGuests(r.guests); }).catch(() => {});
  const link = el("div", { className: "invite-link" });
  const who = can.invite && s.members?.length ? el("select", { ariaLabel: "Member" }, ...s.members.map((m) => el("option", { value: m.id, text: m.name }))) : null;
  return el("div", {},
    el("h3", { text: s.unheard && ["running", "unknown"].includes(s.state.state) ? "Who is on is not known: its box has not answered" : s.online?.length ? `On now (${s.online.length})` : "Nobody on now" }), list,
    can.say && s.state.state === "running" ? el("label", { className: "cmdline" }, say) : null,
    el("h3", { text: "Who can join" }), invited, empty,
    who ? el("div", { className: "addmember" }, who,
      el("button", { type: "button", text: "Invite", onclick: () => ask({ do: "invite", id: s.id, who: who.value }).then(again, fail) })) : null,
    can.invite ? el("button", { type: "button", text: "Invite a guest", onclick: async () => {
      try { const r = await guests({ do: "invite", ...thingOf(s) }); link.replaceChildren(el("p", { className: "spec", text: "Works once, for 7 days." }), copyable(r.link)); } catch (e) { fail(e); }
    } }) : null, link);
}

// cores, memory and disk, the owner's to change; the disk only grows
function sizeForm(s, g, again) {
  const now = s.size;
  const pick = (label, all, value, word) => el("select", { ariaLabel: label },
    ...[...new Set([...all, value])].sort((a, b) => a - b).map((n) => el("option", { value: n, text: word(n), selected: n === value })));
  const cores = pick("Cores", [1, 2, 4, 6, 8].filter((n) => n >= g.cores), now.cores, (n) => (n === 1 ? "1 core" : `${n} cores`));
  const mem = pick("Memory", [2048, 4096, 6144, 8192, 12288, 16384].filter((n) => n >= g.memory_mib), now.memory_mib, gb);
  const disk = el("input", { type: "number", min: now.disk_gib, max: 16384, value: now.disk_gib, className: "mins", ariaLabel: "Disk in GB" });
  const running = s.state.state === "running";
  return el("form", { className: "panel-form size-form", onsubmit: async (e) => {
    e.preventDefault();
    const size = { cores: Number(cores.value), memoryMib: Number(mem.value), diskGib: Number(disk.value) };
    // as Stop and Restart: not until the game has saved, or the person says
    if (await end(s, "resize", again, false, size)) toast(running ? "Resized: the server restarts, world kept" : "Resized: it starts at this size");
  } }, el("h3", { text: "Size" }),
  el("div", { className: "row" }, cores, mem, el("label", { className: "check" }, el("span", { text: "Disk" }), disk, el("span", { text: "GB" }))),
  el("p", { className: "spec", text: "The disk can grow, never shrink." }),
  el("button", { type: "submit", text: running ? "Resize and restart" : "Resize" }));
}

function settingsSection(s, again) {
  const g = byId.get(s.game);
  if (!g || !s.can.settings) return el("p", { className: "spec", text: "Only the server's owner and managers change its settings." });
  const box = el("div", { className: "fields" }, ...settingsFields(g, s.settings));
  const auto = el("input", { type: "checkbox", checked: s.autoStop });
  const after = el("input", { type: "number", min: 1, max: 1440, value: s.autoStopMins, className: "mins", ariaLabel: "Minutes" });
  const every = el("input", { type: "number", min: 5, max: 1440, value: s.backupMins, className: "mins", ariaLabel: "Minutes between backups" });
  const update = el("input", { type: "checkbox", checked: s.updateOnStart });
  const running = s.state.state === "running";
  const secrets = (s.secrets ?? []).map((x) => el("label", { className: "gfield" }, el("span", { className: "lab", text: x.label }), copyable(x.value, true)));
  const form = el("form", { className: "panel-form", onsubmit: async (e) => {
    e.preventDefault();
    try {
      const r = await ask({ do: "configure", id: s.id, settings: formValues(box), autoStop: auto.checked, autoStopMins: Number(after.value),
        backupMins: Number(every.value), updateOnStart: update.checked });
      toast(r.restart ? "Saved: the server restarts, world kept" : "Saved");
      if (r.restart) { document.querySelector(".server-page .spanel")?.scrollIntoView({ block: "nearest" }); end(s, "restart", again); } else again();
    } catch (err) { fail(err); }
  } }, box,
  el("label", { className: "check" }, auto, el("span", { text: "Stop when nobody has played for" }), after, el("span", { text: "minutes" })),
  el("label", { className: "check" }, el("span", { text: "Back the world up every" }), every, el("span", { text: "minutes" })),
  el("label", { className: "check" }, update, el("span", { text: "Update the game on each start" })),
  secrets.length ? el("div", { className: "secrets" }, el("h3", { text: "Passwords" }), ...secrets) : null,
  el("button", { type: "submit", text: running ? "Save and restart" : "Save" }));
  return s.size ? el("div", {}, form, sizeForm(s, g, again)) : form;
}

function chipSection(s, again) {
  const c = s.chips;
  const head = c.total ? `${gb(s.needs.memory_mib)} needed · ${gb(c.total.memory_mib)} chipped in${s.fits ? "" : " · short"}` : `${gb(s.needs.memory_mib)} needed`;
  const mem = el("select", { ariaLabel: "Memory to give" }, ...[1024, 2048, 4096].map((m) => el("option", { value: m, text: gb(m) })));
  const cores = el("select", { ariaLabel: "Cores to give" }, ...[0, 1, 2].map((n) => el("option", { value: n, text: n === 1 ? "1 core" : `${n} cores` })));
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
  return el("li", {}, el("span", { text: when(w.at) }), el("span", { className: "kind", text: size(w.bytes) }),
    confirmed(`${s.id} world ${w.from ?? ""} ${w.version ?? w.save}`, from ? "Put on this server" : "Roll back to this", "Roll back", w.version ? { do: "rollBack", id: s.id, version: w.version, from: w.from } : { do: "rollBack", id: s.id, save: w.save }, () => { toast("Rolling back: the server restarts with that world"); again(); }),
    w.version && s.can.download ? doing("Download", { do: "download", id: s.id, name: s.name, version: w.version, from: w.from }) : null);
}

function worldsSection(s, again) {
  const w = s.worlds ?? { kept: [], others: [] };
  return el("div", {},
    el("div", { className: "row" }, doing("Back up now", { do: "backupNow", id: s.id }, () => { toast("Backing up"); again(); }, false),
      s.can.upload ? doing("Upload a world", { do: "upload", id: s.id }, (r) => { if (r?.rolling) toast("Putting it on: the server restarts with that world"); again(); }) : null),
    s.can.upload ? el("p", { className: "spec", text: "From another host: a zip of the world's folder or files, up to 2 GB. The world it has now is kept." }) : null,
    s.rolling ? el("p", { className: "spec", text: "Putting the world back…" }) : null,
    s.rollFailed ? el("p", { className: "spec", text: `Roll back failed: ${s.rollFailed}` }) : null,
    s.backupFailed ? el("p", { className: "spec", text: `The last backup was not kept: ${s.backupFailed}` }) : null,
    el("h3", { text: "Kept" }),
    w.kept.length ? el("ul", { className: "plist" }, ...w.kept.map((x) => worldRow(s, x, again))) : el("p", { className: "spec", text: s.unheard ? "Not known: its box has not answered." : "None yet." }),
    s.backups?.length ? el("h3", { text: "On the server" }) : null,
    s.backups?.length ? el("ul", { className: "plist" }, ...[...s.backups].reverse().map((b) => worldRow(s, b, again))) : null,
    ...w.others.flatMap((o) => [el("h3", { text: `From ${o.name}, deleted` }), el("ul", { className: "plist" }, ...o.worlds.map((x) => worldRow(s, x, again, true)))]));
}

// what was searched, found and is to be restarted for on a server's Mods, by
// server id: the section is drawn again whenever its box says something new
const modded = new Map();

function modsSection(s, again) {
  const g = byId.get(s.game);
  if (!g?.mods) return el("p", { className: "spec", text: "This game takes no mods here." });
  const kept = modded.get(s.id) ?? { q: "", found: [], restart: false };
  modded.set(s.id, kept);
  const results = el("ul", { className: "plist" });
  const restart = el("div", { className: "row restart", hidden: !kept.restart },
    el("span", { text: "Restart the server to use the change." }),
    el("button", { type: "button", text: "Restart", onclick: () => { kept.restart = false; restart.hidden = true; end(s, "restart", again); document.querySelector(".server-page .spanel")?.scrollIntoView({ block: "nearest" }); } }));
  const changed = () => { if (s.state.state === "running") { kept.restart = true; restart.hidden = false; } again(); };
  const q = el("input", { type: "search", placeholder: `Search ${g.mods === "modrinth" ? "Modrinth" : g.mods === "thunderstore" ? "Thunderstore" : "mods"}`, ariaLabel: "Search mods", value: kept.q, oninput: () => { kept.q = q.value; } });
  const showFound = () => results.replaceChildren(...kept.found.map((m) => el("li", {}, el("span", { text: m.name }), el("span", { className: "kind", text: m.summary ?? "" }),
    doing("Add", { do: "modInstall", id: s.id, mod: m }, changed))));
  kept.show = showFound;
  showFound();
  q.addEventListener("keydown", async (e) => {
    if (e.key !== "Enter") return;
    try {
      kept.found = await ask({ do: "modSearch", id: s.id, q: q.value });
      kept.show();
    } catch (err) { fail(err); }
  });
  return el("div", {},
    s.can.mods && g.mods !== "files" ? el("label", { className: "gsearch-wrap" }, icon("search"), q) : null, results, restart,
    el("h3", { text: s.can.mods ? "On this server" : "Install these to play" }),
    s.unheard ? el("p", { className: "spec", text: "Not known: its box has not answered." }) : null,
    el("ul", { className: "plist" }, ...s.mods.map((m) => el("li", {}, el("span", { text: m.name }),
      s.can.mods ? doing(m.on ? "Turn off" : "Turn on", { do: "modSwitch", id: s.id, name: m.name, on: !m.on }, changed) : el("span", { className: "kind", text: m.on ? "" : "off" }),
      s.can.mods ? doing("Remove", { do: "modRemove", id: s.id, name: m.name }, changed) : null))));
}

function consoleSection(s) {
  const pre = el("pre", { className: "log", tabIndex: 0, ariaLabel: "Console" });
  let next = 0;
  let alive = true;
  const tick = async () => {
    if (!alive || !pre.isConnected) return;
    try {
      const r = await ask({ do: "console", id: s.id, after: next });
      const atEnd = pre.scrollTop + pre.clientHeight >= pre.scrollHeight - 8;
      for (const [, line] of r.lines) pre.append(line + "\n");
      next = r.next;
      if (atEnd) pre.scrollTop = pre.scrollHeight;
    } catch { /* the next tick tries again */ }
    setTimeout(tick, 1000);
  };
  const line = el("input", { type: "text", placeholder: "A command for the game", ariaLabel: "Command" });
  line.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" || !line.value.trim()) return;
    const c = line.value; line.value = "";
    ask({ do: "command", id: s.id, line: c }).catch(fail);
  });
  queueMicrotask(tick);
  const box = el("div", {}, pre, el("label", { className: "cmdline" }, el("span", { text: ">" }), line));
  box.stop = () => { alive = false; };
  return box;
}

// its box cannot run it: move it to one that can, saying what comes along
function moveOffer(s, offer, again) {
  const words = [`${offer.why[0].toUpperCase()}${offer.why.slice(1)}. Move it to another box?`,
    offer.at ? `It starts with the world backed up ${when(offer.at)}.` : "It has no backed-up world yet, so it starts with a new one.",
    offer.at && offer.unsure ? "Its box holds no copy from its last stop: anything played since then stays behind." : "",
    offer.mods ? "Its mods stay behind: add them again after." : "",
    "Passwords are made anew."];
  const done = () => { offers.delete(s.id); again(); };
  return el("div", { className: "move-offer" }, el("p", { className: "spec", text: words.filter(Boolean).join(" ") }),
    el("div", { className: "row" }, doing("Move and start", { do: "move", id: s.id }, done, false),
      el("button", { type: "button", className: "quiet", text: "Not now", onclick: done })));
}

// the panel at the top: the server, how to join it, Start and Stop
function head(s, again) {
  const g = byId.get(s.game);
  const addr = s.port ? `${s.address}:${s.port}` : s.address;
  const st = s.state.state;
  const up = st === "running" || st === "starting";
  const owner = s.can.delete;
  const join = s.can.join && !["running", "trash", "purging"].includes(st)
    ? doing("Join", { do: "join", id: s.id }, () => { toast("Waking it: the game connects once it is up"); again(); }, !owner) : null;
  const actions = st === "trash"
    ? [doing("Restore", { do: "restore", id: s.id }, again, false), confirmed(`${s.id} purge`, "Delete forever", "Delete forever", { do: "purge", id: s.id }, () => go("games"))]
    : [
      s.can.startStop ? (up ? el("button", { type: "button", className: "quiet", text: "Stop", onclick: () => end(s, "stop", again) })
        : doing("Start", { do: "start", id: s.id }, (r) => { if (r?.move) offers.set(s.id, r); again(); }, false)) : null,
      s.can.startStop && st === "running" ? el("button", { type: "button", className: "quiet", text: "Restart", onclick: () => end(s, "restart", again) }) : null,
      join,
      owner ? confirmed(`${s.id} delete`, "Delete", "Delete it", () => end(s, "delete", again)) : null,
    ];
  return el("div", { className: "spanel", dataset: { id: s.id } }, cover(g),
    el("div", { className: "body" },
      el("h2", { text: s.name }),
      el("p", { className: "desc" }, stateWord(s.state), ` · ${g?.name ?? s.game}${s.owner ? ` · ${s.owner}'s` : ""}`),
      s.state.why ? el("p", { className: "spec", text: `What went wrong: ${s.state.why}` }) : null,
      s.moving ? el("p", { className: "spec", role: "status", text: "Moving to another box: the world goes there once the game is installed." }) : null,
      s.rollFailed && s.moving ? el("p", { className: "spec", text: s.rollFailed }) : null,
      offers.has(s.id) && !up && !s.moving ? moveOffer(s, offers.get(s.id), again) : null,
      s.unheard && st === "running" ? el("p", { className: "spec", text: "This is the computer it runs on: its box has not answered, so whether the game itself is up is not known." }) : null,
      el("div", { className: "join" }, el("label", {}, el("span", { className: "lab", text: "Address" }), copyable(addr))),
      el("p", { className: "spec", text: `Needs the Commonty app's network on. ${g?.join ?? "Paste the address where the game asks for a server."}` }),
      ending.has(s.id) ? endingRow(s, again) : el("div", { className: "row" }, ...actions)));
}

function serverPage(s, again, tab, pick) {
  const bodies = { players: playersSection, settings: settingsSection, chip: chipSection, worlds: worldsSection, mods: modsSection, console: consoleSection };
  const shown = SECTIONS.filter(([k]) => (k !== "console" || s.can.console) && (k !== "worlds" || s.can.worlds));
  if (!shown.some(([k]) => k === tab)) tab = "players";
  const tabs = el("c-tabs", { tabs: shown.map(([key, label]) => ({ key, label })), active: tab });
  const body = el("div", { className: "gsection", dataset: { tab } }, bodies[tab](s, again));
  tabs.addEventListener("change", (e) => { body.firstChild?.stop?.(); pick(e.detail); body.dataset.tab = e.detail; body.replaceChildren(bodies[e.detail](pages.get(s.id) ?? s, again)); });
  const page = el("div", { className: "server-page" },
    el("button", { type: "button", className: "back quiet", onclick: () => go("games") }, icon("back"), "Games"),
    head(s, again), tabs, body);
  // a newer word: the panel at once, the section unless it is being typed in
  page.update = (n) => {
    page.querySelector(".spanel").replaceWith(head(n, again));
    const t = body.dataset.tab;
    const a = document.activeElement;
    const busy = body.contains(a) && a.matches("input, select, textarea");
    // a guest link just made stays until the page is left
    const linkShown = body.querySelector(".invite-link .copy");
    if (t === "console" || t === "settings" || busy || linkShown) return;
    body.replaceChildren(bodies[t](n, again));
  };
  return page;
}

export const gameServer = {
  frame: "app",
  service: "Games",
  search: false,
  render(p) {
    drawnAt = performance.now();
    const root = el("div", { className: "games-page" });
    let tab = p.tab ?? "players";
    const pick = (t) => { tab = t; };
    let seen = "";
    let drawn = null;
    const draw = (s) => {
      const now = JSON.stringify([s, offers.get(s.id) ?? null]);
      if (now === seen) return;
      seen = now;
      if (drawn?.isConnected) { drawn.update(s); return; }
      root.querySelector(".gsection")?.firstChild?.stop?.();
      drawn = serverPage(s, refresh, tab, pick);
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
  leave() { asked = null; document.querySelector(".gsection")?.firstChild?.stop?.(); },
};

// A guest's server page: its address and Join, whether it is up, who plays
// and which mods to install; no settings, console or logs
export const guestServer = {
  frame: "app",
  service: "Games",
  search: false,
  render(p) {
    const root = el("div", { className: "games-page" });
    const draw = (s) => {
      const join = el("button", { type: "button", text: "Join", onclick: async () => {
        try { await guests({ do: "join", thing: p.thing }); toast(`Start the game and join ${s.address}`, "long"); } catch (e) { fail(e); }
      } });
      root.replaceChildren(el("div", { className: "server-page" },
        el("button", { type: "button", className: "back quiet", onclick: () => go("games") }, icon("back"), "Games"),
        el("div", { className: "spanel" }, cover(null),
          el("div", { className: "body" },
            el("h2", { text: s.name }),
            el("p", { className: "desc" }, s.state ? stateWord(s.state) : "", ` · ${s.owner}'s`),
            el("div", { className: "join" }, el("label", {}, el("span", { className: "lab", text: "Address" }), copyable(s.address))),
            el("div", { className: "row" }, join,
              el("button", { type: "button", className: "quiet", text: "Leave", onclick: async () => {
                try { guestList = (await guests({ do: "leave", thing: p.thing })).servers; go("games"); } catch (e) { fail(e); }
              } })))),
        el("div", { className: "gsection" },
          el("h3", { text: s.unheard && ["running", "unknown"].includes(s.state.state) ? "Who is on is not known: its box has not answered" : s.online?.length ? `On now (${s.online.length})` : "Nobody on now" }),
          el("ul", { className: "plist" }, ...(s.online ?? []).map((n) => el("li", {}, el("span", { text: n })))),
          s.mods?.length ? el("h3", { text: "Install these to play" }) : null,
          el("ul", { className: "plist" }, ...(s.mods ?? []).map((m) => el("li", {}, el("span", { text: m.name }), el("span", { className: "kind", text: m.version ?? "" })))))));
    };
    const known = guestList?.find((x) => x.thing === p.thing);
    if (known) draw(known);
    guests({ do: "server", thing: p.thing }).then(draw).catch(fail);
    return root;
  },
};
