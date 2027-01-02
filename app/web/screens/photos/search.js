// Search in Photos (docs/design/photos.md, Search): what is typed in the
// header is a view of the timeline, "search/<words>", which the device
// answers; and under the head, what the last word may be the beginning of
"use strict";

import { el, icon } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";
import { go } from "../../app.js";
import { currentSpace, inOrg } from "../../space.js";

adopt("photos-search", `
.ph-suggest { display: flex; flex-wrap: wrap; gap: 8px; padding: 0 28px 12px 0; }
.ph-suggest:empty { display: none; }
.ph-suggest button { display: inline-flex; align-items: center; gap: 8px; min-height: 36px; max-width: 100%; padding: 0 14px; border: 1px solid var(--line); border-radius: 18px; background: none; color: var(--ink); font: inherit; font-size: var(--t-sm); cursor: pointer; }
.ph-suggest button:hover { background: var(--picked); }
.ph-suggest button:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
.ph-suggest .t { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.ph-suggest .n { color: var(--ink-4); font-variant-numeric: tabular-nums; }
@media (max-width: 640px) { .ph-suggest { flex-wrap: nowrap; overflow-x: auto; padding-right: 0; } .ph-suggest button { flex: none; min-height: 44px; border-radius: 22px; } }
`);

const VIEW = "search/";
/** The view of what is typed, or the timeline for nothing */
export const viewOf = (typed) => (typed.trim() ? VIEW + typed.trim() : "timeline");
/** What is looked for in a view, or null for one that is no search */
export const typedIn = (view) => (view.startsWith(VIEW) ? view.slice(VIEW.length) : null);

/** The header's search, on every screen of Photos; a space's own library is
 * looked through in the one search, whose chip leads on to the rest of the space */
export const searched = { placeholder: "Search photos", asTyped: () => true, onSearch(q) { if (inOrg()) go("search", { query: q, only: currentSpace().id, chips: [{ app: "photos" }] }); else go("photos", { view: viewOf(q), query: q }); } };

const ICONS = { person: "person", place: "globe", album: "photos", camera: "photos", month: "clock", kind: "search" };
/** The suggestions as buttons; `take(search)` for the one chosen */
export const suggestions = (list, take) => (list ?? []).map((s) => el("button", { type: "button", dataset: { search: s.search }, onclick: () => take(s.search) }, // a word and how many it leaves: the kit's button has one label
  icon(ICONS[s.what] ?? "search", 16), el("span", { className: "t", text: s.name }), el("span", { className: "n", text: s.count.toLocaleString() })));
