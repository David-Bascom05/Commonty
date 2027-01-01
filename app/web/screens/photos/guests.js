// What others added to an album through its link (docs/design/links.md,
// Photos): each waits here until the person adds it to the album or deletes it
"use strict";

import { el, icon } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { invoke, fail, toast } from "../../app.js";

const ask = (action) => invoke("photos", { action });
const photos = (n) => (n === 1 ? "1 photo" : `${n} photos`);
// so many pictures are made at once
const AT_ONCE = 3;

// how many wait for each album; none where it cannot be said now
export const waiting = () => ask({ do: "guests" }).catch(() => ({}));

// a button that says how many wait, hidden while none does; `done`: something went into the album
export function guests(from, done) {
  const host = el("c-button", { label: "", icon: "upload", size: "small", className: "ph-guests", hidden: true, onclick: () => look(from, () => { count(); done(); }) });
  const count = () => ask({ do: "guests", from }).then((g) => { host.hidden = !g.count; host.label = `${photos(g.count)} to approve`; }, () => { host.hidden = true; });
  count();
  return host;
}

async function look(from, done) {
  let got;
  try { got = await ask({ do: "guests", from }); } catch (e) { fail(e); return; }
  if (!got.files.length) { done(); return; }
  const chosen = new Set(got.files.map((f) => f.file));
  const add = el("c-button", { onclick: () => answer("guestTake") });
  const drop = el("c-button", { variant: "danger", onclick: () => answer("guestDrop") });
  const say = () => {
    add.label = `Add ${photos(chosen.size)}`;
    drop.label = "Delete";
    add.disabled = drop.disabled = !chosen.size;
  };
  const tiles = got.files.map((f) => {
    const b = el("button", { type: "button", className: "ph-sq ph-pick picked", title: f.name, ariaLabel: f.name, ariaPressed: "true", // a whole picture is the button: the kit has no tile
      onclick: () => {
        const on = !chosen.has(f.file);
        if (on) chosen.add(f.file); else chosen.delete(f.file);
        b.classList.toggle("picked", on);
        b.ariaPressed = String(on);
        say();
      } },
      icon(f.video ? "film" : "photos", 28), el("span", { className: "ph-guest-name", text: f.name }), el("span", { className: "ph-check" }, icon("check", 14)));
    return b;
  });
  let busy = false;
  const answer = async (what) => {
    if (busy) return;
    busy = true;
    add.disabled = drop.disabled = true;
    const files = [...chosen];
    let n = 0;
    const failed = [];
    try {
      // a few at a time, so that what is done stays done and is said as it goes
      for (let i = 0; i < files.length; i += 5) {
        const r = await ask({ do: what, from, files: files.slice(i, i + 5) });
        n += r.done;
        failed.push(...r.failed);
        if (files.length > 5) add.label = `${Math.min(i + 5, files.length)} of ${files.length}`;
      }
    } catch (e) { fail(e); }
    p.close();
    if (failed.length) fail(`${failed[0].name}${failed.length > 1 ? ` and ${failed.length - 1} more` : ""}: ${failed[0].error}`);
    else if (n) toast(what === "guestTake" ? `${photos(n)} added` : `${photos(n)} deleted`);
    done();
  };
  say();
  const p = popup({ title: "Added by link", className: "ph-guests-popup", body: el("div", { className: "ph-sq-grid" }, tiles), foot: [drop, add] });
  // (a film, or a picture this device cannot draw, keeps its sign and its name)
  const queue = got.files.map((f, n) => [f, tiles[n]]).filter(([f]) => !f.video);
  const next = async () => {
    for (let one = queue.shift(); one && p.el.isConnected; one = queue.shift()) {
      const [f, b] = one;
      try { b.prepend(el("img", { alt: "", src: (await ask({ do: "guestPicture", from, files: [f.file] })).picture })); b.classList.add("drawn"); } catch { /* as above */ }
    }
  };
  for (let n = 0; n < AT_ONCE; n++) next();
}
