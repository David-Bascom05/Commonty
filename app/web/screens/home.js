// Home: a greeting, the one search (screens/search.js), and the apps
"use strict";

import { el, icon } from "../kit/dom.js";
import { invoke, status, go, fail, hasScreen, asks } from "../app.js";
import { inOrg, hasService, spaceList } from "../space.js";
import { built, appOn, catalog, inHomeOrder, setHomeOrder, friendsTile, SPACE_APPS } from "../apps.js";
import { arrange } from "../kit/arrange.js";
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
      onkeydown: (e) => { if (e.key === "Enter" && query.value.trim()) { clearTimeout(first); go("search", { query: query.value.trim(), entered: true }); } } });
    // the results come as one types: the first letter goes on in the header's
    // field. Not in the middle of a character put together of several keys
    let first = 0;
    const typed = (e) => { clearTimeout(first); if (!e.isComposing && query.value.trim()) first = setTimeout(() => { if (!query.isConnected) return; go("search", { query: query.value }); document.getElementById("header").type(); }, 0); };
    query.addEventListener("input", typed);
    query.addEventListener("compositionend", typed);
    const count = el("span", { className: "count", hidden: true });
    const app = (key, name, label, tile, to, ...extra) => {
      const b = el("button", { type: "button", className: "app", onclick: () => go(to), ariaKeyShortcuts: "Alt+ArrowLeft Alt+ArrowRight" },
        el("span", { className: `tile ${tile}` }, icon(name), ...extra), el("span", { text: label }));
      b.dataset.key = key;
      b.dataset.name = label;
      return b;
    };
    // the apps turned on (Settings, Apps) that this space has: Files, Git,
    // Movies, Music and Photos are a space's services, where the person has them, and its pages are
    // among its files; every other
    // app is the person's own and has nothing in an organisation's space
    const own = ["mail", "games", "computers", "music", "passwords", "translate"];
    const shown = inHomeOrder(built().filter((a) => hasScreen(a.screen) && appOn(a.key)
      && (SPACE_APPS.includes(a.key) ? hasService(a.key) && (org || status.account || !own.includes(a.key)) : org && a.key === "pages" ? hasService("files") : !org && (status.account || !own.includes(a.key)))));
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
    // an organisation somebody added this person to waits for their own yes
    const added = !warn && !askNote ? spaceList().find((s) => s.asked) : null;
    const addedNote = added
      ? el("div", { className: "home-check" }, el("c-notice", { text: `You were added to ${added.title}. It waits for your answer.` }),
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
    rows = new ResizeObserver(() => evenRows(apps));
    // told by a line as wide as the page, whose size the rows never change
    const across = el("div", { className: "home-across" });
    drawn.append(across);
    rows.observe(across);
    return drawn;
  },
};
