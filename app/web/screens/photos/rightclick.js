// The menu of a right click on photos, in the grid and on the open one
// (docs/design/photos-everyday.md): what the bars offer, in words. One thing
// is in one place: what a line does is the bar's own.
"use strict";

// `lines`: [{ label, icon, onpick, key }]. Opened where the mouse is, or
// beside `on` for the menu key. No lines, no menu, and the
// window's own neither
export function opensMenu(e, on, lines) {
  e.preventDefault();
  if (!lines.length) return;
  const keyed = e.button !== 2;
  import("../../kit/menu.js").then(({ menu }) => on.isConnected && menu(on, lines, { label: "Photo", at: keyed ? null : { x: e.clientX, y: e.clientY } }), (err) => console.error("photos: menu", err));
}
