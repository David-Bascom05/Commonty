// Collages people make together in a shared album (docs/design/photos.md,
// Collages: the spec): those of one album, and its photos to pick from.
"use strict";

import "../../../kit/button.js";
import { el, icon } from "../../../kit/dom.js";
import { go, fail, toast, when } from "../../../app.js";
import { ready, side, sharedTile } from "../photos.js";
import { iconButton } from "../../../shared/photo/parts.js";
import { searched } from "../search.js";
import { asks } from "./ask.js";
import { some } from "./good.js";

// beside an album's other buttons (photos.js, photoShared)
export const togetherButton = (act, album, from) => act("Collages", () => go("photoTogether", { album, from }));

const jpeg = (d) => `data:image/jpeg;base64,${d.jpeg}`;

export const photoTogether = {
  frame: "app",
  service: "Photos",
  ...searched,
  render(p) {
    const ask = asks(p.album), grid = el("div", { className: "co-all" }), title = el("h1", { text: "Collages" });
    const to = p.from?.space ? { space: p.from.space } : { album: p.album };
    const fresh = el("c-button", { label: "New collage", icon: "plus", size: "small", hidden: true, onclick: () => begin() });
    const back = { name: "photoTogether", params: p };
    let album = null, shown = "", left = false;
    const begin = () => go("photoCollage", { together: p.album, ids: some(album.entries), title: album.name, back });
    async function remove(c) {
      try {
        await ask({ do: "collageRemove", id: c.id });
        await look();
        toast("Removed for everyone in this album", { undo: () => ask({ do: "collageSave", id: c.id, was: null, collage: c.collage }).then(look).catch(fail) });
      } catch (e) { fail(e); }
    }
    const saves = (c) => ["jpeg", "pdf"].map((as) => ({ label: as === "pdf" ? "PDF to print" : "JPEG", onpick: () => ask({ do: "download", collage: c.id, as }).then((r) => { if (r?.saved) toast("Saved"); }, fail) }));
    function card(c) {
      const img = el("img", { alt: "" });
      ask({ do: "collagePreview", collage: c.collage, width: 320 }).then((d) => Object.assign(img, { src: jpeg(d) }), () => { /* its title is there */ });
      img.style.setProperty("--k", c.w / c.h);
      const b = el("button", { type: "button", className: "co-one", ariaLabel: c.title || "Collage" }, el("span", {}, img), c.title ? el("b", { text: c.title }) : null); // a whole picture is the button: the kit has no tile
      const may = album?.canAdd;
      b.onclick = () => (may ? go("photoCollage", { together: p.album, id: c.id, back }) : import("../../../kit/menu.js").then((m) => m.menu(b, saves(c), { label: "Save as" })));
      import("../../../kit/menu.js").then((m) => m.contextMenu(b, () => [...saves(c), ...(may ? ["-", { label: "Remove from album", icon: "trash", danger: true, onpick: () => remove(c) }] : [])]));
      return b;
    }
    const draw = (list) => {
      if (left) return;
      const is = JSON.stringify([list, album?.canAdd]);
      if (is === shown) return;
      shown = is;
      fresh.hidden = !album?.canAdd;
      grid.replaceChildren(...(list?.length ? list.map(card) : [el("div", { className: "empty", text: list ? "No collages yet" : "" })]));
    };
    // as last seen at once, and as they are behind it
    const look = async () => draw(await ask({ do: "collagesTogether", now: true }));
    ready().then(async () => {
      album = await ask({ do: "sharedOpen", album: p.album });
      if (album?.name) title.textContent = `Collages in ${album.name}`;
      draw(await ask({ do: "collagesTogether" }));
      await look();
    }).catch((e) => { if (!left) fail(e); });
    photoTogether.leave = () => { left = true; };
    return el("div", { className: "ph-page" }, side(p.from?.space ? "timeline" : "albums"), el("main", { className: "ph-main" },
      el("div", { className: "ph-head" }, iconButton("Back", "back", () => go("photoShared", to)), title, el("span", { className: "grow" }), fresh), grid));
  },
};

// The album's photos to pick from, in the place of the library's (albums.js, picker)
export const picker = (album) => async (main, there, { cancel, add }) => {
  const v = await asks(null)({ do: "sharedOpen", album });
  const chosen = new Set(), n = el("h2", { text: "0 selected" });
  const done = el("c-button", { label: "Add", size: "small", disabled: true, onclick: () => add([...chosen]) });
  const tiles = (v?.entries ?? []).filter((e) => !there.has(e.id)).map((e) => {
    const b = el("button", { type: "button", className: "ph-sq ph-pick", ariaLabel: `Photo, ${when(e.taken, false)}`, ariaPressed: "false" }, // a whole picture is the button: the kit has no tile
      el("img", { alt: "", loading: "lazy", draggable: false, src: sharedTile(album, e.id, e.tile) }), el("span", { className: "ph-check" }, icon("check", 14)));
    b.onclick = () => {
      if (!chosen.delete(e.id)) chosen.add(e.id);
      b.ariaPressed = String(chosen.has(e.id));
      b.classList.toggle("picked", chosen.has(e.id));
      n.textContent = `${chosen.size} selected`;
      done.disabled = !chosen.size;
    };
    return b;
  });
  main.replaceChildren(el("div", { className: "ph-head ph-pick-bar" }, iconButton("Cancel", "x", cancel), n, el("span", { className: "grow" }), done),
    el("div", { className: "ph-sq-grid" }, ...tiles));
};
