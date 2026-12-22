// The admins' page: each box, what is wrong with it and its history, and each
// service's typed errors (docs/design/uptime.md). Admins only; never the
// members' page
import { h, pill, date, clock } from './view.js';
import { SERVICES } from './types.js';

const when = (t) => `${date(t)}, ${clock(t)}`;
export const errorName = (e) => (e.kind === 'own' ? e.of : e.of ? `${e.kind}: ${e.of}` : e.kind);

export function boxRows(boxes) {
  if (!boxes.length) return h('p', { class: 'st-none', text: 'No boxes yet.' });
  return h('ul', { class: 'st-rows' }, ...boxes.map((b) => {
    const wrong = Object.entries(b.open ?? {});
    const errors = b.errors ?? [];
    const state = b.silent ? 'down' : wrong.length || errors.length ? 'slow' : 'working';
    return h('li', { class: 'st-row' },
      h('div', { class: 'st-line' }, h('h3', { text: b.box }), pill(state)),
      h('p', { class: 'st-said', text: b.lastReport ? `${b.silent ? 'Silent. ' : ''}Last heard ${when(b.lastReport)}` : 'Never heard' }),
      ...errors.map((e) => h('p', { class: 'st-said', text: `${SERVICES[e.service]?.name ?? e.service}: ${errorName(e.error)} since ${when(e.since)}` })),
      ...wrong.map(([check, detail]) => h('p', { class: 'st-said', text: `${check}: ${detail}` })),
      (b.history ?? []).length ? h('details', {}, h('summary', { text: 'History' }),
        ...[...b.history].reverse().map((e) => h('p', { class: 'st-said', text: `${when(e.at)}  ${e.text}` }))) : null);
  }));
}

export function errorRows(errors) {
  if (!errors.length) return h('p', { class: 'st-none', text: 'No service errors kept.' });
  return h('ul', { class: 'st-rows' }, ...[...errors].reverse().map((e) => h('li', { class: 'st-row' },
    h('div', { class: 'st-line' }, h('h3', { text: `${SERVICES[e.service]?.name ?? e.service}: ${errorName(e.error)}` }), e.to === null ? pill('down') : null),
    h('p', { class: 'st-said', text: `${e.source ? `said by ${e.source} · ` : ''}${when(e.from)}${e.to === null ? ', still' : ` to ${when(e.to)}`}` }))));
}
