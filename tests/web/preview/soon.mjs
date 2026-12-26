import { Budget } from "../../../app/web/shared/preview/read/bytes.js";

// Whether something ended soon, by what this process worked itself: other work
// on the machine takes nothing from it, as it does by the clock.
export function worked() {
  const began = process.cpuUsage();
  return () => { const { user, system } = process.cpuUsage(began); return Math.round((user + system) / 1000); };
}

// how much a reader took from its limits while `f` ran: the same on every machine
export function taken(f) {
  const real = Budget.prototype.take;
  let all = 0;
  Budget.prototype.take = function (n = 1) { all += n; return real.call(this, n); };
  try { f(); } finally { Budget.prototype.take = real; }
  return all;
}
