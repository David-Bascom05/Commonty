// Settings, an organisation (docs/design/accounts.md, Organisations): a tab
// for each one the person belongs to, a person's page, adding a person or a
// grant, a new team, and founding one. The app says what may be changed,
// worked out from the checked record; this page only shows it. Shown from
// what was last read, and read again side by side
"use strict";

import "../../kit/choice.js";
import "../../kit/chips.js";
import { el, icon } from "../../kit/dom.js";
import { failure, says } from "../../kit/failure.js";
import { invoke, take, status, go, toast, fail } from "../../app.js";
import { invitations, loadSpaces, onSpaces } from "../../space.js";
import { picker } from "../../shared/people/picker.js";

let list = null;
const views = new Map();
let listing = null;
// why it could not be read, while there is none
let unread = null;
// places on the page drawn from the list, drawn again when it changes
const watchers = new Set();

function same(a, b) { return JSON.stringify(a) === JSON.stringify(b); }

function listChanged() {
  for (const w of [...watchers]) {
    if (!w.node.isConnected) watchers.delete(w);
    else w.draw();
  }
}

onSpaces(listChanged);

function watch(node, draw) {
  watchers.add({ node, draw });
  draw();
  return node;
}

export function loadOrgs() {
  if (!status?.account) return Promise.resolve([]);
  listing ??= invoke("org", { action: { do: "list" } })
    .then((l) => { const changed = !same(l, list); list = l; if (changed || unread) { unread = null; listChanged(); } return l; })
    // said on the page while nothing was read yet
    .catch((e) => { if (!list) { unread = e; listChanged(); } return list ?? []; })
    .finally(() => { listing = null; });
  return listing;
}

async function readOrg(id) {
  const v = await invoke("org", { action: { do: "read", id } });
  views.set(id, v);
  if (v.syncError) toast(`Shared items are still synchronising: ${v.syncError}`);
  return v;
}

// a change: the app answers with the organisation as it now stands
async function act(id, action) {
  const v = await invoke("org", { action: { ...action, id } });
  views.set(v.id, v);
  if (v.syncError) toast(`Your change was saved. Shared items are still synchronising: ${v.syncError}`);
  loadOrgs();
  return v;
}

// where an organisation's page is: the Organisations tab, opened at it
const tabOf = (id) => ({ tab: "orgs", org: id });
const roleLabel = { owner: "Owner", admin: "Admin", member: "Member", guest: "Guest" };
const roleTone = { owner: "green", admin: "blue" };
const serviceIcon = { files: "folder", git: "branch", photos: "photos", movies: "film", music: "music" };
const rungLevel = { read: 1, comment: 2, write: 3, manage: 4, owner: 5 };
const RUNGS = [
  { value: "read", label: "Read", line: "See it" },
  { value: "comment", label: "Comment", line: "Read, discuss and organise" },
  { value: "write", label: "Write", line: "Change content" },
  { value: "manage", label: "Manage", line: "Settings and sharing" },
];
const ROLES = [
  { value: "guest", label: "Guest", line: "See it", tag: "Read" },
  { value: "member", label: "Member", line: "Change content", tag: "Write" },
  { value: "admin", label: "Admin", line: "Settings and sharing", tag: "Manage", tone: "blue" },
  { value: "owner", label: "Owner", line: "Delete and hand over", tone: "green" },
];
// a role and the rung it gives, either way, as How much changes with What
const alike = { guest: "read", member: "write", admin: "manage", owner: "manage", read: "guest", comment: "guest", write: "member", manage: "admin" };

function section(title, body, ...buttons) {
  const head = buttons.some(Boolean)
    ? el("div", { className: "sect-head" }, el("h2", { text: title }), el("div", { className: "buttons" }, ...buttons))
    : el("h2", { text: title });
  return el("section", { className: "sect" }, head, body);
}

const rows = (...children) => el("div", { className: "card rows" }, ...children);
const empty = (text) => el("div", { className: "empty", text });
const button = (label, onclick) => el("c-button", { label, variant: "secondary", size: "small", onclick });

function mark(v) {
  return el("span", { className: `org-mark ${v.kind}`, text: (v.title || "?").slice(0, 1).toUpperCase(), ariaHidden: "true" });
}

function head(v) {
  const badge = v.role
    ? el("c-badge", { text: roleLabel[v.role], tone: roleTone[v.role] ?? "grey" })
    : v.mine?.[0] ? el("c-badge", { text: `${v.mine[0].label} · ${v.mine[0].rungLabel}`, tone: "grey" }) : null;
  return el("h1", { className: "page-title org-head" }, mark(v), v.title, badge);
}

// what is opened over the list, for the page itself: an organisation, or a
// person in it, with its title (none before it was read) and the way back
export function orgInside(p) {
  if (!p.org) return null;
  const v = views.get(p.org);
  if (!p.person) return { up: "Organisations", onup: () => go("settings", { tab: "orgs" }), head: v && head(v) };
  const who = v?.people?.find((x) => x.key === p.person);
  return { up: v?.title ?? "Back", onup: () => go("settings", tabOf(p.org)),
    head: who && el("div", { className: "me-line" }, el("span", { className: "avatar", text: who.username.slice(0, 1).toUpperCase(), ariaHidden: "true" }),
      el("span", { className: "names" }, el("h1", { className: "page-title", text: who.username }), el("span", { text: `${who.username}@${status.mailDomain}` }))) };
}

// a grant as a row: what, where, how much
function grantRow(g) {
  return el("c-row", {
    icon: g.service ? serviceIcon[g.service] : "all", title: g.label, meta: g.place,
    badge: g.rungLabel, badgeTone: g.rung === "manage" ? "blue" : "grey",
  });
}

// what someone loses when a grant is taken back, in words
function lost(v, who, g) {
  const where = g.service === null ? `everything in ${v.title}` : g.at?.service ? `${v.title}'s ${g.label}` : g.label;
  return `${who} loses ${g.rungLabel} on ${where}.`;
}

const pinField = () => (status.needsPin ? el("c-pin", { id: "again", label: "Device PIN" }) : null);

// whose storage it uses: cards to pick from, or a row with Change (a family).
// `leaving` is sent back as it was set
function storagePart(v, tab) {
  const s = v.settings;
  const owners = v.owners.length === 1 ? `${v.owners[0]}'s storage` : "The owners' storage";
  const opts = [
    { value: "owners", label: owners, line: v.owners.length === 1 ? "The owner" : "The owners" },
    { value: "shared", label: "Shared", line: `Everyone in ${v.title}` },
  ];
  const cards = () => {
    const c = el("c-choice", { options: opts.map((o) => ({ ...o, disabled: !v.can.configure })), value: s.storage, cols: 2, ariaLabel: "Storage" });
    c.addEventListener("change", async (e) => {
      try {
        await act(v.id, { do: "configure", storage: e.detail, leaving: s.leaving });
        toast("Saved");
      } catch (x) { fail(x); }
      go("settings", tab);
    });
    return c;
  };
  if (v.kind === "work" && v.can.configure) return section("Storage", cards());
  const row = el("c-row", { icon: "box", title: opts.find((o) => o.value === s.storage)?.label ?? "" });
  const body = rows(row);
  if (v.can.configure) {
    row.update({ action2: "Change" });
    row.onaction2 = () => body.replaceWith(cards());
  }
  return section("Storage", body);
}

function leaveRow(v) {
  const row = el("c-row", { icon: "person", title: `Leave ${v.title}`, action: "Leave", danger: true, confirm: `Leave ${v.title}?` });
  row.onaction = async () => {
    try {
      await act(v.id, { do: "leave" });
      views.delete(v.id);
      toast(`You left ${v.title}`);
      loadSpaces();
      await loadOrgs();
      go("settings", { tab: "orgs" });
    } catch (e) { fail(e); }
  };
  return section("Leave", rows(row));
}

function orgPage(v) {
  const tab = tabOf(v.id);
  // with grants only: what was granted, and nothing of anyone else
  if (v.grantsOnly) {
    return [section("Your access", v.mine.length ? rows(...v.mine.map(grantRow)) : rows(empty("Nothing granted"))),
      v.can.leave ? leaveRow(v) : null];
  }
  const people = v.people.map((p) => {
    const row = el("c-row", {
      icon: "person", title: p.username,
      meta: p.me ? "You" : p.role ? (p.teams.join(", ") || undefined) : "No role",
      badge: p.role ? roleLabel[p.role] : p.summary ?? undefined,
      badgeTone: p.role ? roleTone[p.role] ?? "grey" : "grey",
    });
    if (p.canChange) {
      row.update({ action2: "Change" });
      row.onaction2 = () => go("settings", { ...tab, person: p.key });
    }
    if (p.canRemove) {
      row.update({ action: "Remove", danger: true, confirm: `Remove ${p.username} from ${v.title}?`, askPin: status.needsPin });
      row.onaction = async () => {
        try {
          await act(v.id, { do: "remove", person: p.key, pin: status.needsPin ? take("again") : null });
          toast(`${p.username} removed`);
          go("settings", tab);
        } catch (e) { fail(e); }
      };
    }
    return row;
  });
  for (const i of v.invited ?? []) {
    const row = el("c-row", { icon: "person", title: i.username, meta: i.gives, badge: i.accepted ? "Accepted" : "Invited", badgeTone: i.accepted ? "green" : "grey",
      action: "Withdraw", danger: true, confirm: `Withdraw ${i.username}'s invitation?` });
    row.onaction = async () => {
      try {
        await act(v.id, { do: "withdraw", person: i.key });
        toast("Invitation withdrawn");
        go("settings", tab);
      } catch (e) { fail(e); }
    };
    people.push(row);
  }
  const teams = v.teams.map((t) => {
    const row = el("c-row", {
      icon: "team", title: t.name, meta: t.people.map((x) => x.username).join(", ") || undefined,
      badge: t.summary ?? undefined, badgeTone: t.grants.some((g) => g.rung === "manage") ? "blue" : "grey",
    });
    if (t.canChange) {
      row.update({ action2: "Change" });
      row.onaction2 = () => go("orgTeam", { org: v.id, team: t.id });
    }
    if (t.canDrop) {
      row.update({ action: "Remove", danger: true, confirm: `Remove the ${t.name} team?`, askPin: status.needsPin });
      row.onaction = async () => {
        try {
          await act(v.id, { do: "dropTeam", team: t.id, pin: status.needsPin ? take("again") : null });
          toast(`${t.name} removed`);
          go("settings", tab);
        } catch (e) { fail(e); }
      };
    }
    return row;
  });
  return [section("People", rows(...people), v.can.add ? button("Add a person", () => go("orgAdd", { org: v.id })) : null),
    teams.length || v.can.teams
      ? section("Teams", teams.length ? rows(...teams) : rows(empty("No teams yet")), v.can.teams ? button("New team", () => go("orgTeam", { org: v.id })) : null)
      : null,
    storagePart(v, tab),
    v.role !== "owner" && v.can.leave ? leaveRow(v) : null];
}

// one person: their role, their grants, and taking them out
function personPage(v, key) {
  const tab = tabOf(v.id);
  const p = v.people.find((x) => x.key === key);
  if (!p) return [empty("Not in this organisation")];
  const ok = Object.fromEntries(p.roles.map((r) => [r.role, r.ok]));
  const role = el("c-choice", {
    cols: 5, value: p.role ?? "none", ariaLabel: "Role",
    options: [{ value: "none", label: "No role", line: "Grants only", disabled: Boolean(p.role) },
      ...ROLES.map((r) => ({ value: r.value, label: r.label, tag: r.tag, tone: r.tone, disabled: !ok[r.value] }))],
  });
  // a new role asks again: the device PIN under the cards where the key store wants it
  const asking = el("div", { className: "org-ask", hidden: true });
  let wanted = null;
  const setRole = async () => {
    try {
      await act(v.id, { do: "setRole", person: p.key, role: wanted, pin: status.needsPin ? take("again") : null });
      toast(views.get(v.id)?.invited?.some((i) => i.key === p.key) ? `${p.username} is invited` : `${p.username} is ${wanted === "admin" ? "an" : "a"} ${wanted}`);
    } catch (err) { fail(err); }
    go("settings", { ...tab, person: p.key });
  };
  role.addEventListener("change", (e) => {
    wanted = e.detail;
    if (!status.needsPin) { setRole(); return; }
    asking.replaceChildren(el("c-pin", { id: "again", label: "Device PIN" }),
      el("div", { className: "buttons" },
        el("c-button", { label: "Keep", variant: "secondary", size: "small", onclick: () => go("settings", { ...tab, person: p.key }) }),
        el("c-button", { label: `Make ${p.username} ${wanted === "admin" ? "an" : "a"} ${wanted}`, size: "small", onclick: setRole })));
    asking.hidden = false;
  });
  const grants = p.grants.map((g) => {
    const row = grantRow(g);
    if (g.canTake) {
      row.update({ action2: "Change", action: "Remove", danger: true, confirm: lost(v, p.username, g), askPin: status.needsPin });
      row.onaction2 = () => go("orgAdd", { org: v.id, person: p.key, at: g.at, rung: g.rung });
      row.onaction = async () => {
        try {
          await act(v.id, { do: "ungrant", who: { person: p.key }, at: g.at, pin: status.needsPin ? take("again") : null });
          toast("Taken back");
          go("settings", { ...tab, person: p.key });
        } catch (e) { fail(e); }
      };
    }
    return row;
  });
  let out = null;
  if (p.canRemove) {
    const row = el("c-row", {
      icon: "person", title: `Remove from ${v.title}`,
      meta: `Their things stay with ${v.title}`,
      action: "Remove", danger: true, confirm: `Remove ${p.username} from ${v.title}?`, askPin: status.needsPin,
    });
    row.onaction = async () => {
      try {
        await act(v.id, { do: "remove", person: p.key, pin: status.needsPin ? take("again") : null });
        toast(`${p.username} removed`);
        go("settings", tab);
      } catch (e) { fail(e); }
    };
    out = section("Remove", rows(row));
  }
  return [
    section("Role", el("div", { className: "org-role" }, role, asking)),
    section("Grants", grants.length ? rows(...grants) : rows(empty("No grants")),
      v.can.add ? button("Add a grant", () => go("orgAdd", { org: v.id, person: p.key })) : null),
    out,
  ];
}

// one organisation's page: from what was last read, then read again
function orgTab(id, p) {
  const box = el("c-sections", { className: "tab org-tab" });
  let shown = views.get(id);
  const draw = (v) => box.replaceChildren(...(p.person ? personPage(v, p.person) : orgPage(v)).filter(Boolean));
  if (shown) draw(shown);
  else box.replaceChildren(empty("Loading…"));
  readOrg(id).then((v) => {
    if (!box.isConnected || same(v, shown)) return;
    // read for the first time, or under another name: the page's title with it
    if (shown?.title !== v.title) { go("settings", { tab: "orgs", ...p }); return; }
    shown = v;
    draw(v);
  }).catch((e) => { if (!shown) box.replaceChildren(says(empty(""), e)); });
  return box;
}

// one somebody added this person to, waiting for their own yes
// (accounts.md, Organisations)
function invitation(o) {
  const row = el("c-row", { icon: o.kind === "family" ? "team" : "all", title: o.title,
    meta: "Accept to join its private network and game servers", badge: roleLabel[o.role] ?? "Grants", badgeTone: roleTone[o.role] ?? "grey",
    action2: "Accept", action: "Leave", danger: true, confirm: `Leave ${o.title}?` });
  row.onaction2 = async () => {
    try {
      await invoke("people", { action: { do: "acceptOrg", org: o.id } });
      toast(`You joined ${o.title}`);
      loadSpaces();
      await loadOrgs();
    } catch (e) { fail(e); }
  };
  row.onaction = async () => {
    try {
      await act(o.id, { do: "leave" });
      views.delete(o.id);
      toast(`You left ${o.title}`);
      loadSpaces();
      await loadOrgs();
    } catch (e) { fail(e); }
  };
  return row;
}

// one this person is invited to: they are in it after their yes, once a
// device of who may take them in is on
function invite(i) {
  const row = el("c-row", { icon: i.kind === "family" ? "team" : "all", title: i.title,
    meta: i.accepted ? `You are in once ${i.by ?? i.title} is online` : i.by ? `From ${i.by}` : undefined,
    badge: i.accepted ? "Accepted" : i.gives, badgeTone: i.accepted ? "green" : roleTone[i.role] ?? "grey",
    action2: i.accepted ? undefined : "Accept", action: "Decline", danger: true, confirm: `Decline ${i.title}?` });
  const say = (yes) => async () => {
    try {
      await invoke("org", { action: { do: "answer", id: i.id, shown: i.shown, yes } });
      toast(yes ? `You accepted ${i.title}` : `You declined ${i.title}`);
    } catch (e) { fail(e); }
    await loadSpaces();
  };
  row.onaction2 = say(true);
  row.onaction = say(false);
  return row;
}

// Settings, Organisations: the families, then the other organisations,
// each group with its own New and left out when the person has none (its
// New then waits below); one opened is its own page (`p.org`), a person in
// it `p.person`
export function orgsTab(p) {
  if (p.org) return orgTab(p.org, p);
  const box = el("c-sections", { className: "tab org-list" });
  const group = (title, l, kind) => section(title, rows(...l.map((o) => {
    const row = el("c-row", { icon: o.kind === "family" ? "team" : "all", title: o.title,
      badge: o.role ? roleLabel[o.role] : "Grants", badgeTone: roleTone[o.role] ?? "grey", action2: "Open" });
    row.onaction2 = () => go("settings", tabOf(o.id));
    // a record other than the one first seen: said, never opened
    if (o.error) row.update({ meta: String(failure(o.error)), badge: undefined, action2: undefined });
    return row;
  })), button(kind === "family" ? "New family" : "New organisation", () => go("orgFound", { kind })));
  loadSpaces();
  watch(box, () => {
    if (!list) {
      box.replaceChildren(unread ? el("c-empty", { failure: unread, action: el("c-button", { label: "Try again", variant: "secondary", onclick: () => loadOrgs() }) }) : rows(empty("Loading…")));
      return;
    }
    if (!list.length && !invitations().length) {
      box.replaceChildren(el("section", { className: "sect wide" }, el("c-empty", { icon: "team", title: "No families or organisations yet",
        action: el("div", { className: "org-new" }, button("New family", () => go("orgFound", { kind: "family" })), button("New organisation", () => go("orgFound", { kind: "work" }))) })));
      return;
    }
    const asked = list.filter((o) => o.asked);
    const families = list.filter((o) => o.kind === "family");
    const work = list.filter((o) => o.kind !== "family");
    const missing = [!families.length ? button("New family", () => go("orgFound", { kind: "family" })) : null,
      !work.length ? button("New organisation", () => go("orgFound", { kind: "work" })) : null].filter(Boolean);
    box.replaceChildren(...[asked.length || invitations().length ? section("Invitations", rows(...invitations().map(invite), ...asked.map(invitation))) : null,
      families.length ? group("Family", families, "family") : null,
      work.length ? group("Organisations", work, "work") : null,
      missing.length ? el("div", { className: "org-new" }, ...missing) : null].filter(Boolean));
  });
  loadOrgs();
  return box;
}

// a change on a page of its own: back to the organisation, a card
function flow(back, title, ...children) {
  return el("div", { className: "flow wide org-flow" },
    el("div", {}, el("button", { type: "button", className: "back-link", onclick: back.go }, icon("back"), back.label)),
    el("div", { className: "card-in" }, el("h1", { text: title }), ...children));
}

function form(fn, ...children) {
  const problem = el("c-notice", { tone: "warn", hidden: true });
  const f = el("form", { noValidate: true }, ...children, problem);
  f.addEventListener("submit", async (e) => {
    e.preventDefault();
    problem.hidden = true;
    const buttons = [...f.querySelectorAll("c-button")];
    for (const b of buttons) b.disabled = true;
    try { await fn(); } catch (err) { problem.failure = err; problem.hidden = false; } finally { for (const b of buttons) b.disabled = false; }
  });
  return f;
}

function fieldset(legend, ...children) {
  return el("fieldset", { className: "org-set" }, el("legend", { text: legend }), ...children);
}

// What and How much: everything, a service or one thing; a role or a rung.
// `roles`: How much for everything is a role (a person new to it)
function whatHow(v, { roles, at, rung, fixed }) {
  const things = v.things ?? [];
  // a person new to a family starts as its members do: a member, of everything
  const member = roles && v.kind === "family" && v.can.roles.includes("member");
  const startWhat = at === undefined ? (member ? "everything" : "service") : at === "everything" ? "everything" : at.service ? "service" : "thing";
  let what = startWhat;
  let service = at?.service ?? "git";
  let how = rung ?? (roles && startWhat === "everything" ? "member" : "write");
  const whatCards = el("c-choice", { cols: 3, value: what, ariaLabel: "What", options: [
    { value: "everything", label: "Everything", line: `All of ${v.title}`, disabled: fixed && startWhat !== "everything" },
    { value: "service", label: "One service", line: "Files, Git or Photos", disabled: fixed && startWhat !== "service" },
    { value: "thing", label: "One thing", line: "A repository, folder or album", disabled: !things.length || (fixed && startWhat !== "thing") },
  ] });
  const serviceCards = el("c-choice", { cols: 3, value: service, ariaLabel: "Service", options: [
    { value: "files", label: "Files", disabled: fixed && service !== "files" },
    { value: "git", label: "Git", disabled: fixed && service !== "git" },
    { value: "photos", label: "Photos", disabled: fixed && service !== "photos" },
  ] });
  const groups = [["git", "Repositories"], ["files", "Folders"], ["photos", "Albums"]]
    .map(([s, title]) => ({ title, options: things.filter((t) => t.service === s).map((t) => ({ value: JSON.stringify(t.at), label: t.label })) })).filter((g) => g.options.length);
  const thingPick = el("c-select", { className: "org-which", label: "Which one", disabled: Boolean(fixed), options: groups, value: at?.thing ? JSON.stringify(at) : groups[0]?.options[0].value });
  const howCards = el("c-choice", { cols: 1, ariaLabel: "How much" });
  const place = () => (what === "everything" ? "everything" : what === "service" ? { service } : JSON.parse(thingPick.value || "null"));
  const mine = () => (what === "everything" ? v.rungs.everything : Math.max(v.rungs.everything, v.rungs[what === "service" ? service : place()?.thing?.[0]] ?? 0));
  const drawHow = () => {
    const asRoles = roles && what === "everything";
    const opts = asRoles
      ? ROLES.map((r) => ({ ...r, disabled: !v.can.roles.includes(r.value) }))
      : RUNGS.map((r) => ({ ...r, disabled: mine() < rungLevel.manage || rungLevel[r.value] > mine() }));
    if (!opts.some((o) => o.value === how && !o.disabled)) {
      const near = alike[how];
      how = opts.find((o) => o.value === near && !o.disabled)?.value ?? opts.find((o) => !o.disabled)?.value ?? opts[0].value;
    }
    howCards.update({ options: opts, value: how });
    serviceCards.hidden = what !== "service";
    thingPick.hidden = what !== "thing";
  };
  whatCards.addEventListener("change", (e) => { what = e.detail; drawHow(); });
  serviceCards.addEventListener("change", (e) => { service = e.detail; drawHow(); });
  thingPick.addEventListener("change", drawHow);
  howCards.addEventListener("change", (e) => { how = e.detail; });
  drawHow();
  return {
    parts: [fieldset("What", whatCards, serviceCards, thingPick), fieldset("How much", howCards)],
    get: () => (roles && what === "everything" ? { role: how } : { rung: how, at: place() }),
  };
}

// an organisation's view for a page of its own: as last read, else read first
function withView(id, render) {
  const v = views.get(id);
  if (v) return render(v);
  const box = el("div", { className: "flow" }, empty("Loading…"));
  readOrg(id).then((nv) => { if (box.isConnected) box.replaceWith(render(nv)); }).catch((e) => box.replaceChildren(says(empty(""), e)));
  return box;
}

// a person in, or a grant for someone already in
const orgAdd = {
  frame: "app",
  service: "Settings",
  sub: true,
  render(p) {
    return withView(p.org, (v) => {
      const tab = tabOf(v.id);
      const who = p.person ? v.people.find((x) => x.key === p.person) : null;
      const back = who ? { label: who.username, go: () => go("settings", { ...tab, person: who.key }) } : { label: v.title, go: () => go("settings", tab) };
      const username = who ? null : picker({ people: (action) => invoke("people", { action }), id: "org-username", label: "Username", without: v.people.map((x) => x.key), autofocus: true });
      const wh = whatHow(v, { roles: !who, at: p.at, rung: p.rung, fixed: Boolean(p.at) });
      const title = who ? (p.at ? `${who.username}'s grant` : `Add a grant for ${who.username}`) : `Add a person to ${v.title}`;
      return flow(back, title, form(async () => {
        const chosen = wh.get();
        if (who) {
          await act(v.id, { do: "grant", who: { person: who.key }, ...chosen, pin: status.needsPin ? take("again") : null });
          toast("Saved");
          go("settings", { ...tab, person: who.key });
        } else {
          const { name } = await username.pick();
          await act(v.id, { do: "add", username: name, ...chosen, pin: status.needsPin ? take("again") : null });
          toast(views.get(v.id)?.invited?.some((i) => i.username === name) ? `${name} is invited` : `${name} added`);
          go("settings", tab);
        }
      }, username, ...wh.parts, pinField(), el("c-button", { label: who ? "Save" : "Add", type: "submit", full: true })));
    });
  },
  back() { go("settings"); return true; },
};

// a new team, or one changed: its people and one grant
const orgTeam = {
  frame: "app",
  service: "Settings",
  sub: true,
  render(p) {
    return withView(p.org, (v) => {
      const tab = tabOf(v.id);
      const team = p.team === undefined ? null : v.teams.find((t) => t.id === p.team);
      // a team keeps its name (the record has no renaming): asked only when new
      const name = team ? null : el("c-field", { id: "team-name", label: "Team name", placeholder: "Design", autofocus: true });
      const people = el("c-chips", { id: "team-people", label: "People", placeholder: "Add a person" });
      if (team) people.value = team.people.map((x) => x.username);
      const g = team?.grants[0];
      const wh = whatHow(v, { roles: false, at: g?.at, rung: g?.rung });
      const f = form(async () => {
        people.commit();
        const chosen = wh.get();
        if (!team) {
          const n = name.value.trim();
          await act(v.id, { do: "addTeam", name: n, people: people.value, ...chosen, pin: status.needsPin ? take("again") : null });
          toast(`${n} made`);
          go("settings", tab);
          return;
        }
        // the whole change at once, asked again once
        const was = team.people.map((x) => x.username);
        const now = people.value;
        const regrant = !g || !same(g.at, chosen.at) || g.rung !== chosen.rung;
        await act(v.id, {
          do: "editTeam", team: team.id,
          join: now.filter((x) => !was.includes(x)),
          part: team.people.filter((y) => !now.includes(y.username)).map((y) => y.key),
          ungrant: g && !same(g.at, chosen.at) ? g.at : null,
          ...(regrant ? chosen : {}),
          pin: status.needsPin ? take("again") : null,
        });
        toast("Saved");
        go("settings", tab);
      }, name, people, ...wh.parts, pinField(), el("c-button", { label: team ? "Save" : "Create team", type: "submit", full: true }));
      return flow({ label: v.title, go: () => go("settings", tab) }, team ? team.name : "New team", f);
    });
  },
  back() { go("settings"); return true; },
};

// founding one: a family or another organisation, as the group it was
// started from says; its name
const orgFound = {
  frame: "app",
  service: "Settings",
  sub: true,
  render(p) {
    const kind = p.kind === "family" ? "family" : "work";
    const name = el("c-field", { id: "org-name", label: "Name", placeholder: kind === "family" ? "ourfamily" : "acme", autofocus: true });
    return flow({ label: "Organisations", go: () => go("settings", { tab: "orgs" }) }, kind === "family" ? "New family" : "New organisation", form(async () => {
      const v = await invoke("org", { action: { do: "found", name: name.value.trim().toLowerCase(), kind } });
      views.set(v.id, v);
      loadSpaces();
      await loadOrgs();
      toast(`${v.title} made`);
      go("settings", tabOf(v.id));
    }, name, el("c-button", { label: "Create", type: "submit", full: true })));
  },
  back() { go("settings", { tab: "orgs" }); return true; },
};

export const screens = { orgAdd, orgTeam, orgFound };
