// Whether a browser draws text in a system font: without one the text is on
// the page, but not drawn, and a check that reads it fails for no fault of the
// page's. Run before every check in a browser (tests/default.nix, inBrowser):
//   node font.mjs <chromium>
"use strict";

import { browser, page } from "./corner.mjs";

const b = await browser(process.argv[2]);
const wide = await (await page(b)).run(`(() => {
  const pre = document.createElement("pre"), all = document.createRange();
  pre.append("text"); document.body.append(pre); all.selectNodeContents(pre);
  return pre.innerText === "text" ? all.getBoundingClientRect().width : 0;
})()`);
await b.close();
if (!(wide > 0)) { console.error("The browser finds no system font, so it draws no text in one: give the check FONTCONFIG_FILE (tests/default.nix, inBrowser)."); process.exitCode = 1; }
