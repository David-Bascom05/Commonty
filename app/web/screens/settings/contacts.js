// Recovery contacts (docs/design/accounts.md): who may open a person's things
// after a wait, and what; and being somebody's. The app decides what may be
// done and what goes in (app/recovery); this draws it. Nothing of it is here
// while the app says it doesn't show
"use strict";

import { el } from "../../kit/dom.js";
import { failure, says } from "../../kit/failure.js";
import { popup } from "../../kit/popup.js";
import { invoke, take, status, go, toast, fail, here, size, refresh } from "../../app.js";
import { built } from "../../apps.js";

const recovery = (action) => invoke("recovery", { action });
const section = (title, body, ...buttons) => el("section", { className: "sect" },
  buttons.length ? el("div", { className: "sect-head" }, el("h2", { text: title }), el("div", { className: "buttons" }, ...buttons)) : el("h2", { text: title }), body);
const rows = (...r) => el("div", { className: "card rows" }, ...r);
const needsPin = () => Boolean(status?.needsPin);
const day = (secs) => new Date(secs * 1000).toLocaleDateString([], { day: "numeric", month: "long", year: "numeric" });
const moment = (secs) => new Date(secs * 1000).toLocaleString([], { day: "numeric", month: "long", hour: "numeric", minute: "2-digit" });
const appOf = (key) => built().find((a) => a.key === key) ?? { name: key[0].toUpperCase() + key.slice(1), icon: "all" };
const nameOf = (c) => c?.name ?? "Your contact";

// what was last read; nothing of it outlives a lock
let page = null;
let redraw = null;
window.addEventListener("commonty-locked", () => { page = redraw = null; });
window.addEventListener("commonty-changed", (e) => {
  if (here() === "settings" && e.detail?.services?.includes("recovery")) redraw?.();
});

async function act(action, said) {
  try {
    page = await recovery(action);
    if (said) toast(said);
  } catch (e) { fail(e); }
  redraw?.(page);
}

const BADGES = { invited: ["Not answered yet", "grey"], named: ["Soon", "grey"], refused: ["Ready", "green"], ready: ["Ready", "green"], asks: ["Asks", "amber"], open: ["Open", "amber"] };

// how things stand between the person and the contact, in one line
function stands(c) {
  const who = nameOf(c);
  return { invited: `Waits until ${who}'s app answers.`,
    named: `Can ask from ${day(c.until)}.`,
    refused: `Can ask again from ${day(c.until)}.`,
    ready: `Can ask, and then waits ${c.days} days.`,
    asks: `Asked on ${day(c.since)}. Opens on ${moment(c.until)} unless you say no.`,
    open: `Can look since ${moment(c.since)}.` }[c.state];
}

/** Whether there is anything of it, as far as was read */
export const contactShows = () => Boolean(page?.shows);

/** The section in Settings, Account: there only when the app says it shows */
export function contactSection() {
  const list = rows();
  const sect = section("Recovery contact", list);
  sect.hidden = true;
  const draw = (v) => {
    page = v;
    sect.hidden = !v?.shows;
    if (sect.hidden) return;
    const c = v.contact;
    const mine = el("c-row", { icon: "person", title: c ? nameOf(c) : "Somebody you trust", meta: c ? stands(c) : "Can open what you choose, after a wait.",
      badge: c ? BADGES[c.state][0] : undefined, badgeTone: c ? BADGES[c.state][1] : undefined, action: c ? "Open" : "Choose" });
    mine.onaction = () => go("settings", { tab: "account", contact: "mine" });
    list.replaceChildren(mine, ...v.theirs.map((t) => {
      const r = el("c-row", { icon: "recovery", title: `You are ${t.name ?? "somebody"}'s`, badge: t.state === "asks" ? "Asked" : t.state === "open" ? "Open" : undefined, badgeTone: "amber", action: "Open" });
      r.onaction = () => go("settings", { tab: "account", contact: t.id });
      return r;
    }));
  };
  redraw = (v) => { if (v) draw(v); else recovery({ do: "list" }).then(draw, () => {}); }; // what stands there stays, and is asked for again at the next change
  recovery({ do: "list" }).then(draw, (e) => { list.replaceChildren(says(el("div", { className: "empty" }), e)); });
  return sect;
}

const themOf = (p) => page?.theirs.find((t) => t.id === p.contact);
const titleOf = (p) => (p.contact === "mine" ? "Recovery contact" : p.app ? appOf(p.app).name : themOf(p)?.name ? `${themOf(p).name}'s things` : "Their things");

/** What is opened over the Account section, if the address says so */
export function contactInside(p) {
  if (!p.contact) return null;
  const them = themOf(p);
  const up = p.app ? { up: them?.name ?? "Back", onup: () => go("settings", { tab: "account", contact: p.contact }) }
    : { up: "Account", onup: () => go("settings", { tab: "account" }) };
  return { ...up, head: el("h1", { className: "page-title", text: titleOf(p) }) };
}

export function contactBody(p) {
  const body = el("c-sections", { className: "tab contacts" }, el("div", { className: "empty", text: "Loading…" }));
  if (p.app) { redraw = null; things(body, p.contact, p.app); return body; }
  const draw = (v) => {
    page = v;
    // whose it is may be known only now
    const title = body.closest("c-settings")?.querySelector(".page-title");
    if (title) title.textContent = titleOf(p);
    body.replaceChildren(...(p.contact === "mine" ? mine(v) : theirs(v, p.contact)));
  };
  redraw = (v) => { if (v) draw(v); else recovery({ do: "list" }).then(draw, () => {}); }; // what stands there stays, and is asked for again at the next change
  if (page) draw(page);
  recovery({ do: "list" }).then(draw, (e) => { if (!page) body.replaceChildren(says(el("div", { className: "empty" }), e)); });
  return body;
}

// ---- the person's own side

function mine(v) {
  const c = v.contact;
  const notes = [];
  if (c?.state === "asks") {
    notes.push(el("div", { className: "contact-asks" }, el("c-notice", { tone: "warn", text: `${nameOf(c)} asks to open your things. They open on ${moment(c.until)} unless you say no.` }),
      el("c-button", { label: "No", size: "small", onclick: () => act({ do: "no" }, "They can't open anything") })));
  }
  if (c?.state === "open") {
    notes.push(el("div", { className: "contact-asks" }, el("c-notice", { tone: "warn", text: `${nameOf(c)} can look at what is in below.` }),
      el("c-button", { label: "Close", size: "small", onclick: () => act({ do: "no" }, "Closed") })));
  }
  if (c && v.oldApp) notes.push(el("c-notice", { tone: "warn", text: "One of your devices has an older Commonty. What you hide there stays in here until a newer one looks. Update it." }));
  return [...notes, c ? person(c) : choose(v), apps(v), means(v), paper(v)];
}

function person(c) {
  const row = el("c-row", { icon: "person", title: nameOf(c), meta: stands(c), badge: BADGES[c.state][0], badgeTone: BADGES[c.state][1],
    action: "End", danger: true, confirm: `${nameOf(c)} can no longer ask, and sees nothing.` });
  row.onaction = () => act({ do: "end" }, "You have no recovery contact");
  const wait = el("c-row", { icon: "clock", title: "Wait", meta: `${c.days} days. To change it, end this and choose again.` });
  const at = ["ready", "named", "refused"].includes(c.state) ? el("c-row", { icon: "key", title: "Open it now", meta: "Without the wait, until you close it.", action: "Open", danger: true,
    confirm: `${nameOf(c)} sees at once what is in below.`, askPin: needsPin() }) : null;
  if (at) at.onaction = () => act({ do: "open", pin: needsPin() ? take("again") : null }, "Open");
  return section("Contact", rows(row, wait, at));
}

function choose(v) {
  if (!v.friends.length) {
    const row = el("c-row", { icon: "person", title: "Choose one of your friends", meta: "You have none in Commonty yet.", action: "Add a friend" });
    row.onaction = () => go("friends");
    return section("Contact", rows(row));
  }
  const problem = el("c-notice", { tone: "warn", hidden: true });
  const who = el("c-select", { label: "Friend", value: v.friends[0].id, options: v.friends.map((f) => ({ value: f.id, label: f.name })) });
  const days = el("c-select", { label: "Wait", value: "30", options: v.waits.map((n) => ({ value: String(n), label: `${n} days` })) });
  const send = el("c-button", { label: "Choose", type: "submit" });
  const f = el("form", { className: "contact-form", noValidate: true }, who, days, needsPin() ? el("c-pin", { id: "again", label: "Device PIN" }) : null, send, problem);
  f.addEventListener("submit", async (e) => {
    e.preventDefault();
    problem.hidden = true;
    send.disabled = true;
    try {
      page = await recovery({ do: "name", person: who.value, days: Number(days.value), pin: needsPin() ? take("again") : null });
      toast("Asked them");
      redraw?.(page);
    } catch (err) { problem.failure = err; problem.hidden = false; send.disabled = false; }
  });
  return section("Contact", el("div", { className: "card" }, f));
}

// how far an app's things are, in words; only "kept" and "done" say it is so
function kept(a, c) {
  if (!a.can) return "Not yet: it can't say what you keep back.";
  if (!a.chosen) return "Not chosen";
  if (!c || c.state === "invited") return undefined;
  const n = `${a.inside.toLocaleString()} ${a.inside === 1 ? "thing" : "things"} in`;
  if (a.state === "kept") return a.on ? n : "Nothing in";
  if (a.state === "done") return a.on ? `${n}. Some boxes haven't heard yet.` : "Nothing in. Some boxes haven't heard yet.";
  if (a.state === "left") return `${a.on ? n : "Nothing in"}. Boxes you no longer have may still hold an older share.`;
  return a.on ? "Being put in…" : "Being taken out…";
}

// a contact gets an edited photo as it shows; what was cut away or covered
// only when this is on. Drawn once Photos has said how it stands
function originals() {
  const ask = (action) => invoke("photos", { action: { do: "contactOriginals", ...action } });
  const t = el("c-toggle", { label: "Originals of edited photos", hidden: true });
  ask().then((r) => { t.checked = Boolean(r.on); t.hidden = false; }, fail);
  t.addEventListener("change", (e) => ask({ on: e.detail }).then((r) => { t.checked = Boolean(r.on); }, (x) => { t.checked = !e.detail; fail(x); }));
  return el("c-row", { icon: "pen", title: "Originals of edited photos", meta: "Off: they see your edit, never what you cut away or covered.", end: t });
}

function apps(v) {
  const all = el("c-toggle", { label: "Recovery contact", checked: v.on });
  all.addEventListener("change", (e) => act({ do: "switch", on: e.detail }));
  const list = v.apps.map((a) => {
    const app = appOf(a.app);
    const t = el("c-toggle", { label: app.name, checked: a.on });
    t.addEventListener("change", (e) => act({ do: "app", app: a.app, on: e.detail }));
    const r = el("c-row", { icon: app.icon, title: app.name, meta: v.on ? kept(a, v.contact) : undefined, end: a.can && v.on ? t : undefined });
    r.dataset.app = a.app;
    return a.app === "photos" && a.on && a.can && v.on ? [r, originals()] : r;
  }).flat();
  return section("What they can open", rows(el("c-row", { icon: "recovery", title: "Let them open what is chosen here", end: all }), ...list));
}

function means(v) {
  const lines = ["They only look, and can save copies. They can't change, delete or send anything.",
    "What you hide is never in.",
    "If no device of yours is online for the whole wait, nobody can say no, and it opens.",
    v.boxes === 1 ? "Commonty, your one box and your contact together could open it sooner." : "Commonty, most of your boxes and your contact together could open it sooner."];
  return section("What it means", el("div", { className: "card" }, el("ul", { className: "means" }, ...lines.map((text) => el("li", { text })))));
}

// the page for a drawer at home: never the recovery key, only where it is
function paper(v) {
  const row = el("c-row", { icon: "print", title: "A page for your papers", meta: "What Commonty is, and what to do first. Never your recovery key.", action: "Print" });
  row.onaction = () => {
    const c = v.contact;
    const line = () => el("span", { className: "blank" });
    const said = el("div", { className: "print-this recovery-paper" },
      el("h1", { text: `${v.me}'s Commonty` }),
      el("p", { text: "Commonty keeps photos, files, mail and passwords, locked. Nobody who runs it can open them or reset anything." }),
      el("h2", { text: "First" }),
      el("ol", {},
        el("li", { text: "Leave the devices and the boxes on. Don't reset or sell them." }),
        el("li", { text: "Look for the recovery key. It opens everything, in the app from commonty.org." }),
        c ? el("li", { text: `Or ask ${nameOf(c)}. In their Commonty, under Settings, Account, they can ask to open what was chosen. It takes ${c.days} days.` })
          : el("li", { text: "There is no recovery contact. Without the recovery key or an unlocked device, nothing can be opened." })),
      el("h2", { text: "Write by hand" }),
      el("p", {}, "The recovery key is kept at: ", line()),
      el("p", {}, "The boxes stand at: ", line()),
      el("p", {}, "Printed on ", day(Date.now() / 1000), "."));
    const shown = popup({ title: "A page for your papers", body: el("div", { className: "paper-shown" }, said,
      el("div", { className: "buttons" }, el("c-button", { label: "Print", icon: "print", onclick: () => print() }))) });
    return shown;
  };
  return section("On paper", rows(row));
}

// ---- being somebody's contact

function theirs(v, id) {
  const t = v.theirs.find((x) => x.id === id);
  if (!t) return [el("div", { className: "empty", text: "You are not their recovery contact any more." })];
  const who = t.name ?? "They";
  const due = t.state === "asks" && Date.now() / 1000 >= t.until;
  const meta = { named: `You can ask from ${t.until ? day(t.until) : ""}.`, refused: `They said no. You can ask again from ${t.until ? day(t.until) : ""}.`,
    ready: `Ask only if ${who} can't. They are told, and can say no for ${t.days} days.`,
    asks: due ? "The wait is over." : `You asked on ${day(t.since)}. It opens on ${moment(t.until ?? t.since)} unless they say no.`,
    open: `Open since ${moment(t.since)}. You can look, and save copies.` }[t.state];
  const row = el("c-row", { icon: "recovery", title: `${who} chose you`, meta, action: t.state === "ready" ? "Ask" : undefined, danger: true, confirm: `All of ${who}'s devices are told.` });
  row.onaction = () => act({ do: "askThem", person: id }, "Asked");
  const out = [section("Recovery contact", rows(row))];
  if (t.state === "open" || due) {
    const list = rows(el("div", { className: "empty", text: "Looking…" }));
    out.push(section("What you can open", list));
    letIn(list, id, v.apps.map((a) => a.app));
  }
  return out;
}

// the apps something was let in of, one asked after the other: the first ask
// is what opens it. One that fails says why, and is never left out
async function letIn(list, person, apps) {
  const found = [];
  for (const key of apps) {
    const app = appOf(key), r = el("c-row", { icon: app.icon, title: app.name });
    r.dataset.app = key;
    r.onaction = () => go("settings", { tab: "account", contact: person, app: key });
    try {
      const { all } = await recovery({ do: "look", person, app: key, from: 0, count: 1 });
      if (!all) continue;
      r.update({ meta: `${all.toLocaleString()} ${all === 1 ? "thing" : "things"}`, action: "Open" });
    } catch (e) { r.update({ meta: String(failure(e)), action: "Try again" }); }
    if (!list.isConnected) return;
    found.push(r);
    list.replaceChildren(...found);
  }
  if (!found.length) list.replaceChildren(el("div", { className: "empty", text: "Nothing was let in." }));
}

const AT_ONCE = 100;
async function things(body, person, app) {
  const of = { person, app };
  const list = rows();
  const more = el("c-button", { label: "Show more", variant: "secondary", hidden: true });
  let shown = 0;
  const save = async (one) => {
    const r = await recovery({ do: "save", ...of, things: [one.id] });
    toast(`Saved to Files: ${r.saved[0]}`);
  };
  const next = async () => {
    more.disabled = true;
    try {
      const v = await recovery({ do: "look", ...of, from: shown, count: AT_ONCE });
      if (!body.isConnected) return;
      if (!v.all) { body.replaceChildren(el("div", { className: "empty", text: "Nothing of this was let in." })); return; }
      if (!shown) body.replaceChildren(el("section", { className: "sect wide" }, el("h2", { text: `${v.all.toLocaleString()} ${v.all === 1 ? "thing" : "things"}` }), list, more));
      shown += v.things.length;
      list.append(...v.things.map((one) => {
        const r = el("c-row", { icon: one.kind?.startsWith("image/") ? "photos" : one.kind?.startsWith("video/") ? "film" : one.file ? "file" : appOf(app).icon, title: one.title || "Without a name",
          meta: [one.at ? day(one.at) : "", one.size ? size(one.size) : ""].filter(Boolean).join(" · ") || undefined, action: "Save a copy",
          action2: one.kind?.startsWith("image/") || !one.file ? "Look" : undefined });
        r.onaction = () => save(one).catch(fail);
        r.onaction2 = () => look(of, one, save).catch(fail);
        return r;
      }));
      more.hidden = shown >= v.all;
    } catch (e) {
      if (shown) fail(e); else body.replaceChildren(says(el("div", { className: "empty" }), e));
    } finally { more.disabled = false; }
  };
  more.onclick = next;
  await next();
}

async function look(of, one, save) {
  const t = await recovery({ do: "thing", ...of, thing: one.id });
  const facts = Object.entries(t.more ?? {});
  popup({ title: t.title || "Without a name", body: el("div", { className: "their-thing" },
    t.picture ? el("img", { src: `data:image/jpeg;base64,${t.picture}`, alt: t.title }) : null,
    facts.length ? el("dl", {}, ...facts.flatMap(([k, x]) => [el("dt", { text: k }), el("dd", { text: x })])) : null,
    el("div", { className: "buttons" }, el("c-button", { label: "Save a copy", variant: "secondary", onclick: () => save(one).catch(fail) }))) });
}

/** On Home, on every device: the contact asks, or looks. Null: neither */
export function contactNote() {
  const c = status.account?.contact;
  if (c?.state === "named" && !c.byMe) {
    return el("div", { className: "home-check" }, el("c-notice", { tone: "warn", text: `Another of your devices chose a recovery contact. They can ask from ${day(c.until)}. If this wasn't you, end it.` }),
      el("c-button", { label: "Look", variant: "secondary", size: "small", onclick: () => go("settings", { tab: "account", contact: "mine" }) }));
  }
  if (c?.state !== "asks" && c?.state !== "open") return null;
  const asks = c.state === "asks";
  const no = el("c-button", { label: asks ? "No" : "Close", size: "small" });
  no.onclick = async () => {
    no.disabled = true;
    try {
      await recovery({ do: "no" });
      await refresh();
      toast(asks ? "They can't open anything" : "Closed");
      go("home");
    } catch (e) { fail(e); no.disabled = false; }
  };
  return el("div", { className: "home-check" }, el("c-notice", { tone: "warn", text: asks
    ? `Your recovery contact asks to open your things. They open on ${moment(c.until)} unless you say no.`
    : "Your recovery contact can look at what you chose." }),
  no);
}
