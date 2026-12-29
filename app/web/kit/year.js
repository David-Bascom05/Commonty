import { Kit, el, prop } from "./dom.js";
import { adopt } from "./style.js";

// A year as a calendar, a square a day: `days` [[days since 1970, how many]],
// `unit` and `units` what is counted ("commit", "commits"). Its squares are
// deeper the more there were, and say the day and the number under the mouse;
// the months in words are under it, for who cannot tell the squares apart.
// The squares of a depth are one shape: an element for each day took longer to
// make and lay out than all the page around them
adopt("year", `
c-year { display: block; min-width: 0; font-size: var(--t-xs); color: var(--ink-3); }
c-year .scroll { overflow-x: auto; }
c-year .grid { display: grid; grid-template: 16px repeat(7, 11px) / repeat(53, 11px); gap: 2px; width: max-content; padding: 2px; }
c-year .grid b { grid-row: 1; font-weight: 500; white-space: nowrap; }
c-year svg { grid-area: 1 / 1 / -1 / -1; width: 687px; height: 107px; overflow: visible; fill: var(--line-soft); }
c-year i { width: 11px; height: 11px; border-radius: 3px; background: var(--line-soft); }
c-year .grid i { background: none; }
c-year i.l1, c-year i.l2, c-year i.l3, c-year i.l4 { background: var(--accent); }
c-year path.l1, c-year path.l2, c-year path.l3, c-year path.l4 { fill: var(--accent); }
c-year .l1 { opacity: .3; } c-year .l2 { opacity: .52; } c-year .l3 { opacity: .76; }
c-year .legend { display: flex; align-items: center; justify-content: flex-end; gap: 4px; margin-top: 8px; }
c-year details { margin-top: 4px; font-size: var(--t-sm); }
c-year summary { cursor: pointer; }
c-year td, c-year th { padding: 4px 16px 4px 0; text-align: left; font-weight: 400; font-variant-numeric: tabular-nums; }
@media (forced-colors: active) { c-year i, c-year svg { forced-color-adjust: none; } c-year .legend i { border: 1px solid CanvasText; } c-year path { stroke: CanvasText; } }
`);

const DAY = 86400000;
const WEEKS = 53;
// a square and the gap after it, the grid's edge, and the months' row
const STEP = 13, EDGE = 2, TOP = 18;
const SVG = "http://www.w3.org/2000/svg";
const square = (x, y) => `M${x + 3} ${y}h5a3 3 0 0 1 3 3v5a3 3 0 0 1-3 3h-5a3 3 0 0 1-3-3v-5a3 3 0 0 1 3-3z`;
// a day's number read in UTC, where it was counted. One format for all of a
// kind: making one is slow
const format = (how) => { const f = new Intl.DateTimeFormat("en-US", { timeZone: "UTC", ...how }); return (day) => f.format(day * DAY); };
const monthOf = format({ month: "short", year: "numeric" });
const dayOf = format({ month: "short", day: "numeric", year: "numeric" });

class Year extends Kit {
  build() {
    const one = this.opt("unit", "item"), many = this.opt("units", `${one}s`);
    const words = (n) => `${n.toLocaleString("en-US")} ${n === 1 ? one : many}`;
    const today = this.opt("today", Math.floor(Date.now() / DAY));
    // Sunday first; 1970 began on a Thursday
    const first = today - ((today + 4) % 7) - (WEEKS - 1) * 7;
    const by = new Map((this.opt("days", []) ?? []).filter(([d, n]) => d >= first && d <= today && n > 0));
    // four depths by quarters of the days that have any, so one great day
    // does not leave the rest pale
    const sorted = [...by.values()].sort((a, b) => a - b);
    const cuts = [.25, .5, .75].map((q) => sorted[Math.floor(q * (sorted.length - 1))] ?? 0);
    const depths = ["", "", "", "", ""], months = [];
    for (let day = first; day <= today; day++) {
      const n = by.get(day) ?? 0, week = Math.floor((day - first) / 7);
      if (day === first || new Date(day * DAY).getUTCDate() === 1) months.push({ name: monthOf(day), week, n: 0 });
      months.at(-1).n += n;
      depths[n ? 1 + cuts.filter((c) => n > c).length : 0] += square(week * STEP, TOP + ((day - first) % 7) * STEP);
    }
    const squares = document.createElementNS(SVG, "svg");
    depths.forEach((d, l) => {
      if (!d) return;
      const path = document.createElementNS(SVG, "path");
      path.setAttribute("d", d);
      if (l) path.setAttribute("class", `l${l}`);
      squares.append(path);
    });
    // a month's name where its first week stands; the first is left out when
    // the next would cover it
    const names = months.filter((m, i) => m.week < WEEKS - 2 && (i || (months[1]?.week ?? 9) > 2)).map((m) => {
      const b = el("b", { text: m.name.slice(0, 3) });
      b.style.gridColumn = `${1 + m.week} / span 3`;
      return b;
    });
    const all = months.reduce((n, m) => n + m.n, 0);
    const grid = el("div", { className: "grid", role: "img", ariaLabel: `${words(all)} in the last year` }, squares, names);
    // the day under the mouse has an element of its own, which says it
    let under = null, on = 0;
    grid.addEventListener("pointermove", (e) => {
      const at = grid.getBoundingClientRect(), x = e.clientX - at.left - EDGE, y = e.clientY - at.top - EDGE - TOP;
      const week = Math.floor(x / STEP), row = Math.floor(y / STEP), day = first + week * 7 + row;
      const there = week >= 0 && row >= 0 && row < 7 && day <= today && x % STEP < 11 && y % STEP < 11;
      if (there && under && on === day) return;
      under?.remove();
      under = null;
      if (!there) return;
      const n = by.get(day) ?? 0;
      on = day;
      under = el("i", { dataset: { tip: `${n ? words(n) : `No ${many}`}, ${dayOf(day)}` } });
      under.style.gridArea = `${2 + row} / ${1 + week}`;
      grid.append(under);
      // a mouse that rests from here on tells no one that it is over it
      under.dispatchEvent(new PointerEvent("pointerover", { bubbles: true, pointerType: e.pointerType }));
    });
    grid.addEventListener("pointerleave", () => { under?.remove(); under = null; });
    const scroll = el("div", { className: "scroll" }, grid);
    this.append(scroll,
      el("div", { className: "legend", ariaHidden: "true" }, "Less", el("i"), ...[1, 2, 3, 4].map((l) => el("i", { className: `l${l}` })), "More"),
      el("details", {}, el("summary", { text: "By month" }),
        el("table", {}, el("tbody", {}, [...months].reverse().map((m) => el("tr", {}, el("th", { scope: "row", text: m.name }), el("td", { text: words(m.n) })))))));
    // the newest weeks first on a narrow window
    requestAnimationFrame(() => { scroll.scrollLeft = scroll.scrollWidth; });
  }
}
prop(Year, "days", "unit", "units", "today");
customElements.define("c-year", Year);
