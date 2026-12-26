import fs from "node:fs";
const [,, root, film, from = "1", to = "40", jumps = "60"] = process.argv;
const { play } = await import(root + "/app/web/screens/photos/video.js");
const bytes = fs.readFileSync(film);
let errs = 0; process.on("uncaughtException", () => {}); let seed; const rnd = () => { seed = (seed * 1103515245 + 12345) & 0x7fffffff; return seed / 0x7fffffff; };
const wait = (ms) => new Promise((ok) => setTimeout(ok, ms));
class T extends EventTarget { fire(n) { this.dispatchEvent(new Event(n)); } }
let scales = [];
function ranges(list) { return { length: list.length, start: (i) => list[i][0], end: (i) => list[i][1] }; }
class SB extends T {
  constructor() { super(); this.slow = [1, 4, 15, 40][Math.floor(rnd() * 4)]; this.updating = false; this.frames = new Map(); this.scale = 0; this.log = []; }
  get buffered() { const f = [...this.frames.values()].sort((a, b) => a[0] - b[0]), out = []; for (const [s, e] of f) { const l = out.at(-1); if (l && s - l[1] < 0.0835) l[1] = Math.max(l[1], e); else out.push([s, e]); } return ranges(out); }
  busy(f) { if (this.updating) throw new Error("busy"); this.updating = true; this.job = setTimeout(() => { f(); this.updating = false; setTimeout(() => this.fire("updateend"), rnd() * 2); }, rnd() * this.slow); }
  abort() { if (this.updating && this.removes) { errs++; throw new Error("InvalidStateError"); } if (this.updating) { clearTimeout(this.job); if (this.part) { this.take(this.part, 1); this.log.push("CUT"); } this.part = null; this.updating = false; queueMicrotask(() => this.fire("updateend")); } }
  appendBuffer(b) { this.busy(() => { this.part = null; this.take(b); }); this.part = b; }
  take(buf, most = Infinity) {
    const d = new DataView(buf), box = (p, end, f) => { while (p < end) { const n = d.getUint32(p), k = String.fromCharCode(...new Uint8Array(buf, p + 4, 4)); f(k, p + 8, p + n); p += n; } };
    box(0, d.byteLength, (k, p, e) => {
      if (k === "moov") box(p, e, (k, p, e) => k === "trak" && box(p, e, (k, p, e) => k === "mdia" && box(p, e, (k, p) => { if (k === "mdhd") this.scale = d.getUint32(p + (d.getUint8(p) ? 20 : 12)); })));
      if (k === "moof") box(p, e, (k, p, e) => { if (k !== "traf") return; let t = 0, def = 0; box(p, e, (k, p) => {
        const fl = d.getUint32(p) & 0xffffff, v = d.getUint8(p);
        if (k === "tfhd") { let q = p + 8; if (fl & 1) q += 8; if (fl & 2) q += 4; if (fl & 8) def = d.getUint32(q); }
        if (k === "tfdt") t = v ? Number(d.getBigUint64(p + 4)) : d.getUint32(p + 4);
        if (k === "trun") { const n = d.getUint32(p + 4); let q = p + 8; if (fl & 1) q += 4; if (fl & 4) q += 4; const got = []; for (let i = 0; i < n; i++) { let dur = def, c = 0, sync = true; if (fl & 0x100) { dur = d.getUint32(q); q += 4; } if (fl & 0x200) q += 4; if (fl & 0x400) { sync = !(d.getUint32(q) & 0x10000); q += 4; } else if (fl & 4) sync = i === 0; if (fl & 0x800) { c = d.getInt32(q); q += 4; } got.push([(t + c) / this.scale, (t + c + dur) / this.scale, sync]); t += dur; } for (const g of got.slice(0, most)) this.frames.set(Math.round(g[0] * 1e5), g); this.log.push(`+${got[0][0].toFixed(2)}x${n}`); }
      }); });
    });
  }
  remove(a, b) { this.removes = true; this.busy(() => { this.removes = false; let gone = false; const f = [...this.frames.entries()].sort((x, y) => x[1][0] - y[1][0]); for (const [k, g] of f) { if (g[0] >= a && g[0] < b) { this.frames.delete(k); gone = true; } else if (g[0] >= b) { if (gone && !g[2]) this.frames.delete(k); else gone = false; } } this.log.push(`-${a.toFixed(1)}..${b}`); }); }
}
class Source extends T { constructor() { super(); this.readyState = "open"; this.sbs = []; } addSourceBuffer() { const s = new SB(); this.sbs.push(s); return s; } }
class Video extends T {
  constructor() { super(); this.t = 0; this.seeking = false; this.paused = false; this.videoWidth = 640; this.videoHeight = 360; }
  get currentTime() { return this.t; } set currentTime(t) { this.t = t; this.seeking = true; setTimeout(() => this.fire("seeking"), 0); }
  play() { return Promise.resolve(); } pause() {} getAttribute() { return ""; } removeAttribute() {} load() {}
}
globalThis.window = globalThis; globalThis.MediaSource = { isTypeSupported: () => true };
globalThis.fetch = async (_, { headers: { Range } }) => { const [, a, b] = /(\d+)-(\d+)/.exec(Range).map(Number), e = Math.min(b, bytes.length - 1); await wait(rnd() * 12); const ab = bytes.buffer.slice(bytes.byteOffset + a, bytes.byteOffset + e + 1); globalThis.reads?.push(`${a}-${e}`); return { status: 206, headers: { get: () => `bytes ${a}-${e}/${bytes.length}` }, arrayBuffer: async () => ab }; };
let bad = 0;
seed = Number(from) * 7919 + Date.now() % 1000; await Promise.all(Array.from({ length: Number(to) - Number(from) + 1 }, async (_, q) => { const s = Number(from) + q; const video = new Video(), source = new Source(); const reads = [];
  let failed = null; const stop = play(video, source, "photo:x", (w) => { failed = w; });
  const has = (t) => source.sbs.length && source.sbs.every((b) => { const r = b.buffered; for (let i = 0; i < r.length; i++) if (r.start(i) <= t + 0.0834 && t < r.end(i)) return true; return false; });
  const landed = async () => { for (let i = 0; i < 1500 && !failed; i++) { if (has(video.t)) { video.seeking = false; return true; } await wait(2); } return false; };
  let ok = await landed(), hist = [];
  for (let j = 0; ok && j < Number(jumps); j++) {
    for (let k = 0, n = Math.floor(rnd() * 4); k < n; k++) { await wait(rnd() * 6); video.t += 0.25; if (!has(video.t)) await landed(); video.fire("timeupdate"); }
    const t = rnd() < 0.6 ? Math.round(rnd() * 118) : Math.max(0, Math.min(118, video.t + (rnd() < 0.5 ? -1 : 1) * (rnd() < .5 ? 10 : 11)));
    hist.push(t.toFixed(2)); for (const b of source.sbs) b.log.push(`| ${t.toFixed(1)}:`); reads.push(`| ${t.toFixed(1)}:`);
    const tick = setInterval(() => video.fire('timeupdate'), 3); await stop.fresh?.(t); clearInterval(tick); if (rnd() < .3) await wait(rnd() * 10); video.currentTime = t; video.fire("timeupdate"); ok = await landed();
  }
  if (!ok) { bad++; if (bad < 4) { console.log(`film ${s}: stuck at ${video.t} after ${hist.length} jumps ${failed ?? ""} of ${hist.slice(-4)}`); source.sbs.forEach((b, i) => { const r = b.buffered; console.log(`  ${i} held ${Array.from({ length: r.length }, (_, k) => r.start(k).toFixed(3) + "-" + r.end(k).toFixed(3)).join(" ")} queue ${b.queue?.length} upd ${b.updating}\n    ${b.log.slice(-14).join(" ")}`); }); console.log("  reads " + reads.slice(-12).join(" ")); } }
  stop();
}));
console.log(`${errs} aborts while removing; ${bad} stuck of ${Number(to) - Number(from) + 1}`); process.exit(0);
