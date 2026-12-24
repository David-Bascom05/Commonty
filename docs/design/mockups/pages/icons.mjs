// Writes icons.css: the kit's icons and the ones Pages adds, each inside the
// file itself, since a page opened from the disk may not read a mask from
// another file. Run it after changing an icon: node icons.mjs
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
const kit = new URL("../../../../app/web/kit/icons/", import.meta.url);
const s = (d) => `<path d="${d}" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>`;
const t = (x, size, text) => `<text x="${x}" y="17.5" font-family="Public Sans,Arial,sans-serif" font-weight="700" font-size="${size}">${text}</text>`;
const dots = (...p) => p.map(([x, y]) => `<circle cx="${x}" cy="${y}" r="1.7"/>`).join("");
const NEW = {
  grip: dots([9, 5.5], [15, 5.5], [9, 12], [15, 12], [9, 18.5], [15, 18.5]),
  up: s("M6 15l6-6 6 6"),
  text: s("M5 7V5h14v2M12 5v14M9 19h6"),
  h1: t(1, 15, "H1"), h2: t(1, 15, "H2"), h3: t(1, 15, "H3"),
  bullets: dots([5, 6], [5, 12], [5, 18]) + s("M10 6h10M10 12h10M10 18h10"),
  numbers: `<text x="2" y="9.5" font-family="Arial" font-weight="700" font-size="8.5">1</text><text x="2" y="20.5" font-family="Arial" font-weight="700" font-size="8.5">2</text>` + s("M10 6h10M10 12h10M10 18h10"),
  todo: s("M5 4h14a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM8 12.2l2.8 2.8L16 9.5"),
  toggle: `<path d="M4 6.5l7 5.5-7 5.5z"/>` + s("M14 7h7M14 12h7M14 17h7"),
  tri: `<path d="M8 5l10 7-10 7z"/>`,
  quote: s("M5 5v14M10 7h10M10 12h10M10 17h6"),
  callout: s("M4 5h16v12h-8l-4 3v-3H4zM12 8.5v3M12 14v.01"),
  divider: s("M3 12h18") + s("M6 6h12M6 18h12").replace("/>", ' opacity=".35"/>'),
  image: s("M4 5h16v14H4zM4 16l5-5 4 4 2-2 5 4") + `<circle cx="15.5" cy="9" r="1.5"/>`,
  bookmark: s("M6 4h12v16l-6-4-6 4z"),
  columns: s("M4 5h7v14H4zM13 5h7v14h-7z"),
  toc: s("M4 6h16M8 12h12M8 18h12"),
  table: s("M4 5h16v14H4zM4 10h16M4 14.5h16M10 5v14"),
  board: s("M4 5h4.5v14H4zM10 5h4.5v9H10zM16 5h4.5v11H16z"),
  list: s("M4 6h16M4 12h16M4 18h16"),
  gallery: s("M4 4h7v9H4zM13 4h7v9h-7zM4 17h7M13 17h7"),
  calendar: s("M4 6h16v14H4zM4 10.5h16M8 3.5V7M16 3.5V7"),
  timeline: s("M4 6h9M8 12h11M5 18h8"),
  star: s("M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.9-5.2-2.8-5.2 2.8 1-5.9L3.500 9.700l5.900-.8z"),
  starred: `<path d="M12 2.500l2.900 6 6.600.9-4.800 4.600 1.200 6.500L12 17.400l-5.900 3.100 1.200-6.500L2.500 9.400l6.600-.9z"/>`,
  undo: s("M8 5L4 9l4 4M4 9h10a6 6 0 0 1 0 12h-3"),
  redo: s("M16 5l4 4-4 4M20 9H10a6 6 0 0 0 0 12h3"),
  link: s("M10 14a4 4 0 0 0 5.700 0l3-3a4 4 0 0 0-5.700-5.700l-1 1M14 10a4 4 0 0 0-5.700 0l-3 3a4 4 0 0 0 5.700 5.700l1-1"),
  sort: s("M7 4v16M3.500 16.500L7 20l3.500-3.500M17 20V4M13.500 7.500L17 4l3.500 3.500"),
  sliders: s("M4 7h9M17 7h3M4 17h3M11 17h9") + `<circle cx="15" cy="7" r="2" fill="none" stroke="#000" stroke-width="2"/><circle cx="9" cy="17" r="2" fill="none" stroke="#000" stroke-width="2"/>`,
  eye: s("M2.500 12S6 5.500 12 5.500 21.500 12 21.500 12 18 18.500 12 18.500 2.500 12 2.500 12z") + `<circle cx="12" cy="12" r="2.600"/>`,
  hide: s("M4 4l16 16M9.500 5.800A9.500 9.500 0 0 1 12 5.500c6 0 9.500 6.500 9.500 6.500a17 17 0 0 1-3 3.700M6 8a16 16 0 0 0-3.500 4S6 18.500 12 18.500a9 9 0 0 0 3.500-.7"),
  color: s("M12 3.500a8.500 8.500 0 1 0 0 17c1.500 0 2-1 1.500-2.200-.6-1.500.3-2.800 2-2.800h2.200c1.600 0 2.800-1.200 2.800-3C20.500 7.300 16.700 3.500 12 3.500z") + dots([8, 10], [12, 7.500], [16, 10]),
  number: s("M9 4L7 20M17 4l-2 16M4 9h16M3.500 15h16"),
  select: s("M12 3.500a8.500 8.500 0 1 0 0 17 8.500 8.500 0 0 0 0-17zM8.500 11l3.500 3.500 3.500-3.500"),
  status: s("M12 3.500a8.500 8.500 0 1 0 0 17 8.500 8.500 0 0 0 0-17z") + `<path d="M12 7v10a5 5 0 0 0 0-10z"/>`,
  formula: s("M17 5H7l6 7-6 7h10"),
  relation: s("M8 16L18 6M10 6h8v8"),
  rollup: s("M10.500 4a6.500 6.500 0 1 0 0 13 6.500 6.500 0 0 0 0-13zM15.500 15.500L20 20M8 10.500h5M10.500 8v5"),
  comment: s("M4 5h16v12h-9l-4 3.500V17H4z"),
  turn: s("M4 9h13l-3.500-3.500M20 15H7l3.500 3.500"),
  move: s("M4 12h15M13 6l6 6-6 6"),
  open: s("M4 5h16v14H4zM13 5v14"),
  expand: s("M14 4h6v6M20 4l-7 7M10 20H4v-6M4 20l7-7"),
  sum: s("M17 6V4.500H6.500L12.500 12l-6 7.500H17V18"),
  side: s("M4 5h16v14H4zM9.500 5v14"),
  sun: s("M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM12 2.500v2M12 19.500v2M2.500 12h2M19.500 12h2M5.300 5.300l1.400 1.400M17.300 17.300l1.400 1.400M18.700 5.300l-1.400 1.400M6.700 17.300l-1.400 1.400"),
  moon: s("M20 14.500A8.500 8.500 0 0 1 9.500 4 8.500 8.500 0 1 0 20 14.500z"),
  smile: s("M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM8.500 14.500a4.500 4.500 0 0 0 7 0") + dots([9, 10], [15, 10]),
  indent: s("M4 5h16M11 10h9M11 15h9M4 20h16M4 10l3.500 2.500L4 15"),
  outdent: s("M4 5h16M11 10h9M11 15h9M4 20h16M7.500 10L4 12.500 7.500 15"),
  al: s("M4 4v16M8 7h12v4H8zM8 14.500h7V18H8z"), ac: s("M12 3v18M5 7h14v4H5zM8 14.500h8V18H8z"), ar: s("M20 4v16M4 7h12v4H4zM9 14.500h7V18H9z"),
  template: s("M4 4h16v5H4zM4 13h7v7H4zM15 13h5M15 16.500h5M15 20h3"),
  group: s("M4 5h16v5H4zM4 14h16v5H4z"),
  wide: s("M3 12h18M6.500 8.500L3 12l3.500 3.500M17.500 8.500L21 12l-3.500 3.500"),
  wrap: s("M4 6h16M4 12h13a3 3 0 0 1 0 6h-4M15 15.500L12.500 18l2.500 2.500M4 18h4"),
};
const url = (svg) => `url("data:image/svg+xml,${svg.replace(/%/g, "%25").replace(/#/g, "%23").replace(/"/g, "'").replace(/</g, "%3C").replace(/>/g, "%3E").trim()}")`;
let css = "/* written by icons.mjs */\n";
for (const f of readdirSync(kit).filter((f) => f.endsWith(".svg")).sort()) css += `.i-${f.slice(0, -4)} { --i: ${url(readFileSync(new URL(f, kit), "utf8"))}; }\n`;
for (const [k, v] of Object.entries(NEW)) css += `.i-${k} { --i: ${url(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">${v}</svg>`)}; }\n`;
css += `.pm c-header .home .mark { background-image: ${url(readFileSync(new URL("../logo-light.svg", kit), "utf8"))}; }\n`;
writeFileSync(new URL("icons.css", import.meta.url), css);
