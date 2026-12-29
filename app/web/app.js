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
import * as nasScreens from "./screens/nas/nas.js";
import * as imageScreens from "./screens/images/images.js";
import * as org from "./screens/settings/org.js";
import { tellNetworkStays } from "./screens/settings/network-stays.js";
import * as photosScreens from "./screens/photos/photos.js";
import * as moviesScreens from "./screens/movies/movies.js";
import * as projectsScreens from "./screens/projects/projects.js";
import * as musicScreens from "./screens/music/music.js";
import * as dictationScreens from "./screens/dictation/dictation.js";
import { talkButton } from "./screens/dictation/talk.js";
import * as aiScreens from "./screens/ai/ai.js";
import * as pagesScreens from "./screens/pages/pages.js";
import * as peopleScreens from "./screens/people/people.js";
import * as filesStore from "./screens/files/store.js";
import * as passwordsScreens from "./screens/passwords/passwords.js";
import * as backupScreens from "./screens/backups/backups.js";
import * as mailSettingsScreens from "./screens/mail/settings.js";
import * as dictationSettingsScreens from "./screens/dictation/settings.js";
import * as translateScreens from "./screens/translate/translate.js";
import * as moviesSettingsScreens from "./screens/movies/settings.js";
import * as musicSettingsScreens from "./screens/music/settings.js";
import * as pagesSettingsScreens from "./screens/pages/settings.js";
import * as translateSettingsScreens from "./screens/translate/settings.js";
import { spaceList, currentSpace, loadSpaces, onSpaces, pickSpace } from "./space.js";
import { screenOn, onApps, settingsChanged, catalog, appOn } from "./apps.js";
import { install as installMontyW9 } from "./screens/monty-w9.js";
import { install as installMonty, can } from "./monty/places.js";
import { askCrash } from "./crash.js";
import { confirmPopup, onlyWhile, popup } from "./kit/popup.js";
import { failure, failures, forget as forgetErrors, keep, keepWhile, past, places, recent, tells } from "./kit/failure.js";
import { hold, holdsAny } from "./leaving.js";
import { reminders } from "./reminders.js";
import { within } from "./kit/within.js";
import * as docsScreens from "./screens/docs/stub.js";
import * as monty from "./monty/monty.js";
import { opens } from "./monty/corner.js";
import { cornerState } from "./kit/monty.js";

// An answer that is an error is a failure (kit/failure.js): what was asked,
// by the names of its fields and never what was in them, and from where. Each
// is among the recent errors, also one its screen has nothing to say about
export function invoke(name, args) { return ask(name, args, pressed(name, args)); }
function ask(name, args, tried) {
  const from = new Error(), mine = locks;
  return window.__TAURI__.core.invoke(name, args).catch((e) => {
    if (String(e) === "locked") foundLocked();
    // asked before a lock and answered after it: it may name what is locked now
    if (mine !== locks) throw failure("locked");
    const { action } = args ?? {}, act = typeof action?.do === "string" ? ` ${action.do}` : "";
    const f = failure(e, { action: { name: name + act, fields: Object.keys(action ?? args ?? {}).filter((k) => k !== "do") }, stack: places(from.stack).slice(2), tried });
    if (isOpen() && f.text !== "locked") keep(f);
    throw f;
  });
}
// What a person did that asked this, looked at while it is being told of:
// what Try again does. A button that goes with something typed is pressed
// again, so that is read as it is now and what follows happens too; else the
// same thing is asked again, of what was picked then and not of what is now
const DOES = ["click", "submit", "change", "keydown", "drop", "pick", "sort", "go"];
function pressed(name, args) {
  const e = window.event;
  if (!e || !DOES.includes(e.type)) return undefined;
  const on = current, tried = { on };
  if (e.type === "click") tried.button = e.target.closest?.("button, a, [role=button]");
  // Enter in a field, or a form sent
  if (e.type === "submit") tried.form = e.target;
  if (e.type === "keydown" && e.key === "Enter" && e.target.matches?.("input, textarea")) tried.enter = e.target;
  // nothing a sign-in was given is held
  if (isOpen()) tried.same = () => ask(name, args, tried).then(() => { if (current === on) reread(); }, fail);
  return tried;
}
// something typed, that a page drawn again would lose
const typed = () => Boolean(document.querySelector(".c-veil, #view [contenteditable]"))
  || [...document.querySelectorAll("#view input, #view textarea")].some((i) => !["checkbox", "radio", "search", "range"].includes(i.type) && i.value !== i.defaultValue);
function reread() {
  if (typed()) return;
  const at = $("view").scrollTop;
  go(current.name, current.params);
  $("view").scrollTop = at;
}
function again(f, inPage) {
  const t = f.tried;
  // a page that did not load
  if (!t) return inPage && current?.screen.frame === "app" && !typed() ? reread : null;
  if (t.on !== current) return null;
  const { button, form, enter, same } = t;
  const there = () => (!same || typed()) && [button, form, enter].find((x) => x?.isConnected && !x.disabled);
  if (!same && !there()) return null;
  return () => {
    const x = there();
    if (!x) same?.();
    else if (x === button) x.click();
    else if (x === form) x.requestSubmit();
    else x.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
  };
}
// someone is let in: signed in, unlocked, and the device has its screen lock
export const isOpen = () => Boolean(status?.unlocked && status.setUp && !status.needsLock);
// a dialog is the person's: what comes late opens none over the lock screen
onlyWhile(isOpen);
// nor is an error kept there, whoever shows it and however late
keepWhile(isOpen);
// what an error says of the app, and its text without what a person wrote:
// from the app itself, which answers once unlocked
let build = {};
async function explain(text) {
  if (!status?.unlocked) return {};
  const { app, ...words } = await window.__TAURI__.core.invoke("explain", { text });
  build = app;
  return words;
}
// what nothing on the page caught is looked at again there too
window.addEventListener("unhandledrejection", (e) => { if (isOpen() && String(e.reason) !== "locked") keep(failure(e.reason)); });
window.addEventListener("error", (e) => { if (isOpen() && e.error) keep(failure(e.error)); });
tells(() => ({ version: status?.version, system: navigator.platform, ...build, screen: current?.name }), explain, again);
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
// placeholder, monty (the search's mark for Monty), sub (or sub(params)), render(params) -> element, leave(),
// back(), onSearch(text) for a search of its own, unsaved() while it has changes
// not saved: the person is asked before it is left }
const screens = {
  welcome: signin.welcome, typeCode: signin.typeCode, login: signin.login, approve: signin.approve, securityKey: signin.securityKey, recovery: signin.recovery,
  join: signin.join, pickName: signin.pickName, guestName: signin.guestName, recoveryShow: signin.recoveryShow, recoveryCheck: signin.recoveryCheck,
  locked: signin.locked, screenLock: signin.screenLock,
  home: home.home, search: home.search,
  mail: mail.mail, compose: mail.compose,
  files: files.files, file: files.file, filesSettings: files.filesSettings, buckets: buckets.buckets,
  settings: settings.settings, devOn: settings.devOn, addDevice: settings.addDevice, addPasskey: settings.addPasskey,
  addKey: settings.addKey, password: settings.password, changePin: settings.changePin, tvChange: settings.tvChange, addBox: settings.addBox,
  closeAccount: settings.closeAccount, closedAccount: settings.closedAccount,
  licences: settings.licences, replaceRecovery: settings.replaceRecovery, checkRecovery: settings.checkRecovery, testRecovery: settings.testRecovery, askRecovery: settings.askRecovery, finishAskRecovery: settings.finishAskRecovery, cancelAskRecovery: settings.cancelAskRecovery, finishRecovery: settings.finishRecovery, decideRemoval: settings.decideRemoval, renewRecovery: settings.renewRecovery,
  whatsNew: about.whatsNew, bugReport: about.bugReport,
  git: git.git,
  games: games.games, gameServer: games.gameServer, guestServer: games.guestServer,
  ...computerScreens.screens,
  ...imageScreens.screens,
  ...nasScreens.screens,
  ...org.screens,
  ...photosScreens.screens,
  ...moviesScreens.screens,
  ...projectsScreens.screens,
  ...musicScreens.screens,
  ...dictationScreens.screens,
  ...aiScreens.screens,
  ...pagesScreens.screens,
  ...passwordsScreens.screens,
  ...backupScreens.screens,
  ...translateScreens.screens,
  ...peopleScreens.screens,
  docs: docsScreens.docs,
  // an app's own settings page (screens/appsettings.js): no tab of Commonty's Settings
  ...mailSettingsScreens.screens,
  ...dictationSettingsScreens.screens,
  ...moviesSettingsScreens.screens,
  ...musicSettingsScreens.screens,
  ...pagesSettingsScreens.screens,
  ...translateSettingsScreens.screens,
};

let current = null;

// the corner button: in every app once unlocked, never on the lock or sign-in screens
let corner = null;
function syncMonty() {
  if (isOpen() && !corner) {
    corner = monty.mount(invoke, () => cornerState({ app: current?.name ?? "", place: current?.name ?? "", title: catalog.find((a) => a.screen === current?.name)?.name ?? current?.name ?? "", summary: "" }), () => catalog.filter((a) => !appOn(a.key)).map((a) => a.key), () => can(hasScreen),
      () => current?.screen?.service ?? "", {
        // who else can answer as him, asked for only when one did not
        others: async (failed) => { const m = await import("./screens/ai/state.js"); await m.loadState(); return m.others(await m.answerers(), failed); },
        use: async (o) => { const m = await import("./screens/ai/state.js"); await m.setMonty(m.montyPin(o.value)); },
      }, () => ({ on: (s) => hasScreen(s) && screenOn(screens[s].service), inSpace: Boolean(currentSpace()?.id), readOnly: Boolean(status?.gitReadOnly) }), talkButton);
  } else if (!isOpen() && corner) {
    corner.unmount();
    corner = null;
  }
}

// show a screen; `params` are its own. An app turned off (Settings, Apps)
// shows Home instead
export function go(name, params = {}, sure = false) {
  let screen = screens[name];
  if (!screen) throw new Error(`no screen ${name}`);
  if (screen.frame === "app" && !screenOn(screen.service)) {
    [name, params, screen] = ["home", {}, screens.home];
  }
  // a screen with something not saved asks first; a lock waits for nothing
  if (status?.unlocked && current?.screen.asks?.(() => go(name, params))) return;
  if (!sure && screen.frame === "app" && current?.screen.unsaved?.()) {
    confirmPopup({ title: "Discard your changes?", text: "You changed something here and have not saved it.", yes: "Discard",
      onyes: async () => { current?.screen.discard?.(); go(name, params, true); } });
    return;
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
      placeholder: screen.placeholder ?? "", monty: screen.monty ?? "",
      name: status?.username ?? "", sub: Boolean(sub), query: params.query ?? "", spaces: space, friends: asks,
      lockLabel: lockSays = lockWords(),
      appSettings: screen.settings ? `${screen.service} settings` : "" });
  } else if (header.monty) header.monty = "";
  renderBanner();
  renderOffline();
  const view = $("view");
  opens(screen.service ?? name);
  nowOn(screen.frame === "app" ? name : "");
  view.replaceChildren(screen.render(params));
  view.scrollTop = 0;
  const first = view.querySelector("[autofocus]");
  first?.focus();
  if (screen.frame === "app") askCrash(invoke, status, toast);
  import("./kit/late.js");
}

export function here() { return current?.name; }

// Notifications (docs/design/notifications.md): the app looked at says
// nothing over itself, and a press of one opens what it is about, after the
// unlock when the app was locked
let on = "";
function nowOn(name) {
  if (!status?.unlocked || name === on) return;
  on = name;
  invoke("notices", { action: { do: "screen", app: name, ahead: -new Date().getTimezoneOffset() } }).catch(() => { on = ""; }); // said again at the next page; until then a note shows over its own
}
async function openNote() {
  if (!status?.unlocked) return;
  let n;
  // locked in between: it is asked again at the unlock
  try { n = await invoke("notices", { action: { do: "pressed" } }); } catch { return; }
  if (n && status?.unlocked && screens[n.app]) go(n.app, n.place ?? {});
}
window.addEventListener("commonty-note", openNote);
// a text was taken from another app by Dictation's command shortcut
window.addEventListener("commonty-selected", () => { if (status?.unlocked) go("dictationSelected"); });
// a phone's list of them drawn over the app and one pressed there
window.addEventListener("focus", openNote);

// whether this build has a screen (an app's, for Home)
export function hasScreen(name) { return Boolean(screens[name]); }

// Monty's `go` to Settings, Devices, Backups, Network, Computers, Games and Home
installMontyW9(go, hasScreen);
// and to the other apps' places
installMonty(go, hasScreen);

// the header's space switcher: on every screen, once the person is in an
// organisation (space.js; docs/design/app.md, Spaces)
function spaceBar(screen) {
  const list = spaceList();
  // Settings, Friends and Backups are the person's own, outside spaces
  if (list.length < 2 || ["Settings", "Friends", "Docs", "Backups"].includes(screen.service)) return null;
  return { list, current: currentSpace()?.id ?? null };
}

// the spaces read: a screen that shows one space's things is drawn again in it
const scoped = ["home", "search", "files", "file", "git", "movies", "music", "pages"];
onSpaces(() => {
  if (current?.screen.frame !== "app") return;
  if (scoped.includes(current.name)) go(current.name, current.params);
  else header.update({ spaces: spaceBar(current.screen) });
});

// asks to be friends that wait (docs/design/people.md), for the header; null
// for who has no Friends: a guest, no account, or before the boxes and the
// users service can take an ask
export let asks = null;
export function friendsWait(n) {
  if (n === asks) return;
  asks = n;
  window.dispatchEvent(new CustomEvent("commonty-friends"));
  if (current?.screen.frame === "app") header.update({ friends: asks });
}
async function countFriends() {
  if (!status?.unlocked || !status.account || status.account.closed || status.guest) { friendsWait(null); return; }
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

// the menu's Lock says what it leaves on (docs/design/network-locked.md)
let lockSays = "";
const lockWords = () => (status?.networkStays ? "Lock. Your private network stays on." : "Lock");

// where the device's state says the person must be
let opened = false; // since what was said was last cleared
function settle() {
  const s = status;
  const at = current?.screen.frame;
  // every app's page starts empty where no one is let in: Photos' picture
  // addresses show nothing now
  const forget = () => {
    [photosScreens, moviesScreens, musicScreens, projectsScreens, passwordsScreens, aiScreens, games, computerScreens, backupScreens].forEach((p) => p.forgetSession());
    // Pages hands over what it holds, and empties its own
    window.dispatchEvent(new CustomEvent("commonty-locked"));
    // what went wrong may name what is locked now. Once: what the lock and the
    // sign-in screens say themselves stands through the next status
    if (opened) { clear(); forgetErrors(); }
    opened = false;
  };
  if (s.unlocked && s.setUp && !s.needsLock && !opened) {
    opened = true;
    window.dispatchEvent(new CustomEvent("commonty-opened"));
  }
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

// the network came up, or ended, on the page that is there
function networkSays() {
  if (!isOpen() || current?.screen.frame !== "app") return;
  if (lockSays !== lockWords()) header.update({ lockLabel: lockSays = lockWords() });
  tellNetworkStays();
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

let wayAgain = 0;
export async function refresh() {
  const read = await readStatus();
  const before = { apps: status?.settings?.apps, order: status?.settings?.homeOrder };
  const account = status?.unlocked ? JSON.stringify(status.account ?? null) : null, opened = !status?.unlocked && read.unlocked;
  status = read;
  // a lock that came by itself cannot ask: what was typed and not saved in Passwords is gone with it
  if (!status.unlocked) { passwordsScreens.drop(); on = ""; }
  settingsChanged(before, { apps: status.settings?.apps, order: status.settings?.homeOrder });
  if (status.unlocked) loadSpaces();
  syncMonty();
  settle();
  networkSays();
  countFriends();
  renderBanner();
  // whether it goes is asked again while it is on
  clearTimeout(wayAgain);
  if (status.wayOut != null) wayAgain = setTimeout(() => refresh().catch(() => {}), 5000);
  offline = Boolean(status.offline);
  clockWrong = Boolean(status.clockWrong);
  renderOffline();
  if (account !== null && status.unlocked) accountRead(account);
  if (current?.screen.frame === "app") openedByNote();
  if (current?.screen.frame === "app") askCrash(invoke, status, toast);
  if (opened) openNote();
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
// The words with the site in them set apart: whole, however long, and most
// of all the part at its end that says whose it is
function askWords(q) {
  const [before, own] = q.site ?? [], at = q.site ? q.words.indexOf(before + own) : -1;
  if (at < 0) return el("p", { className: "words", text: q.words });
  return el("p", { className: "words" }, q.words.slice(0, at), el("span", { className: "ask-site" }, before, el("b", { text: own })), q.words.slice(at + before.length + own.length));
}
function renderAsk(q) {
  asked = q;
  $("agent-ask")?.remove();
  if (!q) return;
  // Photos: how much the program may do, chosen here (photos.md, Programs and services)
  const scope = q.photos ? photoScope(q.albums ?? []) : null;
  // its level from here on (docs/design/cli.md, Levels)
  const level = q.level ? el("c-select", { bare: true, size: "small", label: "From now on", value: "default", options: [{ value: "default", label: "Allow, ask before risky steps" },
    { value: "read", label: "Allow reads only" }, { value: "all", label: "Allow everything" }, { value: "ask", label: "Ask every time" }] }) : null;
  // a login that asks for the PIN each time (extension.md): the Allow is the PIN
  const pin = q.pin && status?.needsPin ? el("c-pin", { label: "Device PIN" }) : null;
  const answer = async (allow) => {
    if (allow && pin && !pin.complete) return pin.focus();
    const typed = allow && pin ? pin.value : null;
    if (pin) pin.value = "";
    const chosen = allow && scope ? scope.value() : null;
    if (allow && scope && !chosen) return;
    const lv = allow && level ? { level: level.value } : {};
    try { await invoke("agent", { action: { do: "answer", id: q.id, allow, ...(chosen ?? {}), ...lv }, pin: typed }); }
    catch (e) { fail(e); pin?.focus(); }
  };
  const box = el("div", { id: "agent-ask", className: "agent-ask", role: "alertdialog", ariaLabel: q.words },
    el("div", { className: "agent-card" },
      askWords(q),
      el("p", { className: "path", text: q.path }),
      scope?.node,
      pin,
      level ? el("label", { className: "ask-level-row" }, el("span", { text: "From now on" }), level) : null,
      el("div", { className: "buttons" },
        el("c-button", { label: "Deny", variant: "secondary", onclick: () => answer(false) }),
        el("c-button", { label: "Allow", className: "allow", disabled: true, onclick: () => answer(true) }))));
  document.body.append(box);
  pin?.addEventListener("keydown", (e) => { if (e.key === "Enter" && !box.querySelector("c-button.allow").disabled) answer(true); });
  pin?.focus();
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
  // the person's word was that nothing goes out another way: said wherever they are
  const stopped = status?.unlocked && status.wayOut === false;
  b.hidden = !(ready || forked || stopped) || current?.screen.frame !== "app";
  b.classList.toggle("offline", Boolean(forked || stopped));
  if (forked) {
    b.replaceChildren(el("span", { text: "The users service showed two different histories. Account changes are stopped; tell your fleet's admins." }));
  } else if (stopped) {
    const signs = (label, on) => el("c-button", { label, size: "tiny", onclick: async () => {
      try { await invoke("network", { action: { do: "wayOutSignIn", on } }); await refresh(); } catch (e) { fail(e); }
    } });
    b.replaceChildren(el("span", { text: status.wifiSignIn ? "Only the sign-in window is on this Wi-Fi. Everything else is stopped." : "Your box at home does not answer. Internet is stopped." }),
      ...(status.wifiSignIn == null ? [] : [status.wifiSignIn ? signs("Close the sign-in", false) : signs("Sign in to this Wi-Fi", true)]),
      el("c-button", { label: "Use this connection instead", size: "tiny", onclick: async () => {
        try { await invoke("network", { action: { do: "wayOut", box: null } }); await refresh(); } catch (e) { fail(e); }
      } }));
  } else if (ready) {
    b.replaceChildren(el("span", { text: `Commonty ${ready} is ready` }),
      el("c-button", { label: "Lock to update", size: "tiny", onclick: lock }));
  }
}

const unsaved = () => Boolean(current?.screen.unsaved?.(true));
hold("screen", unsaved);

// locking, closing or quitting while something is not saved. An entry or a Send in
// Passwords, then a photo's edits, ask to be saved first (Save, Discard, Keep editing);
// what Pages holds no page took, or a change in Files not made yet, goes only on the
// person's yes (the app asks the same way, leaving.rs)
async function askLeaving(what, go) {
  if ((passwordsScreens.holds() && !(await passwordsScreens.settleEdits())) || !(await screens.photoEdit.settle())) {
    // Keep editing: the question is over and nothing goes ahead
    invoke("leave", { holds: holdsAny() }).catch(fail);
    return;
  }
  const inPages = pagesScreens.holds();
  if (!inPages && !unsaved() && !filesStore.holds()) {
    try { await go(); } catch (e) { fail(e); }
    return;
  }
  let gone = false;
  const word = { lock: "lock", close: "close", quit: "quit" }[what];
  const [title, text] = inPages ? ["Something you typed is not saved", `Pages could not save it on this device. If you ${word} now, it is gone.`]
    : unsaved() ? ["Your changes are not saved", `You changed something here and have not saved it. If you ${word} now, it is gone.`]
      : ["Files is not done", `If you ${word} now, what is not done is left.`];
  confirmPopup({ title, text, anytime: true,
    yes: word[0].toUpperCase() + word.slice(1),
    onyes: async () => { gone = true; pagesScreens.letGo(); try { await go(); } catch (e) { gone = false; fail(e); throw e; } },
    onclose: () => { if (!gone) invoke("leave", { holds: holdsAny() }).catch(fail); } });
}
// "commonty-finish": what a screen left behind still has to do adds its promise.
// What was typed (a screen's own unsaved words too) and what was changed in
// Files is with the app, or 2 s have passed: a lock never hangs on it. What
// could not be is still held, and asked about.
// The page takes nothing more meanwhile: what stands in it is what was handed
// over. `covered`: the computer locks, and nothing of it shows until the lock
// screen does. `stays`: nobody is using it, and it goes on (leaving.rs)
const still = (on) => { document.body.inert = on; };
const cover = (on) => document.body.classList.toggle("covered", on);
window.addEventListener("commonty-locked", () => { still(false); cover(false); });
const sent = async ({ covered = false, stays = false } = {}) => {
  if (!stays) still(true);
  if (covered) cover(true);
  else if (!stays) setTimeout(() => { if (!document.body.classList.contains("covered")) still(false); }, 3000);
  const more = [];
  window.dispatchEvent(new CustomEvent("commonty-finish", { detail: more }));
  const typed = Promise.all([...more, pagesScreens.sendNow(), aiScreens.sendNow(), current?.screen.flush?.()]);
  await Promise.allSettled([within(typed, 2000), within(filesStore.settled(), 2000)]);
};
// closing, quitting or locking from outside the window waits for this
window.addEventListener("commonty-ending", async ({ detail }) => {
  // asked twice (the screen locks, the computer sleeps), and locked by now
  if (detail?.covered && !status?.unlocked) return;
  await sent(detail ?? {});
  invoke("leave", { holds: holdsAny(), go: "sent" }).catch(fail);
});
async function lockNow() {
  await invoke("lock");
  await refresh();
}
// the person's lock: what was typed and changed is waited for, and what could
// not be is asked about
export async function lock() {
  await sent();
  if (holdsAny()) { still(false); await askLeaving("lock", lockNow); }
  else await lockNow();
}
window.addEventListener("commonty-leaving", ({ detail }) => {
  still(false);
  askLeaving(detail, detail === "lock" ? lockNow : () => invoke("leave", { holds: false, go: detail }));
});

// a short word after an action, or what went wrong (tone "error": the error
// itself, so that it can be copied whole; `undo`: what takes it back, or
// [label, does] for each thing that can be done now). Answers what closes it
let toasts = null; // kit/toast.js, asked for with the first
export async function toast(text, tone = "", undo = null) {
  // the lock screen is what says so
  if (tone === "error" && !opened && String(text) === "locked") return;
  const wrong = tone === "error" ? failure(text) : null;
  // from before a lock, or finished only after it: it may name what is locked
  // now. The sign-in screens say an error as it was caught, and their own words
  // in the tone "signin"
  if (wrong ? past(wrong) || (!isOpen() && typeof text === "string") : !isOpen() && tone !== "signin") return;
  const what = wrong ? keep(wrong) : text, mine = locks;
  toasts ??= await import("./kit/toast.js");
  // not on a lock that came meanwhile
  return mine === locks ? toasts.toast(what, tone === "error" ? { tone } : { ...(Array.isArray(undo) ? { actions: undo } : { undo }), ms: tone === "stays" ? 86_400_000 : ["long", "signin"].includes(tone) ? 12000 : undo ? 7000 : 4000 }) : null;
}
let locks = 0;
function clear() { locks++; toasts?.clear(); }

export function fail(e) { toast(e, "error"); }

// sizes and times as people read them
export function size(n) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  // as it is written: 999,960 bytes are 1.0 MB, not 1000.0 KB
  while ((i ? Number(n.toFixed(1)) : n) >= 1000 && i < units.length - 1) { n /= 1000; i++; }
  return `${i ? n.toFixed(1) : n} ${units[i]}`;
}

// how this device writes a time, a weekday and a date: making one of these
// takes longer than a row of a list, so a list's rows share them; made again
// a second later, for a device that is moved to another time zone
let written = null;
function write(kind, d) {
  if (!written || performance.now() - written.at >= 1000) {
    const as = (o) => new Intl.DateTimeFormat([], o);
    written = { time: as({ hour: "numeric", minute: "2-digit" }), weekday: as({ weekday: "short" }), day: as({ month: "short", day: "numeric" }),
      date: as({ year: "numeric", month: "short", day: "numeric" }), at: performance.now() };
  }
  return written[kind].format(d);
}

export function when(secs, withTime = true) {
  const d = new Date(secs * 1000);
  const now = new Date();
  const day = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((day(now) - day(d)) / 86400000);
  if (days === 0) return withTime ? write("time", d) : "Today";
  if (days === 1) return "Yesterday";
  if (days > 1 && days < 7) return write("weekday", d);
  return write(d.getFullYear() === now.getFullYear() ? "day" : "date", d);
}

// a day and its time, for one thing looked at by itself
export function moment(secs) {
  return isToday(secs) ? when(secs) : `${when(secs)}, ${write("time", new Date(secs * 1000))}`;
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
// Android's own back, by its gesture or its button (MainActivity asks): a
// popup closes, a screen deeper in goes back as its own way out does. Whether
// it was for the page; if not, the phone does what it does
function phoneBack() {
  // a menu first, as Esc closes it
  if (document.querySelector(".c-layer")) { window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", cancelable: true })); return true; }
  const popups = document.querySelectorAll(".c-veil .c-popup-x");
  if (popups.length) { popups[popups.length - 1].click(); return true; }
  return Boolean(current?.screen.back?.());
}
window.__back = phoneBack;
header.addEventListener("search", (e) => {
  if (current?.screen.onSearch) current.screen.onSearch(e.detail);
  else go("search", { query: e.detail });
});
header.addEventListener("friends", () => go("friends"));
header.addEventListener("settings", () => go("settings"));
header.wrong = () => recent().length > 0;
header.addEventListener("errors", () => popup({ title: "Recent errors", body: failures() }));
// Backups and Docs keep where the person was, for their Back
header.addEventListener("backups", () => {
  if (current?.name !== "backups") go("backups", { from: current && { name: current.name, params: current.params } });
});
document.addEventListener("monty-guide", (e) => go("docs", { page: e.detail, from: current && current.name !== "docs" ? { name: current.name, params: current.params } : null }));
header.addEventListener("docs", () => {
  if (current?.name !== "docs") go("docs", { from: current && { name: current.name, params: current.params } });
});
// the one way into an app's own settings, the same in every app: the person menu
header.addEventListener("appsettings", () => { if (current?.screen.settings) go(current.screen.settings); });
header.addEventListener("space", async (e) => {
  await pickSpace(e.detail);
  go("home");
});
header.addEventListener("lock", lock);
// the app asks for a screen: Passwords, from the browser's extension
window.addEventListener("commonty-open", (e) => { if (e.detail === "passwords" && status?.unlocked && corner && screenOn("Passwords")) go("passwords"); });

// what the person does keeps the app unlocked: said at most every ten seconds,
// whatever a page does with the event, and never for a script's own click
let lastActivity = 0;
function used(e) {
  const now = Date.now();
  if (!e.isTrusted || !status?.unlocked || now - lastActivity < 10000) return;
  lastActivity = now;
  invoke("activity");
}
for (const kind of ["pointerdown", "keydown", "wheel", "touchstart", "click", "input", "drop"]) {
  window.addEventListener(kind, used, { capture: true, passive: true });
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

// what the dates in Pages remind of
const reminding = reminders({
  ask: () => window.__TAURI__.core.invoke("pages", { action: { do: "reminders" } }),
  async say({ page, block, row, text, title }) {
    const close = await toast(`Reminder: ${text || title || "Untitled"}`, "stays", [["Open", () => { close(); go("pages", { page, ...(row ? { row } : { at: { block } }) }); }]]);
  },
});
// (asked again at the next look: an error every quarter minute would be no help)
setInterval(() => { if (isOpen()) reminding.look().catch(keep); }, reminding.every);
window.addEventListener("commonty-changed", (e) => { if (e.detail?.services?.includes("pages")) reminding.changed(); });
window.addEventListener("commonty-dates", reminding.changed);
window.addEventListener("commonty-locked", reminding.changed);

// the app opened by a signed-in device's code (a camera app read it): a new
// device goes straight on with it
async function openedByCode() {
  let code = null;
  try { code = await invoke("opened_code"); } catch { return; }
  if (!code || !status) return;
  if (status.setUp) { toast("This device is already signed in. Use that code on a new device.", "signin"); return; }
  try { await signin.addThis(code, null, false); }
  catch (e) { go("typeCode"); fail(e); }
}
document.addEventListener("visibilitychange", () => { if (!document.hidden) { openedByCode(); openedByNote(); openNote(); } });

// mails' notices pressed on the phone: the message, and what was asked, one
// after the other. The phone keeps each until the page says it is done: what a
// lock takes away comes again after the unlock
let noting = false, noteAgain = false;
async function openedByNote() {
  if (!status?.unlocked) return;
  if (noting) { noteAgain = true; return; }
  noting = true;
  try {
    let done = null;
    do {
      noteAgain = false;
      const note = await invoke("opened_note", { done });
      done = note && status?.unlocked && await shown(note) ? note : null;
    } while ((done || noteAgain) && status?.unlocked);
  } catch { /* locked meanwhile: asked again once it is not */ }
  noting = false;
}
// true once Mail did what was asked, or could not; false when the app locked
const shown = ({ id, act }) => new Promise((said) => {
  const locked = () => end(false), late = setTimeout(() => end(true), 30000);
  const end = (is) => { clearTimeout(late); window.removeEventListener("commonty-locked", locked); said(is); };
  window.addEventListener("commonty-locked", locked);
  go("mail", { open: id, act, did: () => end(Boolean(status?.unlocked)) });
});

refresh().then(agentChanged).then(openedByCode).catch(fail);
