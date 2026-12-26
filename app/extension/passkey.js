// The question which passkey signs in, over the page: an extension page in a
// frame. A press counts as in the menu
import { el, note, tile } from "./list.js";
import { watch } from "./seen.js";
const at = document.getElementById("list");
const port = chrome.runtime.connect({ name: `passkey:${location.hash.slice(1)}` });
const seen = watch(at);
const press = (f) => (e) => { if (e.isTrusted && seen()) f(); };
const size = () => port.postMessage({ do: "size", height: Math.ceil(document.body.getBoundingClientRect().height) });
const foot = () => el("footer", {}, el("button", { className: "quiet", textContent: "Another way", onclick: press(() => port.postMessage({ do: "no" })) }));
const head = (words) => el("header", {}, el("img", { src: "icons/32.png", alt: "", width: 24, height: 24 }), el("h1", { textContent: words }));

port.onMessage.addListener((v) => {
  if (v.error) at.replaceChildren(head("Not signed in"), el("p", { textContent: v.error }), foot());
  else {
    const rows = v.logins.map((l, i) => {
      const sub = el("span", { className: "sub", textContent: [l.user, (v.verify || l.asks) && "Asks for your PIN"].filter(Boolean).join(" · ") });
      return el("button", { className: "row", onclick: press(() => {
        if (v.verify || l.asks) sub.textContent = "Enter your PIN in Commonty";
        port.postMessage({ do: "sign", i });
      }) }, tile(l.name), el("span", { className: "words" }, el("span", { className: "name", textContent: l.name }), sub));
    });
    at.replaceChildren(head(`Sign in to ${v.host}`), ...rows, foot());
  }
  size();
});
