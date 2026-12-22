// The app's Status page and the admins' box health, drawn from what they are
// given (the app's screen and the mockup call these; docs/design/uptime.md)
import { clock, date, h, headline, incidentList, METHOD, notices, serviceRows } from './view.js';
import { alertRows, thingRows } from './things.js';
import { boxRows, errorRows } from './health.js';

// An answer kept from before is shown at once, saying how old it is once that
// is more than a few minutes
export function ageWords(at, now) {
  if (now - at < 300) return null;
  return `As of ${date(at)}, ${clock(at)}`;
}

export function statusPage(view, { things = [], alerts = {}, change = () => {}, now = Math.floor(Date.now() / 1000) } = {}) {
  const top = [];
  if (!view) top.push(h('p', { class: 'st-none', text: 'Status can’t be read right now.' }));
  else {
    const head = headline(view);
    const age = ageWords(view.at, now);
    top.push(h('div', { class: `st-head ${head.tone}` }, h('span', { class: 'st-dot', 'aria-hidden': 'true' }), h('h2', { text: head.words })),
      ...(age ? [h('p', { class: 'st-age', text: age })] : []),
      ...notices(view), serviceRows(view), h('p', { class: 'st-method', text: METHOD }));
  }
  return h('div', { class: 'st' }, ...top,
    h('h2', { class: 'st-h', text: 'Your things' }), thingRows(things),
    h('h2', { class: 'st-h', text: 'Tell me' }), alertRows(alerts, change),
    ...(view ? [h('h2', { class: 'st-h', text: 'Past incidents' }), incidentList(view)] : []));
}

export function healthPage({ boxes = [], errors = [], parts = [], at = 0 }) {
  return h('div', { class: 'st' },
    h('h2', { class: 'st-h', text: 'Parts of Commonty' }), serviceRows({ at, heard: at, services: parts }),
    h('h2', { class: 'st-h', text: 'Boxes' }), boxRows(boxes),
    h('h2', { class: 'st-h', text: 'Service errors' }), errorRows(errors));
}
