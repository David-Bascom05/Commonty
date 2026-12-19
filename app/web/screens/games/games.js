// Games (docs/design/games.md, The Games screen): the old Games page's look,
// in the app and instant. The library is part of the app (library.json), so
// the grid never waits on the network: each game is its name on a coloured
// tile until its cover, fetched from Steam by the app (games.rs), fades in
// over it. The servers list is drawn from the last answer and refreshed behind it
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, go, fail, toast } from "../../app.js";

let library = null;
let byId = new Map();
let loading = null;
// the last answer for the servers, and for each server's page
let servers = null;
const pages = new Map();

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

// the game opened over the library: a ribbon the width of the window, the
// cover standing proud of it on the left, the settings scrolling inside it,
// Start at the far right
function ribbon(g, close) {
  const fields = el("div", { className: "fields" }, ...settingsFields(g));
  const where = el("select", { className: "where", ariaLabel: "Where it runs" },
    el("option", { value: "any", text: "Any box" }), el("option", { value: "mine", text: "My hardware only" }));
  const start = el("button", { type: "submit", className: "start", text: "Start a server" });
  const form = el("form", { className: "open", onsubmit: async (e) => {
    e.preventDefault();
    start.disabled = true;
    try {
      const s = await ask({ do: "create", game: g.id, settings: formValues(fields), placement: where.value });
      servers = null;
      go("gameServer", { id: s.id });
    } catch (err) { fail(err); start.disabled = false; }
  } },
    cover(g, "big"),
    el("div", { className: "body" },
      el("h2", { id: "game-name" }, g.name, g.wine ? el("span", { className: "tag", text: "Windows server, via Wine" }) : null),
      el("p", { className: "desc", tabIndex: 0, text: g.description }),
      fields),
    el("div", { className: "actions" }, start, where,
      el("span", { className: "spec", text: `${gb(g.memory_mib)} of memory, ${g.cores} cores` }),
      el("span", { className: `spec fit ${g.free ? "free" : ""}`, text: g.free ? "Fits the free allowance" : "Runs on your hardware, or with chip-ins" })));
  const veil = el("div", { className: "veil", onclick: close });
  const dialog = el("div", { className: "ribbon", role: "dialog", ariaModal: "true", ariaLabelledBy: "game-name" },
    el("button", { type: "button", className: "close", ariaLabel: "Close", onclick: close }, icon("x")), form);
  return [veil, dialog];
}

export const games = {
  frame: "app",
  service: "Games",
  search: false,
  render(p) {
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
      mine.hidden = all.length === 0;
      mine.replaceChildren(el("h2", { text: "My servers" }), el("div", { className: "servers" }, ...all.map(serverCard)));
    };
    if (library) draw(library); else loadLibrary().then(draw);
    if (servers) drawServers(servers);
    ask({ do: "servers" }).then((l) => { servers = l; if (page.isConnected) drawServers(l); }).catch(() => {});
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

function copyable(value) {
  const input = el("input", { type: "text", readOnly: true, value, size: Math.min(40, Math.max(12, value.length)) });
  return el("span", { className: "copy" }, input, el("button", { type: "button", className: "quiet", text: "Copy", onclick: async (e) => {
    try { await navigator.clipboard.writeText(value); } catch { input.select(); }
    e.target.textContent = "Copied";
    setTimeout(() => { e.target.textContent = "Copy"; }, 1200);
  } }));
}

function playersSection(s, again) {
  const can = s.can;
  const list = el("ul", { className: "plist" }, ...(s.online ?? []).map((n) => el("li", {}, el("span", { text: n }),
    can.kick ? el("button", { type: "button", className: "quiet", text: "Kick", onclick: () => ask({ do: "kick", id: s.id, name: n }).then(again, fail) }) : null,
    can.kick ? el("button", { type: "button", className: "quiet", text: "Ban", onclick: () => ask({ do: "ban", id: s.id, name: n }).then(again, fail) }) : null)));
  const invited = el("ul", { className: "plist" }, ...s.invited.map((p) => el("li", {},
    el("span", { text: p.name }), el("span", { className: "kind", text: p.guest ? "guest" : "member" }),
    can.invite ? el("button", { type: "button", className: "quiet", text: "Remove", onclick: () => ask({ do: "revoke", id: s.id, who: p.id }).then(again, fail) }) : null)));
  const link = el("div", { className: "invite-link" });
  return el("div", {},
    el("h3", { text: s.online?.length ? `On now (${s.online.length})` : "Nobody on now" }), list,
    el("h3", { text: "Who can join" }), s.invited.length ? invited : el("p", { className: "spec", text: "Only you, so far." }),
    can.invite ? el("button", { type: "button", text: "Invite someone", onclick: async () => {
      try { const r = await ask({ do: "invite", id: s.id }); link.replaceChildren(el("p", { className: "spec", text: "Send this link. It works once, for one person, for 7 days." }), copyable(r.link)); } catch (e) { fail(e); }
    } }) : null, link);
}

const MINUTE = 60;
const span = (secs) => secs % 3600 === 0 ? `${secs / 3600} hour${secs === 3600 ? "" : "s"}` : `${Math.round(secs / 60)} minutes`;

// a choice of periods, the game's own marked, the server's picked
function periods(id, label, list, game, now) {
  const all = [...new Set([...list, game, now])].sort((a, b) => a - b);
  return el("label", { className: "gfield", htmlFor: id }, el("span", { className: "lab", text: label }),
    el("select", { id }, ...all.map((v) => el("option", { value: v, text: v === game ? `${span(v)} (the game's)` : span(v), selected: v === now }))));
}

function settingsSection(s, again) {
  const g = byId.get(s.game);
  if (!g || !s.can.settings) return el("p", { className: "spec", text: "Only the server's owner changes its settings." });
  const box = el("div", { className: "fields" }, ...settingsFields(g, s.settings));
  const gameStop = g.auto_stop ?? { enabled: true, after_secs: 15 * MINUTE };
  const stop = s.autoStop ?? { enabled: gameStop.enabled, afterSecs: gameStop.after_secs };
  const auto = el("input", { type: "checkbox", id: "auto-stop", checked: stop.enabled });
  const after = periods("auto-stop-after", "Stop after nobody has played for", [5, 10, 15, 30, 60, 120].map((m) => m * MINUTE), gameStop.after_secs, stop.afterSecs);
  const backup = periods("backup-every", "Back up the world every", [5, 10, 15, 30, 60, 120, 360].map((m) => m * MINUTE), g.backup_secs ?? 15 * MINUTE, s.backupSecs ?? g.backup_secs ?? 15 * MINUTE);
  const delay = after.querySelector("select");
  const follow = () => { delay.disabled = !auto.checked; };
  auto.addEventListener("change", follow);
  follow();
  return el("form", { className: "panel-form", onsubmit: async (e) => {
    e.preventDefault();
    try {
      await ask({ do: "configure", id: s.id, settings: formValues(box), autoStop: { enabled: auto.checked, afterSecs: Number(delay.value) }, backupSecs: Number(backup.querySelector("select").value) });
      toast(s.state.state === "running" ? "Saved: the server restarts, world kept" : "Saved");
      again();
    } catch (err) { fail(err); }
  } }, box,
  el("div", { className: "fields running-rules" },
    el("label", { className: "check", htmlFor: "auto-stop" }, auto, el("span", { text: `Stop when nobody is on${gameStop.enabled ? "" : " (the game's default is off)"}` })),
    after, backup),
  el("button", { type: "submit", text: s.state.state === "running" ? "Save and restart" : "Save" }));
}

function chipSection(s, again) {
  const c = s.chips;
  const mem = el("select", { ariaLabel: "Memory to give" }, ...[1024, 2048, 4096].map((m) => el("option", { value: m, text: gb(m) })));
  return el("div", {},
    el("p", { text: `${gb(s.needs.memory_mib)} needed · ${gb(c.total.memory_mib)} chipped in${s.fits ? "" : " · short"}` }),
    c.list ? el("ul", { className: "plist" }, ...c.list.map((x) => el("li", {}, el("span", { text: x.name }), el("span", { className: "kind", text: gb(x.memory_mib) })))) : null,
    s.can.chipIn ? el("div", { className: "row" }, mem,
      el("button", { type: "button", text: "Chip in", onclick: () => ask({ do: "chipIn", id: s.id, memoryMib: Number(mem.value) }).then(again, fail) }),
      c.mine ? el("button", { type: "button", className: "quiet", text: "Take back mine", onclick: () => ask({ do: "takeBack", id: s.id }).then(again, fail) }) : null)
      : el("p", { className: "spec", text: "Members chip in; guests join." }));
}

function worldsSection(s, again) {
  return el("div", {},
    s.can.worlds ? el("div", { className: "row" }, el("button", { type: "button", text: "Back up now", onclick: () => ask({ do: "backUp", id: s.id }).then(again, fail) })) : null,
    el("h3", { text: "Backups" }),
    el("ul", { className: "plist" }, ...s.worlds.map((w) => el("li", {}, el("span", { text: w.label }), el("span", { className: "kind", text: w.when }),
      s.can.worlds ? el("button", { type: "button", className: "quiet", text: "Roll back to this", onclick: () => ask({ do: "rollBack", id: s.id, backup: w.id }).then(again, fail) }) : null))));
}

function modsSection(s, again) {
  const g = byId.get(s.game);
  if (!g?.mods) return el("p", { className: "spec", text: "This game takes no mods here." });
  const results = el("ul", { className: "plist" });
  const q = el("input", { type: "search", placeholder: `Search ${g.mods === "modrinth" ? "Modrinth" : g.mods === "thunderstore" ? "Thunderstore" : "mods"}`, ariaLabel: "Search mods" });
  q.addEventListener("keydown", async (e) => {
    if (e.key !== "Enter") return;
    try {
      const r = await ask({ do: "modSearch", id: s.id, q: q.value });
      results.replaceChildren(...r.map((m) => el("li", {}, el("span", { text: m.name }), el("span", { className: "kind", text: m.version }),
        el("button", { type: "button", className: "quiet", text: "Add", onclick: () => ask({ do: "modInstall", id: s.id, mod: m }).then(again, fail) }))));
    } catch (err) { fail(err); }
  });
  return el("div", {},
    s.can.mods ? el("label", { className: "gsearch-wrap" }, icon("search"), q) : null, results,
    el("h3", { text: s.can.mods ? "On this server" : "Install these to play" }),
    el("ul", { className: "plist" }, ...s.mods.map((m) => el("li", {}, el("span", { text: m.name }),
      s.can.mods ? el("button", { type: "button", className: "quiet", text: m.on ? "Turn off" : "Turn on", onclick: () => ask({ do: "modSwitch", id: s.id, name: m.name, on: !m.on }).then(again, fail) }) : el("span", { className: "kind", text: m.version ?? "" }),
      s.can.mods ? el("button", { type: "button", className: "quiet", text: "Remove", onclick: () => ask({ do: "modRemove", id: s.id, name: m.name }).then(again, fail) }) : null))),
    s.can.mods ? el("p", { className: "spec", text: "Or drop a mod file here, or paste its link." }) : null);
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

function serverPage(s, again, tab, pick) {
  const g = byId.get(s.game);
  const addr = `${s.address}:${s.port}`;
  const running = s.state.state === "running";
  const bodies = { players: playersSection, settings: settingsSection, chip: chipSection, worlds: worldsSection, mods: modsSection, console: consoleSection };
  const shown = SECTIONS.filter(([k]) => k !== "console" || s.can.console);
  const tabs = el("c-tabs", { tabs: shown.map(([key, label]) => ({ key, label })), active: tab });
  const body = el("div", { className: "gsection" }, bodies[tab](s, again));
  tabs.addEventListener("change", (e) => { body.firstChild?.stop?.(); pick(e.detail); body.replaceChildren(bodies[e.detail](s, again)); });
  return el("div", { className: "server-page" },
    el("button", { type: "button", className: "back quiet", onclick: () => go("games") }, icon("back"), "Games"),
    el("div", { className: "spanel" }, cover(g),
      el("div", { className: "body" },
        el("h2", { text: s.name }),
        el("p", { className: "desc" }, stateWord(s.state), ` · ${g?.name ?? s.game}${s.owner ? ` · ${s.owner}'s` : ""}`),
        s.state.why ? el("p", { className: "spec", text: `What went wrong: ${s.state.why}` }) : null,
        el("div", { className: "join" }, el("label", {}, el("span", { className: "lab", text: "Address" }), copyable(addr))),
        el("p", { className: "spec", text: `With the Commonty app's network on, ${g?.join ?? "paste the address where the game asks for a server."}` }),
        el("div", { className: "row" },
          s.can.startStop
            ? (running || s.state.state === "starting"
              ? el("button", { type: "button", className: "quiet", text: "Stop", onclick: () => ask({ do: "stop", id: s.id }).then(again, fail) })
              : el("button", { type: "button", text: "Start", onclick: () => ask({ do: "start", id: s.id }).then(again, fail) }))
            : (running ? null : el("button", { type: "button", text: "Join, and start it", onclick: () => ask({ do: "start", id: s.id }).then(again, fail) }))))),
    tabs, body);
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
    const draw = (s) => {
      if (!root.isConnected && root.childElementCount) return;
      root.querySelector(".gsection")?.firstChild?.stop?.();
      root.replaceChildren(serverPage(s, refresh, tab, pick));
    };
    const refresh = () => ask({ do: "server", id: p.id }).then((s) => { pages.set(p.id, s); draw(s); }).catch(fail);
    const known = pages.get(p.id) ?? (servers && [...servers.mine, ...servers.invited].find((x) => x.id === p.id));
    const ready = () => {
      if (known?.settings) draw(known);
      else if (known) root.replaceChildren(el("div", { className: "server-page" }, el("div", { className: "spanel" }, cover(byId.get(known.game)),
        el("div", { className: "body" }, el("h2", { text: known.name }), el("p", { className: "desc" }, stateWord(known.state))))));
      refresh();
    };
    if (library) ready(); else loadLibrary().then(ready);
    return root;
  },
  leave() { document.querySelector(".gsection")?.firstChild?.stop?.(); },
};
