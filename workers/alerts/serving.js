// The services that run on boxes, judged as a whole from what the boxes say in
// their signed reports (docs/design/uptime.md). No answer made here names a
// box, or says how many there are
import { meaning } from '../status/beat.js';

export const BOX_SERVICES = ['files', 'photos', 'movies', 'network', 'computers'];
const MOST_REACHED = 64;
const NAME = /^[a-z][a-z0-9-]{0,31}$/;
const only = (o, keys) => o !== null && typeof o === 'object' && !Array.isArray(o) && Object.keys(o).every((k) => keys.includes(k));

// {errors: {service: [error]}, reached: [[box, bool]]} off a report's
// `serving` check, or null when any of it is not what the types name
export function boxServing(more) {
  const { serving, reached, ...rest } = more;
  if (Object.keys(rest).length || !Array.isArray(serving) || !Array.isArray(reached) || reached.length > MOST_REACHED) return null;
  const errors = {};
  for (const s of serving) {
    if (!only(s, ['service', 'errors']) || !BOX_SERVICES.includes(s.service) || Object.hasOwn(errors, s.service)) return null;
    if (!Array.isArray(s.errors) || s.errors.length > 16 || !s.errors.every((e) => meaning(s.service, e))) return null;
    errors[s.service] = s.errors.map(({ kind, of }) => (of === undefined ? { kind } : { kind, of }));
  }
  const good = reached.every((r) => Array.isArray(r) && r.length === 2 && typeof r[0] === 'string' && NAME.test(r[0]) && typeof r[1] === 'boolean');
  return good ? { errors, reached } : null;
}

const union = (lists) => {
  const seen = new Map();
  for (const e of lists.flat()) seen.set(`${e.kind} ${e.of}`, e);
  return [...seen.values()];
};

// `table` is {box: {errors, reached, serves, silent}}. Per service: working
// while more of the boxes that should serve it are good than say they fail;
// as many failing as good, or only disputed ones left, is slow; no good or
// disputed one is down. One box's word against another is only a dispute
export function judge(table) {
  const speaking = Object.entries(table).filter(([, b]) => !b.silent);
  const reach = (box) => {
    let yes = 0; let no = 0;
    for (const [name, b] of speaking) {
      if (name === box) continue;
      const said = b.reached.find(([n]) => n === box);
      if (said) (said[1] ? (yes += 1) : (no += 1));
    }
    return { yes, no };
  };
  return Object.fromEntries(BOX_SERVICES.map((service) => {
    const good = []; const disputed = []; const faults = [];
    for (const [name, b] of Object.entries(table)) {
      if (!b.serves.includes(service) || b.silent) continue;
      const errors = b.errors?.[service];
      if (!errors) continue;
      const down = errors.filter((e) => meaning(service, e).state === 'down');
      const { yes, no } = reach(name);
      if (down.length) faults.push(down);
      else if (no >= 2 && no > yes) continue;
      else if (no === 1 && yes === 0) disputed.push(errors);
      else good.push(errors);
    }
    // what serves is the box's own word, so one box that says it works cannot
    // outweigh as many that say they do not
    if (good.length && faults.length >= good.length) return [service, union([{ kind: 'own', of: 'boxes-disputed' }, ...good])];
    if (good.length) return [service, good.some((e) => !e.length) ? [] : union(good)];
    if (disputed.length) return [service, union([{ kind: 'own', of: 'boxes-disputed' }, ...disputed])];
    return [service, union([{ kind: 'own', of: 'too-few-boxes' }, ...faults])];
  }));
}
