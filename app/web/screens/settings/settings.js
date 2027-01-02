// Settings: the account's ways in, the fleet's members for admins, the
// member's boxes, and this device. Each change that asks for more has a page of its own
"use strict";

import { el, icon } from "../../kit/dom.js";
import { failure, says } from "../../kit/failure.js";
import { popup } from "../../kit/popup.js";
import { translating } from "../../kit/translate.js";
import { invoke, take, status, go, refresh, toast, fail, phone, when, here, settingsWrite } from "../../app.js";
import { drawQr } from "../../kit/qr.js";
import "../../kit/sidenav.js";
import { boxMeta } from "./box-meta.js";
import { orgsTab, orgInside } from "./org.js";
import { appsTab } from "./apps.js";
import { networkTab } from "./network.js";
import { keyList, keysUse } from "../../shared/keys/keys.js";
import { montyTab } from "./monty.js";
import { keptHere } from "./here.js";
import { mineOn, catalog, built } from "../../apps.js";
import { placeOfTab, shareState } from "../monty-w9.js";

keysUse({ invoke, fail, when });

let lastTab = "account";
// on a phone the sections are a list until one is opened (a tab asked for)
let opened = false;
// what is opened inside a section: an organisation, a person in it
let inside = null;
const needsPin = () => Boolean(status?.needsPin);
const offers = (way) => Boolean(status?.signIn.includes(way));
const kindIcon = { device: "laptop", passkey: "passkey", "security key": "key", password: "password" };

function section(title, body, ...buttons) {
  return el("section", { className: "sect" },
    buttons.length ? el("div", { className: "sect-head" }, el("h2", { text: title }), el("div", { className: "buttons" }, ...buttons)) : el("h2", { text: title }),
    body);
}

function rows(...children) {
  return el("div", { className: "card rows" }, ...children);
}

function account() {
  const a = status.account;
  const ways = a.ways.map((w) => {
    const row = el("c-row", {
      icon: kindIcon[w.kind] ?? "laptop", title: w.kind === "password" ? "Password" : w.name,
      badge: w.thisDevice ? "This device" : undefined,
    });
    if (w.kind === "password") {
      row.update({ action: "Change" });
      row.onaction = () => go("password");
    } else if (!w.thisDevice) {
      row.update({ action: "Remove", danger: true, confirm: !w.vouched ? `${w.name} will stop opening your account.`
        : a.vouched ? `${w.name} will stop opening your account after a day; every device and your email are told.`
        : `${w.name} will stop opening your account after a week, unless a device another of your devices approved objects.`, askPin: needsPin() });
      row.onaction = async () => {
        try {
          const r = await invoke("manage", { action: { do: "revoke", key: w.key, pin: status.needsPin ? take("again") : null } });
          toast(r.pending ?? `${w.name} removed`);
          await refresh();
          go("settings", { tab: "account" });
        } catch (e) { fail(e); }
      };
    }
    return row;
  });
  if (!a.ways.some((w) => w.kind === "password")) {
    const row = el("c-row", { icon: "password", title: "Password", action: "Set" });
    row.onaction = () => go("password");
    ways.push(row);
  }
  return el("c-sections", { className: "tab" },
    el("div", { className: "me-line" },
      el("span", { className: "avatar", text: a.username.slice(0, 1).toUpperCase() }),
      el("span", { className: "names" }, el("b", { text: a.username }), el("span", { text: `${a.username}@${status.mailDomain}` }))),
    section("Signing in", rows(...ways),
      el("c-button", { label: "Add a device", variant: "secondary", size: "small", dataset: { monty: "settings.add-device-button" }, onclick: () => go("addDevice") }),
      offers("securityKey") ? el("c-button", { label: "Add a security key", variant: "secondary", size: "small", onclick: () => go("addKey") }) : null,
      offers("nativePasskey") ? el("c-button", { label: "Add a passkey", variant: "secondary", size: "small", onclick: () => go("addPasskey") }) : null),
    tvs(),
    a.removals?.length ? section("Removals waiting", rows(...a.removals.map(removalRow))) : null,
    section("Recovery key", rows(recoveryRow(), testRow(), a.rootAsk ? rootAskRow(a.rootAsk) : lostRow())),
    section("Close account", rows(closeRow())));
}

// the TVs let in (docs/design/tv.md): there once this device has read them,
// and only when there are any
function tvs() {
  const list = rows();
  const sect = section("TVs", list);
  sect.hidden = true;
  const draw = async () => {
    const all = (await invoke("manage", { action: { do: "tvs" } })).tvs ?? [];
    sect.hidden = !all.length;
    list.replaceChildren(...all.map((t) => {
      const row = el("c-row", {
        icon: "cast", title: t.name, meta: ["Plays your films and series", t.albums.length ? "Shows photo albums" : "", t.pin ? "Asks for a PIN" : ""].filter(Boolean).join(" · "),
        action: "Remove", danger: true, action2: "Change",
        confirm: `${t.name} will stop playing within seconds.`,
      });
      row.onaction2 = () => go("tvChange", { tv: t });
      row.onaction = async () => {
        try {
          await invoke("manage", { action: { do: "removeTv", key: t.key } });
          toast(`${t.name} removed`);
          await draw();
        } catch (e) { fail(e); }
      };
      return row;
    }));
  };
  draw().catch(fail);
  return sect;
}

function closeRow() {
  const row = el("c-row", { icon: "warn", title: "Close your account", action: "Close" });
  row.onaction = () => go("closeAccount");
  return row;
}

const removalWhen = (secs) => new Date(secs * 1000).toLocaleString([], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
const askerText = (r) => ({ me: "this device", root: "your recovery key", unapproved: "a way your devices never approved" })[r.asker] ?? `“${r.by}”`;

// a removal asked of one of the account's ways: shown on every device
function removalRow(r) {
  const row = el("c-row", {
    icon: "recovery", title: `${r.name} · ${r.key.slice(0, 8)}`,
    meta: r.disputed ? `Removal asked by ${askerText(r)}, disputed: your recovery key decides`
      : r.contestable ? `Removal asked by ${askerText(r)}, from ${removalWhen(r.until)} unless a device another of your devices approved syncs first`
      : r.asker === "root" ? `Removal asked again by ${askerText(r)}, from ${removalWhen(r.until)}: only replacing the recovery key stops it`
      : `Removal asked by ${askerText(r)}, which may finish it from ${removalWhen(r.until)} unless disputed or held`,
    action: "Decide",
  });
  row.onaction = () => go("decideRemoval", { key: r.key });
  return row;
}

function recoveryRow() {
  const unfinished = Boolean(status.account?.recoveryUnfinished);
  const elsewhere = Boolean(status.account?.recoveryUsedElsewhere);
  // devices make at most 10 changes in a row before the recovery key is typed once
  const left = status.account?.deviceChangesLeft ?? 10;
  const cp = Boolean(status.account?.checkpointDue);
  const old = status.account?.oldBoxes ?? [];
  const renew = !unfinished && !elsewhere && (left <= 3 || cp);
  const due = !unfinished && !elsewhere && !renew && Boolean(status.account?.recoveryCheckDue);
  const meta = unfinished ? "Replacement not finished" : elsewhere ? "Used elsewhere to take your devices away: replace it now"
    : left <= 3 && renew ? `Your devices can add or remove ${left} more device${left === 1 ? "" : "s"}: type your recovery key once to reset this`
    : renew && old.length ? `Waiting on ${old.join(", ")}: update or remove ${old.length === 1 ? "it" : "them"} to keep your account's history short`
    : renew ? "Type your recovery key once to keep your account's history short"
    : due ? "Check you still have it"
    : undefined;
  const row = el("c-row", { icon: "recovery", title: "Recovery key", meta, action: unfinished ? "Finish" : renew ? "Type it" : due ? "Check" : "Replace" });
  row.onaction = () => go(unfinished ? "finishRecovery" : renew ? "renewRecovery" : due ? "checkRecovery" : "replaceRecovery");
  return row;
}

const testBadge = { good: ["Good", "green"], weakened: ["Weakened", "amber"], failed: ["Failed", "red"], nothing: ["Nothing to test", "grey"], notTested: ["Not tested", "grey"] };
const testCount = (t) => t.why ?? `${t.restored} of ${t.files} file${t.files === 1 ? "" : "s"} restored and checked, ${size(t.bytes)}`;
const sentence = (t) => t.slice(0, 1).toUpperCase() + t.slice(1);

// the last test of the recovery key against the boxes, or the one that runs.
// "Good" never stands without what is not whole on the boxes
function testRow() {
  const { running, last } = status.account?.recoveryTest ?? {};
  const [badge, badgeTone] = !running && last ? testBadge[last.outcome] ?? [] : [];
  const meta = running ? "Testing…" : last && [testCount(last), last.notWhole ? `${last.notWhole} not whole on the boxes` : null, when(last.at)].filter(Boolean).join(" · ");
  const row = el("c-row", { icon: "recovery", title: "Test my recovery", meta: meta ?? undefined, badge, badgeTone, action: running || last ? "Open" : "Test" });
  row.onaction = () => go("testRecovery");
  return row;
}

// a lost recovery key: a new one asked from this device, taking over after
// the wait unless any device calls it off
function lostRow() {
  const row = el("c-row", { icon: "recovery", title: "Lost your recovery key?", action: "New key" });
  row.onaction = () => go("askRecovery");
  return row;
}

function rootAskRow(r) {
  const ready = r.byMe && Date.now() / 1000 >= r.until;
  const row = el("c-row", {
    icon: "recovery", title: "New recovery key waiting",
    meta: ready ? "Type it once more to put it in force"
      : `Asked by ${r.byMe ? "this device" : `“${r.by}”`}, takes over ${removalWhen(r.until)}`,
    action: ready ? "Finish" : "Call off",
  });
  row.onaction = () => go(ready ? "finishAskRecovery" : "cancelAskRecovery");
  return row;
}





// what a replacement still waits for, or the toast that it is done
async function replaced(s, where) {
  await refresh();
  if (s.pending) {
    where.replaceChildren(el("c-notice", { tone: "warn", text: s.pending }),
      el("c-button", { label: "Back to Settings", full: true, onclick: () => go("settings", { tab: "account" }) }));
    return;
  }
  toast("Recovery key replaced");
  go("settings", { tab: "account" });
}

// for admins: invites by email and those still open, and the fleet's members
function admin() {
  const members = rows(el("div", { className: "empty", text: "Loading…" }));
  const problem = el("c-notice", { tone: "warn", hidden: true, className: "problem" });
  const email = el("c-field", { id: "invite-email", label: "Invite someone by email", placeholder: "name@example.com", autocomplete: "email" });
  const send = el("c-button", { label: "Send invite", type: "submit" });
  const f = el("form", { className: "invite-form", noValidate: true }, email, send);
  const open = el("div", { className: "open-invites" });
  const sent = (secs) => new Date(secs * 1000).toLocaleDateString([], { month: "short", day: "numeric" });
  const drawInvites = async () => {
    let list;
    try { list = await invoke("admin", { action: { do: "invites" } }); }
    catch (e) { open.replaceChildren(says(el("div", { className: "empty" }), e)); return; }
    open.replaceChildren(...list.map((i) => {
      const row = el("c-row", {
        icon: "invite", title: i.email ?? "Invite",
        meta: i.sent ? `Sent ${sent(i.sent)}` : undefined,
        action: "Cancel invite", danger: true, confirm: "The invite will stop working.",
      });
      row.onaction = async () => {
        try {
          await invoke("admin", { action: { do: "cancelInvite", key: i.key } });
          toast("Invite cancelled");
          await drawInvites();
        } catch (e) { fail(e); }
      };
      return row;
    }));
  };
  f.addEventListener("submit", async (e) => {
    e.preventDefault();
    problem.hidden = true;
    send.disabled = true;
    try {
      await invoke("admin", { action: { do: "invite", email: email.value.trim() } });
      toast(`Invite sent to ${email.value.trim()}`);
      email.value = "";
      await drawInvites();
    } catch (err) { problem.failure = err; problem.hidden = false; }
    finally { send.disabled = false; }
  });
  const act = async (what, key, done) => {
    try {
      const r = await invoke("admin", { action: { do: what, key } });
      toast(done(r));
      await draw();
    } catch (e) { fail(e); }
  };
  const draw = async () => {
    let list;
    try { list = await invoke("admin", { action: { do: "members" } }); }
    catch (e) { members.replaceChildren(says(el("div", { className: "empty" }), e)); return; }
    list.sort((a, b) => Number(b.owner) - Number(a.owner) || Number(b.admin) - Number(a.admin) || a.name.localeCompare(b.name));
    members.replaceChildren(...list.map((m) => {
      const row = el("c-row", {
        icon: "person", title: m.name,
        badge: m.kind === "test" ? "Test" : m.purged ? "Export ended" : m.exportDeadline ? "Export only" : m.owner ? "Owner" : m.admin ? "Admin" : m.proposed ? "Proposed" : undefined,
        badgeTone: m.owner ? "green" : m.admin ? "blue" : "amber",
      });
      // the owner is never made a member or removed; nobody acts on their own row
      if (m.owner || m.me) return row;
      if (m.purged) return row;
      // a declared account: removed at once, never an admin
      if (m.kind) {
        row.update({ action: "Remove", danger: true, confirm: `Remove the test account ${m.name}? Its name stays held.` });
        row.onaction = () => act("removeDeclared", m.key, () => `${m.name} is removed`);
        return row;
      }
      if (m.exportDeadline) {
        row.update({ meta: `Downloads until ${new Date(m.exportDeadline * 1000).toLocaleDateString()}`, action: "Extend 30 days" });
        row.onaction = async () => {
          try {
            const deadline = Math.max(m.exportDeadline, Math.floor(Date.now() / 1000)) + 30 * 86400;
            await invoke("admin", { action: { do: "extendExport", key: m.key, deadline } });
            toast(`Export extended for ${m.name}`); await draw();
          } catch (e) { fail(e); }
        };
        return row;
      }
      if (m.admin) {
        row.update({ action2: "Make member" });
        row.onaction2 = () => act("makeMember", m.key, () => `${m.name} is a member`);
      } else if (!m.proposed) {
        row.update({ action2: "Make admin" });
        row.onaction2 = () => act("makeAdmin", m.key, (r) => (r.admin ? `${m.name} is an admin` : `${m.name} proposed; the owner approves`));
      }
      row.update({ action: "Ban uploads", danger: true, confirm: `Stop ${m.name}'s uploads and jobs and remove their boxes from service? Existing downloads stay available for 30 days.` });
      row.onaction = () => act("remove", m.key, () => `${m.name} can export existing files for 30 days`);
      return row;
    }));
  };
  drawInvites();
  draw();
  return el("c-sections", { className: "tab" },
    section("Invites", el("div", { className: "card" }, f, problem, open)),
    section("Members", members),
    fleetBoxes());
}

const shortKey = (k) => `${k.slice(0, 4)} ${k.slice(4, 8)}`;
const lifeTone = { active: "green", paused: "amber", retired: "grey", removed: "red" };
const lifeWord = (l) => ({ active: "Active", paused: "Paused", retired: "Retired", removed: "Removed", gone: "Not in the fleet" })[l] ?? "Unknown";

// for admins: the fleet's joined boxes, whose each is read from the record
// sealed to this admin's key (published first), and taking one out
function fleetBoxes() {
  const key = rows(el("div", { className: "empty", text: "Loading…" }));
  const list = el("div", { className: "card rows fleet-boxes" }, el("div", { className: "empty", text: "Loading…" }));
  // drawn at once from what this device read last, then read again behind
  let shown = false;
  const draw = async () => {
    let v;
    try { v = await invoke("control", { action: { do: "adminBoxes" } }); }
    catch (e) {
      if (shown) return;
      list.replaceChildren(says(el("div", { className: "empty" }), e)); v = { published: false, boxes: null };
    }
    render(v);
  };
  const render = (v) => {
    shown = true;
    const row = el("c-row", {
      icon: "recovery", title: "Your key to see whose each box is",
      badge: v.published ? "Published" : v.publishing ? "Publishing" : undefined, badgeTone: v.published ? "green" : "grey",
      action: v.published || v.publishing ? undefined : "Publish",
      // its device has a key of its own that no other device can read with
      meta: v.olderApp ? "A device with an older Commonty published another key. Update Commonty there, then publish this one." : undefined,
    });
    row.onaction = async () => {
      try { if (await invoke("control", { action: { do: "publishKey" } })) toast("Key published"); await draw(); }
      catch (e) { fail(e); }
    };
    key.replaceChildren(row);
    if (!v.boxes) return;
    if (!v.boxes.length) { list.replaceChildren(el("div", { className: "empty", text: "No boxes have joined yet" })); return; }
    list.replaceChildren(...v.boxes.map((b) => {
      const r = el("c-row", {
        icon: "box", title: shortKey(b.key),
        meta: b.owner ? `Added by ${b.owner}` : b.problem,
        badge: lifeWord(b.lifecycle), badgeTone: lifeTone[b.lifecycle] ?? "grey",
      });
      // added by a stick's ticket from a box nobody saw before: said plainly
      if (b.notice) r.update({ meta: b.notice });
      if (b.lifecycle !== "removed" && b.lifecycle !== "retired") {
        r.update({ action: "Remove", danger: true, confirm: "Take this box out of the fleet for good? Its work moves to other boxes." });
        r.onaction = async () => {
          try { await invoke("control", { action: { do: "removeBox", key: b.key } }); toast("Box removed"); await draw(); }
          catch (e) { fail(e); }
        };
      }
      return r;
    }));
  };
  // the key was published behind the page
  const again = (e) => {
    if (!list.isConnected) window.removeEventListener("commonty-changed", again);
    else if (e.detail?.services?.includes("settings")) draw();
  };
  window.addEventListener("commonty-changed", again);
  invoke("control", { action: { do: "adminBoxesKept" } }).then((v) => { if (v && !shown) render(v); }).catch(() => {}).finally(draw);
  return section("Boxes in the fleet", el("div", { className: "fleet" }, list, key));
}

const units = ["bytes", "KB", "MB", "GB", "TB", "PB"];
function size(n) {
  let i = 0;
  while (n >= 1000 && i < units.length - 1) { n /= 1000; i += 1; }
  return i ? `${n < 10 ? n.toFixed(1).replace(/\.0$/u, "") : Math.round(n)} ${units[i]}` : `${n} bytes`;
}

// the member's own boxes and what the account stores (app/NOTES.md, Hardware)
function hardware() {
  const boxes = rows(el("div", { className: "empty", text: "Loading…" }));
  const draw = async () => {
    let list;
    try { list = await invoke("my_boxes"); }
    catch (e) { boxes.replaceChildren(says(el("div", { className: "empty" }), e)); return; }
    if (!list.length) { boxes.replaceChildren(el("div", { className: "empty", text: "No boxes yet" })); return; }
    boxes.replaceChildren(...list.map((b) => {
      if (b.leaving) return el("c-row", { icon: "box", title: b.name, meta: "Removed. Keep it on until its files have moved to a box with room." });
      const row = el("c-row", {
        icon: "box", title: b.name,
        badge: b.up ? undefined : "Away", badgeTone: "grey",
        action2: "Rename", rename: true,
        action: "Remove", danger: true, confirm: `Remove ${b.name} from your account?`,
      });
      row.onrename = async (name) => {
        try { await invoke("rename_box", { id: b.id, name }); await draw(); }
        catch (e) { fail(e); }
      };
      row.onaction = async () => {
        try {
          await invoke("remove_box", { id: b.id });
          toast(`${b.name} removed`);
          await Promise.all([draw(), drawUsage()]);
        } catch (e) { fail(e); }
      };
      return row;
    }));
  };
  const joined = el("div", { className: "card rows joined-boxes" }, el("div", { className: "empty", text: "Loading…" }));
  const drawJoined = async () => {
    let list;
    try { list = await invoke("control", { action: { do: "joined" } }); }
    catch (e) { joined.replaceChildren(says(el("div", { className: "empty" }), e)); return; }
    if (!list.length) { joined.replaceChildren(el("div", { className: "empty", text: "You have added no boxes to the fleet yet" })); return; }
    joined.replaceChildren(...list.map((b) => {
      const row = el("c-row", {
        icon: "box", title: shortKey(b.key),
        meta: boxMeta(b),
        badge: lifeWord(b.lifecycle), badgeTone: lifeTone[b.lifecycle] ?? "grey",
      });
      const change = (what, done) => async () => {
        try { await invoke("control", { action: { do: "change", key: b.key, change: what } }); toast(done); await drawJoined(); }
        catch (e) { fail(e); }
      };
      if (b.lifecycle === "active") {
        row.update({ action2: "Pause", action: "Retire", danger: true, confirm: "Retire this box for good? Its work moves to other boxes." });
        row.onaction2 = change("pause", "Box paused");
        row.onaction = change("retire", "Box retired");
      } else if (b.lifecycle === "paused") {
        row.update({ action2: "Resume", action: "Retire", danger: true, confirm: "Retire this box for good? Its work moves to other boxes." });
        row.onaction2 = change("resume", "Box resumed");
        row.onaction = change("retire", "Box retired");
      } else if (b.lifecycle === "gone") {
        row.update({ action: "Take off", danger: true, confirm: "Take this box off the list on all your devices? Adding it again lists it." });
        row.onaction = change("takeOff", "Box taken off the list");
      }
      return row;
    }));
  };
  draw();
  drawJoined();
  // a claim ticket for `commonty stick --claim`: the box installed from
  // that stick is added to this account when this app is next unlocked
  const ticket = el("c-row", { icon: "key", title: "Claim ticket for an install stick", meta: "Single use, three days", action: "Make" });
  ticket.onaction = async () => {
    try {
      const path = await invoke("control", { action: { do: "claimTicket" } });
      toast(`Saved ${path}: commonty stick --claim ${path}`);
    } catch (e) { fail(e); }
  };
  return el("c-sections", { className: "tab" }, section("Your boxes", boxes,
    el("c-button", { label: "Add a box", variant: "secondary", size: "small", dataset: { monty: "settings.add-box-button" }, onclick: () => go("addBox") })),
    section("Boxes you added to the fleet", joined),
    // (made by the program in a terminal, so where there is one)
    status.developer ? section("Install sticks", rows(ticket)) : null);
}

async function setting(name, value) {
  try { await settingsWrite(() => invoke("set_setting", { name, value })); }
  catch (e) { fail(e); }
  await refresh();
}

function pinRow() {
  if (!needsPin()) return null;
  const row = el("c-row", { icon: "password", title: "Device PIN", action: "Change" });
  row.onaction = () => go("changePin");
  return row;
}

// What the account stores, what this device keeps of it, and what waits
// to go up to the boxes
let uploadsTimer = 0;
function storageTab() {
  const s = status.settings;
  const used = el("span", { className: "used" });
  const fill = el("div", { className: "fill" });
  const meter = el("div", { className: "meter", role: "meter", ariaLabel: "Storage used" }, fill);
  const usage = el("section", { className: "card storage wide", hidden: true },
    el("div", { className: "storage-head" }, el("h2", { text: "Used" }), used), meter);
  invoke("storage_usage").then((u) => {
    used.replaceChildren(size(u.used), el("span", { text: ` of ${size(u.limit)}` }));
    fill.style.width = `${u.limit ? Math.min(100, (u.used / u.limit) * 100) : 0}%`;
    meter.ariaValueMin = "0";
    meter.ariaValueMax = String(u.limit);
    meter.ariaValueNow = String(u.used);
    usage.hidden = false;
  }, (e) => { meter.replaceWith(says(el("div", { className: "empty" }), e)); usage.hidden = false; });
  // what is kept of recently viewed things held on the boxes (photos,
  // films' pictures, the map), least recently used going first; none at 0
  const sizes = [0, 100, 200, 500, 1000, 2000, 5000];
  if (!sizes.includes(s.cacheMb)) sizes.push(s.cacheMb);
  const mb = (n) => (n === 0 ? "Nothing" : n >= 1000 ? `${n / 1000} GB` : `${n} MB`);
  const keep = el("c-select", { bare: true, size: "small", label: "Keep recently viewed", value: String(s.cacheMb), onchange: () => setting("cacheMb", Number(keep.value)),
    options: sizes.sort((a, b) => a - b).map((n) => ({ value: String(n), label: mb(n) })) });
  // uploads as they go: read again while the tab is open
  const uploads = el("c-row", { icon: "upload", title: "Uploads", className: "uploads" });
  const drawUploads = ({ uploads: u, notOnBoxes, notOnBoxesUnknown }) => {
    const missing = u?.missing || notOnBoxes?.length || notOnBoxesUnknown;
    uploads.update({ meta: u?.error ? String(failure(u.error)) : "",
      badge: u?.waiting ? `${u.waiting.toLocaleString()} waiting` : missing ? "Not complete" : "Up to date",
      badgeTone: u?.error || missing ? "amber" : u?.waiting ? "grey" : "green" });
  };
  drawUploads(status);
  clearTimeout(uploadsTimer);
  const again = () => {
    uploadsTimer = setTimeout(() => {
      if (!uploads.isConnected) return;
      invoke("status").then((st) => { if (uploads.isConnected) drawUploads(st); }, () => {}).finally(again);
    }, 3000);
  };
  again();
  const shared = status.sharedProtection;
  const sharedOverdue = !shared || shared.checkedAt > Date.now() / 1000 || Date.now() / 1000 - shared.checkedAt > 2 * 86400;
  const sharedPending = sharedOverdue || shared?.pending > 0;
  const sharedRow = status.organisations && status.protects ? el("c-row", {
    icon: "file", title: "Shared storage protection",
    badge: sharedPending ? "Verification pending" : shared.bestEffort ? "Best effort" : shared.protected ? "Protected" : "No shared files",
    badgeTone: sharedPending || shared?.bestEffort ? "amber" : "green",
    meta: sharedOverdue ? "Checked once your boxes answer." :
      `${shared.protected} protected · ${shared.bestEffort} best effort · ${shared.pending} pending`,
  }) : null;
  const lost = status.notOnBoxes ?? [];
  const one = lost.length === 1;
  const notOnBoxes = status.notOnBoxesUnknown ? el("c-row", {
    icon: "file", title: "Files not on your boxes", badge: "Not known", badgeTone: "amber",
    meta: "The list of missing files could not be read.",
  }) : lost.length ? el("c-row", {
    icon: "file", title: one ? "1 file is not on your boxes" : `${lost.length.toLocaleString()} files are not on your boxes`,
    badge: "Missing", badgeTone: "amber",
    meta: `${lost.slice(0, 20).join(", ")}${lost.length > 20 ? ` and ${(lost.length - 20).toLocaleString()} more` : ""}. Add ${one ? "it" : "them"} again if you still have ${one ? "it" : "them"}.`,
  }) : null;
  // said once, here, where a member can add a box
  const homes = status.homesShort ? el("c-row", {
    icon: "box", title: "Protection against losing a home", badge: "Best effort", badgeTone: "amber",
    meta: status.homesShort === 1
      ? "Your boxes are all in one home. Add boxes in two other homes to protect your files."
      : "Your boxes are in two homes. Add a box in a third home to protect your files.",
  }) : null;
  const kept = status.unreadSaves;
  const unread = status.unreadSavesUnknown ? el("c-row", {
    icon: "file", title: "Saves kept here", badge: "Not known", badgeTone: "amber",
    meta: "The saves kept on this device could not be read.",
  }) : kept ? el("c-row", {
    icon: "file", title: kept.count === 1 ? "1 save could not be read" : `${kept.count.toLocaleString()} saves could not be read`,
    badge: "Kept here", badgeTone: "amber",
    meta: kept.count === 1 ? `Saved ${when(kept.oldest)}` : `The oldest saved ${when(kept.oldest)}`,
  }) : null;
  return el("c-sections", { className: "tab storage-tab" }, usage,
    section("On this device", rows(el("c-row", { icon: "file", title: "Keep recently viewed", end: keep }), uploads, unread)),
    keptHere(section, rows, toggle),
    // about the account's boxes, not this device
    notOnBoxes || homes || sharedRow ? section("Protection", rows(notOnBoxes, homes, sharedRow)) : null);
}

function toggle(label, on, name) {
  const t = el("c-toggle", { label, checked: on });
  t.addEventListener("change", (e) => setting(name, e.detail));
  return t;
}

const onPhone = () => Boolean(status?.lockPreviews);

function device() {
  const s = status.settings;
  const minutes = [5, 15, 30, 60, 240, 1440];
  if (!minutes.includes(s.idleMinutes)) minutes.push(s.idleMinutes);
  const words = (m) => (m % 60 ? `${m} minutes` : m === 60 ? "1 hour" : `${m / 60} hours`);
  const idle = el("c-select", { bare: true, size: "small", label: "Lock after", value: String(s.idleMinutes), onchange: () => setting("idleMinutes", Number(idle.value)),
    options: minutes.sort((a, b) => a - b).map((m) => ({ value: String(m), label: words(m) })) });
  return el("c-sections", { className: "tab" },
    // a phone starts and keeps its apps itself: neither does anything there
    onPhone() ? null : section("Running", rows(
      el("c-row", { icon: "power", title: "Start with the computer", end: toggle("Start with the computer", s.autostart, "autostart") }),
      el("c-row", { icon: "laptop", title: "Keep running in the background", end: toggle("Keep running in the background", s.background, "background") }))),
    section("Locking", rows(el("c-row", { icon: "lock", title: "Lock after", end: idle }), pinRow())),
    language(s),
    lockScreen(s),
    crashReports(s, toggle),
    section("About", rows(
      el("c-row", { icon: "info", title: `Commonty ${status.version}`,
        badge: status.updateReady ? `${status.updateReady} ready` : undefined, badgeTone: "amber" }),
      el("c-row", { icon: "recovery", title: "Device key", badge: status.keyStore?.replace(/^(?:the|a) (.)/, (_, c) => c.toUpperCase()), badgeTone: "grey" }),
      el("c-row", { icon: "info", title: "What's new", action: "Show", onaction: () => go("whatsNew") }),
      el("c-row", { icon: "file", title: "Licences", action: "Show", onaction: () => go("licences") }),
      el("c-row", { icon: "info", title: "Report a bug", action: "Write", onaction: () => go("bugReport") }))));
}

// the language every app's Translate writes; no row where the device can't
const words = translating(invoke);
function language(s) {
  const list = rows(), sect = section("Language", list);
  sect.hidden = true;
  words.ready().then((can) => {
    if (!can) return;
    const pick = el("c-select", { bare: true, size: "small", label: "Translate into", value: s.reads ?? "en", onchange: () => setting("reads", pick.value), options: words.tongues.map(([value, label]) => ({ value, label })) });
    list.replaceChildren(el("c-row", { icon: "translate", title: "Translate into", end: pick }));
    sect.hidden = false;
  });
  return sect;
}

// Crash reports (docs/design/app.md, Crash reports): off to start with;
// Send without asking shows once it is on, to turn it back off
function crashReports(s, toggle) {
  return section("Crash reports", rows(
    el("c-row", { icon: "info", title: "Send crash reports",
      meta: "After a crash, sends the app's version, your system's version and where in the app's code it failed, never your files, names or anything you wrote.",
      end: toggle("Send crash reports", Boolean(s.crashReports), "crashReports") }),
    s.crashReports && s.crashAlways
      ? el("c-row", { icon: "upload", title: "Send without asking", end: toggle("Send without asking", true, "crashAlways") })
      : null));
}

// A phone's lock screen (docs/design/feed.md, Notify-only key): with the app
// locked, each service says who and what, or only that something is new
function lockScreen(s) {
  if (!onPhone()) return null;
  const row = (service, icon, title) => {
    const t = el("c-toggle", { label: title, checked: s.previews?.[service] !== false });
    t.addEventListener("change", (e) => setting("previews", { [service]: e.detail }));
    return el("c-row", { icon, title, end: t });
  };
  return section("Lock screen", rows(row("mail", "mail", "Mail previews"), row("photos", "photos", "Photos previews")));
}

// a program's level in a service (docs/design/cli.md, Levels)
const LEVELS = [["ask", "Ask every time"], ["read", "Allow reads only"], ["default", "Allow, ask before risky steps"], ["all", "Allow everything"]];

// Developer settings (docs/design/agent.md): programs on this computer may
// use Commonty; which did, what and when, each with Stop
let devState = null;
function developer() {
  const list = rows(el("div", { className: "empty", text: "Loading…" }));
  const programs = section("Programs", list);
  const left = el("c-notice", { tone: "warn", hidden: true });
  const toggle = el("c-toggle", { label: "Let programs on this computer use Commonty", checked: Boolean(status.settings.developer) });
  toggle.addEventListener("change", async (e) => {
    if (e.detail) { toggle.checked = false; go("devOn"); return; }
    try { devState = await invoke("agent", { action: { do: "turnOff" } }); toast("Programs can no longer use Commonty"); }
    catch (err) { fail(err); }
    await refresh();
    go("settings", { tab: "developer" });
  });
  // each service's switch (docs/design/cli.md): off to start with
  const switches = rows();
  const services = section("Services", switches);
  services.hidden = true; // no heading over nothing: shown when the state says there are services to switch
  // drawn at once from what was read last, read again behind: never
  // Loading for good (2026-12-20: it waited on a sync holding the client)
  const draw = async () => {
    if (devState) show(devState);
    const slow = setTimeout(() => {
      if (!devState) list.replaceChildren(el("div", { className: "empty", text: "Commonty is busy and has not answered yet; the programs show when it does" }));
    }, 3000);
    let st;
    try { st = await invoke("agent", { action: { do: "state" } }); }
    catch (e) { list.replaceChildren(says(el("div", { className: "empty" }), `The programs could not be read: ${e}`)); return; }
    finally { clearTimeout(slow); }
    devState = st;
    show(st);
  };
  const show = (st) => {
    programs.hidden = !st.on;
    services.hidden = !st.on || !st.services?.length;
    switches.replaceChildren(...(st.services ?? []).map((sv) => {
      const t = el("c-toggle", { label: sv.label, checked: sv.on && sv.app, disabled: !sv.app });
      t.addEventListener("change", async (e) => {
        try { devState = await invoke("agent", { action: { do: "service", name: sv.name, on: e.detail } }); }
        catch (err) { fail(err); }
        await draw();
      });
      const row = el("c-row", { icon: catalog.find((a) => a.key === sv.name)?.icon ?? "code", title: sv.label, meta: sv.app ? undefined : "Off in Apps", end: t });
      row.dataset.service = sv.name;
      return row;
    }));
    left.hidden = !st.left.length;
    left.text = `Already taken by another program: ${st.left.join(", ")}`;
    // the remembered programs could not be read: said over what shows
    const why = st.error ? says(el("div", { className: "empty" }), st.error) : null;
    if (!st.programs.length) {
      list.replaceChildren(why ?? el("div", { className: "empty", text: st.reading ? "Reading the remembered programs…" : "No program has used Commonty yet" }));
      return;
    }
    list.replaceChildren(...(why ? [why] : []), ...st.programs.map((p) => {
      const row = el("c-row", {
        icon: "code", title: p.name, meta: `${p.services.join(", ")}${p.photos ? ` (Photos: ${p.photos})` : ""}${p.last ? ` · ${when(p.last)}` : ""} · ${p.path}`,
        badge: p.allowed || p.remembered ? "Allowed" : undefined, badgeTone: "green",
        action: p.allowed || p.remembered ? "Stop" : undefined,
      });
      row.classList.add("program");
      row.dataset.key = p.key;
      row.onaction = async () => {
        try { devState = await invoke("agent", { action: { do: "stop", key: p.key } }); toast(`${p.name} stopped`); }
        catch (e) { fail(e); }
        await draw();
      };
      // its level in each service it used (cli.md, Levels)
      const levels = el("div", { className: "levels" }, ...p.services.map((name) => {
        const pick = el("c-select", { bare: true, size: "small", label: `${p.name} in ${name}`, value: p.levels?.[name] ?? "default",
          options: LEVELS.map(([value, words]) => ({ value, label: words })) });
        pick.addEventListener("change", async () => {
          try { devState = await invoke("agent", { action: { do: "level", key: p.key, service: name.toLowerCase(), level: pick.value } }); }
          catch (e) { fail(e); }
          await draw();
        });
        return el("label", { className: "level" }, el("span", { text: name }), pick);
      }));
      return el("div", { className: "program-item" }, row, levels);
    }));
  };
  devRedraw = draw;
  draw();
  return el("c-sections", { className: "tab developer" },
    section("This computer", rows(el("c-row", { icon: "code", title: "Let programs on this computer use Commonty", end: toggle }))),
    left, services, programs);
}

// redrawn when the agent says something changed
let devRedraw = null;
window.addEventListener("commonty-agent", () => { if (here() === "settings" && document.querySelector(".tab.developer")) devRedraw?.(); });

let unshare = null;
const shown_title = (tabs, tab) => tabs.find((t) => t.key === tab)?.label ?? "Settings";

// what a search looks for in each tab: its rows and headings by their titles,
// and what else they may be called (kit/settings.js)
const FIND = {
  account: () => [["Signing in", "devices"], "Add a device", ["Password", "sign in"], "Recovery key", ["Lost your recovery key?", "forgot"], ["Close your account", "delete"]],
  apps: () => built().map((a) => a.name),
  admin: () => [["Invites", "email people"], "Members", ["Boxes in the fleet", "key records owner"]],
  storage: () => [["Keep recently viewed", "cache space"], ["Uploads", "waiting"]],
  hardware: () => ["Your boxes", ["Boxes you added to the fleet", "code pause retire"], ...(status?.developer ? [["Claim ticket for an install stick", "box"]] : [])],
  monty: () => [["Memory", "assistant"], "Remember things between conversations", "What Monty remembers"],
  device: () => [...(onPhone() ? [["Lock screen", "previews notifications"]] : [["Start with the computer", "boot login"], ["Keep running in the background", "close tray"]]), ["Lock after", "minutes idle"], ...(needsPin() ? ["Device PIN"] : []),
    ["Send crash reports", "errors"], ["Device key", "tpm"], ["What's new", "changes version"], ["Licences", "open source"], ["Report a bug", "feedback"]],
  network: () => [["Forwarded ports", "forwards localhost"], ["Use your networks in every program", "vpn system join"]],
  keys: () => [["New key", "programs s3 buckets git repositories access token secret deploy"]],
  developer: () => [["Let programs on this computer use Commonty", "terminal ssh"], "Services"],
};

export const settings = {
  frame: "app",
  service: "Settings",
  render(p) {
    // Passwords is no tab here: its settings are its own page, and an old link to the tab opens it
    // no app has a tab here: an app's settings are its own page, and an old link to such a tab opens it
    const own = { passwords: "passwordsSettings", music: "musicSettings", movies: "moviesSettings", pages: "pagesSettings", dictation: "dictationSettings" }[p.tab];
    if (own) {
      queueMicrotask(() => go(own));
      return el("div", { className: "settings" });
    }
    const tabs = [{ key: "account", label: "Account", icon: "person" }];
    if (status.account) tabs.push({ key: "apps", label: "Apps", icon: "all" });
    if (status.account?.admin) tabs.push({ key: "admin", label: "Admin", icon: "invite" });
    if (status.account) tabs.push({ key: "storage", label: "Storage", icon: "disk" });
    if (status.account) tabs.push({ key: "hardware", label: "Hardware", icon: "box" });
    if (status.account) tabs.push({ key: "monty", label: "Monty", icon: "comment" });
    tabs.push({ key: "device", label: "This device", icon: "laptop" });
    if (status.account) tabs.push({ key: "network", label: "Network", icon: "globe" });
    if (status.account) tabs.push({ key: "keys", label: "API keys", icon: "recovery" });
    if (status.account && status.organisations) tabs.push({ key: "orgs", label: "Organisations", icon: "team" });
    if (status.developer) tabs.push({ key: "developer", label: "Developer settings", icon: "code" });
    // the keys' name until 0.14
    let tab = (p.tab === "programs" ? "keys" : p.tab) ?? lastTab;
    if (!tabs.some((t) => t.key === tab) || (["account", "apps", "network", "keys", "admin", "hardware", "storage", "monty"].includes(tab) && !status.account)) tab = status.account ? "account" : "device";
    lastTab = tab;
    opened = p.tab !== undefined;
    // what Monty may know of this page: which one, and the apps that are off
    unshare?.();
    unshare = shareState("settings", placeOfTab(tab), shown_title(tabs, tab), () => catalog.filter((a) => !mineOn(a.key)).map((a) => a.key));
    const shown = status.account ? tabs : tabs.filter((t) => t.key === "device" || t.key === "developer");
    const body = tab === "orgs" ? orgsTab(p) : { account, apps: appsTab, network: networkTab, keys: () => el("c-sections", { className: "tab" }, el("section", { className: "sect wide" }, keyList())), admin, hardware, storage: storageTab, monty: montyTab, device, developer }[tab]();
    inside = tab === "orgs" ? orgInside(p) : null;
    return el("c-settings", { className: "settings", inside, sections: shown.map((t) => ({ ...t, find: FIND[t.key]?.() })), active: tab, body, open: opened,
      onpick: (e) => go("settings", { tab: e.detail }), onback: (e) => { if (e.detail === "list") go("settings"); } });
  },
  sub: (p) => p.tab !== undefined,
  changed: (services) => testEnded(services),
  leave() { unshare?.(); unshare = null; },
  back() {
    if (!opened) return false;
    if (inside) { inside.onup(); return true; }
    go("settings");
    return true;
  },
};

// a change on a page of its own: back to Settings, a card
function flow(title, wide, ...children) {
  return flowFrom("account", title, wide, ...children);
}

export function flowFrom(tab, title, wide, ...children) {
  return el("div", { className: `flow${wide ? " wide" : ""}` },
    el("div", {}, el("button", { type: "button", className: "back-link", onclick: () => go("settings", { tab }) }, icon("back"), "Settings")),
    el("div", { className: "card-in" }, el("h1", { text: title }), ...children));
}

// a form whose submit runs `fn` with its button busy and errors shown in it
function form(fn, ...children) {
  const problem = el("c-notice", { tone: "warn", hidden: true });
  const f = el("form", { noValidate: true }, ...children, problem);
  f.addEventListener("submit", async (e) => {
    e.preventDefault();
    problem.hidden = true;
    const buttons = [...f.querySelectorAll("c-button")];
    for (const b of buttons) b.disabled = true;
    try { await fn(); }
    catch (err) { problem.tone = "warn"; problem.failure = err; problem.hidden = false; }
    finally { for (const b of buttons) b.disabled = false; }
  });
  return f;
}

const again = () => (needsPin() ? el("c-pin", { id: "again", label: "Device PIN" }) : null);
const back = () => { go("settings", { tab: "account" }); return true; };
export const toDevice = () => { go("settings", { tab: "device" }); return true; };

// the approving side: this device shows a code for the new one (or reads the
// new one's), says who is asking, and lets them in only when told to
let watching = 0;
export const addDevice = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    const shown = el("div", { className: "adding" }, el("div", { className: "empty", text: "Making a code…" }));
    const problem = el("c-notice", { tone: "warn", hidden: true });
    const manage = (action) => invoke("manage", { action });
    const say = (e) => { problem.failure = e; problem.hidden = false; };
    let at = "";
    let busy = false;
    const newCode = () => act({ do: "offer" });
    const act = async (action) => {
      problem.hidden = true;
      try { draw((await manage(action)).adding); }
      catch (e) { say(e); }
    };
    const other = form(async () => {
      const code = $code().value.trim();
      if (!code) throw new Error("Type the code the new device or TV shows.");
      problem.hidden = true;
      draw((await manage({ do: "read", code })).adding);
    },
    el("h2", { text: "Or the new device or TV shows a code" }),
    el("c-field", { id: "approve-code", label: "The code it shows", mono: true }),
    status?.canScan ? el("c-button", { label: "Scan its code", variant: "secondary", icon: "camera", full: true, onclick: scan }) : null,
    el("c-button", { label: "Continue", type: "submit", variant: "secondary", full: true }));

    // drawn again only when what is shown changes, so a press is never lost
    const draw = (a) => {
      if (!a) return;
      const now = JSON.stringify([a.state, a.code, a.name, a.check]);
      if (now === at) return;
      at = now;
      other.hidden = a.state !== "waiting";
      if (a.state === "waiting") {
        const qr = el("canvas", { role: "img", ariaLabel: "QR code for the new device" });
        if (a.qr.length) drawQr(qr, a.qr);
        shown.replaceChildren(a.code
          ? el("div", { className: "show-code" },
            el("p", { text: "On your new phone, open Commonty and tap “Scan a code from your computer”." }),
            qr,
            el("code", { text: a.code }),
            el("p", { className: "hint", text: "The code is good for 5 minutes, for one device. Nothing is let in until you say so here." }))
          : el("c-notice", { tone: "wait", text: "Waiting for the new device" }));
      } else if (a.state === "asking") {
        shown.replaceChildren(el("c-notice", { tone: "wait", text: `“${a.name}” (${a.kind}) is asking. Getting the number to compare…` }),
          el("c-button", { label: "Stop", variant: "secondary", full: true, onclick: deny }));
      } else if (a.state === "ready") {
        const no = el("c-button", { label: "No", full: true, autofocus: true, onclick: deny });
        const yes = el("c-button", { label: "Approve", variant: "secondary", full: true, disabled: true, onclick: allow });
        shown.replaceChildren(el("div", { className: "asking" },
          el("h2", { text: a.tv ? "Let this TV play your films?" : "Let this device into your account?" }),
          el("p", { className: "who", text: `“${a.name}” (${a.kind})` }),
          a.tv ? el("p", { text: "Anyone at the TV can play all your films and series. It can't open anything else unless you choose it." }) : null,
          a.older
            ? el("c-notice", { tone: "warn", text: "It runs an older Commonty, so there is no number to compare. Approve only if it is your own and in front of you." })
            : el("div", {}, el("p", { text: "Its screen must show this number. If it doesn't, press No." }), el("div", { className: "check-number", text: a.check })),
          el("div", { className: "two" }, no, yes)));
        no.focus();
        // a press meant for what was there before is never an Approve
        setTimeout(() => { yes.disabled = false; }, 1000);
      } else if (a.state === "expired") {
        clearInterval(watching);
        shown.replaceChildren(el("c-notice", { tone: "warn", text: "The code ran out." }),
          el("c-button", { label: "Make a new code", full: true, onclick: () => { at = ""; start(); } }));
      }
    };
    const allow = async () => {
      problem.hidden = true;
      clearInterval(watching);
      try {
        const s = await manage({ do: "allow" });
        shown.replaceChildren(el("c-notice", { tone: "ok", text: s.adding.tv ? `Added “${s.adding.name}”. Your films will appear on it.` : `Added “${s.adding.name}”. It can now open your account.` }),
          el("c-button", { label: "Done", full: true, onclick: back }));
        other.hidden = true;
        await refresh();
      } catch (e) {
        say(e);
        at = "";
        watch();
      }
    };
    const deny = async () => {
      try { await manage({ do: "deny" }); } catch (e) { say(e); }
      at = "";
      start();
    };
    const tick = async () => {
      if (busy) return;
      busy = true;
      try { draw((await manage({ do: "watch" })).adding); problem.hidden = true; }
      catch (e) { say(e); }
      finally { busy = false; }
    };
    const watch = () => { clearInterval(watching); watching = setInterval(tick, 2000); };
    const start = async () => { await newCode(); watch(); };
    start();
    return flow("Add a device", true, shown, problem, other);
  },
  leave() {
    clearInterval(watching);
    invoke("manage", { action: { do: "deny" } }).catch(() => {});
  },
  back,
};

const $code = () => document.getElementById("approve-code");

// the phone's camera reads the code off the new device's screen
async function scan() {
  try {
    const code = await invoke("scan_code");
    const field = $code();
    field.value = code;
    field.closest("form").requestSubmit();
  } catch (e) {
    if (!String(e).includes("nothing was scanned")) fail(e);
  }
}

export const addPasskey = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    return flow("Add a passkey", false, form(async () => {
      await invoke("manage", { action: { do: "addPasskey", pin: status.needsPin ? take("again") : null } });
      toast("Passkey added");
      await refresh();
      go("settings", { tab: "account" });
    },
    again(),
    el("c-button", { label: "Continue", type: "submit", full: true }),
    el("p", { className: "hint", text: "Your phone or computer will ask for its fingerprint, face or PIN." })));
  },
  back,
};

export const addKey = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    return flow("Add a security key", false, el("c-notice", { tone: "wait", text: "Plug in your key and touch it when it blinks." }), form(async () => {
      await invoke("manage", { action: { do: "addSecurityKey", keyPin: take("manage-key-pin") || null, pin: status.needsPin ? take("again") : null } });
      toast("Security key added");
      await refresh();
      go("settings", { tab: "account" });
    },
    el("c-field", { id: "manage-key-pin", label: "Key PIN", type: "password", autofocus: true }),
    again(),
    el("c-button", { label: "Add key", type: "submit", full: true })));
  },
  back,
};

export const password = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    const has = status.account?.ways.some((w) => w.kind === "password");
    return flow(has ? "Change password" : "Set a password", false, form(async () => {
      await invoke("manage", { action: { do: "setPassword", password: take("new-password"), pin: status.needsPin ? take("again") : null } });
      toast("Password saved");
      await refresh();
      go("settings", { tab: "account" });
    },
    el("c-field", { id: "new-password", label: "New password", type: "password", autocomplete: "new-password", autofocus: true }),
    again(),
    el("c-button", { label: "Save password", type: "submit", full: true })));
  },
  back,
};

// The recovery key replaced (docs/design/accounts.md, Signing in): the current
// key signs the hand-over, so it is typed first; the new key is shown as at
// sign-up, and nothing changes until the person says it is saved
// Licences: Commonty's own and those of what it contains or uses, with
// where their sources are (web/licences, shipped in every package too)
export const licences = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    const text = el("pre", { className: "licence-text" });
    const show = (file) => fetch(`licences/${file}`).then((r) => r.text()).then((t) => { if (pick.value === file) text.textContent = t; }, fail);
    const pick = el("c-select", { label: "Licence", value: "NOTICES.txt", options: [["Notices", "NOTICES.txt"], ["AGPL 3.0", "AGPL-3.0.txt"], ["LGPL 2.1", "LGPL-2.1.txt"],
      ["GPL 2.0", "GPL-2.0.txt"], ["MPL 2.0 (ForgeCAD)", "MPL-2.0.txt"], ["BSD 3-Clause (mp4box.js)", "mp4box-BSD-3-Clause.txt"], ["Apache 2.0 (fonts)", "Apache-2.0.txt"], ["OFL 1.1 (fonts)", "OFL-1.1.txt"], ["Translator", "translator.txt"], ["Unicode", "unicode.txt"]].map(([label, value]) => ({ value, label })) });
    pick.addEventListener("change", () => show(pick.value));
    show("NOTICES.txt");
    const page = flowFrom("device", "Licences", true, pick, text);
    page.classList.add("licences");
    return page;
  },
  back: toDevice,
};

export const replaceRecovery = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    const body = el("div", { className: "part" });
    const ask = form(async () => {
      const s = await invoke("manage", { action: { do: "newRecovery", key: take("current-recovery"), pin: status.needsPin ? take("again") : null } });
      const code = el("c-codebox", { value: s.recovery ?? "" });
      code.classList.add("print-this");
      const check = s.check ?? [];
      const confirm = form(async () => {
        const r = await invoke("manage", { action: { do: "replaceRecovery", check: check.map((g) => take(`group-${g}`)).join(" ") } });
        await replaced(r, body);
      },
      el("h2", { text: "Check your new key" }),
      el("div", { className: "two" }, ...check.map((g, i) => el("c-field", { id: `group-${g}`, label: `Group ${g}`, mono: true, autofocus: i === 0 }))),
      el("c-notice", { tone: "warn", text: "Your old key stops working once you save this one." }),
      el("c-button", { label: "Replace", type: "submit", full: true }));
      const save = form(async () => {
        code.value = "";
        body.replaceChildren(confirm);
      },
      el("div", { className: "two" },
        el("c-button", { label: "Print", variant: "secondary", full: true, onclick: () => print() }),
        el("c-button", { label: "I've saved it", type: "submit", full: true, autofocus: true })));
      body.replaceChildren(code, save);
    },
    el("c-field", { id: "current-recovery", label: "Current recovery key", placeholder: "CRK1-XXXXX-XXXXX-…", mono: true, autofocus: true }),
    again(),
    el("c-button", { label: "Continue", type: "submit", full: true }));
    body.append(ask);
    return flow("New recovery key", false, body);
  },
  back,
};

// the periodic check: the key typed, nothing changes
export const cancelAskRecovery = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    const body = el("div", { className: "part" });
    body.append(form(async () => {
      await invoke("manage", { action: { do: "cancelAskRecovery", pin: status.needsPin ? take("again") : null } });
      await refresh();
      toast("Called off");
      go("settings", { tab: "account" });
    },
    again(),
    el("c-button", { label: "Call off", type: "submit", full: true })));
    return flow("Call off the new recovery key", false, body);
  },
  back,
};

export const askRecovery = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    const body = el("div", { className: "part" });
    body.append(form(async () => {
      const s = await invoke("manage", { action: { do: "askRecovery", pin: status.needsPin ? take("again") : null } });
      const code = el("c-codebox", { value: s.recovery ?? "" });
      code.classList.add("print-this");
      const check = s.check ?? [];
      const confirm = form(async () => {
        const r = await invoke("manage", { action: { do: "confirmAskRecovery", check: check.map((g) => take(`group-${g}`)).join(" ") } });
        await refresh();
        body.replaceChildren(el("c-notice", { tone: "ok", text: r.pending ?? "Asked" }),
          el("c-button", { label: "Back to Settings", full: true, onclick: () => go("settings", { tab: "account" }) }));
      },
      el("h2", { text: "Check your new key" }),
      el("div", { className: "two" }, ...check.map((g, i) => el("c-field", { id: `group-${g}`, label: `Group ${g}`, mono: true, autofocus: i === 0 }))),
      el("c-button", { label: "Ask", type: "submit", full: true }));
      const saved = form(async () => { code.value = ""; body.replaceChildren(confirm); },
        el("div", { className: "two" },
          el("c-button", { label: "Print", variant: "secondary", full: true, onclick: () => print() }),
          el("c-button", { label: "I've saved it", type: "submit", full: true, autofocus: true })));
      body.replaceChildren(code, saved);
    },
    el("c-notice", { text: "Your other devices are told. The new key takes over in 7 days unless one of them calls it off." }),
    again(),
    el("c-button", { label: "Continue", type: "submit", full: true })));
    return flow("New recovery key", false, body);
  },
  back,
};

export const finishAskRecovery = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    const body = el("div", { className: "part" });
    body.append(form(async () => {
      const r = await invoke("manage", { action: { do: "finishAskRecovery", key: take("asked-recovery"), pin: status.needsPin ? take("again") : null } });
      await replaced(r, body);
    },
    el("c-field", { id: "asked-recovery", label: "New recovery key", placeholder: "CRK1-XXXXX-XXXXX-…", mono: true, autofocus: true }),
    again(),
    el("c-button", { label: "Finish", type: "submit", full: true })));
    return flow("New recovery key", false, body);
  },
  back,
};

export const checkRecovery = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    const body = el("div", { className: "part" });
    body.append(form(async () => {
      await invoke("manage", { action: { do: "checkRecovery", key: take("check-recovery") } });
      await refresh();
      toast("Recovery key checked");
      go("settings", { tab: "account" });
    },
    el("c-field", { id: "check-recovery", label: "Recovery key", placeholder: "CRK1-XXXXX-XXXXX-…", mono: true, autofocus: true }),
    el("c-button", { label: "Check", type: "submit", full: true }),
    el("button", { type: "button", className: "link", text: "Lost it? Replace it", onclick: () => go("replaceRecovery") })));
    return flow("Check your recovery key", false, body);
  },
  back,
};

// "Test my recovery": some files brought back from the boxes with the recovery
// key alone, and compared. It runs behind the window; this page may be left
export const testRecovery = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    const { running, last } = status.account?.recoveryTest ?? {};
    const parts = [];
    if (running) parts.push(el("c-notice", { text: "Testing…" }));
    else if (last) {
      const [badge, badgeTone] = testBadge[last.outcome] ?? [];
      parts.push(el("div", { className: "tested" },
        rows(el("c-row", { icon: "recovery", title: when(last.at), badge, badgeTone, meta: sentence(testCount(last)) })),
        ...last.faults.map((f) => el("c-notice", { tone: "warn", text: sentence(f) })),
        last.failed.length ? section("Did not come back", el("ul", {}, ...last.failed.map((f) => el("li", { text: f })))) : null,
        last.notProved.length ? section("Not proved", el("ul", {}, ...last.notProved.map((f) => el("li", { text: sentence(f) })))) : null));
    }
    if (!running) parts.push(form(async () => {
      await invoke("manage", { action: { do: "testRecovery", key: take("test-recovery") } });
      await refresh();
      go("testRecovery");
    },
    el("c-field", { id: "test-recovery", label: "Recovery key", placeholder: "CRK1-XXXXX-XXXXX-…", mono: true, autofocus: true }),
    el("c-button", { label: "Test", type: "submit", full: true })));
    return flow("Test my recovery", false, ...parts);
  },
  changed: (services) => testEnded(services),
  back,
};

// a test ended behind the window: read again, never over a key being typed
async function testEnded(services) {
  if (!services.includes("settings")) return;
  await refresh();
  if (document.activeElement?.matches?.("input, textarea")) return;
  if (here() === "testRecovery") go("testRecovery");
  else if (here() === "settings" && lastTab === "account") go("settings", opened ? { tab: "account" } : {});
}

// a replacement the users service did not take: both keys typed again, and
// the step signed anew
export const finishRecovery = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    const body = el("div", { className: "part" });
    body.append(form(async () => {
      const r = await invoke("manage", { action: { do: "finishRecovery", old: take("old-recovery"), new: take("new-recovery"), pin: status.needsPin ? take("again") : null } });
      await replaced(r, body);
    },
    el("c-field", { id: "old-recovery", label: "Old recovery key", placeholder: "CRK1-XXXXX-XXXXX-…", mono: true, autofocus: true }),
    el("c-field", { id: "new-recovery", label: "New recovery key", placeholder: "CRK1-XXXXX-XXXXX-…", mono: true }),
    again(),
    el("c-button", { label: "Finish", type: "submit", full: true })));
    return flow("Finish replacing the recovery key", false, body);
  },
  back,
};

// a removal waiting, decided with the recovery key: removed now, or called off
export const decideRemoval = {
  frame: "app",
  service: "Settings",
  sub: true,
  render(p) {
    const r = status.account?.removals?.find((x) => x.key === p.key);
    // settled meanwhile: back to Account, once this page is drawn (a go inside it would be drawn over)
    if (!r) { queueMicrotask(() => go("settings", { tab: "account" })); return el("div", {}); }
    let remove = false;
    const body = el("div", { className: "part" });
    body.append(form(async () => {
      await invoke("manage", { action: { do: "decideRemoval", key: r.key, recovery: take("decide-recovery"), remove, pin: status.needsPin ? take("again") : null } });
      await refresh();
      toast(remove ? `${r.name} removed` : "Removal called off");
      go("settings", { tab: "account" });
    },
    el("c-notice", { tone: "warn", text: `Removal of ${r.name} asked by ${askerText(r)}. It can be finished from ${removalWhen(r.until)}.` }),
    el("c-field", { id: "decide-recovery", label: "Recovery key", placeholder: "CRK1-XXXXX-XXXXX-…", mono: true, autofocus: true }),
    again(),
    el("c-button", { label: "Call it off", type: "submit", full: true, onclick: () => { remove = false; } }),
    // the recovery key hurries only a removal one of the devices asked
    !r.contestable && r.asker !== "root"
      ? el("c-button", { label: `Remove ${r.name} now`, type: "submit", variant: "secondary", full: true, onclick: () => { remove = true; } })
      : null));
    // another device's ask, not disputed yet: "Not me" leaves it to the recovery key
    // (never from the device being removed: it disputes nothing of its own)
    const me = status.account?.ways?.find((w) => w.thisDevice)?.key;
    if (r.asker === "device" && r.key !== me && !r.disputed && status.account?.vouched) {
      const notMe = el("c-button", { label: "Not me: leave it to the recovery key", variant: "secondary", full: true });
      notMe.onclick = async () => {
        try {
          await invoke("manage", { action: { do: "disputeRemoval", key: r.key, pin: status.needsPin ? take("again") : null } });
          await refresh();
          toast("Left to the recovery key");
          go("settings", { tab: "account" });
        } catch (e) { fail(e); }
      };
      body.append(notMe);
    }
    return flow("Removal waiting", false, body);
  },
  back,
};

// the recovery key typed once: the devices may make 10 changes again
export const renewRecovery = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    const body = el("div", { className: "part" });
    body.append(form(async () => {
      await invoke("manage", { action: { do: "renewWithRecovery", recovery: take("renew-recovery"), pin: status.needsPin ? take("again") : null } });
      await refresh();
      toast("Done: your devices can add and remove devices again");
      go("settings", { tab: "account" });
    },
    el("c-notice", { text: "Typing your recovery key once lets your devices add and remove devices again. Nothing else changes." }),
    el("c-field", { id: "renew-recovery", label: "Recovery key", placeholder: "CRK1-XXXXX-XXXXX-…", mono: true, autofocus: true }),
    again(),
    el("c-button", { label: "Continue", type: "submit", full: true })));
    return flow("Type your recovery key", false, body);
  },
  back,
};

// the device PIN: the current one, then the new; the key itself stays
export const changePin = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    return flowFrom("device", "Change device PIN", false, form(async () => {
      await invoke("change_pin", { pin: take("pin-now"), newPin: take("pin-new") });
      toast("PIN changed");
      go("settings", { tab: "device" });
    },
    el("c-pin", { id: "pin-now", label: "Current PIN", autofocus: true }),
    el("c-pin", { id: "pin-new", label: "New PIN" }),
    el("c-button", { label: "Save PIN", type: "submit", full: true })));
  },
  back() { go("settings", { tab: "device" }); return true; },
};

// what a TV shows beside films, and the PIN it asks for (docs/design/tv.md)
export const tvChange = {
  frame: "app",
  service: "Settings",
  sub: true,
  render({ tv }) {
    const set = (pin, said) => invoke("manage", { action: { do: "tvPin", key: tv.key, pin } }).then(() => {
      toast(said);
      go("settings", { tab: "account" });
    });
    const off = tv.pin ? el("c-button", { label: "Remove PIN", variant: "secondary", full: true, onclick: () => set(null, `${tv.name} will stop asking for a PIN`).catch(fail) }) : null;
    // each switch is saved as it is turned, one after the other
    const on = new Set(tv.albums);
    const list = rows();
    let saving = Promise.resolve();
    const turn = (id, yes) => {
      if (yes) on.add(id); else on.delete(id);
      const albums = [...on];
      saving = saving.then(() => invoke("manage", { action: { do: "tvPhotos", key: tv.key, albums } })).then(() => { tv.albums = albums; }, fail);
    };
    invoke("photos", { action: { do: "albums" } }).then((all) => {
      list.replaceChildren(...(all.length ? all.map((a) => {
        const t = el("c-toggle", { label: a.name, checked: on.has(a.id) });
        t.addEventListener("change", (e) => turn(a.id, e.detail));
        return el("c-row", { icon: "photos", title: a.name, meta: `${a.count} photo${a.count === 1 ? "" : "s"}`, end: t });
      }) : [el("div", { className: "empty", text: "No albums yet" })]));
    }, fail);
    return flowFrom("account", tv.name, false,
      section("Photo albums", el("div", {}, el("p", { text: "Anyone at the TV can look at the ones you turn on." }), list)),
      section("PIN", form(() => set(take("tv-pin"), `${tv.name} will ask for this PIN`),
      el("p", { text: "The TV asks for it whenever Commonty is opened there. Choose another than your own devices' PIN: someone who takes the TV apart could find it out." }),
      el("c-pin", { id: "tv-pin", label: "PIN for the TV" }),
      el("c-button", { label: "Save PIN", type: "submit", full: true }), off)));
  },
  back() { go("settings", { tab: "account" }); return true; },
};

// a box onto this account, by the name its screen shows; then waiting until
// this device reaches it
let waiting = 0;
export const addBox = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    const code = el("c-field", { id: "box-code", label: "Code on its screen", placeholder: "ABCD EFGH", mono: true, autofocus: true });
    const name = el("c-field", { id: "box-name", label: "Name on its screen", placeholder: "box-7f3a", mono: true });
    const third = el("c-stage", { n: 3, title: "Type the code on its screen" });
    const named = el("c-stage", { n: 4, title: "Type the name on its screen", state: "later" });
    const fourth = el("c-stage", { n: 5, title: "Waiting for the box", state: "later" });
    const claim = form(async () => {
      const b = await invoke("control", { action: { do: "claim", code: code.value } });
      third.update({ state: "done", body: el("span", { className: "text", text: shortKey(b.key) }) });
      named.update({ state: "now", body: f });
    }, code, el("c-button", { label: "Add to the fleet", type: "submit", full: true }));
    const f = form(async () => {
      const b = await invoke("add_box", { id: name.value });
      named.update({ state: "done", body: el("span", { className: "text", text: b.id }) });
      fourth.update({ state: "now", body: el("c-notice", { tone: "wait", text: `Looking for ${b.id}` }) });
      const look = async () => {
        if (!waiting) return;
        let list = [];
        try { list = await invoke("my_boxes"); } catch { /* asked again */ }
        if (list.some((x) => x.id === b.id && x.up)) {
          toast(`${b.id} added`);
          go("settings", { tab: "hardware" });
        } else waiting = setTimeout(look, 5000);
      };
      clearTimeout(waiting);
      waiting = setTimeout(look, 0);
    }, name, el("c-button", { label: "Add box", type: "submit", full: true }));
    third.update({ body: claim });
    return flowFrom("hardware", "Add a box", true,
      el("c-stage", { n: 1, title: "Get an install stick", text: "Your fleet's admin makes one." }),
      el("c-stage", { n: 2, title: "Start the box from the stick", text: "Plug the stick and a network cable into the box, then turn it on." }),
      third, named, fourth);
  },
  leave() { clearTimeout(waiting); waiting = 0; },
  back() { go("settings", { tab: "hardware" }); return true; },
};

// turning Developer settings on: the PIN again (the key store's own check
// where it has none)
export const devOn = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    return flowFrom("developer", "Let programs on this computer use Commonty", false, form(async () => {
      await invoke("agent", { action: { do: "turnOn" }, pin: status.needsPin ? take("again") : null });
      toast("Programs on this computer can use Commonty");
      await refresh();
      go("settings", { tab: "developer" });
    },
    again(),
    el("c-button", { label: "Turn on", type: "submit", full: true })));
  },
  back() { go("settings", { tab: "developer" }); return true; },
};

const day = (secs) => new Date(secs * 1000).toLocaleDateString([], { year: "numeric", month: "long", day: "numeric" });

// Closing the account (docs/design/accounts.md, Closing an account): only the
// recovery key closes it, so a stolen device cannot
export const closeAccount = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    return flow("Close your account", false, form(async () => {
      const { pending } = await invoke("manage", { action: { do: "closeAccount", recovery: take("close-recovery"), pin: status.needsPin ? take("again") : null } });
      await refresh();
      if (pending) {
        const p = popup({ title: "Disconnect Commonty in ChatGPT", className: "small", body: el("p", { className: "c-popup-text", text: pending }),
          foot: [el("c-button", { label: "Done", size: "small", onclick: () => p.close() })] });
      }
    },
    el("p", { text: "For 90 days you can still restore it or download everything in it, from any of your devices. Then everything in it is erased from every box for good: files, photos, mail and their history." }),
    el("p", { text: "Your username stays reserved, so nobody else can take it." }),
    el("c-field", { id: "close-recovery", label: "Recovery key", placeholder: "CRK1-XXXXX-XXXXX-…", mono: true, autofocus: true }),
    again(),
    el("c-button", { label: "Close account", type: "submit", variant: "danger", full: true }),
    el("button", { type: "button", className: "link", text: "Lost your recovery key? Get a new one first", onclick: () => go("askRecovery") })));
  },
  back,
};

// Signed in to a closed account: restoring it and downloading everything are
// all it does (app.js keeps every other screen away)
export const closedAccount = {
  frame: "app",
  service: "Commonty",
  search: false,
  render() {
    const c = status.account?.closed;
    if (!c) return el("div", {});
    if (c.expired) {
      return el("div", { className: "flow" }, el("div", { className: "card-in" },
        el("h1", { text: "Your account was erased" }),
        el("p", { text: `It was closed on ${day(c.since)}, and everything in it is erased. Its username stays reserved.` })));
    }
    const restore = form(async () => {
      await invoke("manage", { action: { do: "restoreAccount", pin: status.needsPin ? take("again") : null } });
      await refresh();
      toast("Your account is open again");
    },
    again(),
    el("div", { className: "two" },
      el("c-button", { label: "Download everything", variant: "secondary", full: true, onclick: async (e) => {
        e.preventDefault();
        try {
          const r = await invoke("manage", { action: { do: "exportAll", pin: status.needsPin ? take("again") : null } });
          if (r.pending) toast(r.pending);
        } catch (err) { fail(err); }
      } }),
      el("c-button", { label: "Restore account", type: "submit", full: true })));
    return el("div", { className: "flow" }, el("div", { className: "card-in" },
      el("h1", { text: "Your account is closed" }),
      el("p", { text: `Until ${day(c.until)} you can still restore it or download everything in it. Then everything in it is erased for good.` }),
      restore));
  },
};
