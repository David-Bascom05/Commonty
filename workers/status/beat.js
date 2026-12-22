// What every Worker that is a service uses to say how it is
// (docs/design/uptime.md): the same type as core/status, the same judging of
// its own requests, and an answer kept so asking often costs it nothing
import { ENOUGH, FAILING, SERVICES, SLOW, SOME_FAILING, WINDOW_MINUTES } from './types.js';

const RANK = { working: 0, slow: 1, down: 2 };
export const worse = (a, b) => (RANK[b] > RANK[a] ? b : a);
const isTime = (n) => Number.isSafeInteger(n) && n >= 0;
const only = (o, keys) => o !== null && typeof o === 'object' && !Array.isArray(o) && Object.keys(o).every((k) => keys.includes(k));
const own = (table, key) => typeof key === 'string' && Object.hasOwn(table, key);

// What one error means, or null when the types do not name it
export function meaning(service, error) {
  const s = SERVICES[service];
  if (!only(error, ['kind', 'of'])) return null;
  const { kind, of } = error;
  if (kind === 'unknown') return of === undefined ? { state: 'slow', ops: Object.keys(s.ops) } : null;
  if (kind === 'own') return own(s.errors, of) ? s.errors[of] : null;
  if (!own(s.ops, of)) return null;
  if (kind === 'failing') return { state: 'down', ops: [of] };
  if (kind === 'some-failing' || kind === 'slow') return { state: 'slow', ops: [of] };
  return null;
}

// A beat of `service` off the wire, or null: anything the types do not name,
// a field too many or another service's beat is no beat
export function accept(service, beat) {
  if (!own(SERVICES, service) || !only(beat, ['service', 'at', 'seq', 'errors'])) return null;
  if (beat.service !== service || !isTime(beat.at) || !isTime(beat.seq)) return null;
  if (!Array.isArray(beat.errors) || beat.errors.length > 32) return null;
  const good = beat.errors.every((h) => only(h, ['error', 'since']) && isTime(h.since) && meaning(service, h.error));
  return good ? beat : null;
}

// state, affected operations and since when, from errors alone
export function typed(service, errors) {
  let state = 'working';
  let since = null;
  const affected = new Set();
  for (const h of errors) {
    const m = meaning(service, h.error);
    state = worse(state, m.state);
    for (const op of m.ops) affected.add(op);
    since = since === null ? h.since : Math.min(since, h.since);
  }
  return { state, affected: Object.keys(SERVICES[service].ops).filter((op) => affected.has(op)), since };
}

const same = (a, b) => a.kind === b.kind && a.of === b.of;

// One service's own book: the counts of the requests it serves, in memory and
// nowhere else, and what is wrong now since when (core/status Book)
export class Book {
  constructor(service) {
    this.service = service;
    this.counts = new Map(Object.keys(SERVICES[service].ops).map((op) => [op, []]));
    this.held = [];
    this.seq = 0;
  }

  // `failed` is a fault of the service's own: a right refusal is not one
  note(op, failed, slow, now) {
    const minutes = this.counts.get(op);
    if (!minutes) return;
    const at = Math.floor(now / 60);
    let m = minutes[at % WINDOW_MINUTES];
    if (m?.at !== at) m = minutes[at % WINDOW_MINUTES] = { at, total: 0, failed: 0, slow: 0 };
    m.total += 1;
    if (failed) m.failed += 1;
    if (slow) m.slow += 1;
  }

  requestsSay(now) {
    const out = [];
    for (const [op, minutes] of this.counts) {
      let total = 0; let failed = 0; let slow = 0;
      for (const m of minutes) {
        if (!m || m.at + WINDOW_MINUTES <= Math.floor(now / 60)) continue;
        total += m.total; failed += m.failed; slow += m.slow;
      }
      if (total < ENOUGH) continue;
      if (failed * 100 >= total * FAILING) out.push({ kind: 'failing', of: op });
      else if (failed * 100 >= total * SOME_FAILING) out.push({ kind: 'some-failing', of: op });
      else if (slow * 100 >= total * SLOW) out.push({ kind: 'slow', of: op });
    }
    return out;
  }

  // the beat now, from the requests and what the own check found
  beat(found, now) {
    const errors = [];
    for (const e of [...this.requestsSay(now), ...found]) if (!errors.some((x) => same(x, e))) errors.push(e);
    this.held = errors.map((error) => ({ error, since: this.held.find((h) => same(h.error, error))?.since ?? now }));
    this.seq = Math.max(this.seq + 1, now * 1000);
    return { service: this.service, at: now, seq: this.seq, errors: structuredClone(this.held) };
  }
}

// how long an answer is kept: asking often costs the service nothing
export const KEPT = 60;

// The service's published state. `books` is one a service this Worker is;
// `checks` runs its own check of each real path with data that is nobody's and
// answers {service: [errors]}. A check's error is broadcast only if a second
// run finds it too, so a blip is not; a check that throws is `unknown`
export function broadcaster(books, checks) {
  let answer = null;
  const run = async () => {
    try {
      return await checks();
    } catch (error) {
      console.error(`own check: ${error.message}`);
      return Object.fromEntries(Object.keys(books).map((s) => [s, [{ kind: 'unknown' }]]));
    }
  };
  return async (now) => {
    if (answer && now - answer.at < KEPT) return answer.body;
    let found = await run();
    if (Object.values(found).some((l) => l.length)) {
      const again = await run();
      found = Object.fromEntries(Object.entries(found).map(([s, l]) => [s, l.filter((e) => (again[s] ?? []).some((x) => same(x, e)))]));
    }
    const beats = Object.entries(books).map(([service, book]) => book.beat(found[service] ?? [], now));
    answer = { at: now, body: { beats } };
    return answer.body;
  };
}

// slower than this, a request counts as slow
export const SLOW_MS = 5000;

// `handle()` answered and counted in `marks` ([[book, operation]]). A 5xx or a
// throw is a fault of the service's own. A refusal (4xx) is not counted at
// all: anyone can send one, and counted as a success a flood of them would
// hide real faults. Nothing of the request is looked at or kept
export async function observed(marks, handle, seconds = () => Math.floor(Date.now() / 1000), faulty = (answer) => answer?.status >= 500) {
  const began = performance.now();
  const note = (failed) => {
    const slow = performance.now() - began > SLOW_MS;
    for (const [book, op] of marks) book.note(op, failed, slow, seconds());
  };
  try {
    const answer = await handle();
    const failed = faulty(answer);
    if (failed || !(answer?.status >= 400 && answer.status < 500)) note(failed);
    return answer;
  } catch (error) {
    note(true);
    throw error;
  }
}

// Asked over a service binding, where the host is the binding's own single
// word: nobody on the internet can send that
export const overBinding = (request) => !new URL(request.url).hostname.includes('.');

// The published state. The typed beats go to the status page's collector over
// its binding. The public question is only whether this Worker answers: it
// says nothing of the service and asks no object
export async function answerStatus(request, publish) {
  const body = overBinding(request) ? await publish(Math.floor(Date.now() / 1000)) : { beats: [] };
  return new Response(JSON.stringify(body), {
    headers: { 'content-type': 'application/json', 'cache-control': `public, max-age=${KEPT}`, 'access-control-allow-origin': '*' },
  });
}

// a row written, read back and removed: an own check's look at the store
export async function alive(storage, stamp) {
  await storage.put('status-check', stamp);
  const got = await storage.get('status-check');
  await storage.delete('status-check');
  return got === stamp;
}
