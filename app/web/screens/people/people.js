// Friends (docs/design/people.md): who said yes, who asks, adding someone by
// their exact username or a link, and who may ask. The app decides what may
// be done; this page shows it. Nobody is listed who is not in the person's
// own list
"use strict";

import "../../kit/choice.js";
import { el, icon } from "../../kit/dom.js";
import { popup, confirmPopup } from "../../kit/popup.js";
import { invoke, status, go, here, when, toast, fail, friendsWait, refresh, settingsWrite } from "../../app.js";
import { avatar } from "../../shared/people/avatar.js";
import { drawQr } from "../signin/signin.js";
import { noteSwitches } from "../../shared/notify/switches.js";

const people = (action) => invoke("people", { action });
const games = (action) => invoke("games", { action });
const LINK = "https://commonty.org/friend#";

// what was last read, and who was looked up; nothing of it outlives a lock
let list = null;
let found = null;
let page = null;
// this person's own game servers, for inviting a friend to one
let servers = [];
window.addEventListener("commonty-locked", () => { list = found = page = null; servers = []; });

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
function button(label, onclick, variant = "secondary") {
  const b = el("c-button", { label, variant, size: "small" });
  b.onclick = async () => {
    b.disabled = true;
    try { await onclick(); } catch { /* said already */ }
    b.disabled = false;
  };
  return b;
}
// a friend by the name they set, and always by their username too: anyone can
// call themself anything
function row(p, meta, ...acts) {
  const name = p.face?.name || nameOf(p);
  if (p.face?.name) meta ??= nameOf(p);
  return el("div", { className: "who-row", dataset: { person: p.id } }, avatar(p),
    el("span", { className: "body" }, el("span", { className: "name", text: name }),
      meta ? el("span", { className: "meta", text: meta }) : null),
    el("span", { className: "acts" }, ...acts));
}
const sect = (title, rows, id) => (rows.length
  ? el("section", { className: "sect", dataset: { part: id } }, el("h2", { text: title }), el("div", { className: "card rows" }, ...rows)) : null);

const CLOSES = "Game servers you only show to friends close to them.";
const KEEPS = "What you invited them to or shared with them stays open until you stop it there.";
const remove = (p) => confirmPopup({ title: `Remove ${nameOf(p)}?`, yes: "Remove",
  text: `You leave each other's lists. They get no message. ${CLOSES} ${KEEPS}`,
  onyes: () => act({ do: "remove", person: p.id }, `${nameOf(p)} removed`) });
const block = (p) => {
  const friend = list?.friends.some((f) => f.id === p.id);
  return confirmPopup({ title: `Block ${nameOf(p)}?`, yes: "Block",
    text: `${friend ? "You leave each other's lists, and they" : "They"} can no longer ask to be your friend. They get no message. Game servers they invite you to no longer show. ${friend ? `${CLOSES} ` : ""}${KEEPS}`,
    onyes: () => act({ do: "block", person: p.id }, `${nameOf(p)} blocked`) });
};

async function readServers(at) {
  let s;
  try { s = await games({ do: "servers" }); } catch { return; } // Games says why on its own page
  if (page !== at || !at.isConnected) return;
  if (JSON.stringify(s.mine) !== JSON.stringify(servers)) { servers = s.mine; draw(); }
  // the first list since the unlock is still on its way
  if (!s.listed && !s.failed) setTimeout(() => readServers(at), 1000);
}

// a friend let in to one of this person's servers, from their row
function invite(p) {
  const rows = servers.map((s) => {
    const r = el("c-row", { icon: "game", title: s.name, action: "Invite" });
    const is = (invited) => { r.badge = invited ? "Invited" : ""; r.action = invited ? "" : "Invite"; };
    r.onaction = async () => {
      try { await games({ do: "invite", id: s.id, who: p.name }); is(true); } catch (e) { fail(e); }
    };
    games({ do: "server", id: s.id }).then((full) => is(full.invited?.some((x) => x.id === p.id)), () => {}); // the invite itself says what is wrong
    return r;
  });
  popup({ title: `Invite ${nameOf(p)} to a server`, className: "small", body: el("div", { className: "invite-to" }, ...rows) });
}

const unblocked = (p) => `${nameOf(p)} unblocked. To be friends, one of you asks again.`;

// what can be done with someone looked up, by how things stand with them
function foundRow({ person: p, link }) {
  const done = async (action, said) => { await act(action, said); found = null; parts.field.value = ""; drawFound(); };
  if (p.me) return row(p, "That is you.");
  if (p.state === "friend") return row(p, "You are friends.");
  if (p.state === "blocked") return row(p, "You blocked this person.", button("Unblock", () => done({ do: "unblock", person: p.id }, unblocked(p))));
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
    parts.field.error = null;
  } catch (e) { found = null; parts.field.error = e; }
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
    el("div", { className: "card rows" }, ...blocked.map((p) => row(p, null, button("Unblock", () => act({ do: "unblock", person: p.id }, unblocked(p)))))));
  all.addEventListener("toggle", () => { parts.blockedOpen = all.open; });
  return all;
}

const SIDE = 96; // face.rs, SIDE
// the middle of a picture, small, at a few qualities for the app to pick from
async function small(file) {
  const img = el("img", { src: await new Promise((ok, no) => {
    const r = new FileReader();
    r.onload = () => ok(r.result);
    r.onerror = () => no(r.error);
    r.readAsDataURL(file);
  }) });
  await img.decode();
  let from = img, side = Math.min(img.naturalWidth, img.naturalHeight), x = (img.naturalWidth - side) / 2, y = (img.naturalHeight - side) / 2, at;
  // halved until it is small: in one step fine lines would break up
  do {
    const next = Math.max(SIDE, Math.min(1024, Math.ceil(side / 2)));
    at = el("canvas", { width: next, height: next });
    const c = at.getContext("2d");
    c.fillStyle = "#fff";
    c.fillRect(0, 0, next, next);
    c.imageSmoothingQuality = "high";
    c.drawImage(from, x, y, side, side, 0, 0, next, next);
    [from, side, x, y] = [at, next, 0, 0];
  } while (side > SIDE);
  return [0.85, 0.75, 0.65, 0.55, 0.45, 0.35, 0.25, 0.15].map((q) => at.toDataURL("image/jpeg", q).split(",")[1]);
}

async function choosePicture(file) {
  if (!file) return;
  let pictures;
  try { pictures = await small(file); } catch { fail("That picture cannot be read. Choose a JPEG or PNG."); return; }
  await act({ do: "setPicture", pictures }, "Picture saved").catch(() => {}); // act said it
}

// what friends see of this person; nothing until they set it
function mePart() {
  const file = el("input", { type: "file", accept: "image/*", hidden: true, ariaLabel: "Picture" });
  file.addEventListener("change", async () => { await choosePicture(file.files?.[0]); file.value = ""; });
  const name = parts.name = el("c-field", { id: "friend-my-name", label: "Name", maxlength: 40 });
  const save = el("c-button", { label: "Save", type: "submit", variant: "secondary" });
  parts.face = el("span", { className: "face" });
  parts.noPicture = button("Remove picture", () => act({ do: "setPicture", pictures: [] }, "Picture removed"), "quiet");
  return el("section", { className: "sect", dataset: { part: "me" } }, el("h2", { text: "What friends see of you" }),
    el("div", { className: "card me" }, parts.face,
      el("form", { onsubmit: async (e) => {
        e.preventDefault();
        await act({ do: "setName", name: name.value }, "Saved").then(() => { name.value = list.face.name ?? ""; }, () => {}); // act said it
      } }, name, save),
      el("div", { className: "more" }, button("Choose picture", () => file.click()), parts.noPicture, file)),
    el("p", { className: "hint", text: "Only your friends see your name and picture." }));
}

const parts = {};
function drawFound() {
  parts.found.hidden = !found;
  parts.found.replaceChildren(...(found ? [foundRow(found)] : []));
}

function draw() {
  if (!page?.isConnected || !list) return;
  const l = list;
  // someone looked up stands as the list now says
  if (found && !found.person.me) {
    const state = Object.entries({ friend: l.friends, wants: l.asks, asked: l.asked, blocked: l.blocked })
      .find(([, all]) => all.some((x) => x.id === found.person.id))?.[0] ?? "nothing";
    if (state !== found.person.state) { found.person.state = state; drawFound(); }
  }
  const waits = l.usedUp ? "You have asked as many people as one month allows. The rest go next month."
    : l.unsent && l.away ? "Something waits to be sent. It goes when your boxes can be reached."
    : l.unsent && l.noKey ? "Something waits to be sent. It goes by itself." : null;
  parts.lists.replaceChildren(...[
    waits ? el("c-notice", { tone: "wait", text: waits }) : null,
    sect("Asking to be your friend", l.asks.map((p) => row(p, `Asked ${when(p.at)}`,
      button("Block", () => { block(p); }),
      button("Decline", () => act({ do: "decline", person: p.id })),
      button("Accept", () => act({ do: "accept", person: p.id }, `You and ${nameOf(p)} are friends`), "primary"))), "asks"),
    el("section", { className: "sect", dataset: { part: "friends" } }, el("h2", { text: "Friends" }),
      el("div", { className: "card rows" }, ...(l.friends.length
        ? l.friends.map((p) => row(p, null, p.servers ? button(p.servers === 1 ? "Game server" : `${p.servers} game servers`, () => go("games")) : null, servers.length && p.name ? button("Invite to play", () => { invite(p); }) : null, button("Block", () => { block(p); }), button("Remove", () => { remove(p); })))
        : [el("div", { className: "empty", text: "Nobody yet. Friends can show each other their game servers and join them." })]))),
    sect("Waiting for their yes", l.asked.map((p) => row(p, `Asked ${when(p.at)}`, button("Take back", () => act({ do: "withdraw", person: p.id }, "Taken back")))), "asked"),
    sect("Open links", l.links.map((k) => linkRow(k, { icon: "invite", title: `…${k.address.slice(-8)}`, meta: `Works once, until ${new Date(k.until * 1000).toLocaleTimeString([], { weekday: "short", hour: "numeric", minute: "2-digit" })}`,
      action: "Take back" })), "links"),
    l.blocked.length ? blockedPart(l.blocked) : null,
  ].filter(Boolean));
  parts.face.replaceChildren(avatar({ name: l.me, face: l.face }));
  parts.noPicture.hidden = !l.face.picture;
  // what is being typed stays
  if (parts.name.value === (parts.nameWas ?? "")) parts.name.value = l.face.name ?? "";
  parts.nameWas = l.face.name ?? "";
  if (parts.who.value !== l.who) parts.who.value = l.who;
}

// this device's own switches (docs/design/notifications.md)
const setHere = (name, value) => settingsWrite(() => invoke("set_setting", { name, value })).then(refresh, (e) => { fail(e); throw e; });

const friends = {
  frame: "app",
  service: "Friends",
  search: false,
  render(p) {
    found = null;
    parts.nameWas = "";
    const field = parts.field = el("c-field", { id: "friend-name", label: "Their exact username, or a friend link", placeholder: "ann", autofocus: true });
    field.addEventListener("input", () => { field.error = null; });
    const add = el("form", { onsubmit: (e) => { e.preventDefault(); look(field.value); } }, field, el("c-button", { label: "Find", type: "submit" }));
    const scan = status?.canScan ? el("c-button", { label: "Scan a friend's code", icon: "camera", variant: "secondary", size: "small" }) : null;
    if (scan) scan.onclick = async () => { try { await look((await people({ do: "scan" })).link); } catch (e) { fail(e); } };
    const link = button("Send a link instead", async () => {
      let l;
      try { l = await people({ do: "link" }); } catch (e) { fail(e); throw e; }
      read(l);
      showLink(l.made);
    });
    parts.found = el("div", { className: "looked-up", hidden: true });
    parts.lists = el("div", { className: "lists" });
    parts.who = el("c-choice", { cols: 3, value: list?.who ?? "anyone", options: [
      { value: "anyone", label: "Anyone", line: "Who knows my username" },
      { value: "link", label: "Only by my link", line: "Nobody else can ask" },
      { value: "nobody", label: "Nobody", line: "No new friends" },
    ] });
    parts.who.addEventListener("change", (e) => act({ do: "who", who: e.detail }, "Saved").catch(() => draw()));
    page = el("div", { className: "friends" }, el("h1", { text: "Friends" }),
      el("section", { className: "sect" }, el("h2", { text: "Add a friend" }),
        el("div", { className: "card add" }, add, el("div", { className: "more" }, link, scan), parts.found),
        el("p", { className: "hint", text: `Your own username is ${status?.username ?? ""}. Friends find you by it.` })),
      parts.lists,
      mePart(),
      el("section", { className: "sect" }, el("h2", { text: "Who can ask me" }), parts.who,
        el("p", { className: "hint", text: "Being friends shares nothing by itself. A game server shows to friends only when you turn that on." })),
      el("section", { className: "sect", dataset: { part: "notes" } }, el("h2", { text: "Notifications" }),
        el("div", { className: "card" }, noteSwitches({ app: "friends", kinds: [["asks", "Someone asks to be your friend"], ["servers", "A friend invites you to a game server"], ["albums", "A friend shares an album with you"]],
          settings: status?.settings ?? {}, set: setHere }))));
    queueMicrotask(draw);
    this.load().then(() => this.again(page));
    readServers(page);
    // from Home's search: whom to look at
    if (p?.find) queueMicrotask(() => { field.value = p.find; look(p.find); });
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
