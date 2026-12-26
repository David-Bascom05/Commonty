import { Session } from "node:inspector";
import { setFlagsFromString } from "node:v8";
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

// how much of the readers' code ran while `f` did, block by block: every turn
// of a loop and every call, also where a reader takes nothing from its limits.
// The same on every machine and beside any other work, if it is the first in
// this process to run them: code that ran before is not counted block by block
export function ran(f) {
  const session = new Session(), ask = (method, params) => { let got; session.post(method, params, (e, r) => { if (e) throw e; got = r; }); return got; };
  session.connect();
  // what is compiled for speed leaves calls out of the count
  for (const by of ["opt", "maglev"]) setFlagsFromString(`--no-${by}`);
  try {
    ask("Profiler.enable");
    ask("Profiler.startPreciseCoverage", { callCount: true, detailed: true });
    ask("Profiler.takePreciseCoverage"); // what ran before
    f();
    return ask("Profiler.takePreciseCoverage").result.filter((s) => s.url.includes("/shared/preview/read/"))
      .reduce((all, s) => s.functions.reduce((n, g) => g.ranges.reduce((m, r) => m + r.count, n), all), 0);
  } finally { ask("Profiler.stopPreciseCoverage"); session.disconnect(); for (const by of ["opt", "maglev"]) setFlagsFromString(`--${by}`); }
}
