// The Remove tab (docs/design/photos.md, Selecting and Remove): a spot goes at
// a tap; anything else is selected first, shown on the photo, and goes with
// the button. The device finds and fills (photos_select.rs); what is done is
// one step of the edit. What is selected can also stay and the rest change:
// Background has its own few things in the strip.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, toast } from "../../app.js";
import { colourMenu, swatch } from "../../kit/colour.js";
import { iconButton } from "../../shared/photo/parts.js";
import { cutoutButton } from "./cutout.js";
import { others } from "./behind.js";
import { card } from "./editorphone.js";
import { lend } from "./lent.js";
import { month, noted, notMontys } from "./photos.js";
import { boxOf, inPhoto, onto, tinted, unpacked } from "./picked.js";
import { pen } from "./pen.js";

const TOOLS = [["spot", "Spot", "spot"], ["tap", "Tap", "select"], ["circle", "Circle", "lasso"], ["outline", "Outline", "pen"], ["brush", "Brush", "highlighter"], ["box", "Box", "rect"]];
const READY = [["subject", "Subject"], ["background", "Background"], ["people", "People"], ["behind", "People behind"], ["sky", "Sky"]];
const RESULTS = 3;
const EDGE = 0.004; // how far an edge goes at a press, of the photo's width

export function remove(ed) {
  let tool = "tap", taking = false, size = 0.04;
  // what is selected: { id, mask, shadow, many }, each picture a canvas, no shadow where none was found; `many`: how many
  // things words or a ready one found, each of which a tap takes off or puts back
  let now = null;
  let shade = true; // whether the shadow goes too
  let line = null; // what is being drawn, in places of the edited picture
  let last = null; // the newest thing taken out: { id, which, before, after }, for another result of it
  let busy = false, begun = false, over = false;
  let clearer = false; // whether the strip is Sharper's
  let behind = false, menu = null; // whether the strip is Background's, and the colours open over it
  const act = { do: "asked", id: ed.id };
  const ask = (action) => invoke("photos", { action: { id: ed.id, ...action } });
  const place = (p) => inPhoto(p, ed.src, ed.recipe);

  // said after the work's own word is gone
  const nothing = () => setTimeout(() => { if (!over) ed.waits("Nothing found there"); setTimeout(() => ed.waits("", "Nothing found there"), 1500); });

  // one thing at a time; a word over the photo if it takes a while
  async function work(says, f) {
    if (busy || over) return false;
    busy = true;
    let ok = true;
    const late = setTimeout(() => ed.waits(says), 250);
    try { await f(); } catch (e) { ok = false; if (!over) ed.wrong(e); }
    clearTimeout(late);
    ed.waits("", says);
    busy = false;
    if (shown()) again();
    return ok;
  }

  // read at each tap, so kept out of the GPU, whose canvas Android's web view may leave unpainted
  async function canvas(mask, edged) {
    const on = el("canvas", { width: mask.w, height: mask.h });
    pen(on).putImageData(new ImageData(tinted(mask, await unpacked(mask), edged), mask.w, mask.h), 0, 0);
    return on;
  }
  // whether a place of the photo is selected
  const on = (p) => pen(now.mask).getImageData(Math.min(now.mask.width - 1, Math.floor(p.x * now.mask.width)), Math.min(now.mask.height - 1, Math.floor(p.y * now.mask.height)), 1, 1).data[3] > 0;
  const select = (what) => work("Selecting", async () => {
    const off = taking || (now?.many && what.point && on(what.point)), named = what.words ?? what.ready;
    const got = await ask({ do: "select", ask: what, selection: now?.id, how: now ? (off ? "take" : "add") : "new" });
    if (over) return;
    if (!got.found) nothing();
    if (!got.box) { now = null; taking = false; return; }
    const many = named ? (off ? 0 : got.found) + (now?.many ?? 0) : now?.many && what.point ? Math.max(1, now.many + (got.found ? (off ? -1 : 1) : 0)) : 0;
    now = { id: got.selection, mask: await canvas(got.mask), shadow: got.shadow && await canvas(got.shadow, false), many };
    last = null;
  });
  // the selection itself: its edge, all but it, a step back
  const change = (what) => now && work("Selecting", async () => {
    const got = await ask({ do: "select", ask: what, selection: now.id });
    if (over) return;
    now = got.box ? { ...now, mask: await canvas(got.mask), shadow: got.shadow && await canvas(got.shadow, false), many: 0 } : null;
    last = null;
  });
  function edge() {
    if (shut()) return;
    open(el("div", { className: "ph-find" }, ...[["Grow", { grow: EDGE }], ["Shrink", { grow: -EDGE }], ["Soften", { soften: EDGE * 2 }], ["Invert", { invert: true }], ["Step back", { undo: true }]]
      .map(([label, what]) => el("c-button", { label, size: "small", variant: "secondary", onclick: async () => { await change(what); if (!now) shut(); } }))));
  }
  // the edit as the device leaves it, one step
  async function asked(how, from) {
    const { recipe, said } = await ask({ ...act, recipe: from, tools: { remove: how } });
    if (over) return false;
    if (!said.remove.taken) { nothing(); return false; }
    const { v, ...set } = recipe.tools.remove;
    ed.use("remove", set, v);
    ed.done();
    return true;
  }
  // what is behind the subject: who stays is said once, and then kept in the edit
  const backed = (how) => work("Background", async () => {
    const { recipe } = await ask({ ...act, recipe: ed.recipe, tools: { background: now && !ed.tool("background") ? { selection: now.id, ...how } : how } });
    if (over) return;
    const { v, ...set } = recipe.tools.background;
    ed.use("background", set, v);
    ed.done();
  });
  const sharp = () => work("Sharper", async () => {
    const { recipe, said } = await ask({ ...act, recipe: ed.recipe, tools: { sharper: 100 } });
    if (over) return;
    if (!said.sharper.amount) { toast("This photo is clear already"); return; }
    const { v, ...set } = recipe.tools.sharper;
    last = null;
    clearer = true;
    ed.use("sharper", set, v);
    ed.done();
  });
  function background() {
    behind = true;
    last = null;
    const was = ed.tool("background");
    // another subject than the one there is a background of its own
    if (now && was) ed.use("background", null);
    if (now || !was) return backed({ blur: was?.blur ?? 50 });
    again();
    return true;
  }
  // moved by hand nothing is asked for: who stays is there already
  const blurred = (n) => { const t = ed.tool("background"); if (!t) return; const { subject, hides, v } = t; ed.use("background", { subject, hides, blur: n }, v); };
  const cut = () => work("Saving", async () => { const got = await ask({ do: "selectCut", selection: now?.id, recipe: ed.recipe }); if (got.id) toast("Saved as a new photo"); });
  const shut = () => { if (!menu) return false; menu.remove(); menu = null; document.removeEventListener("pointerdown", away, true); return true; };
  function away(e) { if (!menu.contains(e.target)) shut(); }
  // over the strip, and gone at a press elsewhere
  function open(what) {
    const over = ed.stage.getBoundingClientRect().bottom - bar.parentNode.getBoundingClientRect().top + 8;
    menu = el("div", { className: "ph-menu ph-behind" }, what);
    menu.style.bottom = `${over}px`;
    what.style.maxHeight = `${ed.stage.clientHeight - over - 8}px`;
    ed.stage.append(menu);
    document.addEventListener("pointerdown", away, true);
  }
  // the colours are the ones Markup keeps
  async function colours() {
    if (shut()) return;
    const kept = await invoke("photos", { action: { do: "colours" } }).catch(() => ({})), keep = (how) => invoke("photos", { action: how }).catch(ed.wrong);
    if (!shown() || !behind || menu) return;
    const all = colourMenu({ color: ed.tool("background")?.colour ?? "#ffffff", recent: kept.recent, saved: kept.saved, onchange: (c) => backed({ colour: c.color }),
      onsave: (s) => keep({ do: "colourSave", ...s }), onforget: (color) => keep({ do: "colourForget", color }) }).el;
    open(all);
  }
  // one of the person's own photos, which the edit then keeps a small copy of
  async function another() {
    if (shut()) return;
    const all = await others(ed.id, (photo) => { shut(); backed({ photo }); }, () => ask({ do: "open", view: "timeline", dpr: devicePixelRatio }).then((o) => { noted(o.first?.entries ?? []); return o; }), month).catch(ed.wrong);
    if (all && shown() && behind && !menu) open(all);
  }
  // by name, or one of the ready ones; what is found is shown and counted, and nothing more
  function find() {
    if (shut()) return;
    const words = model?.words;
    if (!words?.ready) { open(el("div", { className: "ph-find" }, el("span", { text: "Find by name" }), words?.getting ? getting(words) : el("c-button", { label: `Download (${large(words)})`, size: "small", onclick: () => looked({ words: true }) }))); return; }
    ask({ do: "selecting", words: true }).catch((e) => { if (shown()) ed.wrong(e); });
    const go = (what) => { shut(); select(what); };
    const field = el("c-field", { bare: true, label: "Find", placeholder: "red car", maxlength: 120, onkeydown: (e) => { if (e.key === "Enter" && field.value.trim()) go({ words: field.value.trim() }); } });
    open(el("div", { className: "ph-find" }, field, ...[...READY, ...(model.text ? [["text", "Text"]] : [])].map(([name, label]) => el("c-button", { label, size: "small", variant: "secondary", onclick: () => go({ ready: name }) }))));
    field.focus();
  }
  const spot = (at) => work("Removing", async () => { last = null; await asked({ spot: at }, ed.recipe); });
  const take = () => now && work("Removing", async () => {
    const { id } = now, before = ed.recipe;
    if (!await asked({ selection: id, which: 0, shadow: shade }, before)) return;
    now = null;
    taking = false;
    last = { id, shade, which: 0, before, after: ed.recipe };
  });
  // another way to fill the same place, in the place of the one there
  const result = (which) => which !== last.which && work("Removing", async () => {
    const { id, before, shade: shadow } = last;
    if (await asked({ selection: id, which, shadow }, before)) last = { id, shade: shadow, which, before, after: ed.recipe };
  });
  // the model that tells things apart: until it is here they are told by colour
  let model = null;
  async function looked(get = null) {
    try { model = await ask({ do: get ? "selectGet" : "selectModel", ...get }); } catch (e) { if (shown()) ed.wrong(e); return; }
    if (!shown()) return;
    if (!busy) again();
    if (menu?.querySelector(".ph-getting, .ph-find > span")) { shut(); find(); }
    if (model.getting || model.words?.getting) setTimeout(() => shown() && looked(), 1000);
  }
  const large = (m) => `${Math.round(m.size / 1e6)} MB`;
  const getting = (m) => el("span", { className: "ph-getting", role: "status", text: `${Math.floor((m.got / m.size) * 100)}% of ${large(m)}` });
  function offer() {
    if (!model?.offered || model.ready) return [];
    return [el("i", { className: "ph-ed-line" }), model.getting ? getting(model) : el("c-button", { label: `Select better (${large(model)})`, size: "small", variant: "secondary", onclick: () => looked({}) })];
  }
  const clear = () => { now = last = null; taking = false; };
  function behinds() {
    const t = ed.tool("background"), rule = () => el("i", { className: "ph-ed-line" });
    const plain = (color, label) => swatch(color, 1, { ariaLabel: label, title: label, ariaPressed: String(t?.colour === color), onclick: () => backed({ colour: color }) });
    return [iconButton("Back", "back", () => { shut(); behind = false; now = null; again(); }), rule(),
      el("c-slider", { className: "ph-brush", label: "Blur", min: 0, max: 100, value: Math.round(t?.blur ?? 0), oninput: (e) => { if (e.detail) blurred(e.detail); }, onchange: () => ed.done() }),
      rule(), plain("#ffffff", "White"), plain("#000000", "Black"), iconButton("Colour", "dropper", colours), iconButton("Another photo", "photos", another), rule(),
      iconButton("Save cut-out", "download", cut),
      iconButton("Own background", "x", () => { shut(); ed.use("background", null); ed.done(); behind = false; now = null; again(); })];
  }

  function parts() {
    const button = ([name, label, symbol]) => Object.assign(iconButton(label, symbol, () => { tool = name; if (name === "spot") clear(); again(); }), { ariaPressed: String(tool === name) });
    const rule = () => el("i", { className: "ph-ed-line" });
    if (behind && (now || ed.tool("background"))) return behinds();
    behind = false;
    const t = ed.tool("sharper");
    if (clearer && t) return [iconButton("Back", "back", () => { clearer = false; again(); }), rule(),
      // (at 0 it is no tool)
      el("c-slider", { className: "ph-brush", label: "Sharper", min: 1, max: 100, value: Math.round(t.amount), oninput: (e) => { const { v, ...set } = ed.tool("sharper"); ed.use("sharper", { ...set, amount: e.detail }, v); }, onchange: () => ed.done() }),
      iconButton("As it was", "x", () => { clearer = false; ed.use("sharper", null); ed.done(); again(); })];
    clearer = false;
    const out = TOOLS.map(button);
    if (model?.words?.offered) out.push(iconButton("Find", "search", find));
    if (tool === "brush") out.push(rule(), el("c-slider", { className: "ph-brush", label: "Size", min: 1, max: 20, value: Math.round(size * 100), oninput: (e) => { size = e.detail / 100; } }));
    // only while the edit is what it left: an undo or another step ends it
    if (last && last.after !== ed.recipe) last = null;
    if (now) {
      if (now.many) out.push(rule(), el("span", { className: "ph-getting", role: "status", text: `${now.many} found` }));
      if (now.shadow) out.push(rule(), Object.assign(iconButton("Shadow or reflection", "shadow", () => { shade = !shade; again(); }), { ariaPressed: String(shade) }));
      out.push(rule(), Object.assign(iconButton("Take away", "minus", () => { taking = !taking; again(); }), { ariaPressed: String(taking) }), iconButton("Edge", "sliders", edge),
        iconButton("Background", "blur", background), iconButton("Clear", "x", () => { clear(); again(); }), cutoutButton(ed, now.id), el("c-button", { label: "Remove", size: "small", onclick: take }));
    } else if (last) {
      // a number where the strip's other buttons have a symbol, which iconButton (shared/photo/parts.js) cannot show
      out.push(rule(), ...Array.from({ length: RESULTS }, (_, i) => el("button", { type: "button", className: "ph-act ph-result", text: String(i + 1), ariaLabel: `Result ${i + 1}`, title: `Result ${i + 1}`, ariaPressed: String(last.which === i), onclick: () => result(i) }))); // by hand: see above
    }
    else {
      if (ed.tool("background")) out.push(rule(), Object.assign(iconButton("Background", "blur", background), { ariaPressed: "true" }));
      out.push(rule(), Object.assign(iconButton("Sharper", "sharper", () => { if (t) { clearer = true; again(); } else sharp(); }), { ariaPressed: String(!!t) }));
      out.push(...offer());
    }
    return out;
  }
  const bar = el("div", { className: "ph-remove" });
  let phone = false; // laid out for a phone: the slider in hand over one row of cards
  function lay() {
    const all = parts(), was = bar.lastChild?.scrollLeft ?? 0;
    if (!phone) { bar.replaceChildren(...all); return; }
    const sliders = all.filter((n) => n.matches("c-slider")), rest = all.filter((n) => !sliders.includes(n));
    for (const b of rest) if (b.matches(".ph-act:not(.ph-result)")) card(b);
    bar.replaceChildren(...[sliders, rest].filter((l) => l.length).map((l) => el("div", { className: "pe-row" }, ...l)));
    bar.lastChild.scrollLeft = was;
  }
  // whether this tab is the one in the strip
  const shown = () => !over && bar.isConnected;
  // (a strip of more rows leaves the photo less room: it is fitted to that)
  const again = () => { lay(); ed.room(); ed.paint(); };

  const inside = (p) => p.x >= 0 && p.y >= 0 && p.x <= 1 && p.y <= 1;
  function down(e) {
    if (!shown() || behind || clearer || e.button || !ed.src || busy || e.target.closest?.("button, input")) return;
    const p = ed.at(e);
    if (!inside(p)) return;
    line = { points: [p], box: ed.box };
    // spot and tap do what they do as the finger is lifted
    if (tool === "brush") ed.paint();
  }
  function move(e) {
    if (!line) return;
    for (const c of e.getCoalescedEvents?.() ?? [e]) line.points.push(ed.at(c));
    ed.paint();
  }
  function up(e) {
    if (!line) return;
    const { points, box } = line, [first] = points, end = ed.at(e);
    line = null;
    const went = Math.max(...[...points, end].map((p) => Math.hypot((p.x - first.x) * box.w, (p.y - first.y) * box.h)));
    if (e.type !== "pointerup") { ed.paint(); return; }
    const round = points.map(place);
    if (tool === "spot") { if (went < 8) spot(place(first)); return; }
    if (tool === "brush") select({ brush: { line: round, size } });
    // a press that drew nothing is a tap, whatever is in hand
    else if (went < 8) select({ point: place(first) });
    // drawn with Tap, a box is round one thing, and says more of it than a tap
    else if (tool === "tap") { const b = boxOf(first, end); if (b.w && b.h) select({ circle: [[0, 0], [1, 0], [1, 1], [0, 1]].map(([x, y]) => place({ x: b.x + b.w * x, y: b.y + b.h * y })) }); }
    else if (tool === "circle" || tool === "outline") { if (round.length > 2) select({ [tool]: round }); }
    else {
      // straight on the page; in the photo what its corners reach, if it is turned
      const b = boxOf(first, end), at = [[b.x, b.y], [b.x + b.w, b.y], [b.x, b.y + b.h], [b.x + b.w, b.y + b.h]].map(([x, y]) => place({ x, y }));
      const [xs, ys] = [at.map((p) => p.x), at.map((p) => p.y)];
      const r = boxOf({ x: Math.min(...xs), y: Math.min(...ys) }, { x: Math.max(...xs), y: Math.max(...ys) });
      if (r.w && r.h) select({ box: r });
    }
    ed.paint();
  }
  const two = () => { line = null; ed.paint(); };
  const hears = [["pointerdown", down], ["pointermove", move], ["pointerup", up], ["pointercancel", up], ["two", two]];
  for (const [type, f] of hears) ed.stage.addEventListener(type, f);

  // what Monty does here (lent.js): the same as the buttons
  const back = lend(ed, {
    busy: () => busy || !ed.src,
    async select(words, out) {
      await looked();
      if (!model?.words?.ready) { if (model?.words?.offered && !menu) find(); throw new Error(model?.words?.offered ? "That needs a download first: it is under Find" : "This device can't find things by name"); }
      shut();
      behind = clearer = false;
      clear();
      if (!await select({ words })) throw new Error("That didn't work");
      if (now) now.out = out;
      return now?.many ?? 0;
    },
    async background(how) {
      if (!how) { behind = false; now = null; ed.use("background", null); ed.done(); again(); return true; }
      // what is to be taken out is not who stays in front
      if (now?.out) now = null;
      if (!now && !ed.tool("background") && !(await select({ ready: "subject" }) && now)) return false;
      behind = true;
      last = null;
      if (now && ed.tool("background")) ed.use("background", null);
      return backed(how);
    },
    async sharper() { await sharp(); return Boolean(ed.tool("sharper")); },
  }, notMontys, ask);

  function shownAs(hand) {
    // the photo is read before the first tap
    if (!begun) { begun = true; ask({ do: "selecting" }).catch((e) => { if (shown()) ed.wrong(e); }); setTimeout(looked); }
    phone = hand;
    lay();
    return [bar];
  }
  return {
    tools: () => shownAs(false),
    phone: () => shownAs(true),
    let() { line = null; shut(); },
    draw(g, b) {
      if (!ed.src) return;
      g.save();
      g.beginPath();
      g.rect(b.x, b.y, b.w, b.h);
      g.clip();
      if (now && !behind) {
        g.save();
        g.transform(...onto(b, ed.src, ed.recipe));
        if (shade && now.shadow) g.drawImage(now.shadow, 0, 0, 1, 1);
        g.drawImage(now.mask, 0, 0, 1, 1);
        g.restore();
      }
      if (line && tool !== "tap" && tool !== "spot") {
        const at = line.points.map((p) => [b.x + p.x * b.w, b.y + p.y * b.h]);
        g.lineCap = g.lineJoin = "round";
        g.beginPath();
        if (tool === "box" || tool === "tap") { const r = boxOf(line.points[0], line.points.at(-1)); g.rect(b.x + r.x * b.w, b.y + r.y * b.h, r.w * b.w, r.h * b.h); } else {
          at.forEach((p, i) => g[i ? "lineTo" : "moveTo"](...p));
          if (at.length === 1) g.lineTo(...at[0]);
        }
        const wide = Math.hypot(...onto(b, ed.src, ed.recipe).slice(0, 2)) * size;
        for (const [color, w] of tool === "brush" ? [["rgba(255, 190, 60, .5)", wide]] : [["rgba(10, 25, 45, .7)", 4 * devicePixelRatio], ["#fff", 2 * devicePixelRatio]]) { g.strokeStyle = color; g.lineWidth = w; g.stroke(); }
      }
      g.restore();
    },
    idle: () => behind || clearer,
    key(e) {
      if (e.key === "Escape" && shut()) return true;
      if (e.key === "Escape" && behind) { behind = false; now = null; again(); return true; }
      if (e.key === "Escape" && clearer) { clearer = false; again(); return true; }
      if (behind || clearer) return false;
      if (e.key === "Escape" && (now || line)) { clear(); line = null; again(); return true; }
      if ((e.key === "Enter" || e.key === "Delete" || e.key === "Backspace") && now) { take(); return true; }
      return false;
    },
    leave() { over = true; back(); shut(); for (const [type, f] of hears) ed.stage.removeEventListener(type, f); },
  };
}
