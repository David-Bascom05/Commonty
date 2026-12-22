// The clickable mockup: the pages' own drawing code on made-up data
import '../../../app/web/kit/button.js';
import '../../../app/web/kit/header.js';
import '../../../app/web/kit/row.js';
import '../../../app/web/kit/toggle.js';
import { h, headline, incidentList, marks, METHOD, notices, serviceRows } from '../../../app/web/status/view.js';
import { healthPage, statusPage } from '../../../app/web/status/page.js';
import { COMMONTY, PARTS, ROWS } from '../../../app/web/status/words.js';

const DAY = 86400;
const now = Math.floor(Date.now() / 1000);
const today = Math.floor(now / DAY);
const born = { movies: 40, computers: 62 };
const troubles = { files: { 71: [0, 1500] }, photos: { 71: [0, 1500] }, mail: { 22: [5400, 0] }, git: { 9: [0, 600] }, network: { 55: [2400, 0] }, 'sign-in': { 55: [2400, 0] }, status: { 33: [0, 900] }, commonty: { 33: [0, 900], 55: [2400, 0] } };

function days(service) {
  return Array.from({ length: 90 }, (_, i) => {
    if (i < 90 - (born[service] ?? 90)) return null;
    const [slow, down] = troubles[service]?.[i] ?? [0, 0];
    const unheard = service !== 'status' && service !== COMMONTY && i === 33 ? 900 : 0;
    return [DAY - slow - down - unheard, slow, down, unheard];
  });
}

function view(kind) {
  const bad = kind === 'trouble' ? { files: ['down', ['upload']], photos: ['down', ['upload']], mail: ['slow', ['send']], 'sign-in': ['down', ['sign-in']], website: ['slow', ['download']] } : {};
  const stopped = kind === 'silent';
  const part = (service) => {
    const [state, affected] = bad[service] ?? ['working', []];
    if (stopped && service === 'status') return { service, state: 'down', affected: ['listen'], since: now - 900 };
    return { service, state: stopped ? null : state, affected, since: bad[service] ? now - 1260 : null };
  };
  const services = ROWS.map((id) => {
    if (id !== COMMONTY) return { ...part(id), days: days(id) };
    const parts = PARTS.map(part).filter((p) => p.state !== null && p.state !== 'working');
    const state = parts.some((p) => p.state === 'down') ? 'down' : parts.length ? 'slow' : 'working';
    return { service: id, state, affected: [], since: parts.length ? Math.min(...parts.map((p) => p.since)) : null, days: days(id), parts };
  });
  const past = [
    { id: 4, service: 'sign-in', state: 'slow', affected: ['sign-in'], start: now - 35 * DAY, end: now - 35 * DAY + 2400, words: '' },
    { id: 3, service: 'files', state: 'down', affected: ['upload'], start: now - 19 * DAY, end: now - 19 * DAY + 1500, words: 'A disk filled up. Nothing was lost.' },
    { id: 2, service: 'mail', state: 'slow', affected: ['send'], start: now - 68 * DAY, end: now - 68 * DAY + 5400, words: '' },
  ];
  const open = Object.entries(bad).map(([service, [state, affected]], i) => ({ id: 10 + i, service, state, affected, start: now - 1260, end: null, words: service === 'files' ? 'We are adding room now.' : '' }));
  return { at: now, heard: kind === 'silent' ? now - 900 : now, services, incidents: [...open, ...past], notices: kind === 'good' ? [{ from: now + 2 * DAY, to: now + 2 * DAY + 3600, words: 'Mail may be slow.' }] : [] };
}

const things = (kind) => [
  { kind: 'computers', name: 'Workbench', state: 'working', note: 'Running' },
  { kind: 'computers', name: 'Old laptop', state: 'off', note: 'You turned it off' },
  { kind: 'games', name: 'Weekend world', state: kind === 'trouble' ? 'down' : 'working', note: kind === 'trouble' ? 'Stopped by itself' : 'Running' },
];

const health = (kind) => ({
  at: now,
  parts: PARTS.map((service) => ({ service, state: kind === 'trouble' && service === 'sign-in' ? 'down' : kind === 'trouble' && service === 'website' ? 'slow' : 'working',
    affected: kind === 'trouble' && service === 'sign-in' ? ['sign-in'] : kind === 'trouble' && service === 'website' ? ['download'] : [],
    since: kind === 'trouble' && (service === 'sign-in' || service === 'website') ? now - 1260 : null, days: days(service) })),
  boxes: [
    { box: 'kitchen', silent: false, lastReport: now - 240, open: {}, errors: [], history: [{ at: now - 3 * DAY, text: 'disk warning cleared' }] },
    { box: 'attic', silent: false, lastReport: now - 500, open: kind === 'good' ? {} : { disk: '96% full' }, errors: kind === 'good' ? [] : [{ service: 'files', error: { kind: 'own', of: 'storage-full' }, since: now - 1260 }], history: [{ at: now - 1260, text: 'disk: 96% full' }] },
    { box: 'cellar', silent: kind !== 'good', lastReport: kind === 'good' ? now - 60 : now - 4 * 3600, open: {}, errors: [], history: [] },
  ],
  errors: [
    { service: 'mail', source: 'mail', error: { kind: 'some-failing', of: 'send' }, from: now - 68 * DAY, to: now - 68 * DAY + 5400 },
    ...(kind === 'good' ? [] : [{ service: 'files', source: 'boxes', error: { kind: 'own', of: 'storage-full' }, from: now - 1260, to: null }]),
  ],
});

const alerts = { games: false };

// the app's own header: the mark, the menu, and the banner where it applies
function appBar(page, v) {
  const bar = document.getElementById('app-bar');
  if (page === 'public') { bar.replaceChildren(); return; }
  const service = { menu: 'Commonty', using: 'Files', app: 'Status', admin: 'Settings' }[page];
  const { mark, words } = marks(v, service, now);
  const header = document.createElement('c-header');
  header.update({ service, name: 'david', search: false });
  header.setMark(mark);
  bar.replaceChildren(header, ...(page === 'using' && words ? [h('div', { class: 'banner' }, h('span', { text: `${words}.` }), h('a', { href: '?page=app&now=trouble', text: 'See status', style: 'color: inherit' }))] : []));
  if (page === 'menu') header.open();
}
const $ = (id) => document.getElementById(id);

function draw() {
  const [page, kind, look] = [$('page').value, $('now').value, $('look').value];
  if (look) document.documentElement.dataset.theme = look;
  else delete document.documentElement.dataset.theme;
  const v = view(kind);
  appBar(page, v);
  if (page === 'menu' || page === 'using') $('page-body').replaceChildren(h('h2', { class: 'st-h', text: page === 'menu' ? 'Home' : 'Files' }),
    h('p', { class: 'st-none', text: page === 'menu'
      ? 'A dot on your picture while something is down. Status is in its menu; it is not an app.'
      : 'A line at the top only where what you are using is affected.' }));
  else if (page === 'app') $('page-body').replaceChildren(statusPage(v, { things: things(kind), alerts, change: (k, on) => { alerts[k] = on; }, now }));
  else if (page === 'admin') $('page-body').replaceChildren(healthPage(health(kind)));
  else {
    const head = headline(v);
    $('page-body').replaceChildren(h('p', { class: 'brand', text: 'Commonty status' }), h('div', { class: 'st' },
      h('div', { class: `st-head ${head.tone}` }, h('span', { class: 'st-dot' }), h('h1', { text: head.words })),
      ...notices(v), serviceRows(v), h('p', { class: 'st-method', text: METHOD }), h('h2', { class: 'st-h', text: 'Past incidents' }), incidentList(v)));
  }
}

const start = new URLSearchParams(location.search);
for (const id of ['page', 'now', 'look']) {
  if (start.get(id)) $(id).value = start.get(id);
  $(id).onchange = draw;
}
draw();
