// Links for people without Commonty (docs/design/links.md), the same in every
// app, which hands over what the window has: `linkPopup` makes a link to
// something, or takes the one there is, copies it and shows its options. The
// screen of all links is Files' (links.js)
"use strict";

import { el } from "../kit/dom.js";
import { popup, confirmPopup } from "../kit/popup.js";
import { toast } from "../kit/toast.js";

let invoke, fail, size, when, go;
export function linksWith(window) { ({ invoke, fail, size, when, go } = window); }

export const ask = (action) => invoke("links", { action });

// 79 random bits, in 31 letters and digits that are not mistaken for each other
export function madePassword() {
  const letters = "abcdefghjkmnpqrstuvwxyz23456789", out = [];
  // a byte past the last whole round of the letters is left out, so that all are as likely
  while (out.length < 16) for (const b of crypto.getRandomValues(new Uint8Array(32))) if (b < 248 && out.length < 16) out.push(letters[b % 31]);
  return out.join("").match(/.{4}/g).join("-");
}

export async function copyLink(link) {
  try { await navigator.clipboard.writeText(link.address); toast("Link copied"); return true; } catch { return false; }
}

// whether a link made now would open, and whether there are any
export const offered = () => ask({ do: "on" }).then((r) => r ?? { on: false, any: false }, () => ({ on: false, any: false }));

const files = (n) => (n === 1 ? "1 file" : `${n} files`);

// how it stands, in words
export function stateOf(l) {
  if (l.state === "ending") return "Ending: it stops as soon as this device is online";
  if (l.state === "opened") return `Opened ${when(l.openedAt, false)}. It opens no more`;
  if (l.state === "gone") return l.leaves ? "Nothing in it can be shown" : "What it showed is deleted";
  if (l.opens && !l.holds) return `Changing: until then it opens as it did${l.failed ? `. Waiting: ${l.failed}` : ""}`;
  if (l.state === "ready") return "Ready";
  const so = l.of ? `Sending ${size(l.sent)} of ${size(l.of)}` : "Sending";
  return l.failed ? `${so}. Waiting: ${l.failed}` : so;
}

// what others added through it
const came = (l) => (l.added?.count ? `${files(l.added.count)} added` : null);
const broken = (l) => (l.added?.broken ? `${files(l.added.broken)} did not arrive whole` : null);
const addsSaid = (l) => [howAdded(l), l.added?.broken ? `${broken(l)} and ${l.added.broken === 1 ? "was" : "were"} left out.` : null].filter(Boolean).join(" ");
// an album asks about each (screens/photos/guests.js)
const album = (l) => l.app === "photos" && l.from?.length === 1 && !l.from[0].startsWith("photo/");
const howAdded = (l) => {
  const a = l.added;
  if (a?.failed) return `Something was added and is not here yet: ${a.failed}.`;
  if (a?.full && l.adds) return `${size(a.most)} came, and it takes no more. Turn it off and on to take more.`;
  if (album(l)) return `Photos they add wait on the album until you approve them. ${size(a?.most ?? 20e9)} at most.`;
  return `Only you see what they add. It goes into ${a?.folder ?? "Added by link"}, ${size(a?.most ?? 20e9)} at most.`;
};

const holds = (l) => (l.times ? (l.times === 1 ? "opens once" : `opens ${l.times} times`) : l.app === "photos" ? (l.files === 1 ? "1 photo" : `${l.files} photos`) : l.app === "movies" ? (l.from?.[0]?.startsWith("show/") ? "season" : "film") : files(l.files));
export const about = (l) => (l.state === "opened" ? stateOf(l) : [holds(l), l.times ? null : size(l.size), l.until ? `ends ${when(l.until, false)}` : null, l.password ? "password" : null, l.adds ? "others may add" : null, came(l), broken(l), l.state === "ready" ? null : stateOf(l), l.leaves].filter(Boolean).join(" · "));

export function endLink(l, ended) {
  return confirmPopup({ title: `End the link to ${l.title}?`, yes: "End link", safe: true,
    text: "Nobody can open it from then on. What someone already downloaded stays with them.",
    onyes: async () => { try { const now = await ask({ do: "end", id: l.id }); ended?.(now); toast("Link ended"); } catch (e) { fail(e); throw e; } } });
}

// the day's end, where the person is
const dayEnd = (day) => { const [y, m, d] = day.split("-").map(Number); return Math.floor(new Date(y, m - 1, d, 23, 59, 59).getTime() / 1000); };
const dayOf = (s) => { const d = new Date(s * 1000); return [d.getFullYear(), String(d.getMonth() + 1).padStart(2, "0"), String(d.getDate()).padStart(2, "0")].join("-"); };

export function options(link, changed) {
  let l = link;
  const said = el("p", { className: "lk-said", role: "status", text: stateOf(l) });
  const address = el("c-copyfield", { label: l.times === 1 ? "Whoever opens this link first sees it, once" : l.times ? `This link opens ${l.times} times, whoever opens it` : "Anyone with this link can open it", value: l.address, mono: true });
  address.addEventListener("copy", async () => { if (!await copyLink(l)) toast("The link could not be copied", { tone: "error" }); });

  const switched = (label, on, field) => {
    const t = el("c-toggle", { label, checked: on });
    field.hidden = !on;
    t.addEventListener("change", (e) => { field.hidden = !e.detail; });
    return { t, row: el("div", { className: "lk-option" }, el("div", { className: "lk-switch" }, el("span", { text: label }), t), field) };
  };
  const day = el("c-field", { label: "Last day", type: "date", value: dayOf(l.until || Date.now() / 1000 + 30 * 86400), min: dayOf(Date.now() / 1000) });
  const ends = switched("End date", l.until > 0, day);
  const word = el("c-field", { label: "Password", mono: true, value: l.password ?? madePassword(), line: "Send it another way than the link. A short one can be guessed." });
  const locks = switched("Password", Boolean(l.password), word);

  const into = el("p", { className: "lk-said", text: addsSaid(l) });
  const open = el("c-button", { label: "Open folder", icon: "folder", variant: "secondary", size: "small", onclick: () => { p.close(); go("files", { folder: l.added.folder }); } });
  open.hidden = !l.added?.count || !go;
  const adds = switched(album(l) ? "Others may add photos" : "Others may add files", Boolean(l.adds), el("div", { className: "lk-adds" }, into, open));

  adds.row.hidden = Boolean(l.times || l.own);
  // one its app looks after goes on the day chosen there
  ends.row.hidden = Boolean(l.own);

  // what of it others do not see, for whoever made the link
  const leaves = el("p", { className: "lk-said lk-leaves", role: "status" });
  const sayLeaves = () => { leaves.hidden = !l.leaves; leaves.textContent = l.leaves ? `${l.leaves}.` : ""; };
  sayLeaves();

  // said where it is made and where it is changed: the Passwords lock does not hold it (links.md, Passwords)
  const outside = l.app === "passwords" ? el("p", { className: "lk-said", text: "Until this link is opened or has ended, it can also be opened from Files on your devices while Passwords is locked." }) : null;

  const save = el("c-button", { label: "Save", onclick: async () => {
    const password = locks.t.checked ? word.value.normalize("NFC") : null;
    if (password === "") { word.error = "Type a password, or turn it off"; return; }
    const until = l.own ? l.until : ends.t.checked ? (day.value ? dayEnd(day.value) : NaN) : 0;
    if (Number.isNaN(until)) { day.error = "Choose a day"; return; }
    save.disabled = true;
    try {
      let now = await ask({ do: "set", id: l.id, until, password, adds: adds.t.checked });
      changed?.(now);
      // saved is what holds on the boxes, not what was only written down
      for (;;) {
        l = now.links.find((x) => x.id === l.id) ?? l;
        if (l.holds !== false) break;
        said.textContent = stateOf(l);
        await new Promise((r) => { setTimeout(r, 500); });
        if (!p.el.isConnected) return;
        now = await ask({ do: "list" });
      }
      toast("Saved");
      p.close();
    } catch (e) { fail(e); save.disabled = false; }
  } });
  const end = el("c-button", { label: "End link", variant: "danger", onclick: () => { p.close(); endLink(l, changed); } });
  const p = popup({ title: l.title, className: "lk-popup", body: el("div", { className: "lk-body" }, address, said, leaves, outside, ends.row, locks.row, adds.row), foot: [end, save] });
  const again = setInterval(async () => {
    if (!p.el.isConnected) { clearInterval(again); return; }
    try {
      l = (await ask({ do: "list" })).links.find((x) => x.id === l.id) ?? l;
      said.textContent = stateOf(l);
      into.textContent = addsSaid(l);
      sayLeaves();
      open.hidden = !l.added?.count || !go;
    } catch { /* locked: the screen goes */ }
  }, 2000);
  return p;
}

// a link to these things of `app`, copied, with its options; `made`: how it is made, `opens`, `until` and
// `pin`; `then`: once it is made. False: it was not
export async function linkPopup(app, from, made = {}, then = null) {
  try {
    const r = await ask({ do: "make", app, from, ...made });
    const l = r.links.find((x) => x.id === r.made);
    then?.();
    options(l);
    await copyLink(l);
    return true;
  } catch (e) { fail(e); return false; }
}
