// One photo or video of a shared album or the family library, in the viewer
// the library has (docs/design/photos-shared-albums.md, A shared photo): zoomed to its
// original, its details, its likes and comments, the way through the whole
// album, and a copy for oneself.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, go, fail, toast, when, size as bytes } from "../../app.js";
import { viewer } from "../../shared/photo/viewer.js";
import { iconButton as act } from "../../shared/photo/parts.js";
import { day, full } from "./said.js";
import { exposure, lens, measure } from "./facts.js";
import { brief } from "./said.js";
import { playIn } from "./viewer.js";
import { talk } from "./talk.js";
import { ready, decoded, readyVideos, sharedUrl, sharedViews } from "./photos.js";

// `from`: where the album is open, [screen, its params]; `visit`: the
// person's visit to the album (news.js), which goes on here
export const sharedPhoto = {
  frame: "app",
  service: "Photos",
  whole: true,
  render({ album, id, from, visit = null, tapped = performance.now() }) {
    const ask = (what, e, more) => invoke("photos", { action: { do: what, album, id: e.id, ...more } });
    let list = sharedViews.get(album)?.entries ?? [];
    let at = list.findIndex((e) => e.id === id);
    let stopVideo = null, looked = null, talking = null;
    let back = false; // back in the album: the visit is not over
    const close = () => { back = true; go(from[0], { ...from[1], at: list[at]?.id ?? id, visit }); };
    sharedPhoto.back = () => { close(); return true; };

    const on = el("b"), by = el("small", { className: "ph-by" });
    const heart = act("Like", "heart", () => talking.press(), { key: "l" });
    const drawLikes = (now) => {
      heart.hidden = !now.say;
      heart.ariaPressed = String(now.liked);
    };
    const keep = act("Save to my Photos", "plus", async () => {
      const e = list[at];
      keep.disabled = true;
      try {
        const r = await ask("sharedSave", e);
        toast(r.trashed ? "It is in your Trash" : "Saved to your Photos");
      } catch (err) { fail(err); }
      keep.disabled = false;
    });
    const save = act("Download", "download", () => ask("download", list[at]).then((r) => r?.saved && toast("Saved"), fail));
    const picture = (id) => decoded(sharedUrl(album, "s", id));
    const eye = viewer({
      close,
      title: el("div", { className: "ph-when" }, on, by),
      actions: [heart, "details", keep, save],
      step: (way) => { if (list[at + way]) show(at + way); },
      beside: (way) => { const e = list[at + way]; return e && e.media !== 1 ? { p: picture(e.id), size: { w: e.width, h: e.height } } : null; },
      // its screen picture, whatever the window's size
      again: async () => null,
      original: (id) => ask("sharedDeep", { id }).then((d) => ({ w: d.width, h: d.height, url: (level, c, r) => sharedUrl(album, "d", `${level}/${c}-${r}/${id}`) })),
      letGo: (id) => { ask("sharedDeepDone", { id }).catch(() => {}); }, // only tells the app its tiles may go
    });
    const { root, stage, info } = eye;
    const noBar = () => root.querySelector(".ph-controls")?.remove();

    function show(i) {
      const e = list[i];
      if (!e) return;
      const other = list[at]?.id !== e.id || !talking;
      at = i;
      eye.ends(list[at - 1], list[at + 1]);
      if (!other) return;
      on.textContent = brief(e);
      by.textContent = e.by;
      by.title = `Added by ${e.by}`;
      keep.hidden = e.by === "You";
      stopVideo?.();
      stopVideo = null;
      noBar();
      if (e.media === 1) {
        eye.empty();
        stopVideo = playIn(stage, sharedUrl(album, "m", e.id), e.id, tapped, { album, id: e.id });
      } else {
        eye.fit(e.id);
        picture(e.id).then((img) => {
          if (list[at]?.id !== e.id) return;
          // (the same picture may be another place's still)
          if (img) eye.show(e.id, img.isConnected && !stage.contains(img) ? img.cloneNode() : img, { w: e.width, h: e.height });
          else eye.empty(el("div", { className: "empty", text: "This photo can't be reached now" }));
        });
      }
      for (const n of [i + 1, i - 1]) {
        const x = list[n];
        if (x?.media === 1) readyVideos([x.id], (id) => sharedUrl(album, "m", id)); else if (x) picture(x.id);
      }
      heart.hidden = true;
      talking = talk({ album, on: e.id, changed: drawLikes });
      details(e);
    }

    function details(e) {
      const row = (k, v) => (v ? el("div", { className: "ph-fact" }, el("span", { text: k }), el("span", { text: v })) : null);
      const facts = el("div", { className: "ph-facts" });
      const draw = (d) => facts.replaceChildren(...[row("Added by", e.by), row("Taken", full(e)), row("Camera", d.camera),
        row("Lens", d.shot && lens(d.shot)), row("Exposure", d.shot && exposure(d.shot)), row("Size", measure({ width: e.width, height: e.height, media: e.media, ...d }, bytes))].filter(Boolean));
      draw({});
      // read from the original, so only once they are looked at
      looked?.disconnect();
      looked = new IntersectionObserver((seen) => {
        if (!seen.some((x) => x.isIntersecting)) return;
        looked?.disconnect();
        ask("sharedDetails", e).then((d) => { if (list[at]?.id === e.id) draw(d); }, () => { /* the original is out of reach: the rest of the details stand */ });
      });
      if (e.media !== 1) looked.observe(facts);
      info.replaceChildren(el("div", { className: "ph-info-in" }, talking.root, facts));
    }

    // another device's change: what is said here, and the ones beside it
    sharedPhoto.changed = (services) => {
      if (!services.includes("photos")) return;
      talking?.read();
      visit?.read();
      invoke("photos", { action: { do: "sharedOpen", album } }).then((now) => {
        if (!now || !root.isConnected) return;
        sharedViews.set(album, now);
        const here = list[at]?.id ?? id, i = now.entries.findIndex((e) => e.id === here);
        // taken out meanwhile: it stays on the screen until the person leaves it
        if (i < 0) return;
        list = now.entries;
        at = i;
        show(i);
      }, fail);
    };
    const keys = (k) => {
      if (k.key !== "l" || heart.hidden || k.ctrlKey || k.metaKey || k.altKey || k.target.closest?.("input, textarea, [contenteditable], c-field, .c-veil")) return;
      talking.press();
    };
    document.addEventListener("keydown", keys);
    sharedPhoto.leave = () => { sharedPhoto.changed = null; document.removeEventListener("keydown", keys); looked?.disconnect(); stopVideo?.(); eye.leave(); if (!back) visit?.leave(); };
    ready().then(async () => {
      if (at < 0) { list = (await invoke("photos", { action: { do: "sharedOpen", album } }))?.entries ?? []; at = list.findIndex((e) => e.id === id); }
      if (!root.isConnected) return;
      if (at < 0) close(); else show(at);
    }).catch(fail);
    return root;
  },
};
