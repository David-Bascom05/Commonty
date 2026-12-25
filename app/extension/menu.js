// The menu under a login field: an extension page in a frame. A press counts
// only when it is a real one on a menu that has been seen, still and
// uncovered, for a moment (docs/design/extension.md, Clickjacking)
import { draw } from "./list.js";
import { watch } from "./seen.js";
const list = document.getElementById("list");
const port = chrome.runtime.connect({ name: location.hash.slice(1) });
const seen = watch(list);
const press = (m) => { if (seen()) port.postMessage(m); };
const size = () => port.postMessage({ do: "size", height: Math.ceil(document.body.getBoundingClientRect().height) });

let at = -1;
port.onMessage.addListener((v) => {
  const rows = () => [...list.querySelectorAll("button")];
  if (v.key) {
    if (v.key === "Enter") { if (seen()) { byKey = true; rows()[at]?.click(); byKey = false; } return; }
    at = (at + (v.key === "ArrowDown" ? 1 : -1) + rows().length) % rows().length;
    rows().forEach((r, i) => r.classList.toggle("on", i === at));
    rows()[at]?.scrollIntoView({ block: "nearest" });
    return;
  }
  if ("filled" in v) return;
  at = -1;
  draw(list, v, (e, m) => { if (e.isTrusted || byKey) press(m); });
  size();
});
// a real key press in the field, passed on by the page's script
let byKey = false;
// once pressed, the menu itself has the keys
addEventListener("keydown", (e) => {
  // once this key has been dealt with: the frame goes with the menu
  if (e.key === "Escape") return void setTimeout(() => port.disconnect(), 30);
  const rows = [...list.querySelectorAll("button")], i = rows.indexOf(document.activeElement);
  if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); rows.at((i + (e.key === "ArrowDown" ? 1 : -1)) % rows.length)?.focus(); }
});
