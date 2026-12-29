// What a server uses of what it has, by its box (docs/design/games.md), and
// what of that can make its game slow.
const gb = (n) => (n / 2 ** 30).toFixed(1).replace(/\.0$/, "");
const of = (x) => (x && x.used !== null && x.total ? x.used / x.total : null);
const FULL = 0.9;

export function uses(v) {
  const cores = v.cpuMillis / 1000;
  const out = [];
  if (v.cpu !== null) out.push(`Processor ${Math.round(v.cpu * 100)}% of ${cores} ${cores === 1 ? "core" : "cores"}`);
  if (of(v.memory) !== null) out.push(`Memory ${gb(v.memory.used)} of ${gb(v.memory.total)} GB`);
  if (of(v.home) !== null) out.push(`Disk ${gb(v.home.used)} of ${gb(v.home.total)} GB`);
  return out.join(" · ");
}

export function why(v) {
  const cores = v.cpuMillis / 1000;
  const out = [];
  if (of(v.memory) >= FULL) out.push("Its memory is almost full, which makes a game slow or stops it. Give it more under Settings.");
  if (v.cpu >= FULL) out.push("Its processor is busy all the time. Give it more cores under Settings, or run fewer mods.");
  // most games do the main part of their work on one core
  else if (v.cpu !== null && cores > 1 && v.cpu * cores >= FULL) out.push("It keeps about one core busy. Many games do most of their work on one, so more cores may not help: fewer mods or players would.");
  if (of(v.home) >= 0.95) out.push("Its disk is almost full: worlds and backups may not be saved. Give it more under Settings.");
  if (!out.length && v.cpu !== null && of(v.memory) !== null) out.push("It has room to spare. If the game feels slow, look at its mods and at your connection.");
  return out;
}
