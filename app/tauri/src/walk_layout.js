// The walk's layout check (walk.rs), run in the page at each window size:
// nothing on the screen sits on anything else, no text is cut off without
// an ellipsis and a title, and nothing runs past the edge of the box it is
// in or the window. window.__layoutCheck() returns one line per fault.
//
// One range measures every text: each is told of every change of the page for
// as long as it is there, and one for each text, there until the page's memory
// was next cleaned, made a step's 8 ms 50 to 90, whichever step that was
const range = document.createRange();
window.__layoutCheck = (scope = document.body) => {
  // Monty's shove, if one is under way: where it ends, for the page
  // (monty/corner.css) and for himself (monty.css)
  for (const a of document.getAnimations()) if (/^(corner-|m-(bar|up)(-scene)?$)/.test(a.animationName ?? "")) a.finish();
  // the stricter look at popups is Projects' alone for now: other apps' have
  // not been put to it yet
  const strict = !!document.querySelector(".pj-page");
  const vw = document.documentElement.clientWidth;
  const out = new Set();
  const styles = new Map();
  const css = (e) => {
    let s = styles.get(e);
    if (!s) styles.set(e, (s = getComputedStyle(e)));
    return s;
  };
  const scrolls = (v) => v === "auto" || v === "scroll";
  const clips = (v) => v !== "visible";

  // a short name for a node: its element's tag and first class, the nearest
  // classed ancestor, and the start of its text
  const words = (s) => s.replace(/\s+/g, " ").trim().slice(0, 28);
  const tag = (e) => e.localName + (e.classList.length ? "." + e.classList[0] : "");
  const say = (node) => {
    const e = node.nodeType === 3 ? node.parentElement : node;
    let up = e.parentElement;
    while (up && up !== document.body && !up.classList.length) up = up.parentElement;
    const where = up && up !== document.body ? tag(up) + " " : "";
    const text = words(node.nodeType === 3 ? node.data : e.value || e.textContent || e.getAttribute("aria-label") || "");
    return where + tag(e) + (text ? ` "${text}"` : "");
  };

  const seen = new Map();
  const shown = (e) => {
    if (!e || e === document.body) return true;
    if (seen.has(e)) return seen.get(e);
    const s = css(e);
    // a closed disclosure draws its summary alone, though the rest keeps boxes
    const shut = e.parentElement?.localName === "details" && !e.parentElement.open && e.localName !== "summary";
    const ok = !shut && s.display !== "none" && s.visibility !== "hidden" && s.opacity !== "0" && shown(e.parentElement);
    seen.set(e, ok);
    return ok;
  };

  const meet = (a, b) => ({ l: Math.max(a.l, b.l), t: Math.max(a.t, b.t), r: Math.min(a.r, b.r), b: Math.min(a.b, b.b) });
  const box = (r) => ({ l: r.left, t: r.top, r: r.right, b: r.bottom });
  const all = { l: -1e9, t: -1e9, r: 1e9, b: 1e9 };
  // the inside of e's padding box, on the axes it clips
  const own = (e, s) => {
    const r = e.getBoundingClientRect();
    const l = r.left + e.clientLeft, t = r.top + e.clientTop;
    return { l: clips(s.overflowX) ? l : -1e9, r: clips(s.overflowX) ? l + e.clientWidth : 1e9, t: clips(s.overflowY) ? t : -1e9, b: clips(s.overflowY) ? t + e.clientHeight : 1e9 };
  };
  // what e is laid out in: its parent, or for a positioned box its
  // containing block, or the window
  const holder = (e) => {
    const p = css(e).position;
    if (p === "fixed") return null;
    let up = e.parentElement;
    if (p === "absolute") while (up && up !== document.body && css(up).position === "static") up = up.parentElement;
    return up;
  };
  // the part of the window e's contents can be seen in: `vis` through every
  // box that clips, `in` up to the nearest box that scrolls (whose contents
  // can sit anywhere in it) and `sc` that box
  const views = new Map();
  const view = (e) => {
    if (!e || e === document.documentElement) return { vis: all, in: all, sc: null };
    if (views.has(e)) return views.get(e);
    const up = e === document.body ? { vis: all, in: all, sc: null } : view(holder(e));
    const s = css(e);
    let v = up;
    if (clips(s.overflowX) || clips(s.overflowY)) {
      const o = own(e, s);
      v = scrolls(s.overflowX) || scrolls(s.overflowY)
        ? { vis: meet(up.vis, o), in: all, sc: e }
        : { vis: meet(up.vis, o), in: meet(up.in, o), sc: up.sc };
    }
    views.set(e, v);
    return v;
  };
  // the floating box e belongs to (a menu, a pop-up, the toast), whose
  // contents may sit over the page under it
  const layers = new Map();
  const layer = (e) => {
    if (!e || e === document.body) return document.body;
    if (layers.has(e)) return layers.get(e);
    const p = css(e).position;
    const l = p === "absolute" || p === "fixed" || p === "sticky" ? e : layer(e.parentElement);
    layers.set(e, l);
    return l;
  };

  // what can be seen: each line of text, and each control
  const items = [];
  const add = (node, e, r, sizeOf) => {
    const v = view(sizeOf);
    const vis = meet(r, v.vis), inn = meet(r, v.in);
    if (vis.r - vis.l < 2 || vis.b - vis.t < 2) return;
    items.push({ node, e, vis, in: inn, sc: v.sc, layer: layer(e) });
  };
  const skip = "script,style,template,select,option,textarea,iframe,svg";
  const walker = document.createTreeWalker(scope, NodeFilter.SHOW_TEXT);
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    const e = n.parentElement;
    if (!e || !n.data.trim() || e.closest(skip) || !shown(e)) continue;
    range.selectNodeContents(n);
    for (const r of range.getClientRects()) add(n, e, box(r), e);
  }
  for (const e of scope.querySelectorAll("button, input:not([type=hidden]), select, textarea, img, canvas")) {
    if (!shown(e) || e.closest("template")) continue;
    const r = e.getBoundingClientRect();
    if (r.width && r.height) add(e, e, box(r), holder(e) || document.documentElement);
  }

  // Monty in his corner (monty/corner.css): always in his place, and nothing
  // to read or press under him that cannot be scrolled clear of him. What
  // lies over him (a dialog, a film) has the corner to itself
  const his = document.querySelector("html.monty-out #monty .m-btn");
  if (his && shown(his)) {
    const m = box(his.getBoundingClientRect());
    if (Math.abs(vw - m.r - 20) > 1 || Math.abs(window.innerHeight - m.b - 20) > 1) out.add(`Monty is not in his place: ${Math.round(vw - m.r)},${Math.round(window.innerHeight - m.b)} from the corner`);
    const under = (node, e, r, from) => {
      const x = meet(meet(r, view(from).vis), m);
      if (x.r - x.l <= 2 || x.b - x.t <= 2) return;
      const top = document.elementFromPoint((x.l + x.r) / 2, (x.t + x.b) / 2);
      if (top && !his.contains(top) && !top.closest("#monty")) return;
      let left = 0;
      for (let up = from; up && up !== document.documentElement; up = holder(up)) if (scrolls(css(up).overflowY)) left += up.scrollHeight - up.clientHeight - up.scrollTop;
      if (r.b - left > m.t + 2) out.add(`under Monty: ${say(node)}`);
    };
    for (const it of items) if (it.node.nodeType === 3 && !it.e.closest("#monty")) {
      range.selectNodeContents(it.node);
      for (const r of range.getClientRects()) under(it.node, it.e, box(r), it.e);
    }
    for (const e of document.body.querySelectorAll("button, a[href], input:not([type=hidden]), select, textarea, summary, video[controls], [role=button], [role=menuitem], [role=slider], [role=tab], [contenteditable=true]")) {
      if (!e.closest("#monty") && shown(e) && e.checkVisibility()) under(e, e, box(e.getBoundingClientRect()), holder(e));
    }
  }

  // two things on top of each other, neither inside the other
  for (let i = 0; i < items.length; i++) {
    const a = items[i];
    for (let j = i + 1; j < items.length; j++) {
      const b = items[j];
      if (a.layer !== b.layer || a.node === b.node) continue;
      const x = a.sc && a.sc === b.sc ? meet(a.in, b.in) : meet(a.vis, b.vis);
      if (x.r - x.l <= 2 || x.b - x.t <= 2 || a.node.contains(b.node) || b.node.contains(a.node)) continue;
      out.add(`overlap: ${say(a.node)} and ${say(b.node)}`);
    }
  }

  // text past the edge of its own box: cut off where the box clips, sitting
  // on its neighbours where it does not; an ellipsis needs a title
  for (const it of items) {
    if (it.node.nodeType !== 3) continue;
    const e = it.e, s = css(e);
    if (s.display === "inline") continue;
    const r = e.getBoundingClientRect();
    range.selectNodeContents(it.node);
    let t = range.getBoundingClientRect();
    const past = (t) => t.right > r.right + 1.5 || t.left < r.left - 1.5 || t.bottom > r.bottom + 2 || t.top < r.top - 2;
    // past its box: measured again by its words alone, as kept spaces at a
    // line's end hang past the edge (pre-wrap) and draw nothing
    if (past(t)) {
      const words = { left: 1e9, top: 1e9, right: -1e9, bottom: -1e9 };
      for (const m of it.node.data.matchAll(/\S+/g)) {
        range.setStart(it.node, m.index);
        range.setEnd(it.node, m.index + m[0].length);
        for (const w of range.getClientRects()) {
          // an empty box where a line breaks, drawn nothing
          if (w.width < 1 || w.height < 1) continue;
          words.left = Math.min(words.left, w.left); words.top = Math.min(words.top, w.top);
          words.right = Math.max(words.right, w.right); words.bottom = Math.max(words.bottom, w.bottom);
        }
      }
      t = words;
    }
    const wide = t.right > r.right + 1.5 || t.left < r.left - 1.5;
    const tall = t.bottom > r.bottom + 2 || t.top < r.top - 2;
    // cut after so many lines, which draws an ellipsis too
    const lines = tall && !wide && s.webkitLineClamp !== "none" && s.display.includes("box") && clips(s.overflowY);
    if (lines || (wide && s.textOverflow === "ellipsis" && clips(s.overflowX))) {
      if (!e.closest("[title]")) out.add(`cut short without a title: ${say(it.node)}`);
    } else if ((wide && !scrolls(s.overflowX)) || (tall && !scrolls(s.overflowY) && clips(s.overflowY))) {
      const at = (b) => [b.left, b.top, b.right, b.bottom].map(Math.round).join(",");
      out.add(`${clips(wide ? s.overflowX : s.overflowY) ? "cut off" : "out of its box"}: ${say(it.node)} (text ${at(t)} in ${at(r)})`);
    }
  }

  // a box wider than the box it sits in, where that box does not scroll
  for (const e of scope.querySelectorAll("*")) {
    const s = css(e);
    if (s.display === "inline" || s.display === "contents" || s.position === "absolute" || s.position === "fixed") continue;
    const up = e.parentElement;
    if (!up || up === document.body || !shown(e) || e.closest(skip) || e.closest("c-header [role=menu], .pop")) continue;
    const us = css(up);
    // (what is in a popup has no business past its side, scrolled to or not:
    // the popup's body scrolls, which hid all of this until 2026-12-25)
    if ((scrolls(us.overflowX) && !(strict && up.closest(".c-popup"))) || us.display === "inline" || us.display === "contents") continue;
    const r = e.getBoundingClientRect(), u = up.getBoundingClientRect();
    if (!r.width || !r.height) continue;
    if (r.right > u.right + 1.5 || r.left < u.left - 1.5) out.add(`wider than its box: ${say(e)} in ${tag(up)}`);
  }

  // a dialog whose contents are wider than it: it scrolls down, never sideways
  for (const e of scope.querySelectorAll(".c-popup-body")) {
    if (shown(e) && e.scrollWidth > e.clientWidth + 1) out.add(`a dialog scrolls sideways: ${say(e)}, ${e.scrollWidth} in ${e.clientWidth}`);
  }

  // a popup higher or wider than the page it is over, one that has to be
  // scrolled sideways, a field cut at its edge, and a dropdown too narrow for its choice
  for (const p of strict ? scope.querySelectorAll(".c-popup") : []) {
    if (!shown(p)) continue;
    const r = p.getBoundingClientRect(), v = (p.closest(".c-veil") ?? document.documentElement).getBoundingClientRect();
    if (r.left < v.left - 1 || r.right > v.right + 1 || r.top < v.top - 1 || r.bottom > v.bottom + 1) out.add(`a popup past its page: ${say(p)}`);
    for (const e of p.querySelectorAll("*")) {
      if (shown(e) && !e.matches("input, textarea") && scrolls(css(e).overflowX) && e.scrollWidth > e.clientWidth + 1) out.add(`a popup scrolled sideways: ${say(e)} (${e.scrollWidth} in ${e.clientWidth})`);
    }
    // a field against the edge its popup cuts at: the ring round it is cut
    // and it runs up to the title and the X
    for (const e of p.querySelectorAll(".c-popup-body :is(input, textarea, select)")) {
      const body = e.closest(".c-popup-body"), b = body.getBoundingClientRect(), q = e.getBoundingClientRect();
      if (shown(e) && (q.left < r.left || q.right > r.right)) out.add(`a field wider than its popup: ${say(e)}`);
      if (shown(e) && !body.scrollTop && (q.top - b.top < 4 || q.left - b.left < 4 || b.right - q.right < 4)) out.add(`a field against its popup's edge: ${say(e)}`);
    }
    for (const e of p.querySelectorAll("select")) {
      if (!shown(e) || !e.selectedOptions[0]) continue;
      const s = css(e), pen = (window.__pen ??= document.createElement("canvas").getContext("2d"));
      pen.font = `${s.fontWeight} ${s.fontSize} ${s.fontFamily}`;
      const room = e.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight);
      if (pen.measureText(e.selectedOptions[0].text).width > room + 1 && !e.title) out.add(`a choice cut short: ${say(e)}`);
    }
  }

  // the photo editor's controls keep their height: none is lower than it is
  // where nothing may shrink (a column that scrolls presses its parts flat)
  const editor = document.querySelector(".ph-edit");
  if (editor && shown(editor)) {
    const parts = [...editor.querySelectorAll("*")].filter((e) => (e.matches("button, input, [role=slider], [role=tablist]") || e.localName.startsWith("c-")) && shown(e));
    const high = () => parts.map((e) => e.getBoundingClientRect().height);
    const are = high();
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(".ph-edit * { flex-shrink: 0 !important; }");
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
    const own = high();
    document.adoptedStyleSheets = document.adoptedStyleSheets.filter((s) => s !== sheet);
    parts.forEach((e, i) => { if (are[i] < own[i] - 1) out.add(`pressed flat: ${say(e)} is ${Math.round(are[i])} high, its own height is ${Math.round(own[i])}`); });
    // on a phone the tools leave the photo its room, and all of it is seen
    const [stage, strip, photo] = [".ph-ed-stage", ".ph-ed-strip", ".ph-ed-frame"].map((q) => editor.querySelector(q));
    if (innerWidth <= 412 && innerHeight >= 800 && stage && strip && photo && shown(strip)) {
      const s = stage.getBoundingClientRect(), p = photo.getBoundingClientRect(), end = strip.getBoundingClientRect().top;
      if (end - s.top < s.height * 0.45) out.add(`the photo has ${Math.round(end - s.top)} of the editor's ${Math.round(s.height)}`);
      if (!stage.classList.contains("zoomed") && (p.left < -1 || p.right > innerWidth + 1 || p.top < s.top - 1 || p.bottom > end + 1)) out.add("the tools cover the photo that is edited");
    }
  }

  // on a phone the whole photo is seen while a tool is used: above the tools,
  // with 200 px for it, over a keyboard too (a strip of 84 px was left of it)
  const photo = editor?.querySelector(".ph-ed-stage:not(.zoomed) .ph-ed-frame"), tools = editor?.querySelector(".ph-ed-strip");
  if (photo && tools && shown(photo) && shown(tools) && window.innerWidth < 560 && window.innerHeight >= 560) {
    const [p, t, st] = [photo, tools, photo.closest(".ph-ed-stage")].map((e) => e.getBoundingClientRect());
    if (p.top < st.top || p.left < st.left || p.right > st.right || p.bottom > t.top) out.add("the photo is not seen whole over its tools");
    if (t.top - st.top < 199) out.add(`the photo has ${Math.round(t.top - st.top)} px over its tools`);
  }

  // a menu or pop-up past the window's sides
  for (const e of scope.querySelectorAll("*")) {
    const p = css(e).position;
    if ((p !== "absolute" && p !== "fixed") || !shown(e) || e.closest(skip)) continue;
    // the small photos under an open one run on past both sides, cut by their
    // strip, which is itself looked at here
    if (e.parentElement?.closest(".ph-strip")) continue;
    const r = e.getBoundingClientRect();
    if (r.width > 2 && r.height > 2 && (r.left < -1 || r.right > vw + 1)) out.add(`past the window's side: ${say(e)}`);
  }

  // the photo's editor on a phone: the whole photo is seen above the tools, and
  // at least half as wide as the window could have it. (Zoomed in, it is not; and
  // a window wider than a phone and low has room for neither.)
  const photo = vw <= 480 && document.querySelector(".ph-ed-stage:not(.zoomed) .ph-ed-frame");
  if (photo && shown(photo)) {
    const f = photo.getBoundingClientRect(), g = photo.parentElement.getBoundingClientRect(), strip = document.querySelector(".ph-ed-strip:not(:empty)")?.getBoundingClientRect();
    if (f.top < g.top - 1 || f.left < -1 || f.right > vw + 1 || f.bottom > Math.min(g.bottom, strip?.top ?? 1e9) + 1) out.add(`the edited photo is not all in sight: ${Math.round(f.top)} to ${Math.round(f.bottom)}, its tools from ${Math.round(strip?.top)}`);
    if (f.width < Math.min(vw, (window.innerHeight * f.width) / f.height) / 2) out.add(`the edited photo is small: ${Math.round(f.width)} by ${Math.round(f.height)} in a window ${vw} wide`);
  }

  // a missing part drawn as its JavaScript name
  for (const it of items) {
    if (it.node.nodeType === 3 && /^(null|undefined|NaN|\[object Object\])$/.test(it.node.data.trim())) out.add(`a stray word: ${say(it.node)}`);
  }

  // Settings: one section under another, with nothing between them, keeps the
  // standard gap (--sect-gap), however the sections are grouped. Under is what
  // is seen: sections can lie in two columns, so each is measured from the
  // lowest one above it that is over any of its width
  const settings = document.querySelector(".settings");
  if (settings && shown(settings)) {
    const want = parseFloat(css(settings).getPropertyValue("--sect-gap"));
    const over = (r, q) => r.left < q.right - 1 && r.right > q.left + 1;
    const all = [...settings.querySelectorAll("*")].map((e) => [e, e.getBoundingClientRect()]).filter(([e, r]) => r.height && shown(e));
    const sects = all.filter(([e]) => e.matches(".sect"));
    for (const [b, q] of sects) {
      const above = sects.filter(([a, r]) => a !== b && !a.contains(b) && !b.contains(a) && over(r, q) && r.bottom <= q.top + 1);
      if (!above.length) continue;
      const [a, r] = above.reduce((x, y) => (y[1].bottom > x[1].bottom ? y : x));
      // anything with a size seen between the two
      if (all.some(([n, m]) => !a.contains(n) && !b.contains(n) && !n.contains(a) && !n.contains(b) && over(m, q) && m.bottom > r.bottom + 1 && m.top < q.top - 1)) continue;
      const gap = q.top - r.bottom;
      if (Math.abs(gap - want) > 1) out.add(`sections ${Math.round(gap)}px apart, not ${want}: ${say(a.querySelector("h2") || a)} and ${say(b.querySelector("h2") || b)}`);
    }
  }

  // the page's style for this window: each of its sheets' media queries as
  // the window answers it, against the same query in a sheet kept since the
  // walk's first look. WebKitGTK re-reads media queries only in a layout of
  // its own; one made to answer a container query skips them, and the page
  // kept its old width's rules after a resize (the header's at 640 px with a
  // film playing, 2026-12-17)
  // (a constructed sheet: the page's content policy refuses a <style>)
  if (!window.__walkMedia) {
    const asked = new Set();
    const collect = (rules) => {
      for (const r of rules) {
        if (r instanceof CSSMediaRule && /width|height|aspect-ratio|orientation/.test(r.conditionText)) asked.add(r.conditionText);
        if (r.cssRules) collect(r.cssRules);
      }
    };
    for (const sheet of document.styleSheets) {
      try { collect(sheet.cssRules); } catch {}
    }
    const sheet = new CSSStyleSheet();
    sheet.replaceSync([...asked].map((q, i) => `@media ${q} { :root { --walk-media-${i}: 1; } }`).join("\n"));
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
    window.__walkMedia = [...asked];
  }
  const rootStyle = getComputedStyle(document.documentElement);
  window.__walkMedia.forEach((q, i) => {
    const forWindow = matchMedia(q).matches, inPage = rootStyle.getPropertyValue(`--walk-media-${i}`).trim() === "1";
    if (forWindow !== inPage) out.add(`the page's style is for another window: ${q} is ${forWindow} for the window, ${inPage} in the page's style`);
  });
  // a query container: what makes WebKitGTK skip the media queries above
  for (const e of document.querySelectorAll("*")) {
    const c = css(e).containerType;
    if (c && c !== "normal") out.add(`a query container (container-type: ${c}), whose layouts leave the page's media queries as they were: ${tag(e)}`);
  }

  // the page itself wider than the window
  const page = document.scrollingElement || document.documentElement;
  if (page.scrollWidth > vw + 1) out.add(`the page is ${page.scrollWidth} wide in a ${vw} window`);
  for (const e of [document.body, document.getElementById("view")]) {
    if (e && e.scrollWidth > e.clientWidth + 1) out.add(`${tag(e)} scrolls sideways: ${e.scrollWidth} in ${e.clientWidth}`);
  }
  return [...out];
};

{
  const { set, frame } = window.__unwrapped;
  const moving = () => document.getAnimations().some((a) => a.playState === "running" && a.effect?.getComputedTiming().endTime !== Infinity);
  // once a new size is laid out: two frames drawn, no short timer due (a
  // screen that redraws after a resize does it from one: Photos' grid) and
  // nothing still moving; 150 ms at the most. Without a new size (the phone's
  // walk) the 150 ms in full: what arrives in it is looked at too
  window.__laidOut = (resized) => new Promise((done) => {
    set(done, 150);
    if (resized) (async () => {
      do { await frame(); await frame(); } while (window.__shortDue() || moving());
      done();
    })();
  });
}

// where everything is, for WALK_SETTLE_CHECK
const boxes = () => [...document.body.getElementsByTagName("*")].map((e) => {
  const r = e.getBoundingClientRect();
  return `${e.localName}.${e.classList[0] ?? ""} ${Math.round(r.x)},${Math.round(r.y)} ${Math.round(r.width)}x${Math.round(r.height)}`;
});

// Asked by the walk after it set the window to `width`: once the page has
// that width, looks (when asked to, once laid out) and says "done", or
// "wait" if it has not come in 10 s. What it finds is kept by size, with the
// steps it was found on, for the report. With `check`, it looks again 200 ms
// later and says in the walk's notes what had still moved
// the same check with a popup's text a quarter larger, as with larger text
// set in the system
window.__layoutBig = () => {
  const all = [...document.querySelectorAll(".c-popup, .c-popup *")].filter((e) => e instanceof HTMLElement);
  const was = all.map((e) => [e, e.style.fontSize, parseFloat(getComputedStyle(e).fontSize)]);
  for (const [e, , size] of was) e.style.fontSize = `${size * 1.25}px`;
  try {
    return all.length && document.querySelector(".pj-page") ? [...window.__layoutCheck(document.querySelector(".c-veil"))].map((f) => `text 125%: ${f}`) : [];
  } finally {
    for (const [e, set] of was) e.style.fontSize = set;
  }
};

window.__layoutAt = async (step, size, width, height, look, check) => {
  const { set, frame } = window.__unwrapped;
  // the window is given its size by the system, some frames after it is asked
  const until = Date.now() + 10000;
  while (window.innerWidth !== width && Date.now() < until) await Promise.race([frame(), new Promise((done) => set(done, 50))]);
  // (and its height, where only that changes; a window a little lower than asked is looked at as it is)
  const high = Date.now() + 1000;
  while (window.innerHeight !== height && Date.now() < high) await Promise.race([frame(), new Promise((done) => set(done, 50))]);
  let said = "wait";
  if (window.innerWidth === width) {
    said = "done";
    if (look) {
      // whether this look is at another size than the last one (the walk asks
      // without looking first, which is not a look)
      const resized = window.__size !== size;
      window.__size = size;
      await window.__laidOut(resized);
      if (check) {
        const h0 = `${innerWidth}x${innerHeight}`, before = boxes();
        await new Promise((done) => setTimeout(done, 200));
        const after = boxes();
        const moved = after.filter((b, i) => b !== before[i]);
        if (moved.length || after.length !== before.length) {
          window.__TAURI__.core.invoke("set_setting", { name: "walk-note", value: `unsettled ${step}@${size}: ${before.length}->${after.length} in ${h0}->${innerWidth}x${innerHeight}, ${moved.slice(0, 2).map((m) => `${before[after.indexOf(m)]} => ${m}`).join("; ")}` });
        }
      }
      let found;
      try {
        found = [...window.__layoutCheck(), ...window.__layoutBig()];
      } catch (e) {
        found = [`the check failed: ${e}`];
      }
      const kept = (window.__layout ||= {});
      for (const f of found) (kept[`${size}: ${f}`] ||= []).push(step);
    }
  }
  window.__TAURI__.core.invoke("set_setting", { name: "walk-step", value: `${step}@${size}:${said}:${window.innerWidth}x${window.innerHeight}` });
};
