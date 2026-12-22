// "Your things" and the alerts' switches, as the app's page draws them
// (docs/design/uptime.md). `things` is [{kind, name, state, note}], from the
// member's own lists; `alerts` is what is on, by kind
import { h, pill } from './view.js';

export const KINDS = [
  ['services', 'Services', 'When a service stops working, and when it is back'],
  ['computers', 'Computers', 'When one of yours stops by itself'],
  ['games', 'Game servers', 'When one of yours stops by itself'],
];
// sites join when the app has them
const WHAT = { computers: 'Computer', games: 'Game server' };

export function thingRows(things) {
  if (!things.length) return h('p', { class: 'st-none', text: 'Your computers and game servers show here.' });
  return h('ul', { class: 'st-rows' }, ...things.map((t) => h('li', { class: 'st-row' },
    h('div', { class: 'st-line' }, h('h3', { text: t.name }), t.state === 'off' ? h('span', { class: 'st-state unheard', text: 'Off' }) : pill(t.state)),
    h('p', { class: 'st-said', text: t.note ? `${WHAT[t.kind]} · ${t.note}` : WHAT[t.kind] }))));
}

export function alertRows(alerts, change) {
  return h('div', { class: 'card rows' }, ...KINDS.map(([kind, title, meta]) => {
    const toggle = h('c-toggle', { label: title });
    toggle.checked = alerts[kind] !== false;
    toggle.addEventListener('change', (e) => change(kind, e.detail));
    const row = h('c-row', { icon: kind === 'games' ? 'game' : kind === 'computers' ? 'laptop' : 'bell', title, meta });
    row.end = toggle;
    return row;
  }));
}

// The app's own lists as "Your things": `computers` as the computers command
// gives it, `games` as the games command's `servers`
export function fromLists(computers, games) {
  const STATE = { running: 'working', stopped: 'off', failed: 'down' };
  const thing = (kind, name, state, note) => ({ kind, name, state: STATE[state] ?? 'slow', note });
  return [
    ...(computers?.computers ?? []).filter((c) => c.state !== 'trash' && c.state !== 'purging')
      .map((c) => thing('computers', c.name, c.state, c.state === 'failed' ? String(c.failed || 'It could not run') : '')),
    ...(games?.mine ?? []).map((g) => thing('games', g.name, g.state?.state, g.state?.state === 'failed' ? String(g.state.why || 'It could not run') : '')),
  ];
}
