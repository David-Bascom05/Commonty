// The controller's answer (docs/design/uptime.md) as the pages draw it. It
// holds when each service was first checked and the stretches in which it was
// not working, or nobody checked it; all the rest of the time it worked
import { SERVICES } from './types.js';
import { COMMONTY, PARTS, ROWS } from './words.js';

const DAY = 86400;
const DAYS = 90;
const RANK = { down: 3, slow: 2, unheard: 1 };
const COLUMN = { slow: 1, down: 2, unheard: 3 };
const worst = (a, b) => ((RANK[b] ?? 0) > (RANK[a] ?? 0) ? b : a);

// Null when this is not such an answer: only what the types name is ever
// shown, least of all as working
export function view(a) {
  const time = (t) => Number.isSafeInteger(t) && t >= 0;
  const period = (p) => p && Object.hasOwn(SERVICES, p.service) && [null, 'slow', 'down'].includes(p.state)
    && Array.isArray(p.ops) && p.ops.every((o) => Object.hasOwn(SERVICES[p.service].ops, o))
    && time(p.from) && (p.to === null || time(p.to));
  const away = Array.isArray(a?.away) ? a.away.filter((w) => w && time(w.since) && time(w.until)) : [];
  if (!a || !time(a.at) || !a.born || typeof a.born !== 'object' || !Array.isArray(a.periods) || !a.periods.every(period)) return null;
  if (!Object.entries(a.born).every(([s, t]) => Object.hasOwn(SERVICES, s) && time(t))) return null;

  // a row's days, a moment counted once however many of its parts were in trouble
  const days = (names) => {
    const born = Math.min(...names.map((n) => a.born[n]));
    const periods = a.periods.filter((p) => names.includes(p.service))
      .map((p) => [p.from, p.to ?? a.at, p.state ?? 'unheard']);
    const today = Math.floor(a.at / DAY);
    return Array.from({ length: DAYS }, (_, i) => {
      const start = Math.max((today - DAYS + 1 + i) * DAY, born);
      const end = Math.min((today - DAYS + 2 + i) * DAY, a.at);
      if (end <= start) return null;
      const out = [0, 0, 0, 0];
      const cuts = [...new Set([start, end, ...periods.flatMap(([from, to]) => [from, to]).filter((t) => t > start && t < end)])].sort((x, y) => x - y);
      for (let c = 1; c < cuts.length; c += 1) {
        const at = periods.filter(([from, to]) => from <= cuts[c - 1] && to >= cuts[c]).reduce((w, p) => worst(w, p[2]), null);
        out[COLUMN[at] ?? 0] += cuts[c] - cuts[c - 1];
      }
      return out;
    });
  };
  const now = (service) => {
    const open = a.periods.find((p) => p.service === service && p.to === null);
    if (!open) return { service, state: 'working', affected: [], since: null };
    return { service, state: open.state, affected: open.ops, since: open.from };
  };
  // a service nobody has ever checked has no row yet
  const services = ROWS.flatMap((id) => {
    if (id !== COMMONTY) return a.born[id] === undefined ? [] : [{ ...now(id), days: days([id]) }];
    const names = PARTS.filter((n) => a.born[n] !== undefined);
    if (!names.length) return [];
    const parts = names.map(now);
    const troubled = parts.filter((p) => p.state !== 'working' && p.state !== null);
    const state = troubled.some((p) => p.state === 'down') ? 'down' : troubled.length ? 'slow'
      : parts.some((p) => p.state === null) ? null : 'working';
    return [{ service: id, state, affected: [], since: troubled.length ? Math.min(...troubled.map((p) => p.since)) : null, parts: troubled, days: days(names) }];
  });
  const incidents = a.periods.filter((p) => p.state !== null).sort((x, y) => y.from - x.from).slice(0, 30)
    .map((p) => ({ service: p.service, state: p.state, affected: p.ops, start: p.from, end: p.to, late: p.late === true }));
  return { at: a.at, services, incidents, away };
}
