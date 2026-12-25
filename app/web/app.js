// The window's page: which screen shows, and the calls to the app. Everything
// private comes from the app through its narrow commands; this page holds no
// key and talks to nothing else
"use strict";

import "./kit/logo.js";
import "./kit/button.js";
import "./kit/field.js";
import "./kit/steps.js";
import "./kit/notice.js";
import "./kit/codebox.js";
import "./kit/pin.js";
import "./kit/header.js";
import "./kit/tabs.js";
import "./kit/row.js";
import "./kit/badge.js";
import "./kit/toggle.js";
import "./kit/stage.js";
import { el } from "./kit/dom.js";
import * as signin from "./screens/signin/signin.js";
import * as home from "./screens/home.js";
import * as mail from "./screens/mail/mail.js";
import * as files from "./screens/files/files.js";
import * as buckets from "./screens/files/buckets.js";
import * as settings from "./screens/settings/settings.js";
import * as about from "./screens/settings/about.js";
import * as git from "./screens/git/inapp.js";
import * as games from "./screens/games/games.js";
import * as computerScreens from "./screens/computers/computers.js";
import * as imageScreens from "./screens/images/images.js";
import * as org from "./screens/settings/org.js";
import * as photosScreens from "./screens/photos/photos.js";
import * as moviesScreens from "./screens/movies/movies.js";
import * as projectsScreens from "./screens/projects/projects.js";
import * as musicScreens from "./screens/music/music.js";
import * as pagesScreens from "./screens/pages/pages.js";
import * as peopleScreens from "./screens/people/people.js";
import * as passwordsScreens from "./screens/passwords/passwords.js";
import { spaceList, currentSpace, loadSpaces, onSpaces, pickSpace } from "./space.js";
import { screenOn, onApps, settingsChanged, catalog, appOn } from "./apps.js";
import { install as installMontyW9 } from "./screens/monty-w9.js";
import { askCrash } from "./crash.js";
import { confirmPopup } from "./kit/popup.js";
import { within } from "./kit/within.js";
import * as monty from "./monty/monty.js";
import { cornerState } from "./kit/monty.js";

export function invoke(name, args) {
  const answer = window.__TAURI__.core.invoke(name, args);
  answer.catch((e) => { if (String(e) === "locked") foundLocked(); });
  return answer;
}
// the app locked by itself: the lock screen at the first answer that says so.
// Asked at most once a second, should the status say otherwise
let looked = 0;
function foundLocked() {
  if (!status?.unlocked || Date.now() - looked < 1000) return;
  looked = Date.now();
  refresh().catch(fail);
}
export const $ = (id) => document.getElementById(id);

// a secret field (a PIN, a password, the recovery key) read once, straight
// into the call it is for, and emptied at once: no page variable keeps it
export function take(id) { const v = $(id).value; $(id).value = ""; return v; }

// the app's last word on this device: set up, unlocked, the account
export let status = null;

// Each screen: { frame: "gate" | "locked" | "app", service, search,
// placeholder, sub (or sub(params)), render(params) -> element, leave(),
// back(), onSearch(text) for a search of its own }
const screens = {
  welcome: signin.welcome, typeCode: signin.typeCode, login: signin.login, approve: signin.approve, securityKey: signin.securityKey, recovery: signin.recovery,
  join: signin.join, pickName: signin.pickName, guestName: signin.guestName, recoveryShow: signin.recoveryShow, recoveryCheck: signin.recoveryCheck,
  locked: signin.locked, screenLock: signin.screenLock,
  home: home.home, search: home.search,
  mail: mail.mail, compose: mail.compose, addresses: mail.addresses,
  files: files.files, file: files.file, buckets: buckets.buckets,
  settings: settings.settings, devOn: settings.devOn, addDevice: settings.addDevice, addPasskey: settings.addPasskey,
  addKey: settings.addKey, password: settings.password, changePin: settings.changePin, addBox: settings.addBox,
  closeAccount: settings.closeAccount, closedAccount: settings.closedAccount,
  licences: settings.licences, replaceRecovery: settings.replaceRecovery, checkRecovery: settings.checkRecovery, askRecovery: settings.askRecovery, finishAskRecovery: settings.finishAskRecovery, cancelAskRecovery: settings.cancelAskRecovery, finishRecovery: settings.finishRecovery, decideRemoval: settings.decideRemoval, renewRecovery: settings.renewRecovery,
  whatsNew: about.whatsNew, bugReport: about.bugReport,
  git: git.git,
  games: games.games, gameServer: games.gameServer, guestServer: games.guestServer,
  ...computerScreens.screens,
  ...imageScreens.screens,
  ...org.screens,
  ...photosScreens.screens,
  ...moviesScreens.screens,
  ...projectsScreens.screens,
  ...musicScreens.screens,
  ...pagesScreens.screens,
  ...passwordsScreens.screens,
  ...peopleScreens.screens,
};

let current = null;

// the corner button: in every app once unlocked, never on the lock or sign-in screens
let corner = null;
function syncMonty() {
  if (status?.unlocked && !corner) {
    corner = monty.mount(invoke, () => cornerState({ app: current?.name ?? "", place: current?.name ?? "", title: current?.name ?? "", summary: "" }), () => catalog.filter((a) => !appOn(a.key)).map((a) => a.key));
  } else if (!status?.unlocked && corner) {
    corner.unmount();
    corner = null;
  }
}

// show a screen; `params` are its own. An app turned off (Settings, Apps)
// shows Home instead
export function go(name, params = {}) {
  let screen = screens[name];
  if (!screen) throw new Error(`no screen ${name}`);
  if (screen.frame === "app" && !screenOn(screen.service)) {
    [name, params, screen] = ["home", {}, screens.home];
  }
  current?.screen.leave?.();
  current = { name, screen, params };
  document.body.className = `frame-${screen.frame}`;
  const header = $("header");
  header.hidden = screen.frame !== "app";
  if (screen.frame === "app") {
    const sub = typeof screen.sub === "function" ? screen.sub(params) : screen.sub;
    const space = spaceBar(screen);
    header.update({ service: screen.service ?? "Commonty", search: screen.search !== false && !status?.guest,
      placeholder: screen.placeholder ?? "",
      name: status?.username ?? "", sub: Boolean(sub), query: params.query ?? "", spaces: space, friends: asks });
  }
  renderBanner();
  renderOffline();
  const view = $("view");
  view.replaceChildren(screen.render(params));
  view.scrollTop = 0;
  const first = view.querySelector("[autofocus]");
  first?.focus();
  if (screen.frame === "app") askCrash(invoke, status, toast);
}

export function here() { return current?.name; }

// whether this build has a screen (an app's, for Home)
export function hasScreen(name) { return Boolean(screens[name]); }

// Monty's `go` to Settings, Devices, Backups, Network, Computers, Games and Home
installMontyW9(go, hasScreen);

// the header's space switcher: on every screen, once the person is in an
// organisation (space.js; docs/design/app.md, Spaces)
function spaceBar(screen) {
  const list = spaceList();
  // Settings and Friends are the person's own, outside spaces
  if (list.length < 2 || screen.service === "Settings" || screen.service === "Friends") return null;
  return { list, current: currentSpace()?.id ?? null };
}

// the spaces read: a screen that shows one space's things is drawn again in it
const scoped = ["home", "search", "files", "file", "git", "movies", "pages"];
onSpaces(() => {
  if (current?.screen.frame !== "app") return;
  if (scoped.includes(current.name)) go(current.name, current.params);
  else header.update({ spaces: spaceBar(current.screen) });
});

// asks to be friends that wait (docs/design/people.md), for the header; null
// for who has no Friends: a guest, or no account
let asks = null;
export function friendsWait(n) {
  if (n === asks) return;
  asks = n;
  if (current?.screen.frame === "app") header.update({ friends: asks });
}
async function countFriends() {
  if (!status?.unlocked || !status.account || status.account.closed || status.guest) { friendsWait(null); return; }
  if (asks === null) friendsWait(0);
  try {
    const { count } = await invoke("people", { action: { do: "count" } });
    if (status?.unlocked) friendsWait(count);
  } catch { /* locked meanwhile: read again at the next unlock */ }
}

// an app turned on or off, here or on another device: what shows it is drawn
// again; a screen of one turned off goes Home
onApps(() => {
  if (current?.screen.frame !== "app") return;
  if (["home", "search"].includes(current.name) || !screenOn(current.screen.service)) go(current.name, current.params);
});

// where the device's state says the person must be
function settle() {
  const s = status;
  const at = current?.screen.frame;
  // every app's page starts empty where no one is let in: Photos' picture
  // addresses show nothing now
  const forget = () => {
    [photosScreens, moviesScreens, musicScreens, projectsScreens, passwordsScreens, games].forEach((p) => p.forgetSession());
    // Pages hands over what it holds, and empties its own
    window.dispatchEvent(new CustomEvent("commonty-locked"));
  };
  // no key can be made or opened without one
  if (s.needsLock) {
    forget();
    if (current?.name !== "screenLock") go("screenLock");
    return;
  }
  if (!s.setUp) {
    // no account here now
    forget();
    if (at === "gate") return;
    if (s.joining) go("approve");
    else if (s.holding) go("pickName", { name: s.holding.name });
    else go(s.canScan ? "welcome" : "login");
  } else if (!s.unlocked) {
    // signing in another way to set this device up again
    if (at === "gate" && current.params?.again) return;
    if (s.joining && current?.name === "approve") return;
    forget();
    if (current?.name !== "locked") go("locked");
  } else if (s.account?.closed) {
    // a closed account restores or downloads, nothing else
    if (current?.name !== "closedAccount") go("closedAccount");
  } else if (at !== "app" || current?.name === "closedAccount") {
    go("home");
  }
}

// Settings writes (Apps, Home's order, the space, an organisation's apps):
// one at a time, in the order made, since the app answers its commands on
// threads of their own and two sent together may land the other way round
// (a drag's last order under an earlier one). A status read that overlaps a
// write may carry the settings from before it, so its answer is read again
// once no write is under way
let writeGen = 0;
const writing = new Set();
let lastWrite = Promise.resolve();
export function settingsWrite(call) {
  writeGen++;
  const p = lastWrite.then(call);
  lastWrite = p.catch(() => {});
  writing.add(p);
  return p.finally(() => { writing.delete(p); writeGen++; });
}

async function readStatus() {
  for (;;) {
    while (writing.size) await Promise.allSettled([...writing]);
    const gen = writeGen;
    const s = await invoke("status");
    if (gen === writeGen) return s;
  }
}

export async function refresh() {
  const read = await readStatus();
  const before = { apps: status?.settings?.apps, order: status?.settings?.homeOrder };
  const account = status?.unlocked ? JSON.stringify(status.account ?? null) : null;
  status = read;
  settingsChanged(before, { apps: status.settings?.apps, order: status.settings?.homeOrder });
  if (status.unlocked) loadSpaces();
  syncMonty();
  settle();
  countFriends();
  renderBanner();
  offline = Boolean(status.offline);
  clockWrong = Boolean(status.clockWrong);
  renderOffline();
  if (account !== null && status.unlocked) accountRead(account);
  if (current?.screen.frame === "app") askCrash(invoke, status, toast);
  return status;
}

// the account read otherwise than before (learnt behind an unlock, or changed
// on another device): Home draws it, and Settings when its tabs come with it,
// never over a form being filled
function accountRead(was) {
  if (JSON.stringify(status.account ?? null) === was) return;
  const came = (was === "null") !== !status.account;
  if (current?.name === "home" || (came && current?.name === "settings")) go(current.name, current.params);
}

// the users service answered after an unlock it had not
window.addEventListener("commonty-account", () => { refresh().catch(fail); });

// a service does not answer: the app says when, and when it is back
let offline = false;
// a wrong clock says more than "offline": nothing else mends it
let clockWrong = false;
function renderOffline() {
  const b = $("offline");
  b.hidden = !(offline || clockWrong) || current?.screen.frame !== "app";
  if (b.hidden) return;
  if (clockWrong) {
    b.replaceChildren(el("span", { text: "This device's clock is wrong, so your boxes turn it away. Set the date and time." }));
    return;
  }
  if (b.querySelector("c-button")) return;
  const again = el("c-button", { label: "Try now", variant: "quiet", size: "tiny" });
  again.onclick = async () => {
    again.disabled = true;
    try { offline = (await invoke("try_now")).offline; }
    catch (e) { fail(e); }
    finally { again.disabled = false; }
    renderOffline();
  };
  b.replaceChildren(el("span", { text: "Offline. Showing what this device has; new mail arrives when you reconnect." }), again);
}
// The live change feed (docs/design/feed.md): the app synced what another
// device or a box changed and names the services. A screen of one of them
// reads it again, where it was, unless the person is typing in it; a screen
// with its own `changed` decides for itself
window.addEventListener("commonty-changed", (e) => {
  const services = e.detail?.services ?? [];
  if (services.includes("bell")) window.dispatchEvent(new CustomEvent("commonty-bell"));
  if (services.includes("people")) countFriends();
  if (!current || current.screen.frame !== "app") return;
  if (current.screen.changed) return current.screen.changed(services);
  const mine = String(current.screen.service ?? "").toLowerCase();
  const name = mine === "commonty" ? "home" : mine;
  if (!services.includes(name)) return;
  const typing = document.activeElement?.matches?.("input, textarea, [contenteditable]");
  if (typing) return;
  const view = $("view");
  const at = view.scrollTop;
  go(current.name, current.params);
  view.scrollTop = at;
});
window.addEventListener("commonty-reach", (e) => {
  offline = Boolean(e.detail?.offline);
  renderOffline();
});

// A program on this computer asks (docs/design/agent.md): one question at
// a time over whatever shows, Allow or Deny. The app says when there is one,
// when the lock changes, and when its list changes
let asked = null;
async function agentChanged() {
  let st = null;
  try { st = await invoke("agent", { action: { do: "state" } }); } catch { /* not unlocked */ }
  const q = st?.question ?? null;
  if (q?.id !== asked?.id) renderAsk(q);
}
// Read, or read and add; the whole library, or only the albums ticked
function photoScope(albums) {
  const choice = (name, options) => el("div", { className: "ask-choice", role: "radiogroup" },
    ...options.map(([value, label], i) => el("label", {}, el("input", { type: "radio", name, value, checked: i === 0 }), el("span", { text: label }))));
  const how = choice("photos-how", [["read", "Read"], ["write", "Read and add"]]);
  const where = choice("photos-where", [["all", "Whole library"], ["albums", "These albums"]]);
  const list = el("div", { className: "ask-albums", hidden: true },
    ...albums.map((a) => el("label", {}, el("input", { type: "checkbox", value: a.id }), el("span", { text: `${a.name} (${a.count})` }))));
  where.addEventListener("change", () => { list.hidden = where.querySelector("input:checked").value !== "albums"; });
  if (!albums.length) where.querySelector("input[value=albums]").disabled = true;
  const node = el("div", { className: "ask-scope" }, how, where, list);
  return {
    node,
    value() {
      const write = how.querySelector("input:checked").value === "write";
      if (where.querySelector("input:checked").value === "all") return { write };
      const picked = [...list.querySelectorAll("input:checked")].map((x) => x.value);
      if (!picked.length) { toast("Tick the albums it may use", "error"); return null; }
      return { write, albums: picked };
    },
  };
}
function renderAsk(q) {
  asked = q;
  $("agent-ask")?.remove();
  if (!q) return;
  // Photos: how much the program may do, chosen here (photos.md, Programs and services)
  const scope = q.photos ? photoScope(q.albums ?? []) : null;
  // its level from here on (docs/design/cli.md, Levels)
  const level = q.level ? el("select", { className: "ask-level", ariaLabel: "From now on" },
    ...[["default", "Allow, ask before risky steps"], ["read", "Allow reads only"], ["all", "Allow everything"], ["ask", "Ask every time"]]
      .map(([value, text]) => el("option", { value, text }))) : null;
  const answer = async (allow) => {
    const chosen = allow && scope ? scope.value() : null;
    if (allow && scope && !chosen) return;
    const lv = allow && level ? { level: level.value } : {};
    try { await invoke("agent", { action: { do: "answer", id: q.id, allow, ...(chosen ?? {}), ...lv } }); }
    catch (e) { fail(e); }
  };
  const box = el("div", { id: "agent-ask", className: "agent-ask", role: "alertdialog", ariaLabel: q.words },
    el("div", { className: "agent-card" },
      el("p", { className: "words", text: q.words }),
      el("p", { className: "path", text: q.path }),
      scope?.node,
      level ? el("label", { className: "ask-level-row" }, el("span", { text: "From now on" }), level) : null,
      el("div", { className: "buttons" },
        el("c-button", { label: "Deny", variant: "secondary", onclick: () => answer(false) }),
        el("c-button", { label: "Allow", className: "allow", disabled: true, onclick: () => answer(true) }))));
  document.body.append(box);
  // a click meant for something else is never an Allow
  setTimeout(() => { const a = box.querySelector("c-button.allow"); if (a) a.disabled = false; }, 1000);
}
window.addEventListener("commonty-agent", () => { refresh().then(agentChanged).catch(fail); });

// an update waits: the app restarts into it once locked
function renderBanner() {
  const b = $("banner");
  const ready = status?.updateReady;
  // the users service showed two histories (accounts.md, Names: copies)
  const forked = status?.usersForked;
  b.hidden = !(ready || forked) || current?.screen.frame !== "app";
  b.classList.toggle("offline", Boolean(forked));
  if (forked) {
    b.replaceChildren(el("span", { text: "The users service showed two different histories. Account changes are stopped; tell your fleet's admins." }));
  } else if (ready) {
    b.replaceChildren(el("span", { text: `Commonty ${ready} is ready` }),
      el("c-button", { label: "Lock to update", size: "tiny", onclick: lock }));
  }
}

// locking, closing or quitting while Pages holds something no page took: only
// on the person's yes (the app asks the same way, leaving.rs)
function askLeaving(what, go) {
  let gone = false;
  const word = { lock: "lock", close: "close", quit: "quit" }[what];
  confirmPopup({ title: "Something you typed is not saved",
    text: `Pages could not save it on this device. If you ${word} now, it is gone.`,
    yes: word[0].toUpperCase() + word.slice(1),
    onyes: async () => { gone = true; try { await go(); } catch (e) { gone = false; fail(e); throw e; } },
    onclose: () => { if (!gone) invoke("leave", { holds: pagesScreens.holds() }).catch(fail); } });
}
// what was typed is with the app, or 2 s have passed: a lock never hangs on it
const sent = () => within(pagesScreens.sendNow(), 2000).catch(() => {});
// closing, quitting or locking from outside the window waits for this
window.addEventListener("commonty-ending", async () => {
  await sent();
  invoke("leave", { holds: pagesScreens.holds(), go: "sent" }).catch(fail);
});
async function lockNow() {
  await invoke("lock");
  await refresh();
}
export async function lock() {
  await sent();
  if (pagesScreens.holds()) askLeaving("lock", lockNow);
  else await lockNow();
}
window.addEventListener("commonty-leaving", ({ detail }) =>
  askLeaving(detail, detail === "lock" ? lockNow : () => invoke("leave", { holds: false, go: detail })));

let toastTimer = 0;
// a short word after an action, or what went wrong
export function toast(text, tone = "") {
  const t = $("toast");
  t.className = tone;
  t.replaceChildren(el("span", { className: `icon i-${tone === "error" ? "warn" : "check"}`, ariaHidden: "true" }), el("span", { text }));
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { t.hidden = true; }, tone === "error" ? 8000 : tone === "long" ? 12000 : 4000);
}

export function fail(e) { toast(String(e), "error"); }

// sizes and times as people read them
export function size(n) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1000 && i < units.length - 1) { n /= 1000; i++; }
  return `${i ? n.toFixed(1) : n} ${units[i]}`;
}

export function when(secs, withTime = true) {
  const d = new Date(secs * 1000);
  const now = new Date();
  const day = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((day(now) - day(d)) / 86400000);
  if (days === 0) return withTime ? d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }) : "Today";
  if (days === 1) return "Yesterday";
  if (days > 1 && days < 7) return d.toLocaleDateString([], { weekday: "short" });
  if (d.getFullYear() === now.getFullYear()) return d.toLocaleDateString([], { month: "short", day: "numeric" });
  return d.toLocaleDateString([], { year: "numeric", month: "short", day: "numeric" });
}

export function isToday(secs) {
  return new Date(secs * 1000).toDateString() === new Date().toDateString();
}

// a middle click on a link would open a window of its own: the app has one
window.addEventListener("auxclick", (e) => { if (e.target.closest?.("a[href]")) e.preventDefault(); });

// the header's own wishes
const header = $("header");
// on a phone a screen deeper in shows a back arrow there instead
export const phone = matchMedia("(max-width: 720px)");
header.addEventListener("home", () => {
  if (phone.matches && current?.screen.back?.()) return;
  go("home");
});
header.addEventListener("search", (e) => {
  if (current?.screen.onSearch) current.screen.onSearch(e.detail);
  else go("search", { query: e.detail });
});
header.addEventListener("friends", () => go("friends"));
header.addEventListener("settings", () => go("settings"));
header.addEventListener("space", async (e) => {
  await pickSpace(e.detail);
  go("home");
});
header.addEventListener("lock", lock);

// what the person does keeps the app unlocked, at most once a minute
let lastActivity = 0;
for (const kind of ["pointerdown", "keydown", "wheel", "touchstart"]) {
  window.addEventListener(kind, () => {
    const now = Date.now();
    if (status?.unlocked && now - lastActivity > 60000) {
      lastActivity = now;
      invoke("activity");
    }
  }, { passive: true });
}

// F11: the whole window fills the screen; the engine takes the window with it
window.addEventListener("keydown", (e) => {
  if (e.key !== "F11") return;
  e.preventDefault();
  const done = document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen();
  done?.catch(() => {});
});

// the app locks by itself when idle or the computer locks: notice it
setInterval(async () => {
  const was = status?.unlocked;
  const now = await readStatus();
  if (now.unlocked !== was || now.updateReady !== status?.updateReady || Boolean(now.offline) !== offline
    || Boolean(now.clockWrong) !== clockWrong
    || Boolean(now.account) !== Boolean(status?.account)
    || JSON.stringify(now.settings?.apps ?? {}) !== JSON.stringify(status?.settings?.apps ?? {})
    || JSON.stringify(now.settings?.homeOrder ?? {}) !== JSON.stringify(status?.settings?.homeOrder ?? {})) await refresh();
}, 15000);

// the app opened by a signed-in device's code (a camera app read it): a new
// device goes straight on with it
async function openedByCode() {
  let code = null;
  try { code = await invoke("opened_code"); } catch { return; }
  if (!code || !status) return;
  if (status.setUp) { toast("This device is already signed in. Use that code on a new device.", "long"); return; }
  try { await signin.addThis(code, null, false); }
  catch (e) { go("typeCode"); fail(e); }
}
document.addEventListener("visibilitychange", () => { if (!document.hidden) openedByCode(); });

refresh().then(agentChanged).then(openedByCode).catch(fail);
