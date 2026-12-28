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

// a clip that cuts nothing off: only the corners are round
const whole = (clip) => clip === "none" || /^inset\(0(px|%)?( round [^()]*)?\)$/.test(clip);

/** Whether a person can see `e`, or scroll to it, more strictly than `shown`:
 *  not faded, clipped, masked, or cut off by what it is in. What lies over it
 *  is not looked at, as many a site draws a field's label there */
function sight(e) {
  const view = e.ownerDocument.defaultView, page = e.ownerDocument.documentElement, body = e.ownerDocument.body, r = e.getBoundingClientRect();
  if (!shown(e, view, new Map())) return false;
  let [left, top, right, bottom, seen] = [r.left, r.top, r.right, r.bottom, 1];
  const hides = (o) => o === "hidden" || o === "clip", scrolls = (o) => o === "auto" || o === "scroll";
  // the page itself scrolls as its root says, or as the body does if the root says nothing
  const root = view.getComputedStyle(page), said = root.overflowX !== "visible" || root.overflowY !== "visible";
  const turns = said || !body ? root : view.getComputedStyle(body);
  let out = ""; // "absolute", "fixed": what it is in cuts nothing off up to what it is placed by
  for (let at = e; at; at = at.parentElement ?? at.getRootNode().host) {
    const s = view.getComputedStyle(at);
    seen *= Number(s.opacity);
    if (seen < 0.4 || !whole(s.clipPath) || (s.clip && s.clip !== "auto") || (s.maskImage ?? "none") !== "none" || /opacity|blur/.test(s.filter)) return false;
    const holds = s.transform !== "none" || s.filter !== "none" || s.perspective !== "none" || /paint|layout|strict|content/.test(s.contain);
    if (at !== e && (holds || (out === "absolute" && s.position !== "static"))) out = "";
    if (at !== e && !out && at !== page && (at !== body || said)) {
      const b = at.getBoundingClientRect(), ltr = s.direction !== "rtl";
      const within = (from, to, o, start, end, back, long) => {
        if (hides(o)) return [Math.max(from, start), Math.min(to, end)];
        if (!scrolls(o)) return [from, to];
        // scrolled to, unless it lies where no scrolling gets: then it is seen inside that box
        if (ltr && (to <= start - back || from >= start - back + long)) return [0, 0];
        return to <= start || from >= end ? [start, end] : [Math.max(from, start), Math.min(to, end)];
      };
      [left, right] = within(left, right, s.overflowX, b.left, b.right, at.scrollLeft, at.scrollWidth);
      [top, bottom] = within(top, bottom, s.overflowY, b.top, b.bottom, at.scrollTop, at.scrollHeight);
      if (right - left < 8 || bottom - top < 8) return false;
    }
    if (!out && (s.position === "absolute" || s.position === "fixed")) out = s.position;
  }
  // past where the page scrolls to, nobody gets; nor past the window's edge,
  // where the page does not scroll or the field stays in its place
  const ends = (o, here, far, window) => (out === "fixed" || hides(o) ? window : Math.max(far, window) - here);
  const [x, y] = [ends(turns.overflowX, view.scrollX, page.scrollWidth, view.innerWidth), ends(turns.overflowY, view.scrollY, page.scrollHeight, view.innerHeight)];
  if (out === "fixed" && (right <= 0 || bottom <= 0)) return false;
  return left < x && top < y && { left, top, right, bottom };
}

/** As `sight`, and with nothing over its middle. `ours(x)`: the menu, which may lie over it */
function clear(e, ours = () => false) {
  const view = e.ownerDocument.defaultView, r = sight(e);
  if (!r) return false;
  const x = (r.left + r.right) / 2, y = (r.top + r.bottom) / 2;
  if (x < 0 || y < 0 || x >= view.innerWidth || y >= view.innerHeight) return true; // to be scrolled to
  return e.getRootNode().elementsFromPoint(x, y).find((o) => !ours(o)) === e;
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
globalThis.commonty = { ...globalThis.commonty, read, clear, sight };
}
