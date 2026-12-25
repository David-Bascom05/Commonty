// commonty.org/status: the controller's answer read, drawn, and read again
// every five minutes while the page is looked at (the day's requests allow no
// more). Nothing about the reader is sent or kept
import { view } from './answer.js';
import { clock, h, headline, incidentList, METHOD, serviceRows } from './view.js';

const at = document.getElementById('status');

function draw(v) {
  const head = headline(v);
  at.replaceChildren(
    h('div', { class: `st-head ${head.tone}` }, h('span', { class: 'st-dot', 'aria-hidden': 'true' }), h('h1', { text: head.words })),
    serviceRows(v),
    h('p', { class: 'st-method', text: METHOD }),
    h('h2', { class: 'st-h', text: 'Past incidents' }),
    incidentList(v),
    h('p', { class: 'st-method', text: `Updated ${clock(v.at)}` }));
}

let shown = false;
async function load() {
  try {
    const answer = await fetch('https://controller.commonty.org/v2/status', { credentials: 'omit' });
    const v = answer.ok ? view(await answer.json()) : null;
    if (!v) throw new Error('not an answer');
    draw(v);
    shown = true;
  } catch {
    // what was drawn stays, with the time it is from
    if (!shown) at.replaceChildren(h('div', { class: 'st-head down' }, h('span', { class: 'st-dot' }), h('h1', { text: 'Status can’t be read right now' })));
  }
}
load();
setInterval(() => { if (!document.hidden) load(); }, 300_000);
