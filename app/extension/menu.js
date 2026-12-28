// The menu under a login field: an extension page in a frame. A press counts
// only when it is a real one on a menu that has been seen, still and
// uncovered, for a moment (docs/design/extension.md, Clickjacking)
import { draw, el, never } from "./list.js";
import { watch } from "./seen.js";
const list = document.getElementById("list");
const port = chrome.runtime.connect({ name: location.hash.slice(1) });
const seen = watch(list);
const press = (m) => { if (seen()) port.postMessage(m); };
const size = () => port.postMessage({ do: "size", height: Math.ceil(document.body.getBoundingClientRect().height) });

// words that take another line after a press
new ResizeObserver(() => { if (all) size(); }).observe(document.body);

let at = -1, all = null, drawn = 0;
// those whose user name or name has the words typed; all of them for none
const fitting = (v, text) => {
  const words = text.trim().toLowerCase();
  const some = (all) => all.filter((l) => !words || `${l.user} ${l.name}`.toLowerCase().includes(words));
  // a passkey is pressed by its place among all of them
  return { ...v, ok: { logins: some(v.ok.logins), passkeys: some((v.ok.passkeys ?? []).map((l, i) => ({ ...l, i }))) } };
};
let typed = "", asked = false; // by a right-click: then nothing to be left alone from
const show = (v) => {
  at = -1;
  const now = v.ok?.logins ? fitting(v, typed) : v;
  // none goes with it: nothing in the way of the typing, until some do again
  if (typed && now.ok?.logins && !now.ok.logins.length && !now.ok.passkeys.length) list.replaceChildren();
  else draw(list, now, (e, m) => { if (byKey || (e.isTrusted && performance.now() - drawn > 250)) press(m); });
  if (list.children.length && !asked) {
    const foot = never((e) => { if (byKey || (e.isTrusted && performance.now() - drawn > 250)) press({ do: "never" }); });
    if (now.ok?.details?.length > 1 && !now.all) foot.prepend(el("button", { textContent: "Others", onclick: (e) => { if ((byKey || (e.isTrusted && performance.now() - drawn > 250)) && seen()) show({ ...now, all: true }); } }));
    list.append(foot);
  }
  // the others: always as high, however many there are
  list.classList.toggle("all", now.all === true);
  list.hidden = !list.children.length;
  // a row that has just come under the pointer was not the one meant
  drawn = performance.now();
  size();
};
port.onMessage.addListener((v) => {
  const rows = () => [...list.querySelectorAll("button")];
  if (v.key) {
    if (v.key === "Enter") { if (seen()) { byKey = true; rows()[at]?.click(); byKey = false; } return; }
    if (rows().length) at = (at + (v.key === "ArrowDown" ? 1 : -1) + rows().length) % rows().length;
    rows().forEach((r, i) => r.classList.toggle("on", i === at));
    rows()[at]?.scrollIntoView({ block: "nearest" });
    return;
  }
  if ("filled" in v) return;
  if ("typed" in v) { typed = v.typed; if (all?.ok?.logins) show(all); return; }
  asked ||= v.asked === true;
  all = v;
  show(v);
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
