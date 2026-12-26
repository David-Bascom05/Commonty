import { Kit, el, prop } from "./dom.js";
import { adopt } from "./style.js";

// A year as a calendar, a square a day: `days` [[days since 1970, how many]],
// `unit` and `units` what is counted ("commit", "commits"). Its squares are
// deeper the more there were, and say the day and the number under the mouse;
// the months in words are under it, for who cannot tell the squares apart
adopt("year", `
c-year { display: block; min-width: 0; font-size: var(--t-xs); color: var(--ink-3); }
c-year .scroll { overflow-x: auto; }
c-year .grid { display: grid; grid-template-rows: 16px repeat(7, 11px); grid-auto-columns: 11px; gap: 2px; width: max-content; padding: 2px; }
c-year .grid b { grid-row: 1; font-weight: 500; white-space: nowrap; }
c-year i { width: 11px; height: 11px; border-radius: 3px; background: var(--line-soft); }
c-year i.l1, c-year i.l2, c-year i.l3, c-year i.l4 { background: var(--accent); }
c-year i.l1 { opacity: .3; } c-year i.l2 { opacity: .52; } c-year i.l3 { opacity: .76; }
c-year .legend { display: flex; align-items: center; justify-content: flex-end; gap: 4px; margin-top: 8px; }
c-year details { margin-top: 4px; font-size: var(--t-sm); }
c-year summary { cursor: pointer; }
c-year td, c-year th { padding: 4px 16px 4px 0; text-align: left; font-weight: 400; font-variant-numeric: tabular-nums; }
@media (forced-colors: active) { c-year i { forced-color-adjust: none; border: 1px solid CanvasText; } }
`);

const DAY = 86400000;
const WEEKS = 53;
// a day's number read in UTC, where it was counted. One format for all of a
// kind: making one for each of the year's days was most of the drawing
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
    const cells = [], months = [];
    let month = "";
    for (let day = first; day <= today; day++) {
      const n = by.get(day) ?? 0, week = Math.floor((day - first) / 7);
      const name = monthOf(day);
      if (name !== month) {
        month = name;
        months.push({ name, week, n: 0 });
      }
      months.at(-1).n += n;
      const cell = el("i", { className: n ? `l${1 + cuts.filter((c) => n > c).length}` : "", dataset: { tip: `${n ? words(n) : `No ${many}`}, ${dayOf(day)}` } });
      cell.style.gridArea = `${2 + ((day - first) % 7)} / ${1 + week}`;
      cells.push(cell);
    }
    // a month's name where its first week stands; the first is left out when
    // the next would cover it
    const names = months.filter((m, i) => m.week < WEEKS - 2 && (i || (months[1]?.week ?? 9) > 2)).map((m) => {
      const b = el("b", { text: m.name.slice(0, 3) });
      b.style.gridColumn = `${1 + m.week} / span 3`;
      return b;
    });
    const all = months.reduce((n, m) => n + m.n, 0);
    const scroll = el("div", { className: "scroll" }, el("div", { className: "grid", role: "img", ariaLabel: `${words(all)} in the last year` }, names, cells));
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
