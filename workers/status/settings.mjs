// The status Worker's modules and bindings, as deploy.sh uploads them; the keys
// are the fleet's public ones (fleet/fleet.json)
//   node settings.mjs > settings.json
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

export const MODULES = ['status/worker.js', 'status/core.js', 'status/rows.js', 'status/beat.js', 'status/types.js',
  'status/admin.js', 'unlock/worker.js'];
// source of beats or words, by the binding the Worker asks it over (worker.js)
export const SERVICES_BOUND = { USERS: 'commonty-users', MAIL_SERVICE: 'commonty-mail-v2', STORAGE: 'commonty-os-storage',
  ALERTS: 'commonty-os-alerts', CONTROLLER: 'commonty-controller', SITE: 'commonty-site' };

export function settings(fleet, { probes = '{}', to = '', first = false } = {}) {
  const text = (name, value) => ({ type: 'plain_text', name, text: value });
  const mail = to
    ? [{ type: 'send_email', name: 'MAIL' }, text('FROM', 'status@commonty.org'), text('TO', to)]
    : [];
  return {
    main_module: 'status/worker.js',
    modules: MODULES,
    bindings: [
      { type: 'durable_object_namespace', name: 'STATUS', class_name: 'Status' },
      ...Object.entries(SERVICES_BOUND).map(([name, service]) => ({ type: 'service', name, service })),
      text('ADMIN_KEYS', fleet.adminKeys.join('\n')),
      text('USERS_KEY', fleet.usersNamesKey),
      text('FLEET_ID', fleet.usersOwner),
      text('PROBES', JSON.stringify(JSON.parse(probes))),
      ...mail,
    ],
    ...(first ? { migrations: { new_tag: 'v1', new_sqlite_classes: ['Status'] } } : {}),
  };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const fleet = JSON.parse(readFileSync(new URL('../../fleet/fleet.json', import.meta.url), 'utf8'));
  const file = process.env.PROBES_FILE;
  console.log(JSON.stringify(settings(fleet, {
    probes: file ? readFileSync(file, 'utf8') : '{}',
    to: process.env.STATUS_MAIL_TO ?? '',
    first: Boolean(process.env.FIRST),
  })));
}
