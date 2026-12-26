// The eye that goes round a model: z up, a turntable, as ForgeCAD's
// (interface/forge-render/src/camera.rs). Lengths in the model's own.
"use strict";

export const FIELD = (45 * Math.PI) / 180;
const TURN = 0.008; // radians a pixel
const UPRIGHT = Math.PI / 2;

export const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
export const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const along = (a, b, s) => [a[0] + b[0] * s, a[1] + b[1] * s, a[2] + b[2] * s];
const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));

// the way the eye is from the model, as the yaw and pitch that look from it
export function angles([x, y, z]) {
  const l = Math.hypot(x, y, z);
  // straight down or up: the front stays at the bottom of the picture
  return { yaw: x || y ? Math.atan2(y, x) : -Math.PI / 2, pitch: Math.asin(clamp(z / l, -1, 1)) };
}

export class Camera {
  constructor(radius) {
    this.radius = radius || 1;
    this.target = [0, 0, 0];
    Object.assign(this, angles([1, -1, 1]));
    this.far = 3 * this.radius;
  }
  // forward, right, up
  axes() {
    const sy = Math.sin(this.yaw), cy = Math.cos(this.yaw), sp = Math.sin(this.pitch), cp = Math.cos(this.pitch);
    const f = [-cp * cy, -cp * sy, -sp], r = [-sy, cy, 0];
    return [f, r, cross(r, f)];
  }
  eye() { return along(this.target, this.axes()[0], -this.far); }
  // the box of these half sides fills a picture of this shape, seen from here
  fitBox(half, aspect) {
    const [f, r, u] = this.axes(), t = Math.tan(FIELD / 2) * 0.88;
    const corners = Array.from({ length: 8 }, (_, i) => { const c = half.map((h, k) => ((i >> k) & 1 ? h : -h)); return [dot(c, r), dot(c, u), dot(c, f)]; });
    // each side of the picture touched by its own corner: the eye before the
    // box's middle would leave more room on the far side than on the near one
    const side = (k, slope) => {
      const hi = Math.max(...corners.map((c) => c[k] - c[2] * slope)), lo = Math.max(...corners.map((c) => -c[k] - c[2] * slope));
      return { far: (hi + lo) / (2 * slope), move: (hi - lo) / 2 };
    };
    const x = side(0, t * aspect), y = side(1, t);
    this.far = Math.max(x.far, y.far, this.radius * 0.01);
    this.target = along(along([0, 0, 0], r, x.move), u, y.move);
  }
  turn(dx, dy) { this.yaw -= dx * TURN; this.pitch = clamp(this.pitch + dy * TURN, -UPRIGHT, UPRIGHT); }
  // the model follows the pointer
  pan(dx, dy, height) {
    const [, r, u] = this.axes(), per = (2 * Math.tan(FIELD / 2) * this.far) / height;
    this.target = along(along(this.target, r, -dx * per), u, dy * per);
    const l = Math.hypot(...this.target), most = 4 * this.radius;
    if (l > most) this.target = this.target.map((v) => (v * most) / l);
  }
  // closer by `s` (above 1), what is under (x, y) staying there: -1 to 1, y up
  zoom(s, x, y, aspect) {
    const next = clamp(this.far / s, this.radius * 0.002, this.radius * 40), moved = this.far - next;
    const [, r, u] = this.axes(), t = Math.tan(FIELD / 2);
    this.target = along(along(this.target, r, x * t * aspect * moved), u, y * t * moved);
    this.far = next;
  }
  // the 4x4 by columns, for a picture of this shape
  matrix(aspect) {
    const [f, r, u] = this.axes(), e = this.eye();
    const reach = Math.hypot(...e) + this.radius * 1.01;
    // close to a corner the eye is within the ball: a share of the way, then
    const near = Math.max(Math.hypot(...e) - this.radius * 1.01, this.far * 0.01, reach * 1e-5);
    const sy = 1 / Math.tan(FIELD / 2), sx = sy / aspect, a = reach / (reach - near), b = -near * a * 2, c = 2 * a - 1;
    const de = [dot(r, e), dot(u, e), dot(f, e)];
    return new Float32Array([r[0] * sx, u[0] * sy, f[0] * c, f[0], r[1] * sx, u[1] * sy, f[1] * c, f[1], r[2] * sx, u[2] * sy, f[2] * c, f[2],
      -de[0] * sx, -de[1] * sy, -de[2] * c + b, -de[2]]);
  }
  state() { return { target: [...this.target], yaw: this.yaw, pitch: this.pitch, far: this.far }; }
  // part of the way from one state to another, the short way round
  between(a, b, k) {
    const s = k * k * (3 - 2 * k), mix = (x, y) => x + (y - x) * s;
    const turn = ((((b.yaw - a.yaw) % (2 * Math.PI)) + 3 * Math.PI) % (2 * Math.PI)) - Math.PI;
    this.target = a.target.map((v, i) => mix(v, b.target[i]));
    this.yaw = a.yaw + turn * s;
    this.pitch = mix(a.pitch, b.pitch);
    this.far = Math.exp(mix(Math.log(a.far), Math.log(b.far)));
  }
}
