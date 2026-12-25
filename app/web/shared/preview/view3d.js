// A finished model turned by hand (read/mesh.js says what a model is): faces,
// edges and the view cube, drawn when something changed and not otherwise. One
// picture, or two beside each other seen by one eye. It knows no file type: a
// model from any source is shown.
"use strict";

import { el } from "../../kit/dom.js";
import { Camera, angles } from "./camera.js";
import { FACES, drawCube, found } from "./cube.js";

const TURNING = 280; // ms, to one of the standard views
const CUBE = 92;
const PIECE = 2 << 20; // bytes handed to the card at once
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
// each edge a thin strip, as wide on every screen, a little before its faces
const EDGE = `#version 300 es
precision highp float;
layout(location=0) in vec3 a; layout(location=1) in vec3 b;
uniform mat4 view, place; uniform vec2 px; uniform float wide;
void main() {
  vec4 p = view * place * vec4(a, 1.0), q = view * place * vec4(b, 1.0);
  float near = 1e-6;
  if (p.w < near) p = mix(p, q, (near - p.w) / (q.w - p.w)); else if (q.w < near) q = mix(q, p, (near - q.w) / (p.w - q.w));
  vec2 d = (q.xy / q.w - p.xy / p.w) * px;
  d = dot(d, d) > 1e-12 ? normalize(d) : vec2(1.0, 0.0);
  bool first = gl_VertexID < 2;
  vec4 o = first ? p : q;
  float side = (gl_VertexID & 1) == 0 ? 1.0 : -1.0;
  o.xy += (vec2(-d.y, d.x) * side + d * (first ? -0.5 : 0.5)) * wide / px * o.w;
  o.z -= 0.002 * o.w;
  gl_Position = o;
}`;
const EDGE_INK = `#version 300 es
precision highp float;
uniform vec4 colour; out vec4 ink;
void main() { ink = vec4(colour.rgb * colour.a, colour.a); }`;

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
  const gl = canvas.getContext("webgl2", { alpha: true, antialias: true, premultipliedAlpha: true, powerPreference: "low-power" });
  if (!gl) throw new NoPicture("no WebGL 2");
  const pen = cube.getContext("2d");
  const style = getComputedStyle(document.documentElement), token = (n) => style.getPropertyValue(n).trim();
  const inks = { paper: token("--paper"), line: token("--ink-5"), ink: token("--ink"), picked: token("--mark"), font: `600 15px ${token("--sans")}` };
  // the usual colour, a part's edges, and a diff's three
  const usual = rgb(token("--edge")), line = rgb(token("--ink"));
  const IS = { added: [...rgb(token("--green")), 1], removed: [...rgb(token("--danger")), 0.55], same: [...rgb(token("--edge")), 1] };

  let shown = [], wanted = [], camera = null, edges = true, over = null, asked = 0, lost = false, done = false, going = null, tools = null, box = { w: 0, h: 0 };
  const hidden = new Set();

  function start() {
    tools = { face: program(gl, FACE, FACE_INK), edge: program(gl, EDGE, EDGE_INK) };
    gl.enable(gl.DEPTH_TEST);
    gl.depthFunc(gl.LEQUAL);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
  }
  // handed to the card a piece at a time, so the page can go on between them
  function* upload(model, held) {
    const parts = [];
    function* buffer(data) {
      const b = gl.createBuffer(), bytes = new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
      held.push(b);
      gl.bindBuffer(gl.ARRAY_BUFFER, b);
      gl.bufferData(gl.ARRAY_BUFFER, bytes.length, gl.STATIC_DRAW);
      for (let i = 0; i < bytes.length; i += PIECE) { gl.bindBuffer(gl.ARRAY_BUFFER, b); gl.bufferSubData(gl.ARRAY_BUFFER, i, bytes.subarray(i, i + PIECE)); yield; }
      return b;
    }
    for (const p of model.parts) {
      if (!p) { parts.push(null); continue; }
      const [pos, nor, paint, edges] = [yield* buffer(p.pos), p.nor && (yield* buffer(p.nor)), p.paint && (yield* buffer(p.paint)), p.edges.length ? yield* buffer(p.edges) : null];
      const face = gl.createVertexArray();
      gl.bindVertexArray(face);
      const put = (at, b, n, type, unit) => { if (!b) return; gl.bindBuffer(gl.ARRAY_BUFFER, b); gl.enableVertexAttribArray(at); gl.vertexAttribPointer(at, n, type, unit, 0, 0); };
      put(0, pos, 3, gl.FLOAT, false);
      put(1, nor, 4, gl.BYTE, true);
      put(2, paint, 4, gl.UNSIGNED_BYTE, true);
      let edge = null;
      if (edges) {
        edge = gl.createVertexArray();
        gl.bindVertexArray(edge);
        gl.bindBuffer(gl.ARRAY_BUFFER, edges);
        for (const k of [0, 1]) { gl.enableVertexAttribArray(k); gl.vertexAttribPointer(k, 3, gl.FLOAT, false, 24, k * 12); gl.vertexAttribDivisor(k, 1); }
      }
      gl.bindVertexArray(null);
      parts.push({ face, edge, own: Boolean(p.nor), paint: Boolean(p.paint), corners: p.pos.length / 3, lines: p.edges.length / 6 });
    }
    return { parts, free() { for (const b of held) gl.deleteBuffer(b); for (const p of parts) if (p) { gl.deleteVertexArray(p.face); if (p.edge) gl.deleteVertexArray(p.edge); } } };
  }
  // `then` once all of it is on the card: at once when it is little, else over
  // some frames, what is shown staying until then
  let loading = 0;
  function load(what, then) {
    const mine = ++loading, held = [];
    function* all() { for (const s of what) s.gpu ??= yield* upload(s.model, held); }
    const steps = all();
    const go = () => {
      if (done || lost) return;
      if (mine !== loading) { for (const b of held) gl.deleteBuffer(b); return; }
      const began = performance.now();
      do {
        if (steps.next().done) {
          then();
          // asked a moment later: asked at once, the page waits for the card
          setTimeout(() => { if (!done && !lost && gl.getError() === gl.OUT_OF_MEMORY) gone("This file is too large to be drawn on this device."); }, 1500);
          return;
        }
      } while (performance.now() - began < 6);
      requestAnimationFrame(go);
    };
    go();
  }

  // beside each other, or on a narrow page one above the other
  const panes = () => {
    const n = shown.length, wide = box.w >= box.h * 1.1 || box.w >= 640;
    return shown.map((s, i) => (wide ? { x: (box.w / n) * i, y: 0, w: box.w / n, h: box.h } : { x: 0, y: (box.h / n) * i, w: box.w, h: box.h / n }));
  };
  const aspect = () => { const p = panes()[0]; return p && p.h ? p.w / p.h : 1; };

  function draw() {
    asked = 0;
    if (lost || done || !camera || !box.w || !box.h) return;
    if (going) {
      const k = Math.min(1, (performance.now() - going.at) / TURNING);
      camera.between(going.from, going.to, k);
      if (k === 1) { going = null; turned?.(); } else again();
    }
    const scale = canvas.width / box.w;
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    const [f, r, u] = camera.axes(), eye = camera.eye();
    panes().forEach((at, i) => {
      const { model, gpu } = shown[i];
      gl.viewport(Math.round(at.x * scale), Math.round((box.h - at.y - at.h) * scale), Math.round(at.w * scale), Math.round(at.h * scale));
      const view = camera.matrix(at.w / at.h);
      const each = (clear, put) => model.placed.forEach((p, k) => {
        const part = gpu.parts[p.part], is = IS[model.parts[p.part]?.is];
        if (part && !hidden.has(k) && (is ? is[3] < 1 : false) === clear) put(p, part, model.parts[p.part], is);
      });
      const faces = (clear) => {
        const { p, at: to } = tools.face;
        gl.useProgram(p);
        gl.uniformMatrix4fv(to.view, false, view);
        gl.uniform3fv(to.eye, eye); gl.uniform3fv(to.right, r); gl.uniform3fv(to.up, u); gl.uniform3fv(to.back, f.map((v) => -v));
        each(clear, (placed, part, of, is) => {
          if (!part.corners) return;
          const c = is ?? [...(of.colour ? of.colour.map((v) => v / 255) : usual), 1];
          gl.uniform4fv(to.colour, c);
          gl.uniform1i(to.own, part.own ? 1 : 0);
          gl.uniformMatrix4fv(to.place, false, placed.m);
          if (!part.paint) gl.vertexAttrib4f(2, 0, 0, 0, 0);
          gl.bindVertexArray(part.face);
          gl.drawArrays(gl.TRIANGLES, 0, part.corners);
        });
      };
      faces(false);
      if (edges) {
        const { p, at: to } = tools.edge;
        gl.useProgram(p);
        gl.uniformMatrix4fv(to.view, false, view);
        gl.uniform2f(to.px, at.w * scale, at.h * scale);
        gl.uniform1f(to.wide, Math.max(1, 1.1 * scale));
        gl.uniform4f(to.colour, ...line, 1);
        each(false, (placed, part) => {
          if (!part.edge) return;
          gl.uniformMatrix4fv(to.place, false, placed.m);
          gl.bindVertexArray(part.edge);
          gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, part.lines);
        });
      }
      gl.enable(gl.BLEND);
      gl.depthMask(false);
      faces(true);
      gl.depthMask(true);
      gl.disable(gl.BLEND);
    });
    gl.bindVertexArray(null);
    drawCube(pen, camera, CUBE, cube.width / CUBE, over, inks);
  }
  const again = () => { if (!asked && !done) asked = requestAnimationFrame(draw); };

  function sized() {
    const w = canvas.clientWidth, h = canvas.clientHeight, dpr = Math.min(3, devicePixelRatio || 1);
    if (!w || !h) return;
    const was = aspect(), first = !box.w;
    box = { w, h };
    canvas.width = Math.round(w * dpr); canvas.height = Math.round(h * dpr);
    cube.width = cube.height = Math.round(CUBE * dpr);
    // what was fitted stays fitted
    if (camera && (first || fitted) && was !== aspect()) camera.fitBox(half, aspect());
    draw();
  }
  let half = [1, 1, 1], fitted = true;
  const seen = new ResizeObserver(sized);
  seen.observe(canvas);

  const go = (to) => {
    const from = camera.state();
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) { camera.between(from, to, 1); going = null; turned?.(); }
    else going = { from, to, at: performance.now() };
    again();
  };
  const fitTo = (change) => { const c = new Camera(camera.radius); Object.assign(c, { yaw: camera.yaw, pitch: camera.pitch }, change); c.fitBox(half, aspect()); fitted = true; go(c.state()); };

  // ---- by hand
  const down = new Map();
  let how = null;
  const local = (e) => { const r = canvas.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
  // a place in its own pane, -1 to 1, y up
  const place = (x, y) => { const p = panes().find((q) => x >= q.x && x < q.x + q.w && y >= q.y && y < q.y + q.h) ?? panes()[0]; return [((x - p.x) / p.w) * 2 - 1, 1 - ((y - p.y) / p.h) * 2]; };
  const paneHeight = () => panes()[0].h;
  const moved = () => { going = null; again(); };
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
    again();
  });

  const at = (e) => { const r = cube.getBoundingClientRect(); return camera && found(camera, CUBE, e.clientX - r.left, e.clientY - r.top); };
  const point = (region) => { if (String(region) === String(over)) return; over = region; cube.style.cursor = region ? "pointer" : ""; again(); };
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
    try { start(); for (const s of wanted) s.gpu = null; const what = wanted; load(what, () => { shown = what; draw(); }); } catch (e) { console.error("preview:", e); gone("This device can't draw this now."); }
  });
  start();

  const api = {
    root,
    // [{ model, name }], one or two of one middle; the eye stays where it is
    // when there is one already
    show(what, label) {
      const next = wanted = what.map(({ model, name }) => shown.find((s) => s.model === model && s.gpu) ? { ...shown.find((s) => s.model === model), name } : { model, name, gpu: null });
      const mid = what[0].model.middle;
      const reach = [0, 1, 2].map((k) => Math.max(...what.map(({ model }) => Math.max(model.max[k] - mid[k], mid[k] - model.min[k]))));
      const swap = () => {
        for (const s of shown) if (!next.some((n) => n.gpu === s.gpu)) s.gpu?.free();
        shown = next;
        half = reach;
        names.replaceChildren(...(what.some((w) => w.name) ? what.map((w) => el("span", { text: w.name ?? "" })) : []));
        canvas.ariaLabel = label;
        if (!camera) { camera = new Camera(Math.hypot(...half)); camera.fitBox(half, aspect()); } else if (fitted && !down.size) camera.fitBox(half, aspect());
        again();
      };
      if (lost) { shown = next; half = reach; } else load(next, swap);
    },
    get edges() { return edges; },
    set edges(on) { edges = on; again(); },
    // a placed part, by its number, shown or not
    hide(k, yes) { if (yes) hidden.add(k); else hidden.delete(k); again(); },
    fit() { if (camera) fitTo({}); },
    from(way) { if (camera) fitTo(angles(way)); },
    // what the walk and the tests ask
    camera: () => camera?.state(),
    drawNow: draw,
    lose: () => gl.getExtension("WEBGL_lose_context"),
    leave() {
      if (done) return;
      done = true;
      cancelAnimationFrame(asked);
      clearTimeout(back);
      seen.disconnect();
      for (const s of shown) s.gpu?.free();
      gl.getExtension("WEBGL_lose_context")?.loseContext();
      shown = wanted = [];
    },
  };
  return api;
}
export { FACES };
