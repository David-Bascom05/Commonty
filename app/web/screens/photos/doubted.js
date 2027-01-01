// Check dates in Photos' menu: there only while there are photos whose date is
// not to be believed (docs/design/photos.md, Dates and places: the spec).
"use strict";

import { el } from "../../kit/dom.js";
import { fail, invoke } from "../../app.js";
import { side } from "./photos.js";

const VIEW = { key: "dates", label: "Check dates", icon: "clock", monty: "photos.check-dates" };
let count = 0;

// `views` in the menu, and Check dates after the map while there is something
// to check. Asked once the page has drawn
export function withDoubted(nav, views) {
  const put = () => {
    const at = views.findIndex((v) => v.key === "map") + 1;
    nav.tabs = count || nav.active === VIEW.key ? [...views.slice(0, at), { ...VIEW, ...(count ? { count: count.toLocaleString() } : {}) }, ...views.slice(at)] : views;
  };
  put();
  setTimeout(async () => {
    if (!nav.isConnected) return;
    const n = (await invoke("photos", { action: { do: "datesDoubted" } }).catch(() => null))?.count;
    if (n === undefined || n === count) return;
    count = n;
    const held = nav.contains(document.activeElement);
    put();
    if (held) nav.focusActive({ preventScroll: true });
  }, 800);
}

// its page, which comes with its first visit (checkdates.js)
export const photoDates = {
  frame: "app",
  service: "Photos",
  render() {
    const count = el("span", { className: "ph-count" }), scroll = el("div", { className: "ph-scroll" });
    import("./checkdates.js").then((m) => scroll.append(m.checkDates(count)), fail);
    return el("div", { className: "ph-page" }, side("dates"), el("main", { className: "ph-main" }, el("div", { className: "ph-head" }, el("h1", { text: "Check dates" }), count), scroll));
  },
};
