// "Your things" and the alerts' switches, as the app's page draws them
// (docs/design/uptime.md). `things` is [{kind, name, state, note}], from the
// member's own lists; `alerts` is what is on, by kind
import { h, pill } from './view.js';

export const KINDS = [
  ['services', 'Services', 'When a service stops working, and when it is back'],
  ['computers', 'Computers', 'When one of yours stops by itself'],
  ['games', 'Game servers', 'When one of yours stops by itself'],
  ['sites', 'Sites', 'When one of yours stops by itself'],
];
const WHAT = { computers: 'Computer', games: 'Game server', sites: 'Site' };

export function thingRows(things) {
  if (!things.length) return h('p', { class: 'st-none', text: 'Your computers, game servers and sites show here.' });
  return h('ul', { class: 'st-rows' }, ...things.map((t) => h('li', { class: 'st-row' },
    h('div', { class: 'st-line' }, h('h3', { text: t.name }), t.state === 'off' ? h('span', { class: 'st-state unheard', text: 'Off' }) : pill(t.state)),
    h('p', { class: 'st-said', text: t.note ? `${WHAT[t.kind]} · ${t.note}` : WHAT[t.kind] }))));
}

export function alertRows(alerts, change) {
  return h('div', { class: 'card rows' }, ...KINDS.map(([kind, title, meta]) => {
    const toggle = h('c-toggle', { label: title });
    toggle.checked = alerts[kind] !== false;
    toggle.addEventListener('change', (e) => change(kind, e.detail));
    const row = h('c-row', { icon: kind === 'games' ? 'game' : kind === 'computers' ? 'laptop' : 'globe', title, meta });
    row.end = toggle;
    return row;
  }));
}
