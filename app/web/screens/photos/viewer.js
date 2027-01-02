// The viewer (docs/design/photos.md, Browsing): one photo or video, its
// details, and the way to the ones beside it. The pictures come decoded
// from photos.js, which this file is only loaded by.
"use strict";

import { handheld } from "../../kit/handheld.js";
import { el, icon } from "../../kit/dom.js";
import { invoke, go, fail, toast, size as bytes } from "../../app.js";
import { play as playVideo, takeHeld as takeVideo } from "../../shared/video/video.js";
import * as here from "../../here.js";
import { viewer } from "../../shared/photo/viewer.js";
import { iconButton as act } from "../../shared/photo/parts.js";
import { filmBar } from "../../shared/photo/film.js";
import { sides } from "../../shared/photo/strip.js";
import { exposure, lens, measure, place } from "./facts.js";
import { chooseAlbum } from "./pick.js";
import { share, shares } from "./share.js";
import { brief, day } from "./said.js";
import { addFact, addViewAct, rows, shows as tell } from "./one.js";
import { actsForOne, said } from "./acts.js";
import { onPhone } from "./phone.js";
import { presses } from "./steps.js";
import { closes, opens, pressedAt } from "./grow.js";
import { along } from "./along.js";
import { peopleIn } from "./people.js";
import { opensMenu } from "./rightclick.js";
import { trouble } from "./trouble.js";
import { smallMap, letSmallGo } from "./smallmap.js";
import { many } from "./many.js";
import "./phototext.js";
import { photos, ready, videoUrl, viewUrl, views, picture, thumb, ownThumbs, tileUrl, ahead, fitAhead, deepUrl, editOf, noted, month, monthsOf, forgetMonths, again, nowIn, hiddenView, leftHidden } from "./photos.js";

// a turned video, fitted to its stage the other way round: when its size is
// known, and whenever the stage changes size. It takes no room before it is
// measured: at its full size it spills over the page, whose scroll bar then
// makes the stage narrower, and wider again once the video is fitted
export function fitTurned(stage, v, deg) {
  const quarter = deg === 90 || deg === 270;
  const pad = 32;
  const fit = () => {
    if (!stage.isConnected) { seen.disconnect(); return; }
    const box = stage.getBoundingClientRect();
    const [w, h] = [v.videoWidth, v.videoHeight];
    const s = w && h ? Math.max(0, quarter ? Math.min((box.width - pad) / h, (box.height - pad) / w) : Math.min((box.width - pad) / w, (box.height - pad) / h)) : 0;
    v.style.width = `${w * s}px`;
    v.style.height = `${h * s}px`;
  };
  const seen = new ResizeObserver(fit);
  v.style.width = v.style.height = "0";
  v.style.maxWidth = v.style.maxHeight = "none";
  fit();
  seen.observe(stage);
  v.addEventListener("resize", fit);
}

// A stored video played in `stage` (the viewer's, or a shared album's):
// the player readied from the grid when there is one, else made now; one
// this window cannot play says so and offers the original (`download`, the
// download request's ids). `opened` is when it was asked for: the walk
// times its start from it. Returns its stop.
export function playIn(stage, url, id, opened, download) {
  const got = takeVideo(url);
  const source = got ? got.source : window.MediaSource ? new MediaSource() : null;
  const address = got ? got.video.src : source ? URL.createObjectURL(source) : "";
  const v = got?.video ?? el("video", { className: "ph-video", autoplay: true, playsInline: true, src: address, dataset: { id } });
  const bar = filmBar(v, stage.closest(".ph-viewer") ?? stage.parentNode ?? stage);
  v.ariaLabel = "Video";
  v.addEventListener("playing", () => { if (window.__videoStarted < 0) window.__videoStarted = performance.now() - opened; }, { once: true });
  stage.replaceChildren(v);
  const cannot = (why) => {
    if (stage.firstChild !== v) return;
    bar.leave();
    bar.el.remove();
    const save = el("button", { type: "button", className: "ph-btn", text: "Download", onclick: () => invoke("photos", { action: { do: "download", ...download } }).then((r) => r?.saved && toast("Saved"), fail) });
    stage.replaceChildren(el("div", { className: "ph-cannot", role: "status", dataset: { why } }, el("p", { text: "This video can't play here yet." }), save));
    URL.revokeObjectURL(address);
  };
  if (!source) { cannot("this window has no MediaSource"); return null; }
  // turned in the viewer when the window does not turn it: fitted to the
  // stage the other way round
  const turned = (deg) => {
    fitTurned(stage, v, deg);
    v.style.transform = `rotate(${deg}deg)`;
    v.dataset.turned = String(deg);
  };
  stage.after(bar.el);
  const stop = got ? got.start(cannot, turned) : playVideo(v, source, url, cannot, turned);
  return () => { bar.leave(); stop?.(); };
}

// the details' own rows; others add theirs (one.js)
addFact({ name: "Caption", at: 0, shows: (d, one) => one.readOnly && d.caption });
addFact({ name: "Camera", at: 20, shows: (d) => d.camera });
addFact({ name: "Albums", at: 15, late: true, shows: async (d, one) => {
  if (one.readOnly) return null;
  const of = (await invoke("photos", { action: { do: "albums" } })).filter((a) => a.items.includes(one.id));
  return of.length ? el("span", { className: "ph-in" }, ...of.map((a) => el("c-button", { label: a.name, size: "small", variant: "secondary", onclick: () => go("photoAlbum", { album: a.id }) }))) : null;
} });
const shot = { id: null, p: null };
const shots = (one) => { if (shot.id !== one.id) Object.assign(shot, { id: one.id, p: invoke("photos", { action: { do: "shot", id: one.id } }).catch((e) => { shot.id = null; throw e; }) }); return shot.p; };
// the camera and how it was set, in one line; the camera at once
addFact({ name: "Camera", at: 20, late: true, shows: (d, one) => {
  if (one.entry.media === 1) return d.camera;
  const line = (s) => [d.camera, exposure(s)].filter(Boolean).join(", ");
  if (!d.camera) return shots(one).then(line);
  const says = el("span", { text: d.camera });
  shots(one).then((s) => { says.textContent = line(s); }, () => {}); // the original is out of reach: the camera's name stands
  return says;
} });
addFact({ name: "Lens", at: 21, late: true, shows: (d, one) => one.entry.media !== 1 && shots(one).then(lens) });
addFact({ name: "Size", at: 30, shows: (d) => measure(d, bytes) });
addFact({ name: "People", at: 50, shows: (d) => d.people?.join(", ") });
addFact({ name: "In it", at: 51, wide: true, shows: (d, one) => !one.readOnly && !d.hidden && peopleIn(one.id) });
addFact({ name: "Map", at: 41, late: true, wide: true, shows: (d) => d.place && smallMap(d.place, place(d)) });
addFact({ name: "File", at: 90, shows: (d) => d.name });

addViewAct({ title: "Add to album", icon: "plus", foot: true, views: ["timeline", "favourites", "search", "person"], does: ({ ids }) => chooseAlbum(ids) });

// One photo: its screen picture, already decoded when it was opened from
// the grid, in the shared viewer; neighbours decoded ahead.
// an album's photos as its page has them, for the way on and back in it
const albumPhotos = async (album) => noted((await invoke("photos", { action: { do: "album", album } })).entries);

export const photo = {
  frame: "app",
  service: "Photos",
  whole: true,
  render(p) {
    // from the tap that opened it, to the frame that shows its picture
    const opened = p.tapped ?? performance.now();
    let tile = pressedAt(p.id); // until the first picture grew out of it
    window.__photoShown = -1;
    window.__videoStarted = -1;
    // where the time went, ms from the tap, for the walk's PhotoOpen note
    const had = views.get(viewUrl(p.id));
    const phases = (window.__photoPhases = { render: Math.round(performance.now() - opened),
      had: had ? (had.done ? "decoded" : "decoding") : "none", views: views.size, size: viewUrl("").split("/").slice(-2)[0], aheadSize: window.__photos?.aheadSize });
    const phase = (k) => { if (!(k in phases)) phases[k] = Math.round(performance.now() - opened); };
    const shownNow = () => { if (window.__photoShown < 0) { phase("in"); requestAnimationFrame(() => { phase("paint"); setTimeout(() => { if (window.__photoShown < 0) window.__photoShown = performance.now() - opened; }); }); } };
    const view = p.view ?? "timeline";
    // opened from an album: the ways on and back are that album's (from Files,
    // `close` below)
    const from = p.readOnly ? undefined : p.from;
    // from the map: back to it, and through the photos of the group opened
    const back = (else_) => (from ? go("photoAlbum", from) : p.onMap ? go("photoMap", { group: p.onMap.among }) : go("photos", else_));
    const among = p.onMap?.among && new Set(p.onMap.among.map((e) => e.id));
    // the photo shown and those beside it: the whole view's, an album's, or
    // what another app showed it among
    const first = { id: p.id, media: p.media ?? 0, w: p.w, h: p.h };
    const whole = p.among ? async () => p.among : from ? () => albumPhotos(from.album) : p.month === undefined ? async () => [] : null;
    const line = along(first, { month: p.month, whole, months: async () => (among ? [...new Set(p.onMap.among.map((e) => e.month))].map((m) => ({ month: m })) : monthsOf(view)), read: async (m) => (await month(view, m)).filter((e) => !among || among.has(e.id)), near: () => (strips ? sides(innerWidth) : undefined), came: () => { ends(); } });
    let left = false; // another screen is shown
    let strips = false; // the strip is there: as many are read as fill it
    let gone = 0; // the way last gone: more is read ahead there
    // the stop of the video playing now, if one is
    let stopVideo = null;
    let below = null; // the rows of its details
    nowIn(hiddenView(view));
    const change = async (what, extra = {}) => {
      try { await invoke("photos", { action: { do: what, id: line.now.id, ...extra } }); forgetMonths(); } catch (e) { fail(e); }
    };
    // Out of this view, and on to the next: said, with the way back (many.js)
    let going = false; // one at a time: the next press is for the next photo
    const away = async (what, on = true, ids = null) => {
      if (going) return;
      going = true;
      const e = line.now;
      let put = () => {};
      const did = await many(what, ids ?? [e.id], { on, undone: (ids) => { if (!ids.length) return; forgetMonths(); if (left) again(); else { put(); show(); } } });
      going = false;
      if (!did.length) return;
      forgetMonths();
      put = line.take(e);
      // gone back to the grid meanwhile, which has it still
      if (left) again(); else if (line.now) show(); else back({ view, at: photos.lastScroll });
    };
    const press = presses(async (e, on) => {
      await invoke("photos", { action: { do: "favourite", id: e.id, on } });
      e.flags = on ? e.flags | 1 : e.flags & ~1;
      forgetMonths();
    }, () => {}, (e) => { fail(e); drawHeart(); });
    const heart = act("Favourite", "heart", () => { drawHeart(heart.ariaPressed !== "true"); press(line.now, Boolean(line.now.flags & 1)); }, { key: "f" });
    const drawHeart = (on = Boolean(line.now?.flags & 1)) => { heart.ariaPressed = String(on); heart.replaceChildren(icon(on ? "heart-full" : "heart", 20)); };
    drawHeart();
    const close = () => {
      const img = stage.classList.contains("zoomed") ? null : stage.querySelector(".ph-pic > img"), at = img?.getBoundingClientRect(), { id } = line.now;
      if (p.readOnly) go("files", { ...p.from, sel: id }); else { back({ view, at: photos.lastScroll, see: line.place() }); closes(img, at, id); }
    };
    this.back = p.readOnly ? () => { close(); return true; } : undefined;
    // with edits it is given as it shows; the original only when picked
    const save = (button) => {
      const id = line.now.id;
      const get = (what) => invoke("photos", { action: { do: "download", id, what } }).then((r) => r?.saved && toast("Saved"), fail);
      if (!editOf(id)) { get("edited"); return; }
      import("../../kit/menu.js").then(({ menu }) => button.isConnected && menu(button, [{ label: "With your edits", onpick: () => get("edited") }, { label: "Original, without them", onpick: () => get("original") }], { label: "Download" }), fail);
    };
    // kept on this device, by its own id: what it is said to be there has
    // nothing of the photo but its day, once that has come
    const keeps = () => [{ app: "photos", id: `p/${line.now.id}`, title: [line.now.media === 1 ? "Video" : "Photo", ...(Number.isFinite(line.now.taken) ? [day(line.now)] : [])].join(", ") }];
    const keep = () => { const l = keeps(); if (here.stateOf(l).state) here.letGo(l); else here.keep(l); };
    const keeper = () => {
      const { state, pct } = here.stateOf(keeps());
      return { label: { "": "Keep on this device", kept: "On this device" }[state] ?? `Coming to this device, ${Math.floor(pct)} %`, icon: onPhone() ? "phone" : "laptop", many: true, checked: Boolean(state), onpick: keep };
    };
    here.read().catch(() => {}); // the menu alone waits for it, and says what is wrong when pressed
    const asked = new Map(); // with which edits each one's own pixels were asked for
    const trashed = view === "trash" || view === "hiddenTrash", hidden = hiddenView(view);
    const edit = () => line.now.collage ? go("photoCollage", { id: line.now.collage, hidden: hiddenView(view), back: { name: "photos", params: { view } } }) : go(line.now.media === 1 ? "photoTrim" : "photoEdit", { id: line.now.id, view, month: line.now.month ?? p.month, from });
    const out = () => away(trashed ? "restore" : "trash");
    // the photo shown, as the other parts are told of it; and what they add
    const one = () => ({ id: line.now.id, entry: line.now, view, album: from?.album, readOnly: Boolean(p.readOnly), away, swap: (e) => { if (!left) { line.swap(e); show(); } } });
    const adds = p.readOnly ? [] : actsForOne(view);
    const does = (a) => Promise.resolve().then(() => a.has(one()) && a.does({ ids: [line.now.id], entries: [line.now], view, at: photos.lastScroll, one: one() })).catch(fail);
    // a phone: what is done stands along the foot, with words, Favourite and
    // More at the top, and what others add is under More
    const narrow = handheld();
    const own = adds.filter((a) => (narrow ? a.foot : a.bar)), rest = adds.filter((a) => !own.includes(a));
    const sends = !p.readOnly && !hidden && !trashed && shares({ ids: [p.id], entries: [first] }) ? () => share({ ids: [line.now.id], entries: [line.now] }) : null;
    const hides = () => away("hide", !hidden);
    const less = () => [{ label: "Download", icon: "download", onpick: () => save(more) },
      ...(hidden || trashed ? [] : [keeper()]), { label: hidden ? "Unhide" : "Hide", icon: "lock", onpick: hides }];
    const added = own.map((a) => [a, act(said(a.title, [first]), said(a.icon, [first]), () => does(a), { key: a.key, words: narrow })]);
    const more = act("More", "more", () => {
      const now = one();
      import("../../kit/menu.js").then(({ menu }) => more.isConnected && menu(more, [...rest.filter((a) => a.has(now)).map((a) => ({ label: said(a.title, [now.entry]), icon: said(a.icon, [now.entry]), ...(a.on ? { checked: Boolean(a.on(now)) } : {}), onpick: () => does(a) })), ...less()], { label: "More" }), fail);
    });
    const drawAdded = () => {
      const now = one();
      for (const [a, b] of added) {
        b.hidden = !a.has(now);
        b.ariaLabel = b.title = said(a.title, [now.entry]);
        b.firstChild.replaceWith(icon(said(a.icon, [now.entry]), 20));
        if (narrow) b.lastChild.textContent = b.title;
        if (a.on) b.ariaPressed = String(Boolean(a.on(now)));
      }
    };
    // when it was taken, and where once its details are read
    const on = el("b"), at = el("small"), when = narrow ? el("button", { type: "button", className: "ph-when", title: "Details (i)", onclick: () => eye.details() }, on, at) : el("div", { className: "ph-when" }, on, at);
    const drawWhen = (e) => { const t = brief(e); if (on.textContent === t && on.dataset.id === e.id) return; on.textContent = on.title = t; on.dataset.id = e.id; at.textContent = ""; };
    const eye = viewer({
      close,
      title: when,
      // looked at from another app: nothing here changes it
      above: !narrow ? [] : p.readOnly ? ["details"] : [heart, more],
      actions: p.readOnly ? (narrow ? [] : ["details"]) : [
        ...(sends ? [act("Share", "invite", sends, { key: "s", words: narrow })] : []),
        ...(narrow ? [] : [heart]),
        act("Edit", "pen", edit, { key: "e", words: narrow }),
        ...(narrow ? [] : ["details"]),
        ...added.map(([, b]) => b),
        trashed ? act("Restore", "undo", out, { words: true }) : act("Move to Trash", "trash", out, { key: "Delete", words: narrow && "Trash" }),
        ...(narrow ? [] : [more]),
      ],
      // what is in Trash has nowhere further to go by a key
      keys: p.readOnly ? {} : { ...Object.fromEntries(adds.filter((a) => a.key).map((a) => [a.key, () => does(a)])), f: () => heart.click(), ...(sends ? { s: sends } : {}), e: edit, ...(trashed ? {} : { Delete: out }) },
      step: (way) => { if (line.step(way)) { gone = way; show(); } },
      small: (n) => {
        if (!strips) { strips = true; line.more().catch(fail); }
        const e = line.beside(n); return e?.taken === undefined ? null : { id: e.id, small: (wanted) => ready().then(() => thumb(ownThumbs, tileUrl(e.id), wanted)) };
      },
      go: (n, quick) => {
        for (let k = Math.abs(n); k && line.step(Math.sign(n)); k--) gone = Math.sign(n);
        if (quick) glimpse(); else show();
      },
      beside: (way) => { const e = line.beside(way); return e && { p: picture(e.id), size: size(e) }; },
      again: picture,
      original: (id) => {
        const edit = editOf(id);
        asked.set(id, edit);
        return invoke("photos", { action: { do: "deep", id, edit } }).then((d) => ({ w: d.width, h: d.height, url: (level, c, r) => deepUrl(id, level, c, r, edit) }));
      },
      letGo: (id) => { invoke("photos", { action: { do: "deepDone", id, edit: asked.get(id) } }).catch(() => {}); }, // only tells the app its tiles may go
    });
    const { root, stage, info } = eye;
    // the right click on it: what the bar and More offer, in words
    root.addEventListener("contextmenu", (e) => {
      if (!stage.contains(e.target) || e.target.closest("video")) return;
      const row = (label, icon, onpick) => ({ label, icon, onpick }), now = one(), loved = Boolean(now.entry.flags & 1);
      opensMenu(e, stage, p.readOnly || eye.touched ? [] : [...(sends ? [row("Share", "invite", sends)] : []),
        ...adds.filter((a) => a.has(now)).map((a) => row(said(a.title, [now.entry]), said(a.icon, [now.entry]), () => does(a))),
        row(loved ? "Take out of Favourites" : "Favourite", "heart", () => heart.click()), row("Edit", "pen", edit), ...less(),
        trashed ? row("Restore", "undo", out) : row("Move to Trash", "trash", out)]);
    });
    const noBar = () => root.querySelector(".ph-controls")?.remove();
    photo.leave = () => { left = true; tell(null); below?.leave(); letSmallGo(); stopVideo?.(); eye.leave(); leftHidden(); };
    // a video plays at once, at full quality, from where it was tapped
    const play = (e) => {
      stopVideo?.();
      eye.empty();
      noBar();
      stopVideo = playIn(stage, videoUrl(e.id), e.id, opened, { id: e.id });
    };
    // `part`: what its edits leave may be a small part, larger in the original
    const size = (e) => (e.w ? { w: e.w, h: e.h, part: Boolean(editOf(e.id)) } : undefined);
    const ends = () => eye.ends(line.beside(-1), line.beside(1));
    // on the way along the strip: its picture alone, one at a time, the
    // newest asked for next. All the rest comes once it stops
    let looking = false;
    const glimpse = () => {
      const e = line.now;
      ends();
      line.more().catch(fail);
      drawWhen(e);
      if (stopVideo) { stopVideo(); stopVideo = null; noBar(); }
      if (looking) return;
      looking = true;
      picture(e.id).then((img) => {
        looking = false;
        if (left || stopVideo) return;
        if (img) eye.show(e.id, img, size(e));
        if (line.now !== e) glimpse();
      });
    };
    const put = (e, img) => {
      eye.show(e.id, img, size(e));
      if (tile && e.id === p.id) opens(stage.querySelector(".ph-pic"), tile);
      tile = null;
    };
    const show = () => {
      const e = line.now;
      ends();
      line.more().catch(fail);
      drawWhen(e);
      drawHeart();
      drawAdded();
      tell(one(), redraw);
      if (e.media === 1) { if (stage.querySelector("video")?.dataset.id !== e.id) play(e); details(e); return; }
      if (stopVideo) { stopVideo(); stopVideo = null; noBar(); }
      const had = views.has(viewUrl(e.id));
      eye.fit(e.id);
      picture(e.id).then((img) => {
        phase(had ? "ready" : "decoded");
        if (line.now !== e) return;
        if (img) { put(e, img); shownNow(); } else eye.empty(trouble(el("div", { className: "empty" }), "This photo could not be shown", "no picture of this photo came", show));
      });
      const next = [1, -1, 2, -2].map((n) => (gone < 0 ? -n : n)).concat([3, 4, 5].map((n) => n * gone).filter(Boolean)).map(line.beside).filter(Boolean).map((x) => x.id);
      fitAhead(next);
      ahead(next);
      details(e);
    };
    async function details(e) {
      let d;
      try { d = await invoke("photos", { action: { do: "details", id: e.id } }); } catch (err) { fail(err); return; }
      if (line.now !== e) return;
      drawWhen({ id: e.id, taken: d.taken, offset: d.offset_minutes, sure: d.sure });
      at.textContent = d.near ?? "";
      const caption = p.readOnly ? null : el("textarea", { rows: 2, value: d.caption ?? "", ariaLabel: "Caption", placeholder: "Add a caption", onchange: () => change("caption", { text: caption.value || null }) });
      below?.leave();
      below = rows(d, one(), caption && el("div", { className: "ph-caption" }, caption));
      info.replaceChildren(below.el);
    }
    // the picture first, from what was decoded on the way here
    if (p.media === 1) ready().then(() => { if (!stage.firstChild) play(first); });
    else ready().then(() => picture(p.id)).then((img) => { if (img && !stage.firstChild) { put(first, img); shownNow(); } });
    // those beside it, for swiping; one not in its month (moved, or just
    // added) stays what is shown, alone, never replaced by another; so does
    // one opened from another app, which knows no month
    const around = () => ready().then(() => line.begin()).catch(fail).then(() => { if (!left) show(); });
    around();
    // asked for by another part: read again. Words being written are kept first
    const redraw = () => {
      if (info.contains(document.activeElement)) document.activeElement.blur();
      forgetMonths();
      around();
    };
    // another device's photos: those beside this one read again, and it stays
    photo.changed = (services) => {
      if (!services.includes("photos")) return;
      forgetMonths();
      // words being written in its details are not drawn over
      if (!info.contains(document.activeElement)) around();
    };
    // built: this function done; task: the opening's whole task done (the
    // grid taken out, the viewer put in and laid out)
    phase("built");
    queueMicrotask(() => phase("task"));
    return root;
  },
};
