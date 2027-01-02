// The Portrait tab (docs/design/photos.md, Portrait: the spec): who is in the
// photo is found on the device (photos_portrait.rs), each set by themselves or
// all at once, by a slider, a tap on a spot or a brush. What is done is one
// step of the edit; what was found is in that edit and nowhere else.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke } from "../../app.js";
import { iconButton } from "../../shared/photo/parts.js";
import { decoded, screenUrl } from "./photos.js";
import { fromSource, toSource } from "./frame.js";
import { colours } from "./portrait_colours.js";
import { auto, autoOf, changed, dress, dressOf, faceOf, lookOf, movable, moveTo, nearest, put, shape, shapeOf, thinned, valueOf, wear } from "./portrait_sums.js";

// the sliders in the groups they are shown in; one the device has and this
// list does not is shown under its own name, at the end of its group
const GROUPS = [
  ["Skin", "skin", { smooth: "Smooth", blemishes: "Blemishes", even: "Even", light: "Light", warmth: "Warmth", match: "Match body", detail: "Texture", shine: "Shine", glow: "Glow", hairs: "Body hair" }],
  ["Lines", "skin", { forehead: "Forehead", frown: "Frown", crow: "Eye corners", folds: "Smile lines", lips: "Lips", neck: "Neck" }],
  ["Fuller", "plump", { cheeks: "Cheeks", forehead: "Forehead", trough: "Under eyes", socket: "Eye sockets", chin: "Chin", nose: "Beside nose", mouth: "Mouth corners" }],
  ["Eyes", "eyes", { under: "Under eyes", whites: "Whites", iris: "Iris", light: "Catchlight", lens: "Lenses", red: "Red eye" }],
  ["Teeth", "teeth", { white: "Whiten", stains: "Stains" }],
  ["Brows", "brows", { fill: "Fill", up: "Height", thick: "Thickness", arch: "Arch", tilt: "Tilt", apart: "Distance" }],
  ["Hair", "hair", { colour: "Colour", strays: "Stray hairs", silky: "Silky", gloss: "Gloss", grease: "Less oily", roots: "Roots", fill: "Fill", beard: "Beard", volume: "Volume", crown: "Crown", line: "Hairline", frame: "Round the face" }],
  ["Lipstick", "makeup", { lips: "Lips", lipline: "Outline" }],
  ["Lids", "makeup", { shadow: "Shadow", liner: "Liner", lashes: "Lashes", crease: "Crease", aegyo: "Lower lid", glitter: "Glitter" }],
  ["Makeup", "makeup", { foundation: "Foundation", blush: "Blush", contour: "Contour", highlight: "Highlight", nose: "Nose", freckles: "Freckles", mark: "Beauty spot", dimples: "Dimples", mend: "Mend", clear: "Remove" }],
  ["Face", "face", { width: "Width", size: "Size", v: "V shape", short: "Shorter", cheekbones: "Cheekbones", temples: "Temples", smooth: "Smooth outline", even: "Both sides alike", head: "Head" }],
  ["Chin", "face", { jaw: "Jaw", chin: "Length", point: "Point", under: "Under chin" }],
  ["Heights", "face", { forehead: "Forehead", middle: "Middle", philtrum: "Upper lip", lower: "Lower face" }],
  ["Eye shape", "eyes", { size: "Size", tall: "Height", wide: "Width", apart: "Distance", up: "Position", tilt: "Tilt", corner: "Inner corner", lid: "Upper lid", lower: "Lower lid", pupil: "Pupil", puff: "Puffy lid" }],
  ["Nose", "nose", { size: "Size", wings: "Wings", tip: "Tip", bridge: "Bridge", root: "Root", up: "Position", length: "Length" }],
  ["Mouth", "mouth", { full: "Fullness", smile: "Smile", size: "Size", up: "Position", tilt: "Tilt", bow: "Upper lip's bow" }],
  ["Body", "body", { height: "Height", legs: "Long legs", waist: "Waist", belly: "Belly", hips: "Hips", seat: "Bottom", chest: "Chest", lift: "Chest lift", muscle: "Muscle" }],
  ["Shoulders", "body", { shoulders: "Width", square: "Square", trapezius: "Slope", neck: "Neck length", slimneck: "Slim neck", back: "Straight back" }],
  ["Arms, legs", "body", { arms: "Arms", upper: "Upper arms", forearms: "Forearms", thighs: "Thighs", calves: "Calves", straight: "Straight legs" }],
  ["Pose", "face", { turn: "Turn", nod: "Nod", lean: "Lean" }],
];
const STYLES = { apples: "Cheeks", lifted: "Lifted", nose: "Nose", under: "Under eyes", temples: "Temples", jaw: "Jaw", lip: "Lip", eye: "Eye", cheek: "Cheek", chin: "Chin", corner: "Corners", both: "Both lids", lower: "Lower lid", cheeks: "Cheeks" };
const styled = (s) => STYLES[s] ?? s[0].toUpperCase() + s.slice(1);
const BRUSHES = { Spot: "spots", Conceal: "conceal", Dye: "dye", Push: "push", Keep: "hold" };
const SIDES = [["", "Both sides"], ["left", "Left"], ["right", "Right"]];
const FACE = 40; // a face's picture, on the page

export function portrait(ed) {
  let said = null; // the device's: the sliders, Auto, and whether its models are here
  let here = []; // who was found: { person, found, marks, face }
  let who = 0; // the one who is set, 0 for everyone
  let part = "Skin", size = 20, side = "", begun = false, over = false, looking = false, line = null, held = null, ink = null, deep = 60, ring = 0, picture = null;
  const at = {}; // the slider shown in each group
  const paints = colours(ed);
  const set = () => ed.tool("portrait");
  const all = () => (who ? [who] : here.map((p) => p.person));
  const use = (to) => { if (to) { const { v, ...rest } = to; ed.use("portrait", rest, v ?? 1); } else ed.use("portrait", null); };
  const change = (f, whose = all()) => use(changed(set(), here, whose, f));

  // the models are fetched once, by a press; who is here, each time
  async function looked(get = false) {
    try {
      said = await invoke("photos", { action: { do: get ? "portraitGet" : "portrait" } });
      if (over) return;
      if (said.ready) {
        looking = true;
        again();
        const [got, img] = await Promise.all([invoke("photos", { action: { do: "portraitPeople", id: ed.id } }), decoded(screenUrl(ed.id))]);
        here = got.people;
        picture = img;
      }
    } catch (e) { if (shown()) ed.wrong(e); }
    looking = false;
    if (over) return;
    known();
    again();
    if (said?.getting && shown()) setTimeout(() => shown() && looked(), 1000); else if (said?.ready) show();
  }
  // whom the edit has is who it has, whatever is found now
  function known() {
    for (const p of set()?.people ?? []) {
      const was = here.find((o) => o.person === p.person);
      if (was) { was.found = p.found; was.marks = p.marks ?? was.marks; } else here.push({ person: p.person, found: p.found, marks: p.marks });
    }
    for (const p of here) p.face = faceOf(p.found);
    here.sort((a, b) => a.person - b.person);
  }

  // round whom it is, for a moment
  function show() {
    if (here.length < 2) return;
    clearTimeout(ring);
    ring = setTimeout(() => { ring = 0; if (!over) ed.paint(); }, 1400);
    ed.paint();
  }
  const pick = (n) => { who = n; again(); show(); };

  const word = (text, on, onclick, more = {}) => el("button", { type: "button", className: "ph-act ph-word", text, ariaPressed: String(on), onclick, ...more }); // a word in the strip, pressed or not
  function face(p) {
    const b = iconButton(`Person ${p.person}`, "person", () => pick(p.person), { className: "ph-whom" }), f = p.face;
    b.ariaPressed = String(who === p.person);
    if (f && picture) {
      const px = Math.round(FACE * devicePixelRatio), c = el("canvas", { width: px, height: px }), [w, h] = [picture.naturalWidth, picture.naturalHeight];
      const wide = Math.max(f.w * w, f.h * h) * 1.35;
      c.getContext("2d", { willReadFrequently: true }).drawImage(picture, (f.x + f.w / 2) * w - wide / 2, (f.y + f.h * 0.44) * h - wide / 2, wide, wide, 0, 0, px, px);
      b.replaceChildren(c);
    }
    return b;
  }
  const isSet = (group, names) => names.some((n) => valueOf(set(), all(), group, n) || valueOf(set(), all(), group, n, "right"));
  // (a device with more of them than this page knows)
  const named = ([label, group, names]) => {
    const own = said.sliders.filter((s) => s.group === group).map((s) => s.name), shownIn = GROUPS.filter((g) => g[1] === group);
    const unknown = shownIn[0][0] === label ? own.filter((n) => !shownIn.some((g) => n in g[2])) : [];
    return [...Object.keys(names).filter((n) => own.includes(n)), ...unknown].map((n) => [n, names[n] ?? n]);
  };

  function group([label, key, names]) {
    const list = named([label, key, names]), now = (at[label] ??= list[0][0]), spec = said.sliders.find((s) => s.group === key && s.name === now);
    const words = list.map(([n, text]) => word(text, n === now, () => { at[label] = n; side = ""; again(); }, { value: n }));
    const dots = () => { for (const b of words) b.classList.toggle("set", isSet(key, [b.value])); };
    const where = spec.sides ? [el("c-select", { bare: true, size: "small", label: "Side", value: side, options: SIDES.map(([value, text]) => ({ value, label: text })), onchange: (e) => { side = e.detail; again(); } })] : [];
    const is = dressOf(set(), all(), key, now), dressed = (how) => { change((p) => dress(p, key, now, how)); dots(); };
    const styles = spec.styles?.length ? [el("c-select", { bare: true, size: "small", label: "Style", value: is.style ?? spec.styles[0], options: spec.styles.map((s) => ({ value: s, label: styled(s) })), onchange: (e) => { dressed({ style: e.detail === spec.styles[0] ? null : e.detail }); ed.done(); again(); } })] : [];
    const inks = spec.colours?.length ? [paints.row({ offered: spec.colours, own: spec.own, colour: is.colour, pick(colour, done) { dressed({ colour }); if (done) { ed.done(); again(); } } })] : [];
    const slider = el("c-slider", { label: list.find(([n]) => n === now)[1], min: spec.low, max: 100, from: 0, reset: 0, value: valueOf(set(), all(), key, now, spec.sides && side || null),
      oninput: (e) => { change((p) => put(p, key, now, e.detail, spec.sides && side || null)); dots(); }, onchange: () => { ed.done(); groupDots(); } });
    dots();
    return [el("div", { className: "ph-words-row", role: "toolbar", ariaLabel: label }, ...words), ...inks, where.length || styles.length ? el("div", { className: "ph-sided" }, ...styles, ...where, slider) : slider];
  }
  function tools() {
    if (part === "Auto") {
      return [el("c-slider", { label: "Strength", min: 0, max: 100, from: 0, reset: 0, value: autoOf(set(), all(), said.auto), oninput: (e) => { change((p) => auto(p, said.auto, e.detail)); groupDots(); }, onchange: () => ed.done() })];
    }
    if (part === "Looks") {
      const now = lookOf(set(), all()), names = said.looks.map((l) => l.name);
      // (one that came with the photo's edit from elsewhere)
      const looks = now && !names.includes(now.name) ? [...said.looks, { name: now.name, set: now.set }] : said.looks;
      const put = (look) => { change((p) => wear(p, look)); ed.done(); again(); };
      const row = el("div", { className: "ph-words-row", role: "toolbar", ariaLabel: "Looks" }, word("None", !now, () => put(null), { value: "" }), ...looks.map((l) => word(l.name, l.name === now?.name, () => put(l), { value: l.name })));
      return [row, ...(now ? [el("c-slider", { label: "Strength", min: 0, max: 100, from: 0, reset: 100, value: now.much ?? 100, oninput: (e) => change((p) => { if (p.look) p.look.much = e.detail; }), onchange: () => ed.done() })] : [])];
    }
    if (part === "Shapes") {
      const on = ["body", "face"].map((of) => shapeOf(set(), all(), said.shapes, of)).filter(Boolean), now = on.find((s) => s.name === at.Shapes) ?? on[0];
      const names = said.shapes.filter((s) => s.of === "face" || hasBody()).map((s) => s.name), named = (name) => said.shapes.find((s) => s.name === name);
      const put = (name) => { at.Shapes = name; change((p) => { if (name) shape(p, named(name), 60); else for (const of of ["body", "face"]) shape(p, said.shapes.find((s) => s.of === of), 0); }); ed.done(); again(); };
      const row = el("div", { className: "ph-words-row", role: "toolbar", ariaLabel: "Shapes" }, word("None", !on.length, () => put(null), { value: "" }), ...names.map((name) => word(name, on.some((s) => s.name === name), () => put(name), { value: name })));
      return [row, ...(now ? [el("c-slider", { label: now.name, min: 1, max: 100, from: 0, reset: 60, value: now.much, oninput: (e) => change((p) => shape(p, named(now.name), e.detail)), onchange: () => ed.done() })] : [])];
    }
    if (part === "Move") return [el("div", { className: "ph-words-row", role: "toolbar", ariaLabel: "Move" }, word("Put back", false, () => { change((p) => { delete p.points; }); ed.done(); again(); }, { disabled: !all().some((n) => set()?.people.some((p) => p.person === n && p.points)) }))];
    if (part === "Dye") {
      const spec = said.sliders.find((s) => s.group === "hair" && s.name === "colour");
      return [paints.row({ offered: spec.colours, own: false, colour: ink, pick(colour, done) { ink = colour; if (done) again(); } }), el("div", { className: "ph-sided" },
        el("c-slider", { label: "Strength", min: 1, max: 100, reset: 60, value: deep, oninput: (e) => { deep = e.detail; } }), el("c-slider", { label: "Size", min: 1, max: 100, value: size, oninput: (e) => { size = e.detail; } }))];
    }
    if (part in BRUSHES) return [el("c-slider", { label: "Size", min: 1, max: 100, value: size, oninput: (e) => { size = e.detail; } })];
    return group(GROUPS.find(([label]) => label === part));
  }
  let heads = [];
  const hasBody = () => here.some((p) => all().includes(p.person) && p.found.body);
  const groupDots = () => { for (const b of heads) { const g = GROUPS.find(([label]) => label === b.value); b.classList.toggle("set", g ? isSet(g[1], Object.keys(g[2])) : b.value === "Looks" ? Boolean(lookOf(set(), all())) : b.value === "Shapes" && ["body", "face"].some((of) => shapeOf(set(), all(), said.shapes, of))); b.disabled = b.value === "Keep" && !set(); } };
  function open(name) {
    part = name;
    // pressed for someone with nothing set: at its usual strength, a step
    if (name === "Auto" && !all().some((n) => set()?.people.some((p) => p.person === n))) { change((p) => auto(p, said.auto, 50)); ed.done(); }
    again();
  }
  function parts() {
    const note = (text) => [el("span", { className: "ph-finding", role: "status", text })];
    if (looking || !said) return note("Finding people");
    if (!said.ready && !here.length) {
      const mb = `${Math.round(said.size / 1e6)} MB`;
      return said.getting ? note(`${Math.floor((said.got / said.size) * 100)}% of ${mb}`) : [el("c-button", { label: `Get Portrait (${mb})`, size: "small", onclick: () => looked(true) })];
    }
    if (!here.length) return note("Nobody found in this photo");
    if (part === "Keep" && !set()) part = "Skin";
    if (GROUPS.find(([label]) => label === part)?.[1] === "body" && !hasBody()) part = "Skin";
    heads = ["Auto", "Looks", "Shapes", ...GROUPS.filter(([, key]) => key !== "body" || hasBody()).map(([label]) => label), ...(said.points && here.some((p) => p.found.face) ? ["Move"] : []), ...Object.keys(BRUSHES)].map((name) => word(name, part === name, () => open(name), { value: name }));
    groupDots();
    const people = here.length > 1 ? [el("div", { className: "ph-words-row ph-heads", role: "toolbar", ariaLabel: "People" }, word("Everyone", !who, () => pick(0)), ...here.map(face))] : [];
    return [...people, el("div", { className: "ph-words-row ph-heads", role: "toolbar", ariaLabel: "Portrait" }, ...heads), ...tools()];
  }
  const bar = el("div", { className: "ph-portrait" });
  const shown = () => !over && bar.isConnected;
  function again() {
    const on = bar.contains(document.activeElement) ? document.activeElement : null, [held, kind] = [on?.value, on?.parentElement?.ariaLabel];
    const rows = [...bar.querySelectorAll(".ph-words-row")].map((r) => [r.ariaLabel, r.scrollLeft]);
    bar.replaceChildren(...parts());
    for (const r of bar.querySelectorAll(".ph-words-row")) {
      r.scrollLeft = rows.find(([k]) => k === r.ariaLabel)?.[1] ?? 0;
      // the keyboard stays where it was
      if (on?.matches?.(".ph-word") && r.ariaLabel === kind) [...r.children].find((b) => b.value === held)?.focus();
    }
    ed.room();
  }

  // the brush's half width, in parts of the photo's width: by the face it is at
  const wide = (p) => ((p.face?.w ?? 0.2) * ({ Spot: 0.2, Push: 1.5 }[part] ?? 0.5) * size) / 100;
  // one of the photo's width, in the canvas's pixels
  const scale = (b) => { const o = fromSource({ x: 0, y: 0 }, ed.src, ed.recipe), x = fromSource({ x: 1, y: 0 }, ed.src, ed.recipe); return Math.hypot((x.x - o.x) * b.w, (x.y - o.y) * b.h); };
  const place = (e) => toSource(ed.at(e), ed.src, ed.recipe);
  const inside = (p) => p.x >= 0 && p.y >= 0 && p.x <= 1 && p.y <= 1;
  // the places of their faces that can be moved, where the edit has them
  const ratio = () => ed.src.h / ed.src.w;
  const places = () => here.filter((p) => p.found.face && all().includes(p.person)).flatMap((p) => movable(p.found, said.points, set()?.people.find((o) => o.person === p.person)?.points, ratio()).map((h) => ({ ...h, person: p.person, found: p.found })));
  const HOLD = 24; // how near a press takes one, on the page
  let pressed = null;
  function down(e) {
    if (!shown() || e.button || !ed.src || !here.length || e.target.closest?.("button, input")) return;
    if (!inside(ed.at(e))) return;
    const p = place(e), person = nearest(here, p);
    pressed = { x: e.clientX, y: e.clientY, p, person };
    if (part === "Move") {
      const c = ed.at(e), box = ed.box, far = (h) => { const q = fromSource(h, ed.src, ed.recipe); return Math.hypot((q.x - c.x) * box.w, (q.y - c.y) * box.h); };
      const near = places().map((h) => ({ h, d: far(h) })).sort((a, b) => a.d - b.d)[0];
      if (near && near.d < HOLD) { held = { ...near.h, off: [near.h.x - p.x, near.h.y - p.y], set: set() }; ed.paint(); }
    }
    if (part in BRUSHES) { line = { at: [[p.x, p.y]], r: wide(person), person }; ed.paint(); }
  }
  function move(e) {
    if (held) { const p = place(e), to = moveTo(held, { x: p.x + held.off[0], y: p.y + held.off[1] }, ratio()); change((o) => { (o.points ??= {})[held.name] = to; if (!to[0] && !to[1]) delete o.points[held.name]; }, [held.person]); ed.paint(); return; }
    if (!line || part === "Spot") return;
    for (const c of e.getCoalescedEvents?.() ?? [e]) { const p = place(c); line.at.push([p.x, p.y]); }
    ed.paint();
  }
  function up(e) {
    const was = pressed, stroke = line, hand = held;
    pressed = line = held = null;
    if (hand) { if (e.type === "pointerup" && set() !== hand.set) { ed.done(); again(); } else use(hand.set); ed.paint(); return; }
    if (!was) return;
    if (e.type !== "pointerup" || !shown()) { ed.paint(); return; }
    const still = Math.hypot(e.clientX - was.x, e.clientY - was.y) < 8;
    if (!(part in BRUSHES)) { if (still && here.length > 1) pick(was.person.person); return; }
    const key = BRUSHES[part], whose = [was.person.person], r = Math.round(stroke.r * 1e5) / 1e5;
    if (part === "Spot") {
      if (!still) { ed.paint(); return; }
      change((p) => { (p.spots ??= []).push([...thinned(stroke.at, r, 1)[0], r]); }, whose);
    } else {
      const made = { r, at: thinned(stroke.at, r, ed.src.w / ed.src.h) };
      if (key === "hold") { if (set()) use({ ...set(), hold: [...(set().hold ?? []), made] }); } else if (key !== "push" || made.at.length > 1) change((p) => { (p[key] ??= []).push(key === "dye" ? { ...made, colour: ink ?? said.sliders.find((s) => s.group === "hair" && s.name === "colour").colours[0], much: deep } : made); }, whose);
    }
    ed.done();
    again();
  }
  const two = () => { if (held) use(held.set); pressed = line = held = null; ed.paint(); };
  const hears = [["pointerdown", down], ["pointermove", move], ["pointerup", up], ["pointercancel", up], ["two", two]];
  for (const [type, f] of hears) ed.stage.addEventListener(type, f);

  return {
    tools() {
      if (!begun) { begun = true; setTimeout(looked); }
      // after an undo it may have other people than were found
      known();
      bar.replaceChildren(...parts());
      return [bar];
    },
    let() { line = pressed = held = null; paints.shut(); },
    draw(g, b) {
      if (!ed.src || !here.length) return;
      const on = ([x, y]) => { const p = fromSource({ x, y }, ed.src, ed.recipe); return [b.x + p.x * b.w, b.y + p.y * b.h]; }, k = scale(b), dpr = devicePixelRatio;
      g.save();
      g.beginPath();
      g.rect(b.x, b.y, b.w, b.h);
      g.clip();
      g.lineCap = g.lineJoin = "round";
      if (line) {
        g.beginPath();
        line.at.map(on).forEach((p, i) => g[i ? "lineTo" : "moveTo"](...p));
        if (line.at.length === 1) g.lineTo(...on(line.at[0]));
        g.strokeStyle = "rgba(255, 190, 60, .5)"; // over a photo of any colour
        g.lineWidth = line.r * 2 * k;
        g.stroke();
      }
      if (part === "Move" && !over) {
        for (const h of places()) {
          const [x, y] = on([h.x, h.y]), mine = held && held.name === h.name && held.person === h.person;
          // small on a small face, or they would hide it; larger once it is zoomed in on
          const dot = Math.min(4.5 * dpr, Math.max(1.2 * dpr, h.e * k * 0.06));
          g.beginPath();
          g.arc(x, y, dot * (mine ? 1.5 : 1), 0, Math.PI * 2);
          g.fillStyle = h.moved || mine ? "rgb(255, 190, 60)" : "#fff"; // over a photo of any colour
          g.fill();
          g.strokeStyle = "rgba(10, 25, 45, .7)"; // the same
          g.lineWidth = Math.min(1.5 * dpr, dot * 0.4);
          g.stroke();
        }
      }
      if (ring) {
        for (const p of here) {
          if (!p.face || (who && who !== p.person)) continue;
          const [x, y] = on([p.face.x + p.face.w / 2, p.face.y + p.face.h / 2]);
          for (const [color, w] of [["rgba(10, 25, 45, .6)", 5], ["#fff", 2.5]]) { // the same
            g.beginPath();
            g.arc(x, y, Math.max(p.face.w, (p.face.h * ed.src.h) / ed.src.w) * 0.68 * k, 0, Math.PI * 2);
            g.strokeStyle = color;
            g.lineWidth = w * dpr;
            g.stroke();
          }
        }
      }
      g.restore();
    },
    idle: () => !(part in BRUSHES) && part !== "Move",
    key(e) {
      if (e.key === "Escape" && (line || held)) { two(); return true; }
      if (e.key === "Escape" && paints.shut()) return true;
      return false;
    },
    leave() { over = true; paints.shut(); clearTimeout(ring); for (const [type, f] of hears) ed.stage.removeEventListener(type, f); },
  };
}
