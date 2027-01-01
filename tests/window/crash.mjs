// The stack of a Chromium that ended by a signal, out of the dump its own
// crash handler wrote: the signal, the thread, and the functions it was in,
// newest first. The handler does not unwind, so every address on the thread's
// stack that follows a call is shown; one left over from an earlier call can
// be among them. Names are as the compiler writes them: c++filt reads them.
//   node crash.mjs <folder with dumps>
import { closeSync, existsSync, openSync, readFileSync, readdirSync, readSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const SIGNALS = { 4: "SIGILL", 5: "SIGTRAP", 6: "SIGABRT", 7: "SIGBUS", 8: "SIGFPE", 11: "SIGSEGV" };
const hex = (n) => `0x${n.toString(16)}`;

// a program or library on disk: its bytes at an address, its functions by address
class Elf {
  constructor(path) {
    this.file = openSync(path, "r");
    const head = this.bytes(0, 64), table = (at, count, size) => Array.from({ length: count }, (_, i) => this.bytes(at + i * size, size));
    const parts = table(Number(head.readBigUInt64LE(32)), head.readUInt16LE(56), 56)
      .map((p) => ({ kind: p.readUInt32LE(0), code: (p.readUInt32LE(4) & 1) === 1, offset: Number(p.readBigUInt64LE(8)), from: Number(p.readBigUInt64LE(16)), size: Number(p.readBigUInt64LE(32)) }));
    this.loads = parts.filter((p) => p.kind === 1);
    this.notes = Buffer.concat(parts.filter((p) => p.kind === 4).map((p) => this.bytes(p.offset, p.size)));
    const sections = table(Number(head.readBigUInt64LE(40)), head.readUInt16LE(60), 64)
      .map((s) => ({ kind: s.readUInt32LE(4), offset: Number(s.readBigUInt64LE(24)), size: Number(s.readBigUInt64LE(32)), link: s.readUInt32LE(40) }));
    const symbols = sections.find((s) => s.kind === 2) ?? sections.find((s) => s.kind === 11);
    this.symbols = symbols ? this.bytes(symbols.offset, symbols.size) : Buffer.alloc(0);
    this.names = symbols ? sections[symbols.link].offset : 0;
  }
  bytes(at, size) { const b = Buffer.alloc(size); readSync(this.file, b, 0, size, at); return b; }
  close() { closeSync(this.file); }
  // whether the instruction before this address is a call
  afterCall(address) {
    const load = this.loads.find((l) => l.code && address - 7 >= l.from && address < l.from + l.size);
    if (!load) return false;
    const b = this.bytes(address - 7 - load.from + load.offset, 7);
    return b[2] === 0xe8 || [0, 1, 3, 4, 5].some((i) => b[i] === 0xff && ((b[i + 1] >> 3) & 7) === 2 && 7 - i === length(b[i + 1], b[i + 2]));
  }
  name(address) {
    let best = -1, from = -1;
    for (let i = 0; i < this.symbols.length; i += 24) {
      const at = Number(this.symbols.readBigUInt64LE(i + 8));
      if ((this.symbols[i + 4] & 15) === 2 && at <= address && at > from) { from = at; best = i; }
    }
    if (best < 0) return "?";
    const name = this.bytes(this.names + this.symbols.readUInt32LE(best), 400);
    return `${name.toString("latin1", 0, name.indexOf(0) < 0 ? 400 : name.indexOf(0))}+${hex(address - from)}`;
  }
}

// the file of a library the dump names without its folder, held to the build
// id the dump has of it
let folders = null;
function open(path, build) {
  folders ??= existsSync("/nix/store") ? readdirSync("/nix/store").map((d) => `/nix/store/${d}/lib`) : [];
  for (const file of path.startsWith("/") ? [path] : folders.map((d) => join(d, path)).filter((f) => existsSync(f))) {
    try {
      const elf = new Elf(file);
      if (elf.notes.includes(build)) return elf;
      elf.close();
    } catch { /* not a program: the kernel's own */ }
  }
  return null;
}

// how long `call *place` is, by the byte that names the place
function length(place, base) {
  const mode = place >> 6, low = place & 7, more = mode !== 3 && low === 4 ? 1 : 0;
  return 2 + more + (mode === 1 ? 1 : mode === 2 || (mode === 0 && (low === 5 || (more && (base & 7) === 5))) ? 4 : 0);
}

export function stack(path, most = 80) {
  const dump = readFileSync(path), u32 = (at) => dump.readUInt32LE(at), u64 = (at) => Number(dump.readBigUInt64LE(at));
  const text = (at) => dump.toString("utf16le", at + 4, at + 4 + u32(at));
  if (dump.toString("latin1", 0, 4) !== "MDMP") throw new Error("not a dump");
  const streams = new Map(Array.from({ length: u32(8) }, (_, i) => [u32(u32(12) + i * 12), u32(u32(12) + i * 12 + 8)]));
  const list = (kind, size) => (streams.has(kind) ? Array.from({ length: u32(streams.get(kind)) }, (_, i) => streams.get(kind) + 4 + i * size) : []);
  const modules = list(4, 108).map((at) => ({ base: u64(at), size: u32(at + 8), path: text(u32(at + 20)), build: dump.subarray(u32(at + 80) + 4, u32(at + 80) + u32(at + 76)) })), files = new Map();
  const place = (address) => {
    const m = modules.find((x) => address >= x.base && address < x.base + x.size);
    if (!m) return null;
    if (!files.has(m)) files.set(m, open(m.path, m.build));
    const elf = files.get(m), first = elf?.loads[0]?.from ?? 0;
    return { elf, at: address - m.base + first, file: m.path.split("/").pop() };
  };
  const crash = streams.get(6), thread = u32(crash), code = u32(crash + 8), regs = u32(crash + 164), rip = u64(regs + 248), rsp = u64(regs + 152);
  const own = list(3, 48).find((at) => u32(at) === thread), named = list(24, 12).find((at) => u32(at) === thread);
  const lines = [`${SIGNALS[code] ?? `signal ${code}`} at ${hex(u64(crash + 24))}, thread ${named === undefined ? thread : text(u64(named + 4))}`];
  const show = (address) => { const p = place(address); lines.push(`  ${p ? `${p.file} ${hex(p.at)} ${p.elf?.name(p.at) ?? "?"}` : hex(address)}`); };
  show(rip);
  if (own !== undefined) {
    const from = u64(own + 24), size = u32(own + 32), at = u32(own + 36);
    for (let i = Math.max(0, rsp - from); i + 8 <= size && lines.length < most; i += 8) {
      const address = u64(at + i), p = place(address);
      if (p?.elf?.afterCall(p.at)) show(address);
    }
  }
  for (const elf of files.values()) elf?.close();
  return lines.join("\n");
}

// every dump in a folder, or why there is none to read
export function stacks(folder) {
  let dumps = [];
  try { dumps = readdirSync(folder, { recursive: true }).filter((f) => f.endsWith(".dmp")); } catch { /* no folder */ }
  return dumps.length ? dumps.map((f) => { try { return stack(join(folder, f)); } catch (e) { return `${f}: ${e.message}`; } }).join("\n") : "its crash handler left no dump";
}

if (process.argv[1] === fileURLToPath(import.meta.url)) console.error(stacks(process.argv[2]));
