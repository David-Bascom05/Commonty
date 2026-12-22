// status.commonty.org: the answer read, drawn, and read again every minute.
// Nothing about the reader is sent or kept
import { headline, incidentList, METHOD, notices, read, serviceRows, h, clock } from '/status/view.js';

const at = document.getElementById('status');

export function draw(into, v) {
  const head = headline(v);
  into.replaceChildren(
    h('div', { class: `st-head ${head.tone}` }, h('span', { class: 'st-dot', 'aria-hidden': 'true' }), h('h1', { text: head.words })),
    ...notices(v),
    serviceRows(v),
    h('p', { class: 'st-method', text: METHOD }),
    h('h2', { class: 'st-h', text: 'Past incidents' }),
    incidentList(v),
    h('p', { class: 'st-method', text: `Updated ${clock(v.at)}` }));
}

let shown = false;
async function load() {
  try {
    const answer = await fetch('/status.json', { credentials: 'omit' });
    const v = answer.ok ? read(await answer.json()) : null;
    if (!v) throw new Error('not an answer');
    draw(at, v);
    shown = true;
  } catch {
    if (!shown) at.replaceChildren(h('div', { class: 'st-head down' }, h('span', { class: 'st-dot' }), h('h1', { text: 'The status page can’t be read right now' })));
  }
}
load();
setInterval(() => { if (!document.hidden) load(); }, 60_000);
