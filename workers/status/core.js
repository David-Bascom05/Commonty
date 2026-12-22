// The collector's rules, pure (docs/design/uptime.md): what stands for each
// service now, what each stretch of time counts as, incidents, and the public
// answer. The Worker (worker.js) does the asking and the keeping
import { accept, meaning, typed, worse } from './beat.js';
import { BEAT_SECS, GRACE_SECS, ORDER, SERVICES } from './types.js';
import { COMMONTY, PARTS, ROWS } from './rows.js';

export const DAY = 86400;
export const DAYS = 90;
// trouble again this soon after an incident ended is the same incident
export const REOPEN = 30 * 60;
export const MOST_INCIDENTS = 100;
export const MOST_ERRORS = 200;
// outside checks: this many failures in a row add trouble, while this fresh
export const OUTSIDE_FAILS = 3;
export const OUTSIDE_STALE = 45 * 60;

// who broadcasts each service; every one of them must be heard. A service
// with none here fails the test that lists the services
export const SOURCES = {
  'sign-in': ['users'],
  files: ['storage', 'boxes'],
  photos: ['storage', 'boxes'],
  movies: ['boxes'],
  mail: ['mail'],
  git: ['controller'],
  network: ['storage', 'boxes'],
  computers: ['controller', 'boxes'],
  website: ['site'],
  notifications: ['storage'],
  status: ['self'],
};

const stands = (heard, now) => now - heard <= BEAT_SECS + GRACE_SECS;
const RANK = { working: 0, slow: 1, down: 2 };
const COLUMN = { working: 0, slow: 1, down: 2 };
const UNHEARD = 3;

export const empty = () => ({ tick: 0, services: {}, days: {}, outside: {} });

function born(now) {
  return { born: now, credited: now, floor: now, from: {} };
}

// [credited, to] of a service counted as `column`, split over UTC days
function credit(state, name, to, column) {
  const s = state.services[name];
  const days = (state.days[name] ??= {});
  for (let t = s.credited; t < to;) {
    const day = Math.floor(t / DAY);
    const end = Math.min(to, (day + 1) * DAY);
    (days[day] ??= [0, 0, 0, 0])[column] += end - t;
    t = end;
  }
  // a part of the Commonty row keeps its stretch until the row has counted it
  if (PARTS.includes(name) && column !== 0 && to > s.credited) state.shared.spans.push([s.credited, to, column]);
  s.credited = Math.max(s.credited, to);
}

// The Commonty row's time: a moment is counted once however many parts were in
// trouble, as the worst of them. Counted as far as every part has been
const WORST = [2, 1, UNHEARD];
function creditShared(state) {
  const shared = state.shared;
  const to = Math.min(...PARTS.map((name) => state.services[name].credited));
  const cuts = [...new Set([shared.credited, to, ...shared.spans.flatMap(([a, b]) => [a, b])])]
    .filter((t) => t >= shared.credited && t <= to).sort((a, b) => a - b);
  const days = (state.days[COMMONTY] ??= {});
  for (let i = 1; i < cuts.length; i += 1) {
    const [from, end] = [cuts[i - 1], cuts[i]];
    const column = WORST.find((c) => shared.spans.some(([a, b, k]) => k === c && a <= from && b >= end)) ?? 0;
    for (let t = from; t < end;) {
      const day = Math.floor(t / DAY);
      const stop = Math.min(end, (day + 1) * DAY);
      (days[day] ??= [0, 0, 0, 0])[column] += stop - t;
      t = stop;
    }
  }
  shared.credited = Math.max(shared.credited, to);
  shared.spans = shared.spans.filter(([, b]) => b > shared.credited);
}

function trim(state, now) {
  const oldest = Math.floor(now / DAY) - DAYS + 1;
  for (const days of Object.values(state.days)) {
    for (const day of Object.keys(days)) if (Number(day) < oldest) delete days[day];
  }
}

// the time of the oldest last good beat among a service's sources
const heardAll = (s, name) => Math.min(...SOURCES[name].map((src) => Math.max(s.from[src]?.heard ?? s.born, s.floor)));

// What stands for a service at `now`: its state, the operations affected,
// since when, and the errors behind it
export function current(state, name, now, manual = []) {
  const s = state.services[name];
  const heard = heardAll(s, name);
  const silent = !stands(heard, now);
  const errors = SOURCES[name].flatMap((src) => (s.from[src]?.errors ?? []).map((h) => ({ ...h, source: src })));
  let t = typed(name, errors);
  if (silent) t = { state: 'down', affected: [], since: heard };
  const add = (level, ops, since) => {
    const affected = new Set([...t.affected, ...ops]);
    t = {
      state: worse(t.state, level),
      // a silent service names nothing: it is not answering at all
      affected: silent ? [] : Object.keys(SERVICES[name].ops).filter((op) => affected.has(op)),
      since: t.since === null ? since : Math.min(t.since, since),
    };
  };
  // outside checks and an admin's notice only ever add trouble
  for (const probe of Object.values(state.outside)) {
    const o = probe.services[name];
    if (o && o.fails >= OUTSIDE_FAILS && now - probe.at <= OUTSIDE_STALE) add('slow', Object.keys(SERVICES[name].ops), o.since);
  }
  for (const m of manual) if (m.service === name && m.end === null) add(m.state, m.affected, m.start);
  return { ...t, silent, errors };
}

// One tick of the collector at `now`. `answers` is what each source said:
// {source: {beats: [...]}}; a source that did not answer is not in it.
// `kept` is {incidents, errors}, changed in place. Says which errors are new
export function tick(state, answers, kept, now) {
  const gap = state.tick && !stands(state.tick, now);
  for (const name of ORDER) state.services[name] ??= born(now);
  state.shared ??= { credited: now, spans: [] };
  if (gap) {
    // the collector was down: nobody was heard. Its own row is down for the
    // stretch; the others are "not heard", never working, and their clocks for
    // silence start again now
    credit(state, 'status', now, COLUMN.down);
    note(kept.incidents, 'status', { state: 'down', affected: ['listen'] }, state.tick, now);
    for (const name of ORDER) {
      if (name === 'status') continue;
      credit(state, name, now, UNHEARD);
    }
    for (const name of ORDER) state.services[name].floor = now;
  }
  const manual = kept.incidents.filter((i) => i.manual);
  const was = Object.fromEntries(ORDER.map((name) => [name, current(state, name, now, manual)]));
  const self = state.services.status.from.self;
  const all = { ...answers, self: { beats: [{ service: 'status', at: now, seq: Math.max((self?.seq ?? 0) + 1, now * 1000), errors: [] }] } };
  for (const name of ORDER) {
    const s = state.services[name];
    for (const source of SOURCES[name]) {
      const said = all[source]?.beats?.find((b) => b?.service === name);
      const beat = said && accept(name, said);
      const last = s.from[source];
      // a beat said before, or older than one already taken, is no beat
      if (!beat || (last && beat.seq <= last.seq) || Math.abs(now - beat.at) > BEAT_SECS + GRACE_SECS) continue;
      s.from[source] = { heard: now, seq: beat.seq, errors: beat.errors };
    }
  }
  state.tick = now;
  const fresh = [];
  for (const name of ORDER) {
    const s = state.services[name];
    const heard = heardAll(s, name);
    // time is counted only up to the last good beat of all: a silence, once
    // past the grace, is down from that beat
    if (was[name].silent) credit(state, name, stands(heard, now) ? heard : now, COLUMN.down);
    else if (stands(heard, now)) credit(state, name, heard, COLUMN[was[name].state]);
    else credit(state, name, now, COLUMN.down);
    const is = current(state, name, now, manual);
    fresh.push(...history(kept.errors, name, is, now));
    note(kept.incidents, name, is, is.silent ? heard : (is.since ?? now), now);
  }
  creditShared(state);
  trim(state, now);
  return fresh;
}

// the incidents a service's state opens, grows and ends
function note(incidents, service, is, since, now) {
  const open = incidents.find((i) => !i.manual && i.service === service && i.end === null);
  if (is.state === 'working') {
    if (open) open.end = now;
    return;
  }
  const again = open ?? incidents.find((i) => !i.manual && i.service === service && i.end !== null && since - i.end <= REOPEN);
  if (!again) {
    const id = incidents.reduce((n, i) => Math.max(n, i.id), 0) + 1;
    incidents.push({ id, service, state: is.state, affected: is.affected, start: since, end: null, words: '' });
    // the oldest ended go first
    while (incidents.length > MOST_INCIDENTS) incidents.splice(incidents.findIndex((i) => i.end !== null), 1);
    return;
  }
  again.end = null;
  if (RANK[is.state] > RANK[again.state]) again.state = is.state;
  again.affected = [...new Set([...again.affected, ...is.affected])];
}

// each error's times, for the admins; returns the ones just begun
function history(log, service, is, now) {
  const fresh = [];
  const key = (e) => `${e.source}|${e.error.kind}|${e.error.of ?? ''}`;
  const have = new Map(is.errors.map((e) => [key(e), e]));
  if (is.silent) have.set('silent', { error: { kind: 'silent' }, source: '', since: is.since });
  for (const row of log.filter((r) => r.service === service && r.to === null)) {
    const k = row.error.kind === 'silent' ? 'silent' : key(row);
    if (have.has(k)) have.delete(k);
    else row.to = now;
  }
  for (const e of have.values()) {
    const row = { service, source: e.source, error: e.error, from: e.since, to: null };
    log.push(row);
    fresh.push(row);
  }
  if (log.length > MOST_ERRORS) log.splice(0, log.length - MOST_ERRORS);
  return fresh;
}

// ---- outside checks

// a place's report: [{service, ok}], nothing else
export function outsideChecks(list) {
  return Array.isArray(list) && list.length <= 32 && list.every((c) => c !== null && typeof c === 'object' &&
    Object.keys(c).length === 2 && Object.hasOwn(SERVICES, c.service) && typeof c.ok === 'boolean') ? list : null;
}

export function outside(state, probe, list, now) {
  const p = (state.outside[probe] ??= { at: 0, services: {} });
  if (now - p.at > OUTSIDE_STALE) p.services = {};
  p.at = now;
  for (const { service, ok } of list) {
    if (ok) delete p.services[service];
    else (p.services[service] ??= { fails: 0, since: now }).fails += 1;
  }
}

// ---- admins' words

// an address of any kind has no place in words the public reads
const ADDRESS = /\b\d{1,3}(\.\d{1,3}){3}\b|\b[0-9a-f]{1,4}(:[0-9a-f]{0,4}){3,}/i;
export const words = (w) => (typeof w === 'string' && w.length <= 400 && !ADDRESS.test(w) && !/[\x00-\x1f]/.test(w) ? w.trim() : null);

// ---- the public answer: built field by field, so nothing else is in it

function daysOf(state, name, today) {
  const days = [];
  for (let d = today - DAYS + 1; d <= today; d += 1) {
    const t = state.days[name]?.[d];
    days.push(t ? [t[0], t[1], t[2], t[3]] : null);
  }
  return days;
}

// each part of the Commonty row on its own, for the admins
export function partViews(state, kept, now) {
  const manual = kept.incidents.filter((i) => i.manual);
  const today = Math.floor(now / DAY);
  return PARTS.filter((name) => state.services[name]).map((name) => {
    const { state: level, affected, since } = current(state, name, now, manual);
    return { service: name, state: level, affected, since: level === 'working' ? null : since, days: daysOf(state, name, today) };
  });
}

export function publicView(state, kept, now) {
  const listening = state.tick > 0 && stands(state.tick, now);
  const manual = kept.incidents.filter((i) => i.manual);
  const today = Math.floor(now / DAY);
  const stateOf = (name) => {
    let is = null;
    if (state.services[name] && listening) is = current(state, name, now, manual);
    // our own silence is our own part's; nothing is said of the others
    else if (state.services[name] && name === 'status') is = { state: 'down', affected: ['listen'], since: state.tick };
    return { service: name, state: is?.state ?? null, affected: is?.affected ?? [], since: is && is.state !== 'working' ? is.since : null };
  };
  // the Commonty row is as bad as its worst part, and names the ones in trouble
  const services = ROWS.map((id) => {
    if (id !== COMMONTY) return { ...stateOf(id), days: daysOf(state, id, today) };
    const parts = PARTS.map(stateOf);
    const heard = parts.filter((p) => p.state !== null);
    const troubled = heard.filter((p) => p.state !== 'working');
    return {
      service: id,
      state: heard.length ? heard.reduce((worst, p) => worse(worst, p.state), 'working') : null,
      affected: [],
      since: troubled.length ? Math.min(...troubled.map((p) => p.since)) : null,
      days: daysOf(state, id, today),
      parts: troubled,
    };
  });
  return {
    at: now,
    heard: state.tick || null,
    services,
    incidents: [...kept.incidents].sort((a, b) => b.start - a.start).slice(0, 30)
      .map(({ id, service, state: level, affected, start, end, words: w }) => ({ id, service, state: level, affected, start, end, words: w })),
    notices: (kept.notices ?? []).filter((n) => n.to > now).map(({ from, to, words: w }) => ({ from, to, words: w })),
  };
}

export { meaning };
