// The words members read, made from the types and nowhere else
// (docs/design/uptime.md)
import { ORDER, SERVICES } from './types.js';

export const STATE_WORDS = { working: 'Working', slow: 'Slow', down: 'Down' };

// The rows of the pages: everything shared in one, first, then each app
export const COMMONTY = 'commonty';
export const ROWS = [COMMONTY, ...ORDER.filter((s) => SERVICES[s].group === 'own')];
export const PARTS = ORDER.filter((s) => SERVICES[s].group === COMMONTY);
export const rowName = (id) => (id === COMMONTY ? 'Commonty' : SERVICES[id].name);

// "Uploads are failing", "Sending mail is slow"; a service down with nothing
// named said nothing at all. A part of the Commonty row is named
export function sentences(service, state, affected) {
  if (state === 'working') return [];
  if (!affected.length) return [SERVICES[service].group === COMMONTY ? `${SERVICES[service].name}: not answering` : 'Not answering'];
  return affected.map((op) => {
    const [noun, verb] = SERVICES[service].ops[op];
    if (service === 'status') return `${noun} stopped`;
    return `${noun} ${verb} ${state === 'down' ? 'failing' : 'slow'}`;
  });
}
