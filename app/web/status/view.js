// The status rows and incidents, as the public page, the app and the mockup
// draw them (docs/design/uptime.md). Everything is set as text; nothing from
// an answer is ever markup
import { SERVICES } from './types.js';
import { COMMONTY, ROWS, rowName, sentences, STATE_WORDS } from './words.js';

const DAY = 86400;

export function h(tag, props = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === 'text') e.textContent = v;
    else if (k === 'class') e.className = v;
    else if (k.startsWith('on')) e[k] = v;
    else if (k.startsWith('data-')) e.dataset[k.slice(5)] = v;
    else e[k === 'aria-hidden' ? 'ariaHidden' : k === 'aria-label' ? 'ariaLabel' : k] = v;
  }
  e.append(...children.filter((c) => c !== null && c !== undefined && c !== false));
  return e;
}

// The answer as the pages take it, or null: the types' services, operations
// and states only, so nothing else is ever shown, least of all as working.
// `unreadable` says which part of an answer is not that, or null
export function unreadable(v) {
  const state = (s) => s === null || Object.hasOwn(STATE_WORDS, s);
  const time = (t) => t === null || (Number.isSafeInteger(t) && t >= 0);
  const known = (service, ops) => Object.hasOwn(SERVICES, service) && Array.isArray(ops) && ops.every((o) => Object.hasOwn(SERVICES[service].ops, o));
  const text = (w) => typeof w === 'string' && w.length <= 400;
  const row = (s) => (s.service === COMMONTY
    ? Array.isArray(s.parts) && s.parts.every((p) => known(p.service, p.affected) && state(p.state))
    : Object.hasOwn(SERVICES, s.service) && known(s.service, s.affected));
  const days = (d) => d === null || (Array.isArray(d) && d.length === 4 && d.every((n) => Number.isFinite(n) && n >= 0));
  if (!v || !Number.isSafeInteger(v.at) || !time(v.heard) || ![v.services, v.incidents, v.notices].every(Array.isArray)) return 'not a status answer';
  const s = v.services.find((s) => !(s && row(s) && state(s.state) && time(s.since) && Array.isArray(s.days) && s.days.length <= 90 && s.days.every(days)));
  if (s !== undefined) return `the row of ${String(s?.service).slice(0, 40)}`;
  const i = v.incidents.find((i) => !(i && known(i.service, i.affected) && state(i.state) && time(i.start) && time(i.end) && text(i.words)));
  if (i !== undefined) return `an incident of ${String(i?.service).slice(0, 40)}`;
  if (!v.notices.every((n) => n && time(n.from) && time(n.to) && text(n.words))) return 'a notice';
  return null;
}

export const read = (v) => (unreadable(v) === null ? v : null);

const list = (names) => (names.length < 3 ? names.join(' and ') : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`);

// the current state first, in plain words
export function headline(v) {
  const rows = v.services;
  if (rows.some((s) => s.state === null)) return { tone: 'down', words: 'We can’t hear our services right now' };
  const names = (state) => rows.filter((s) => s.state === state).map((s) => rowName(s.service));
  const [down, slow] = [names('down'), names('slow')];
  // only something shared is in trouble: say which
  const bad = rows.filter((s) => s.state !== 'working');
  if (bad.length === 1 && bad[0].service === COMMONTY) return { tone: bad[0].state, words: said(bad[0])[0] };
  if (down.length > 3) return { tone: 'down', words: 'Several things are down' };
  if (down.length) return { tone: 'down', words: `${list(down)} ${down.length > 1 ? 'are' : 'is'} down` };
  if (slow.length > 3) return { tone: 'slow', words: 'Several things are slow' };
  if (slow.length) return { tone: 'slow', words: `${list(slow)} ${slow.length > 1 ? 'are' : 'is'} slow` };
  return { tone: 'working', words: 'Everything is working' };
}

// what a row says is wrong: the Commonty row, which parts
export const said = (row) => (row.service === COMMONTY
  ? row.parts.flatMap((p) => sentences(p.service, p.state, p.affected))
  : sentences(row.service, row.state, row.affected));

export const date = (t) => new Date(t * 1000).toLocaleDateString(undefined, { day: 'numeric', month: 'short' });
export const clock = (t) => new Date(t * 1000).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
export function lasting(seconds) {
  const m = Math.max(1, Math.round(seconds / 60));
  if (m < 60) return `${m} min`;
  if (m < 48 * 60) return `${Math.floor(m / 60)} h${m % 60 ? ` ${m % 60} min` : ''}`;
  return `${Math.round(m / 1440)} days`;
}

// (working + slow) of the time listened; rounded down, so 100% means no
// downtime at all. Null with nothing to count
export function share(days) {
  let up = 0; let all = 0;
  for (const d of days) if (d) { up += d[0] + d[1]; all += d[0] + d[1] + d[2]; }
  return all ? Math.floor((up / all) * 10000) / 100 : null;
}

export function dayWords(t, d) {
  if (!d) return `${date(t)}: not there yet`;
  const [, slow, down, unheard] = d;
  const said = [down && `down ${lasting(down)}`, slow && `slow ${lasting(slow)}`, unheard && `not heard ${lasting(unheard)}`].filter(Boolean);
  return `${date(t)}: ${said.join(', ') || 'working'}`;
}

function bar(row, at) {
  const first = Math.floor(at / DAY) - row.days.length + 1;
  const cells = row.days.map((d, i) => {
    const tone = !d ? 'blank' : d[2] ? 'down' : d[1] ? 'slow' : d[3] ? 'unheard' : 'working';
    return h('span', { class: `st-day ${tone}`, title: dayWords((first + i) * DAY, d) });
  });
  const bad = row.days.filter((d) => d && d[2]).length;
  return h('div', { class: 'st-bar', role: 'img', 'aria-label': `Last 90 days: ${bad ? `down on ${bad}` : 'never down'}` }, ...cells);
}

export function pill(state) {
  const tone = state ?? 'unheard';
  return h('span', { class: `st-state ${tone}` }, h('span', { class: 'st-dot', 'aria-hidden': 'true' }), state ? STATE_WORDS[state] : 'Not heard');
}

export function serviceRows(v) {
  const order = (id) => (ROWS.includes(id) ? ROWS.indexOf(id) : ROWS.length);
  const rows = [...v.services].sort((a, b) => order(a.service) - order(b.service));
  return h('ul', { class: 'st-rows' }, ...rows.map((row) => {
    const pct = share(row.days);
    const words = row.state === null ? [`Not heard since ${v.heard ? clock(v.heard) : 'we started'}`] : said(row);
    const since = row.since !== null && words.length ? ` since ${clock(row.since)}` : '';
    return h('li', { class: 'st-row', 'data-service': row.service },
      h('div', { class: 'st-line' }, h('h3', { text: row.service === COMMONTY ? 'Commonty' : SERVICES[row.service].name }), pill(row.state)),
      words.length ? h('p', { class: 'st-said', text: `${words.join('. ')}${since}` }) : null,
      bar(row, v.at),
      h('div', { class: 'st-ends' }, h('span', { text: '90 days ago' }), h('span', { text: pct === null ? '' : `${pct}%` }), h('span', { text: 'Today' })));
  }));
}

export function incidentList(v) {
  if (!v.incidents.length) return h('p', { class: 'st-none', text: 'No incidents in the last 90 days.' });
  return h('ol', { class: 'st-incidents' }, ...v.incidents.map((i) => {
    const when = i.end === null ? `Since ${date(i.start)}, ${clock(i.start)}`
      : `${date(i.start)}, ${clock(i.start)} to ${date(i.end) === date(i.start) ? '' : `${date(i.end)}, `}${clock(i.end)} · ${lasting(i.end - i.start)}`;
    return h('li', { class: `st-incident${i.end === null ? ' open' : ''}` },
      h('h3', { text: SERVICES[i.service].name }),
      h('p', { class: 'st-when', text: when }),
      h('p', { text: `${sentences(i.service, i.state, i.affected).join('. ')}.` }),
      i.words ? h('p', { class: 'st-words', text: i.words }) : null);
  }));
}

export const notices = (v) => v.notices.map((n) => h('p', { class: 'st-notice', role: 'note', text: `Planned work, ${date(n.from)} ${clock(n.from)} to ${clock(n.to)}. ${n.words}` }));

export const METHOD = 'Share of the time we listened that it worked. Planned work counts too.';

// the app's screens, by the row that speaks for each
const ROW_OF = { Files: 'files', Photos: 'photos', Movies: 'movies', Mail: 'mail', Git: 'git', Games: 'computers', Computers: 'computers' };
// a kept answer older than this says nothing about now
export const STALE = 2 * 3600;

// What the app shows outside the status page: a mark on the person's picture
// while something is down, and words only when what they are using (a screen's
// `service`) is down or slow
export function marks(v, service, now) {
  if (!v || now - v.at > STALE) return { mark: false, words: null };
  const mark = v.services.some((s) => s.state === 'down');
  const row = v.services.find((s) => s.service === ROW_OF[service]);
  const bad = row && (row.state === 'down' || row.state === 'slow');
  return { mark, words: bad ? said(row).join('. ') || `${rowName(row.service)} is ${row.state}` : null };
}
