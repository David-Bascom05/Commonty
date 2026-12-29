// A finished model turned by hand (read/draw.js says what it is given): faces,
// edges and the view cube, drawn when something changed and not otherwise. One
// picture, or two beside each other seen by one eye. It knows no file type: a
// model from any source is shown.
//
// It stays smooth on a machine that draws slowly, or without a graphics card:
// while the eye moves a large model's light one is drawn, with fewer pixels
// when a picture takes too long; at rest the whole is drawn a slice at a time
// behind what is seen. Nothing more is asked of the card until it has done
// what it was asked before, so the page never waits for it.
"use strict";

import { el } from "../../kit/dom.js";
import { watchSizes } from "../../kit/sizes.js";
import { Camera, FIELD, angles } from "./camera.js";
import { FACES, drawCube, found } from "./cube.js";

const HERE = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
const TURNING = 280; // ms, to one of the standard views
const CUBE = 92;
const CHUNK = 20_000; // triangles or lines handed over and drawn at once
const ROW = 256; // lines in a row of the texture that holds them
const REST = 90; // ms without a move until the whole is drawn
const SLOW = 26, QUICK = 9; // ms a moving picture takes: fewer pixels, or more
const PIXELS = [1, 0.7, 0.5, 0.35, 0.25]; // of the picture's width, while it moves
const FACE = `#version 300 es
precision highp float;
layout(location=0) in vec3 at; layout(location=1) in vec4 n; layout(location=2) in vec4 paint;
uniform mat4 view, place;
out vec3 p; out vec3 q; out vec4 c;
void main() { vec4 w = place * vec4(at, 1.0); p = w.xyz; q = mat3(place) * n.xyz; c = paint; gl_Position = view * w; }`;
// a key light and a fill that go with the eye, and a room lighter above
const FACE_INK = `#version 300 es
precision highp float;
in vec3 p; in vec3 q; in vec4 c;
uniform vec3 eye, right, up, back; uniform vec4 colour; uniform bool own;
out vec4 ink;
void main() {
  vec3 g = cross(dFdx(p), dFdy(p));
  vec3 v = normalize(eye - p);
  vec3 n = own && dot(q, q) > 0.01 ? normalize(q) : normalize(g);
  if (dot(n, v) < 0.0) n = -n;
  vec3 base = pow(mix(colour.rgb, c.rgb, c.a), vec3(2.2));
  float key = max(dot(n, normalize(right * -0.45 + up * 0.65 + back * 0.75)), 0.0);
  float fill = max(dot(n, normalize(right * 0.8 - up * 0.1 + back * 0.45)), 0.0);
  float room = mix(0.24, 0.46, 0.5 + 0.5 * n.z);
  float shine = pow(max(dot(reflect(-v, n), normalize(right * -0.35 + up * 0.7 + back * 0.6)), 0.0), 28.0);
  vec3 lit = base * (room + 0.62 * key + 0.16 * fill) + 0.06 * shine;
  ink = vec4(pow(lit, vec3(1.0 / 2.2)) * colour.a, colour.a);
}`;
// Each edge a thin strip, as wide on every screen, a little before its faces.
// Its ends are read from a texture and not drawn as instances, which cost a
// machine without a graphics card about a call each
const EDGE = `#version 300 es
precision highp float;
uniform mat4 view, place; uniform vec2 px; uniform float wide; uniform highp sampler2D ends;
void main() {
  int line = gl_VertexID / 6, corner = gl_VertexID - line * 6;
  ivec2 row = ivec2(line % ${ROW} * 2, line / ${ROW});
  vec3 a = texelFetch(ends, row, 0).xyz, b = texelFetch(ends, row + ivec2(1, 0), 0).xyz;
  vec4 p = view * place * vec4(a, 1.0), q = view * place * vec4(b, 1.0);
  float near = 1e-6;
  if (p.w < near) p = mix(p, q, (near - p.w) / (q.w - p.w)); else if (q.w < near) q = mix(q, p, (near - q.w) / (p.w - q.w));
  vec2 d = (q.xy / q.w - p.xy / p.w) * px;
  d = dot(d, d) > 1e-12 ? normalize(d) : vec2(1.0, 0.0);
  bool first = corner == 0 || corner == 1 || corner == 3;
  vec4 o = first ? p : q;
  float side = corner == 0 || corner == 2 || corner == 4 ? 1.0 : -1.0;
  o.xy += (vec2(-d.y, d.x) * side + d * (first ? -0.5 : 0.5)) * wide / px * o.w;
  o.z -= 0.002 * o.w;
  gl_Position = o;
}`;
const EDGE_INK = `#version 300 es
precision highp float;
uniform vec4 colour; out vec4 ink;
void main() { ink = vec4(colour.rgb * colour.a, colour.a); }`;

// a finished picture put on the page, larger than it was drawn if need be
const WHOLE = `#version 300 es
uniform vec2 part; out vec2 at;
void main() { vec2 v = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2); at = v * part; gl_Position = vec4(v * 2.0 - 1.0, 0.0, 1.0); }`;
const WHOLE_INK = `#version 300 es
precision highp float;
uniform sampler2D from; in vec2 at; out vec4 ink;
void main() { ink = texture(from, at); }`;

// what the last viewer learnt of this machine: which of PIXELS is quick enough
let level = 0;

export class NoPicture extends Error {}

function program(gl, vertex, fragment) {
  const p = gl.createProgram();
  for (const [type, text] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]]) {
    const s = gl.createShader(type);
    gl.shaderSource(s, text);
    gl.compileShader(s);
    gl.attachShader(p, s);
  }
  gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS) && !gl.isContextLost()) throw new NoPicture(gl.getProgramInfoLog(p) ?? "no program");
  const at = {};
  for (let i = 0, n = gl.getProgramParameter(p, gl.ACTIVE_UNIFORMS) ?? 0; i < n; i++) { const { name } = gl.getActiveUniform(p, i); at[name] = gl.getUniformLocation(p, name); }
  return { p, at };
}

const rgb = (hex) => { const v = parseInt(hex.trim().slice(1), 16); return [v >> 16, (v >> 8) & 255, v & 255].map((x) => x / 255); };

// `gone(why)`: there is no picture any more. Its element is `root`
export function view3d({ gone, turned }) {
  const canvas = el("canvas", { className: "pv-canvas", tabIndex: 0, role: "img" });
  const cube = el("canvas", { className: "pv-cube", ariaHidden: "true" });
  const names = el("div", { className: "pv-names" });
  const root = el("div", { className: "pv-3d" }, canvas, cube, names);
  const gl = canvas.getContext("webgl2", { alpha: true, antialias: false, depth: false, premultipliedAlpha: true, powerPreference: "low-power" });
  if (!gl) throw new NoPicture("no WebGL 2");
  const pen = cube.getContext("2d");
  const style = getComputedStyle(document.documentElement), token = (n) => style.getPropertyValue(n).trim();
  const inks = { paper: token("--paper"), line: token("--ink-5"), ink: token("--ink"), picked: token("--mark"), font: `600 15px ${token("--sans")}` };
  // the usual colour, a part's edges, and a diff's three
  const usual = rgb(token("--edge")), line = rgb(token("--ink"));
  const IS = { added: [...rgb(token("--green")), 1], removed: [...rgb(token("--danger")), 0.55], same: [...rgb(token("--edge")), 1] };

  let shown = [], wanted = [], camera = null, edges = true, over = null, asked = 0, lost = false, done = false, going = null, tools = null, goal = null, box = { w: 0, h: 0 };

  function start() {
    tools = { face: program(gl, FACE, FACE_INK), edge: program(gl, EDGE, EDGE_INK), whole: program(gl, WHOLE, WHOLE_INK), none: gl.createVertexArray() };
    gl.depthFunc(gl.LEQUAL);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    goal = asking = giving = resting = null;
  }
  // where pictures are drawn before they are put on the page: `rest` with
  // smooth edges, and `move`, of which a part is used when fewer pixels are
  function goals() {
    const w = canvas.width, h = canvas.height;
    if (goal?.w === w && goal.h === h) return;
    for (const b of goal?.buffers ?? []) gl.deleteRenderbuffer(b);
    for (const t of goal?.textures ?? []) gl.deleteTexture(t);
    for (const f of goal?.frames ?? []) gl.deleteFramebuffer(f);
    const buffers = [], textures = [], frames = [];
    const frame = () => { const f = gl.createFramebuffer(); frames.push(f); gl.bindFramebuffer(gl.FRAMEBUFFER, f); return f; };
    const buffer = (kind, at, samples) => { const b = gl.createRenderbuffer(); buffers.push(b); gl.bindRenderbuffer(gl.RENDERBUFFER, b); gl.renderbufferStorageMultisample(gl.RENDERBUFFER, samples, kind, w, h); gl.framebufferRenderbuffer(gl.FRAMEBUFFER, at, gl.RENDERBUFFER, b); };
    const texture = () => { const t = gl.createTexture(); textures.push(t); gl.bindTexture(gl.TEXTURE_2D, t); gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA8, w, h);
      for (const k of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, k, gl.CLAMP_TO_EDGE);
      for (const k of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, k, gl.LINEAR);
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, t, 0); return t; };
    const samples = Math.min(4, gl.getParameter(gl.MAX_SAMPLES));
    const rest = frame(); buffer(gl.RGBA8, gl.COLOR_ATTACHMENT0, samples); buffer(gl.DEPTH_COMPONENT24, gl.DEPTH_ATTACHMENT, samples);
    const smooth = frame(), smoothed = texture();
    const move = frame(), moving = texture(); buffer(gl.DEPTH_COMPONENT24, gl.DEPTH_ATTACHMENT, 0);
    goal = { w, h, buffers, textures, frames, rest, smooth, smoothed, move, moving };
  }

  // A model's pieces on the card, in chunks no larger than are drawn at once:
  // a step of this hands over one. `into` is a set being filled
  function* upload(pieces, into) {
    const buffer = (data) => { const b = gl.createBuffer(); into.buffers.push(b); gl.bindBuffer(gl.ARRAY_BUFFER, b); gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW); };
    const array = () => { const a = gl.createVertexArray(); into.arrays.push(a); gl.bindVertexArray(a); return a; };
    // a part placed again is the same triangles
    const had = new Map();
    for (const p of pieces) {
      let one = had.get(p.pos.buffer);
      if (!one) {
        one = { faces: [], edges: [] };
        had.set(p.pos.buffer, one);
        const corners = p.pos.length / 3, lines = p.edges.length / 6;
        for (let i = 0; i < corners; i += CHUNK * 3) {
          const n = Math.min(CHUNK * 3, corners - i), a = array();
          const put = (at, data, size, type, unit) => { if (!data) return; buffer(data.subarray(i * size, (i + n) * size)); gl.enableVertexAttribArray(at); gl.vertexAttribPointer(at, size, type, unit, 0, 0); };
          put(0, p.pos, 3, gl.FLOAT, false);
          put(1, p.nor, 4, gl.BYTE, true);
          put(2, p.paint, 4, gl.UNSIGNED_BYTE, true);
          gl.bindVertexArray(null);
          one.faces.push({ a, n });
          yield;
        }
        for (let i = 0; i < lines; i += CHUNK) {
          const n = Math.min(CHUNK, lines - i), t = gl.createTexture(), rows = Math.ceil(n / ROW), full = n % ROW === 0;
          into.textures.push(t);
          gl.bindTexture(gl.TEXTURE_2D, t);
          for (const k of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, k, gl.NEAREST);
          let ends = p.edges.subarray(i * 6, (i + n) * 6);
          if (!full) { const whole = new Float32Array(rows * ROW * 6); whole.set(ends); ends = whole; }
          gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGB32F, ROW * 2, rows, 0, gl.RGB, gl.FLOAT, ends);
          one.edges.push({ t, n });
          yield;
        }
      }
      into.pieces.push({ ...one, m: p.m ?? HERE, is: IS[p.is], colour: p.colour, own: Boolean(p.nor), paint: Boolean(p.paint) });
    }
  }
  const fresh = () => ({ pieces: [], buffers: [], arrays: [], textures: [] });
  const free = (set) => { for (const b of set?.buffers ?? []) gl.deleteBuffer(b); for (const a of set?.arrays ?? []) gl.deleteVertexArray(a); for (const t of set?.textures ?? []) gl.deleteTexture(t); };
  // [{ model, name, light, full }] on the card: `light` what is turned, `full`
  // what is drawn at rest, null where they are the same
  function* handed(what, then) {
    for (const s of what) if (!s.light) { const set = fresh(); s.sets.push(set); yield* upload(s.model.light ?? s.model.full, set); s.light = set; }
    then();
    for (const s of what) if (s.model.light && !s.full) { const set = fresh(); s.sets.push(set); yield* upload(s.model.full, set); s.full = set; }
    // asked a moment later: asked at once, the page waits for the card
    setTimeout(() => { if (!done && !lost && gl.getError() === gl.OUT_OF_MEMORY) gone("This file is too large to be drawn on this device."); }, 1500);
  }

  // beside each other, or on a narrow page one above the other: as their names are
  let wide = true;
  const panes = () => {
    const n = shown.length;
    return shown.map((s, i) => (wide ? { x: (box.w / n) * i, y: 0, w: box.w / n, h: box.h } : { x: 0, y: (box.h / n) * i, w: box.w, h: box.h / n }));
  };
  const aspect = () => { const p = panes()[0]; return p && p.h ? p.w / p.h : 1; };

  // how strong a model's edges are drawn: how much of it they would cover
  const strength = (model, at) => {
    const wide = Math.hypot(...[0, 1, 2].map((k) => model.max[k] - model.min[k])), mm = at.h / (2 * Math.tan(FIELD / 2) * camera.far);
    return Math.min(1, Math.max(0.08, (0.12 * wide * wide * mm) / Math.max(1e-9, model.long)));
  };
  // What the shown models look like from here, on a framebuffer, `scale` pixels a
  // CSS pixel: a step of this is as much as is asked of the card at once
  function* painted(frame, scale, whole) {
    const [f, r, u] = camera.axes(), eye = camera.eye(), W = Math.round(box.w * scale), H = Math.round(box.h * scale);
    const on = () => gl.bindFramebuffer(gl.FRAMEBUFFER, frame);
    on();
    gl.viewport(0, 0, W, H);
    gl.depthMask(true);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    let left = CHUNK;
    const where = panes(), what = shown;
    for (let i = 0; i < where.length; i++) {
      const at = where[i], set = whole ? what[i].full ?? what[i].light : what[i].light, view = camera.matrix(at.w / at.h);
      // the same state again after a pause, in which others may have drawn
      const enter = (tool, clear, strong) => {
        on();
        gl.viewport(Math.round(at.x * scale), Math.round((box.h - at.y - at.h) * scale), Math.round(at.w * scale), Math.round(at.h * scale));
        gl.enable(gl.DEPTH_TEST);
        if (clear || strong < 1) gl.enable(gl.BLEND); else gl.disable(gl.BLEND);
        gl.depthMask(!clear);
        const { p, at: to } = tools[tool];
        gl.useProgram(p);
        gl.uniformMatrix4fv(to.view, false, view);
        if (tool === "face") { gl.uniform3fv(to.eye, eye); gl.uniform3fv(to.right, r); gl.uniform3fv(to.up, u); gl.uniform3fv(to.back, f.map((v) => -v)); }
        else { gl.uniform2f(to.px, at.w * scale, at.h * scale); gl.uniform1f(to.wide, Math.max(1, 1.1 * scale)); gl.uniform4f(to.colour, ...line, strong); }
        return to;
      };
      for (const [tool, clear] of [["face", false], ["edge", false], ["face", true]]) {
        // so many edges that they would hide the faces are drawn faintly, and
        // not at all while the eye moves
        const strong = tool === "edge" ? strength(what[i].model, at) : 1;
        if (tool === "edge" && (!edges || (strong < 0.5 && !whole))) continue;
        let to = null, now = null;
        for (const piece of set.pieces) {
          if ((piece.is ? piece.is[3] < 1 : false) !== clear) continue;
          for (const { a, t, n } of piece[tool === "face" ? "faces" : "edges"]) {
            to ??= enter(tool, clear, strong);
            if (now !== piece) {
              now = piece;
              gl.uniformMatrix4fv(to.place, false, piece.m);
              if (tool === "face") {
                gl.uniform4fv(to.colour, piece.is ?? [...(piece.colour ? piece.colour.map((v) => v / 255) : usual), 1]);
                gl.uniform1i(to.own, piece.own ? 1 : 0);
                if (!piece.paint) gl.vertexAttrib4f(2, 0, 0, 0, 0);
              }
            }
            if (tool === "face") { gl.bindVertexArray(a); gl.drawArrays(gl.TRIANGLES, 0, n); }
            else { gl.bindVertexArray(tools.none); gl.bindTexture(gl.TEXTURE_2D, t); gl.drawArrays(gl.TRIANGLES, 0, n * 6); }
            // a call costs too, however little it draws
            left -= 1000 + (tool === "face" ? n / 3 : n * 2);
            if (left <= 0) { gl.bindVertexArray(null); yield; left = CHUNK; to = now = null; }
          }
        }
      }
    }
    gl.bindVertexArray(null);
  }
  function shownFrom(texture, part) {
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.disable(gl.DEPTH_TEST);
    gl.disable(gl.BLEND);
    gl.useProgram(tools.whole.p);
    gl.uniform2f(tools.whole.at.part, ...part);
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.bindVertexArray(tools.none);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    gl.bindVertexArray(null);
  }

  // ---- what is asked of the card, one thing at a time
  let asking = null, giving = null, resting = null, stirred = true, movedAt = 0, still = false, timer = 0;
  // whether the card has done what it was asked; what that took, told to `then`
  function idle() {
    if (!asking) return true;
    const took = performance.now() - asking.at;
    if (gl.getSyncParameter(asking.sync, gl.SYNC_STATUS) !== gl.SIGNALED && took < 4000) return false;
    gl.deleteSync(asking.sync);
    asking.then?.(took);
    asking = null;
    return true;
  }
  const ask = (then) => { asking = { sync: gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0), at: performance.now(), then }; gl.flush(); };
  // three slow ones in a row, or many quick ones, change how many pixels
  let slow = 0, quick = 0, early = 3;
  const learnt = (took) => {
    // the first ones also make the card ready
    if (early-- > 0) return;
    slow = took > SLOW ? slow + 1 : 0;
    quick = took < QUICK ? quick + 1 : 0;
    if (took > SLOW * 3 || slow >= 3) { level = Math.min(PIXELS.length - 1, level + (took > SLOW * 3 ? 2 : 1)); slow = 0; } else if (quick >= 30 && level) { level--; quick = 0; }
  };

  function turn() {
    cancelAnimationFrame(asked);
    asked = 0;
    if (lost || done) return;
    if (!idle()) { later(); return; }
    if (camera && shown.length && box.w && box.h) {
      if (going) {
        const k = Math.min(1, (performance.now() - going.at) / TURNING);
        camera.between(going.from, going.to, k);
        stirred = true;
        if (k === 1) { going = null; turned?.(); }
      }
      if (stirred) {
        stirred = false;
        still = false;
        resting = null;
        movedAt = performance.now();
        goals();
        const dpr = canvas.width / box.w, scale = dpr * PIXELS[level];
        for (const step of painted(goal.move, scale, false)) void step;
        shownFrom(goal.moving, [Math.round(box.w * scale) / goal.w, Math.round(box.h * scale) / goal.h]);
        drawCube(pen, camera, CUBE, cube.width / CUBE, over, inks);
        ask(learnt);
        again();
        return;
      }
    }
    if (giving) {
      if (giving.next().done) giving = null;
      ask();
      again();
      return;
    }
    if (still || !camera || !shown.length || !box.w) return;
    const wait = REST - (performance.now() - movedAt);
    if (wait > 0) { clearTimeout(timer); timer = setTimeout(again, wait); return; }
    resting ??= painted(goal.rest, canvas.width / box.w, true);
    if (resting.next().done) {
      resting = null;
      gl.bindFramebuffer(gl.READ_FRAMEBUFFER, goal.rest);
      gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, goal.smooth);
      gl.blitFramebuffer(0, 0, goal.w, goal.h, 0, 0, goal.w, goal.h, gl.COLOR_BUFFER_BIT, gl.NEAREST);
      shownFrom(goal.smoothed, [1, 1]);
      still = !giving;
    }
    ask();
    again();
  }
  // soon, without waiting for the screen's next picture
  const later = () => { clearTimeout(timer); timer = setTimeout(turn, 2); };
  const again = () => { if (!asked && !done) asked = requestAnimationFrame(turn); };
  // something is to be seen anew
  const stir = () => { stirred = true; again(); };

  function sized() {
    const w = canvas.clientWidth, h = canvas.clientHeight, dpr = Math.min(3, devicePixelRatio || 1);
    if (!w || !h) return;
    const was = aspect(), first = !box.w;
    box = { w, h };
    wide = getComputedStyle(names).flexDirection !== "column";
    canvas.width = Math.round(w * dpr); canvas.height = Math.round(h * dpr);
    cube.width = cube.height = Math.round(CUBE * dpr);
    // what was fitted stays fitted
    if (camera && (first || fitted) && was !== aspect()) camera.fitBox(half, aspect());
    stir();
  }
  let half = [1, 1, 1], fitted = true;
  const seen = watchSizes(sized, { press: true });
  seen.observe(canvas);

  const go = (to) => {
    const from = camera.state();
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) { camera.between(from, to, 1); going = null; turned?.(); }
    else going = { from, to, at: performance.now() };
    stir();
  };
  const fitTo = (change) => { const c = new Camera(camera.radius); Object.assign(c, { yaw: camera.yaw, pitch: camera.pitch }, change); c.fitBox(half, aspect()); fitted = true; go(c.state()); };

  // ---- by hand
  const down = new Map();
  let how = null;
  const local = (e) => { const r = canvas.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
  // a place in its own pane, -1 to 1, y up
  const place = (x, y) => { const p = panes().find((q) => x >= q.x && x < q.x + q.w && y >= q.y && y < q.y + q.h) ?? panes()[0]; return [((x - p.x) / p.w) * 2 - 1, 1 - ((y - p.y) / p.h) * 2]; };
  const paneHeight = () => panes()[0].h;
  const moved = () => { going = null; stir(); };
  canvas.addEventListener("pointerdown", (e) => {
    if (!camera) return;
    down.set(e.pointerId, local(e));
    canvas.setPointerCapture(e.pointerId);
    // left turns; the wheel's button, the right one and Shift move, as in CAD
    how = e.pointerType !== "touch" && (e.button === 1 || e.button === 2 || e.shiftKey) ? "pan" : "turn";
    if (e.button === 1) e.preventDefault();
    canvas.classList.add("held");
  });
  canvas.addEventListener("pointermove", (e) => {
    const was = down.get(e.pointerId);
    if (!was || !camera) return;
    const now = local(e), dx = now[0] - was[0], dy = now[1] - was[1];
    if (down.size === 1) { if (how === "pan") { camera.pan(dx, dy, paneHeight()); fitted = false; } else camera.turn(dx, dy); }
    else if (down.size === 2) {
      // two fingers: apart is closer, together moves
      const other = [...down].find(([id]) => id !== e.pointerId)[1], d = (a) => Math.hypot(a[0] - other[0], a[1] - other[1]);
      camera.pan(dx / 2, dy / 2, paneHeight());
      if (d(was) > 8 && d(now) > 8) camera.zoom(d(now) / d(was), ...place((now[0] + other[0]) / 2, (now[1] + other[1]) / 2), aspect());
      fitted = false;
    }
    down.set(e.pointerId, now);
    moved();
  });
  const up = (e) => { down.delete(e.pointerId); if (!down.size) { canvas.classList.remove("held"); turned?.(); } };
  canvas.addEventListener("pointerup", up);
  canvas.addEventListener("pointercancel", up);
  canvas.addEventListener("contextmenu", (e) => e.preventDefault());
  canvas.addEventListener("wheel", (e) => {
    if (!camera) return;
    e.preventDefault();
    const lines = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? 400 : 1;
    camera.zoom(Math.exp(-Math.max(-240, Math.min(240, e.deltaY * lines)) * (e.ctrlKey ? 0.01 : 0.0018)), ...place(...local(e)), aspect());
    fitted = false;
    moved();
  }, { passive: false });
  canvas.addEventListener("dblclick", () => api.fit());
  canvas.addEventListener("keydown", (e) => {
    if (!camera || e.ctrlKey || e.metaKey || e.altKey) return;
    const step = 40, turn = (x, y) => () => (e.shiftKey ? camera.pan(-x * 2, -y * 2, paneHeight()) : camera.turn(x, y));
    const f = { ArrowLeft: turn(step, 0), ArrowRight: turn(-step, 0), ArrowUp: turn(0, step), ArrowDown: turn(0, -step),
      "+": () => camera.zoom(1.25, 0, 0, aspect()), "=": () => camera.zoom(1.25, 0, 0, aspect()), "-": () => camera.zoom(0.8, 0, 0, aspect()), 0: () => api.fit(), f: () => api.fit() }[e.key];
    if (!f) return;
    e.preventDefault();
    if (e.shiftKey || /^[+=-]$/.test(e.key)) fitted = false;
    going = null;
    f();
    stir();
  });

  const at = (e) => { const r = cube.getBoundingClientRect(); return camera && found(camera, CUBE, e.clientX - r.left, e.clientY - r.top); };
  const point = (region) => { if (String(region) === String(over)) return; over = region; cube.style.cursor = region ? "pointer" : ""; drawCube(pen, camera, CUBE, cube.width / CUBE, over, inks); };
  cube.addEventListener("pointermove", (e) => point(at(e)));
  cube.addEventListener("pointerleave", () => point(null));
  cube.addEventListener("click", (e) => { const r = at(e); if (r) api.from(r); });

  // the graphics card taken away (a driver restarted, too many pages): it
  // comes back within a moment, or the file's text is shown instead
  let back = 0;
  canvas.addEventListener("webglcontextlost", (e) => {
    e.preventDefault();
    if (done) return;
    lost = true;
    back = setTimeout(() => gone("This device can't draw this now."), 4000);
  });
  canvas.addEventListener("webglcontextrestored", () => {
    clearTimeout(back);
    lost = false;
    try { start(); for (const s of wanted) Object.assign(s, { light: null, full: null, sets: [] }); shown = []; hand(); } catch (e) { console.error("preview:", e); gone("This device can't draw this now."); }
  });
  start();

  // `wanted` handed over, then shown; what is shown already stays until then
  function hand() {
    const what = wanted;
    giving = handed(what, () => {
      for (const s of shown) if (!what.includes(s)) for (const set of s.sets) free(set);
      shown = what;
      const mid = what[0].model.middle;
      half = [0, 1, 2].map((k) => Math.max(...what.map(({ model }) => Math.max(model.max[k] - mid[k], mid[k] - model.min[k]))));
      if (!camera) { camera = new Camera(Math.hypot(...half)); camera.fitBox(half, aspect()); } else if (fitted && !down.size) camera.fitBox(half, aspect());
      stir();
    });
    still = false;
    // little is there at once
    for (const end = performance.now() + 4; giving && performance.now() < end;) if (giving.next().done) giving = null;
    again();
  }

  const api = {
    root,
    // [{ model, name }], one or two of one middle; the eye stays where it is
    // when there is one already
    show(what, label) {
      // those of an earlier call that never came to be shown
      for (const s of wanted) if (!shown.includes(s)) for (const set of s.sets) free(set);
      resting = null;
      wanted = what.map(({ model, name }) => {
        const had = shown.find((s) => s.model === model);
        if (had) { had.name = name; return had; }
        return { model, name, light: null, full: null, sets: [] };
      });
      names.replaceChildren(...(what.some((w) => w.name) ? what.map((w) => el("span", { text: w.name ?? "" })) : []));
      canvas.ariaLabel = label;
      if (!lost) hand();
    },
    get edges() { return edges; },
    set edges(on) { edges = on; stir(); },
    fit() { if (camera) fitTo({}); },
    from(way) { if (camera) fitTo(angles(way)); },
    // what the walk and the tests ask
    camera: () => camera?.state(),
    get still() { return still; },
    get level() { return level; },
    lose: () => gl.getExtension("WEBGL_lose_context"),
    leave() {
      if (done) return;
      done = true;
      cancelAnimationFrame(asked);
      clearTimeout(back);
      clearTimeout(timer);
      seen.disconnect();
      gl.getExtension("WEBGL_lose_context")?.loseContext();
      shown = wanted = [];
    },
  };
  return api;
}
export { FACES };
