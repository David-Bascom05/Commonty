// The popup from the browser's bar: drawn by the browser, over no page. The
// logins of the site open; words typed look through all of them
import { draw, note } from "./list.js";
const list = document.getElementById("list"), find = document.getElementById("find");
const port = chrome.runtime.connect({ name: "popup" });
let first = null, asked = "", wait, byKey = false;
const words = () => find.value.trim();
const press = (e, m) => { if (e.isTrusted || byKey) port.postMessage(m); };
const show = (v) => {
  if (v.site === null && v.ok) return list.replaceChildren(note("Open a site to fill a login there"));
  draw(list, v, press);
};
port.onMessage.addListener((v) => {
  if (v.filled) return window.close();
  if (v.filled === false) return list.replaceChildren(note("There is no login form on this page"));
  // an answer to words that have changed since
  if (v.found !== undefined && v.found !== words()) return;
  if (v.found === undefined) {
    first = v;
    if (!v.ok) find.value = asked = "";
    // nothing to look through until the app is open
    if (find.hidden && v.ok) { find.hidden = false; find.focus(); } else find.hidden = !v.ok;
  }
  show(v);
});
find.addEventListener("input", () => {
  clearTimeout(wait);
  // one letter says too little, one sign of Chinese or Japanese enough
  const w = words();
  if (w.length > 1 || /[^\x00-\u024f]/.test(w)) wait = setTimeout(() => { if (asked !== words()) port.postMessage({ do: "find", text: asked = words() }); }, 120);
  else { asked = ""; if (first) show(first); }
});
addEventListener("keydown", (e) => {
  if (!e.isTrusted) return;
  const rows = [...list.querySelectorAll("button")], i = rows.indexOf(document.activeElement);
  if (e.key === "Enter" && e.target === find && !e.isComposing) {
    // the words as they are now, not an answer to those before
    if (words() === asked) { byKey = true; rows[0]?.click(); byKey = false; }
  } else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && rows.length) {
    e.preventDefault();
    const to = i + (e.key === "ArrowDown" ? 1 : -1);
    if (to < 0 && !find.hidden) find.focus(); else rows[Math.min(Math.max(to, 0), rows.length - 1)].focus();
  }
});
document.getElementById("open").onclick = (e) => { if (e.isTrusted) port.postMessage({ do: "open" }); };
