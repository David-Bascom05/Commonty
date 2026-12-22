// The words members read, made from the types and nowhere else
// (docs/design/uptime.md)
import { SERVICES } from './types.js';

export const STATE_WORDS = { working: 'Working', slow: 'Slow', down: 'Down' };

// "Uploads are failing", "Sending mail is slow"; a service down with nothing
// named said nothing at all
export function sentences(service, state, affected) {
  if (state === 'working') return [];
  if (!affected.length) return ['Not answering'];
  return affected.map((op) => {
    const [noun, verb] = SERVICES[service].ops[op];
    if (service === 'status') return `${noun} stopped`;
    return `${noun} ${verb} ${state === 'down' ? 'failing' : 'slow'}`;
  });
}
