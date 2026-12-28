// A page's fields described for find.js: only what a field says of itself
// (its names, label and kind), never what is typed in it. The caller gives
// the root; this reads and changes nothing
{
const text = (e) => (e?.textContent ?? "").replace(/\s+/g, " ").trim().slice(0, 80);
const SKIP = new Set(["hidden", "submit", "button", "reset", "image", "file", "checkbox", "radio", "range", "color"]);
// a field in a closed shadow root is before a person's eyes like any other
const rootIn = (e) => (globalThis.commonty?.rootIn ?? ((o) => o.shadowRoot))(e);
const MOST = 200; // fields looked at on one page

// cut off to nothing: the ways to keep a field in the page and out of sight
const cut = (e, s) => /^inset\((50|[6-9]\d|100)%/.test(s.clipPath) || /^rect\((0px,? ?){4}\)$|^rect\(1px,? 1px,? 1px,? 1px\)$/.test(s.clip)
  || ([s.overflowX, s.overflowY].some((o) => o === "hidden" || o === "clip") && s.display !== "contents" && s.display !== "inline" && (e.clientWidth < 2 || e.clientHeight < 2));

// drawn, with a size, not see-through, nor moved out of the page or cut off.
// Its box and its ancestors' styles, read once each
function shown(e, view, seen) {
  const r = e.getBoundingClientRect();
  if (r.width < 8 || r.height < 8 || r.right + view.scrollX <= 0 || r.bottom + view.scrollY <= 0) return false;
  for (let at = e; at; at = at.parentElement ?? at.getRootNode().host) {
    let ok = seen.get(at);
    if (ok === undefined) {
      const s = view.getComputedStyle(at);
      ok = !(s.display === "none" || Number(s.opacity) < 0.1 || (at === e && s.visibility !== "visible") || cut(at, s));
      seen.set(at, ok);
    }
    if (!ok) return false;
  }
  return true;
}

/** Whether a person can see `e`, more strictly than `shown`: not faded, cut
 *  off or under something else. `ours(x)`: the menu, which may lie over it */
function clear(e, ours = () => false) {
  const view = e.ownerDocument.defaultView, r = e.getBoundingClientRect();
  let [left, top, right, bottom, seen] = [r.left, r.top, r.right, r.bottom, 1];
  if (!shown(e, view, new Map())) return false;
  for (let at = e; at; at = at.parentElement ?? at.getRootNode().host) {
    const s = view.getComputedStyle(at);
    seen *= Number(s.opacity);
    if (seen < 0.4 || s.clipPath !== "none" || (s.clip && s.clip !== "auto") || (s.maskImage ?? "none") !== "none" || /opacity|blur/.test(s.filter)) return false;
    // cut off by what it is in; the page itself scrolls
    if (at !== e && at !== document.body && at !== document.documentElement) {
      const b = at.getBoundingClientRect(), cuts = (o) => o === "hidden" || o === "clip";
      if (cuts(s.overflowX)) [left, right] = [Math.max(left, b.left), Math.min(right, b.right)];
      if (cuts(s.overflowY)) [top, bottom] = [Math.max(top, b.top), Math.min(bottom, b.bottom)];
    }
  }
  if (right - left < 8 || bottom - top < 8) return false;
  // past the side the page scrolls to, nobody gets
  if (left + view.scrollX >= Math.max(document.documentElement.scrollWidth, view.innerWidth)) return false;
  const x = (left + right) / 2, y = (top + bottom) / 2;
  if (x < 0 || y < 0 || x >= view.innerWidth || y >= view.innerHeight) return true; // to be scrolled to
  const over = e.getRootNode().elementsFromPoint(x, y).find((o) => !ours(o));
  return over === e;
}

function label(e) {
  const root = e.getRootNode();
  const by = (e.getAttribute("aria-labelledby") ?? "").split(/\s+/).filter(Boolean).map((id) => text(root.getElementById?.(id))).join(" ");
  const own = [...(e.labels ?? [])].map(text).join(" ");
  const said = [by, e.getAttribute("aria-label"), own, e.title].filter(Boolean).join(" ");
  if (said) return said;
  // no label of its own: the words just before it, in a table's cell too
  for (let at = e, up = 0; at && up < 3; at = at.parentElement, up++) {
    const p = at.previousElementSibling;
    if (p && !p.querySelector("input,select,textarea") && !p.matches("input,select,textarea,button,script,style")) { const t = text(p); if (t) return t; }
  }
  return "";
}

const BUTTONS = "button,input[type=submit],input[type=button],input[type=image],[role=button]";
// the form, or without one the nearest part of the page with a button too;
// out through the shadow roots around it
function group(e) {
  let last = e;
  for (let at = e; at; at = at.parentElement ?? at.getRootNode().host) {
    if (at.form ?? at.localName === "form") return at.form ?? at;
    if (at !== e && at.querySelector(BUTTONS)) return at;
    last = at;
  }
  return last;
}
// the words of the buttons that send it: not of every small one in it
function buttons(g) {
  const all = [...(g.querySelectorAll?.(BUTTONS) ?? [])];
  const send = all.filter((b) => b.type === "submit" || b.type === "image");
  return (send.length ? send : all).slice(0, 4).map((b) => b.value || b.getAttribute("aria-label") || text(b)).join(" | ").slice(0, 160);
}

/** The fields under `root` in document order, open shadow roots included; `at(id)` gives a field's element back */
function read(root) {
  const view = (root.defaultView ?? root.ownerDocument.defaultView);
  const elements = [], groups = new Map(), seen = new Map();
  const walk = (r) => {
    for (const e of r.querySelectorAll("*")) {
      if (elements.length >= MOST) return;
      const inner = e.localName === "input" ? null : rootIn(e);
      if (inner) walk(inner);
      else if (e.localName === "input" ? !SKIP.has(e.type) : e.localName === "select" || e.localName === "textarea") elements.push(e);
    }
  };
  walk(root);
  const fields = elements.map((e, id) => {
    const g = group(e);
    if (!groups.has(g)) groups.set(g, { n: groups.size, buttons: buttons(g) });
    return {
      id, group: groups.get(g).n, tag: e.localName, type: e.localName === "input" ? e.type : "", name: `${e.name} ${e.id}`.trim(),
      auto: (e.getAttribute("autocomplete") ?? "").toLowerCase().trim(), label: label(e).slice(0, 160), hint: e.getAttribute("placeholder") ?? "",
      mode: e.inputMode ?? "", max: e.maxLength > 0 ? e.maxLength : 0, shown: shown(e, view, seen), off: e.disabled, buttons: groups.get(g).buttons,
    };
  });
  return { fields, at: (id) => elements[id] };
}
globalThis.commonty = { ...globalThis.commonty, read, clear };
}
