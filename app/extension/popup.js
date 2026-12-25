// The popup from the browser's bar: drawn by the browser, over no page
import { draw } from "./list.js";
const list = document.getElementById("list");
const port = chrome.runtime.connect({ name: "popup" });
port.onMessage.addListener((v) => {
  if (v.filled) return window.close();
  if (v.filled === false) { list.replaceChildren(Object.assign(document.createElement("div"), { className: "note", textContent: "There is no login form on this page" })); return; }
  if (v.site === null && v.ok) { list.replaceChildren(Object.assign(document.createElement("div"), { className: "note", textContent: "Open a site to fill a login there" })); return; }
  draw(list, v, (e, m) => { if (e.isTrusted) port.postMessage(m); });
});
document.getElementById("open").onclick = (e) => { if (e.isTrusted) port.postMessage({ do: "open" }); };
