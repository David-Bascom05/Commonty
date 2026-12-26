// Friends (docs/design/people.md): who said yes, who asks, adding someone by
// their exact username or a link, and who may ask. The app decides what may
// be done; this page shows it. Nobody is listed who is not in the person's
// own list
"use strict";

import "../../kit/choice.js";
import { el, icon } from "../../kit/dom.js";
import { popup, confirmPopup } from "../../kit/popup.js";
import { invoke, status, here, when, toast, fail, friendsWait } from "../../app.js";
import { drawQr } from "../signin/signin.js";

const people = (action) => invoke("people", { action });
const LINK = "https://commonty.org/friend#";

// what was last read, and who was looked up; nothing of it outlives a lock
let list = null;
let found = null;
let page = null;
window.addEventListener("commonty-locked", () => { list = found = page = null; });

function read(l) {
  list = l;
  friendsWait(l.asks.length);
  draw();
}

// a choice about someone, the list as it is after it
async function act(action, said) {
  try {
    read(await people(action));
    if (said) toast(said);
  } catch (e) { fail(e); throw e; }
}

const nameOf = (p) => p.name ?? "A closed account";
const avatar = (p) => el("span", { className: "avatar", text: (p.name ?? "?").slice(0, 1).toUpperCase(), ariaHidden: "true" });
function button(label, onclick, variant = "secondary") {
  const b = el("c-button", { label, variant, size: "small" });
  b.onclick = async () => {
    b.disabled = true;
    try { await onclick(); } catch { /* said already */ }
    b.disabled = false;
  };
  return b;
}
function row(p, meta, ...acts) {
  return el("div", { className: "who-row", dataset: { person: p.id } }, avatar(p),
    el("span", { className: "body" }, el("span", { className: "name", text: nameOf(p), title: nameOf(p) }),
      meta ? el("span", { className: "meta", text: meta }) : null),
    el("span", { className: "acts" }, ...acts));
}
const sect = (title, rows, id) => (rows.length
  ? el("section", { className: "sect", dataset: { part: id } }, el("h2", { text: title }), el("div", { className: "card rows" }, ...rows)) : null);

const remove = (p) => confirmPopup({ title: `Remove ${nameOf(p)}?`, yes: "Remove",
  text: "You leave each other's lists. They get no message. What you shared stays shared until you stop it there.",
  onyes: () => act({ do: "remove", person: p.id }, `${nameOf(p)} removed`) });
const block = (p) => confirmPopup({ title: `Block ${nameOf(p)}?`, yes: "Block",
  text: "They can no longer ask to be your friend, and are not told. Game servers they invite you to no longer show. What you shared stays shared until you stop it there.",
  onyes: () => act({ do: "block", person: p.id }, `${nameOf(p)} blocked`) });

// what can be done with someone looked up, by how things stand with them
function foundRow({ person: p, link }) {
  const done = async (action, said) => { await act(action, said); found = null; parts.field.value = ""; drawFound(); };
  if (p.me) return row(p, "That is you.");
  if (p.state === "friend") return row(p, "You are friends.");
  if (p.state === "blocked") return row(p, "You blocked this person.", button("Unblock", () => done({ do: "unblock", person: p.id })));
  if (p.state === "wants") return row(p, "Asks to be your friend.", button("Accept", () => done({ do: "accept", person: p.id }, `You and ${nameOf(p)} are friends`), "primary"));
  if (link) return row(p, "Made this link for you.", button("Be friends", () => done({ do: "open", link }, "Sent. They are in your list once it arrives."), "primary"));
  if (p.state === "asked") return row(p, "Asked already.");
  return row(p, null, button("Ask to be friends", () => done({ do: "ask", person: p.id }, `Asked ${nameOf(p)}`), "primary"));
}

async function look(text) {
  const t = text.trim();
  if (!t) return;
  const link = t.startsWith(LINK) ? t : null;
  try {
    found = { person: await people(link ? { do: "look", link } : { do: "find", name: t }), link };
  } catch (e) { found = null; fail(e); }
  drawFound();
}

function showLink(made) {
  const qr = el("canvas", { role: "img", ariaLabel: "QR code of the link" });
  if (made.qr.length) drawQr(qr, made.qr);
  const copy = button("Copy link", async () => {
    try { await navigator.clipboard.writeText(made.address); toast("Link copied"); } catch (e) { fail(e); throw e; }
  }, "primary");
  popup({ title: "A link for one friend", className: "small", body: el("div", { className: "friend-link" },
    el("p", { text: "Whoever opens it first is your friend at once. It works once, until this time tomorrow." }),
    qr, el("code", { text: made.address }), copy) });
}

function linkRow(k, props) {
  const r = el("c-row", props);
  r.onaction = () => act({ do: "unlink", address: k.address }, "The link no longer works").catch(() => {}); // act said it
  return r;
}

// shut until asked for: a list nobody needs to look at each time
function blockedPart(blocked) {
  const all = el("details", { className: "sect", open: Boolean(parts.blockedOpen), dataset: { part: "blocked" } },
    el("summary", { className: "blocked-more", text: `Blocked (${blocked.length})` }),
    el("div", { className: "card rows" }, ...blocked.map((p) => row(p, null, button("Unblock", () => act({ do: "unblock", person: p.id }))))));
  all.addEventListener("toggle", () => { parts.blockedOpen = all.open; });
  return all;
}

const parts = {};
function drawFound() {
  parts.found.hidden = !found;
  parts.found.replaceChildren(...(found ? [foundRow(found)] : []));
}

function draw() {
  if (!page?.isConnected || !list) return;
  const l = list;
  const waits = l.usedUp ? "You have asked as many people as one month allows. The rest go next month."
    : "Something waits to be sent. It goes when your boxes can be reached.";
  parts.lists.replaceChildren(...[
    l.unsent ? el("c-notice", { tone: "wait", text: waits }) : null,
    sect("Asking to be your friend", l.asks.map((p) => row(p, `Asked ${when(p.at)}`,
      button("Block", () => { block(p); }),
      button("Decline", () => act({ do: "decline", person: p.id })),
      button("Accept", () => act({ do: "accept", person: p.id }, `You and ${nameOf(p)} are friends`), "primary"))), "asks"),
    el("section", { className: "sect", dataset: { part: "friends" } }, el("h2", { text: "Friends" }),
      el("div", { className: "card rows" }, ...(l.friends.length
        ? l.friends.map((p) => row(p, null, button("Block", () => { block(p); }), button("Remove", () => { remove(p); })))
        : [el("div", { className: "empty", text: "Nobody yet. Friends come first when you share something or invite someone." })]))),
    sect("Asked", l.asked.map((p) => row(p, `Asked ${when(p.at)}`, button("Take back", () => act({ do: "withdraw", person: p.id }, "Taken back")))), "asked"),
    sect("Open links", l.links.map((k) => linkRow(k, { icon: "invite", title: `…${k.address.slice(-8)}`, meta: `Works once, until ${new Date(k.until * 1000).toLocaleTimeString([], { weekday: "short", hour: "numeric", minute: "2-digit" })}`,
      action: "Take back" })), "links"),
    l.blocked.length ? blockedPart(l.blocked) : null,
  ].filter(Boolean));
  if (parts.who.value !== l.who) parts.who.value = l.who;
}

const friends = {
  frame: "app",
  service: "Friends",
  search: false,
  render() {
    found = null;
    const field = parts.field = el("c-field", { id: "friend-name", label: "Exact username or friend link", placeholder: "ann" });
    const add = el("form", { onsubmit: (e) => { e.preventDefault(); look(field.value); } }, field, el("c-button", { label: "Find", type: "submit" }));
    const scan = status?.canScan ? el("c-button", { label: "Scan a friend's code", icon: "camera", variant: "secondary", size: "small" }) : null;
    if (scan) scan.onclick = async () => { try { await look((await people({ do: "scan" })).link); } catch (e) { fail(e); } };
    const link = button("Make a link", async () => {
      let l;
      try { l = await people({ do: "link" }); } catch (e) { fail(e); throw e; }
      read(l);
      showLink(l.made);
    });
    parts.found = el("div", { className: "found", hidden: true });
    parts.lists = el("div", { className: "lists" });
    parts.who = el("c-choice", { cols: 3, value: list?.who ?? "anyone", options: [
      { value: "anyone", label: "Anyone", line: "Who knows my username" },
      { value: "link", label: "Only by my link", line: "Nobody else can ask" },
      { value: "nobody", label: "Nobody", line: "No new friends" },
    ] });
    parts.who.addEventListener("change", (e) => act({ do: "who", who: e.detail }, "Saved").catch(() => draw()));
    page = el("div", { className: "friends" }, el("h1", { text: "Friends" }),
      el("section", { className: "card add" }, add, el("div", { className: "more" }, link, scan), parts.found),
      parts.lists,
      el("section", { className: "sect" }, el("h2", { text: "Who can ask me" }), parts.who,
        el("p", { className: "hint", text: "Being friends shares nothing by itself. It only puts you first in each other's lists." })));
    queueMicrotask(draw);
    this.load().then(() => this.again(page));
    return page;
  },
  async load() {
    try { const l = await people({ do: "list" }); if (here() === "friends") read(l); } catch (e) { fail(e); }
  },
  // while it is open, what comes in shows by itself
  again(at) {
    setTimeout(async () => {
      if (page !== at || !at.isConnected) return;
      const l = await people({ do: "listAgain" }).catch(() => null); // locked meanwhile
      if (l && page === at && JSON.stringify(l) !== JSON.stringify(list)) read(l);
      this.again(at);
    }, 5000);
  },
  // read again where it stands: nothing typed is lost, the lists alone are drawn
  changed(services) { if (services.includes("people")) this.load(); },
  leave() { page = null; },
};

export const screens = { friends };
