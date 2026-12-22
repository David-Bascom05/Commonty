// The pages' rows, from each service's group (core/status)
import { ORDER, SERVICES } from './types.js';

export const COMMONTY = 'commonty';
export const ROWS = [COMMONTY, ...ORDER.filter((s) => SERVICES[s].group === 'own')];
export const PARTS = ORDER.filter((s) => SERVICES[s].group === COMMONTY);
