// The colours of one of Portrait's tools: the ones it offers, the person's
// own where it can go by that, and any other from the kit's menu, which has
// the account's recent and saved colours as Markup has them.
"use strict";

import { el, icon } from "../../kit/dom.js";
import { colourMenu, swatch } from "../../kit/colour.js";
import { invoke } from "../../app.js";

export function colours(ed) {
  let menu = null, room = null, kept = { recent: [], saved: [] }, asked = false, last = null;
  const store = (action) => invoke("photos", { action }).then((k) => { kept = k; }).catch((e) => ed.wrong(e));
  const away = (e) => { if (!menu.el.contains(e.target)) shut(); };

  // over the strip, at the side: a face is mostly in the middle
  function place() {
    const r = ed.stage.getBoundingClientRect(), box = menu.el.parentNode.style, strip = ed.stage.parentNode.querySelector(".ph-portrait")?.getBoundingClientRect();
    menu.el.style.maxHeight = `${r.height - 16}px`;
    box.left = r.width > 720 ? "8px" : `${Math.max(8, (r.width - menu.el.offsetWidth) / 2)}px`;
    box.bottom = `${Math.max(8, Math.min(r.height - menu.el.offsetHeight - 8, strip ? r.bottom - strip.top + 16 : 8))}px`;
  }
  async function open(colour, pick) {
    shut();
    if (!asked) { asked = true; kept = await invoke("photos", { action: { do: "colours" } }).catch(() => kept); }
    if (menu) return;
    menu = colourMenu({ color: colour, recent: kept.recent, saved: kept.saved, solid: true, oninput: (c) => { last = c.color; pick(c.color.toLowerCase(), false); },
      onsave: (s) => store({ do: "colourSave", ...s }), onforget: (color) => store({ do: "colourForget", color }) });
    menu.done = () => { if (last) { store({ do: "colourUsed", color: `${last.toUpperCase()}FF` }); pick(last.toLowerCase(), true); } last = null; };
    ed.stage.append(el("div", { className: "ph-menu" }, menu.el));
    place();
    room = new ResizeObserver(place);
    for (const e of [ed.stage, ...menu.el.children]) room.observe(e);
    document.addEventListener("pointerdown", away, true);
  }
  // whether one was open; the colour it leaves is one step of the edit
  function shut() {
    if (!menu) return false;
    const was = menu;
    document.removeEventListener("pointerdown", away, true);
    room.disconnect();
    was.el.parentNode.remove();
    menu = null;
    was.done();
    return true;
  }
  return {
    shut,
    row({ offered, own, colour, pick }) {
      const now = colour ?? (own ? null : offered[0]), other = now && !offered.includes(now);
      const one = (c, props) => swatch(c, 1, { ariaPressed: String(c === now), onclick: () => pick(c === offered[0] && !own ? null : c, true), ...props });
      return el("div", { className: "ph-words-row ph-inks", role: "toolbar", ariaLabel: "Colour" },
        own ? el("button", { type: "button", className: "ph-act ph-word", text: "Own", ariaPressed: String(!now), onclick: () => pick(null, true) }) : null,
        ...offered.map((c) => one(c)), other ? one(now) : null,
        el("button", { type: "button", className: "ph-act", ariaLabel: "Another colour", title: "Another colour", onclick: () => open(now ?? offered[0], pick) }, icon("plus", 18)));
    },
  };
}
