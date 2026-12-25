// Every icon of the kit twice: at the left as the page draws it, 640 px to
// the right in a layer of its own. A row starts 0 to 7/8 px off the grid,
// across, the next one down (tests/kit/icon-lines.sh)
"use strict";

const icons = [...document.styleSheets[0].cssRules].flatMap((r) => (r.selectorText?.startsWith(".i-") && r.style.getPropertyValue("--i") ? [r.selectorText.slice(1)] : []));
const COLUMNS = 26;
for (let row = 0; row < 16; row++) {
  const off = (row >> 1) / 8;
  for (let n = 0; n < COLUMNS; n++) {
    for (const own of [false, true]) {
      const icon = document.createElement("span");
      icon.className = `icon s16 ${icons[(row * COLUMNS + n) % icons.length]}${own ? " own" : ""}`;
      const cell = document.createElement("div");
      cell.className = "cell";
      cell.style.left = `${n * 24 + 4 + (own ? 640 : 0) + (row % 2 ? 0 : off)}px`;
      cell.style.top = `${row * 24 + 4 + (row % 2 ? off : 0)}px`;
      cell.append(icon);
      document.body.append(cell);
    }
  }
}
addEventListener("load", () => { document.title = `ready ${icons.length}`; });
