// What every reader of a file's bytes uses: how a file is refused, the limits,
// and a cursor over text that makes no string of what it passes.
"use strict";

// a file refused, in words for the person
export class Bad extends Error {}

export const MOST_BYTES = 64 << 20; // of a file
export const MOST_OPEN = 256 << 20; // of what a packed file holds, unpacked
// of a whole file, and of what is drawn of it: a part placed twice counts twice
export const MOST_TRIANGLES = 4_000_000;
export const MOST_PARTS = 10_000;
export const MOST_PLACED = 20_000;

const POW = Array.from({ length: 23 }, (_, i) => 10 ** i);
export const space = (c) => c === 32 || (c >= 9 && c <= 13);

// a number from `at` on: its value, and where it ends in `num.end`. NaN when
// there is none. Exact to a unit in a double's last place, and it copies nothing
export function num(b, at, end) {
  let i = at, sign = 1, mantissa = 0, scale = 0, digits = 0, seen = false;
  if (b[i] === 45) { sign = -1; i++; } else if (b[i] === 43) i++;
  for (; i < end; i++) {
    const c = b[i] - 48;
    if (c < 0 || c > 9) break;
    seen = true;
    if (digits < 17) { mantissa = mantissa * 10 + c; if (mantissa) digits++; } else scale++;
  }
  if (i < end && b[i] === 46) {
    for (i++; i < end; i++) {
      const c = b[i] - 48;
      if (c < 0 || c > 9) break;
      seen = true;
      if (digits < 17) { mantissa = mantissa * 10 + c; if (mantissa) digits++; scale--; }
    }
  }
  if (!seen) { num.end = at; return NaN; }
  if (i < end && (b[i] | 32) === 101) {
    let j = i + 1, s = 1, e = 0, any = false;
    if (b[j] === 45) { s = -1; j++; } else if (b[j] === 43) j++;
    for (; j < end && b[j] >= 48 && b[j] <= 57; j++) { any = true; if (e < 10000) e = e * 10 + b[j] - 48; }
    if (any) { scale += s * e; i = j; }
  }
  num.end = i;
  if (!mantissa || !scale) return sign * mantissa;
  if (scale > 0) return sign * (scale < 23 ? mantissa * POW[scale] : mantissa * 10 ** scale);
  return sign * (scale > -23 ? mantissa / POW[-scale] : mantissa / 10 ** Math.min(300, -scale) / 10 ** Math.max(0, -scale - 300));
}

// a list of numbers that grows: `most` of them, then the file is refused
export class Grow {
  constructor(type, most, why) { this.type = type; this.a = new type(1024); this.n = 0; this.most = most; this.why = why; }
  room(k) {
    if (this.n + k <= this.a.length) return;
    if (this.n + k > this.most) throw new Bad(this.why);
    const next = new this.type(Math.min(this.most, Math.max(this.a.length * 2, this.n + k)));
    next.set(this.a.subarray(0, this.n));
    this.a = next;
  }
  push3(x, y, z) { this.room(3); this.a[this.n++] = x; this.a[this.n++] = y; this.a[this.n++] = z; }
  push(x) { this.room(1); this.a[this.n++] = x; }
  done() { return this.a.subarray(0, this.n); }
}

export const TOO_MANY = "This model has more triangles than can be shown here.";
export const TOO_MANY_PARTS = "This model has more parts than can be shown here.";

// What is left of a limit for a whole file, however many files, objects or
// repeats it is spread over: `take` before anything is made of it
export class Budget {
  constructor(most, why) { this.left = most; this.why = why; }
  take(n = 1) { this.left -= n; if (!(this.left >= 0)) throw new Bad(this.why); }
}
