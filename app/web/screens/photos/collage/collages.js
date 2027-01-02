// The collages of the library (docs/design/photos.md, Collages): each as its
// first page is, and a new one.
"use strict";

import "../../../kit/button.js";
import { el } from "../../../kit/dom.js";
import { adopt } from "../../../kit/style.js";
import { invoke, go, fail } from "../../../app.js";
import { ready, side, viewUrl, tileUrl } from "../photos.js";
import { searched } from "../search.js";

adopt("ph-collages", `
.co-all { display: grid; grid-template-columns: repeat(auto-fill, minmax(190px, 1fr)); gap: 20px 16px; align-items: end; padding: 4px 0 90px; }
.co-all > .empty { grid-column: 1 / -1; }
.co-one { display: flex; flex-direction: column; align-items: center; gap: 8px; min-width: 0; padding: 0; border: 0; background: none; color: var(--ink); cursor: pointer; }
.co-one span { display: grid; place-items: end center; width: 100%; height: 220px; container-type: size; }
.co-one img { display: block; width: min(100cqw, 100cqh * var(--k)); aspect-ratio: var(--k); border-radius: 4px; box-shadow: 0 1px 6px rgba(15, 31, 51, .25); }
.co-one b { font: 600 var(--t-sm) var(--sans); max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
@media (max-width: 720px) { .co-all { grid-template-columns: repeat(2, minmax(0, 1fr)); padding: 4px 12px 90px; } .co-one span { height: 170px; } }
`);

const ask = (action) => invoke("photos", { action });

export const photoCollages = {
  frame: "app",
  service: "Photos",
  ...searched,
  render() {
    const grid = el("div", { className: "co-all" });
    const draw = () => ready().then(() => ask({ do: "collages" })).then((list) => {
      if (!list.length) { grid.replaceChildren(el("div", { className: "empty", text: "No collages yet" })); return; }
      grid.replaceChildren(...list.map((c) => {
        const img = el("img", { alt: "", loading: "lazy" });
        // its picture in the library, or one made now where that is still on its way
        const made = () => ask({ do: "collageOpen", id: c.id }).then((r) => ask({ do: "collagePreview", collage: r.collage, width: 320 })).then((d) => { Object.assign(img, { onerror: null, src: `data:image/jpeg;base64,${d.jpeg}` }); }, () => { /* its title is there */ });
        if (c.entry) { Object.assign(img, { onerror: made, src: viewUrl(c.entry) ?? tileUrl(c.entry) }); } else made();
        img.style.setProperty("--k", c.w / c.h);
        return el("button", { type: "button", className: "co-one", ariaLabel: c.title || "Collage", onclick: () => go("photoCollage", { id: c.id }) }, el("span", {}, img), c.title ? el("b", { text: c.title }) : null); // a whole picture is the button: the kit has no tile
      }));
    }).catch(fail);
    draw();
    // one just left gets its picture a moment later
    window.addEventListener("ph-collages", draw);
    photoCollages.leave = () => window.removeEventListener("ph-collages", draw);
    return el("div", { className: "ph-page" }, side("collages"), el("main", { className: "ph-main" },
      el("div", { className: "ph-head" }, el("h1", { text: "Collages" }), el("span", { className: "grow" }), el("c-button", { label: "New collage", icon: "plus", size: "small", onclick: () => go("photoCollage", { ids: [] }) })), grid));
  },
};
