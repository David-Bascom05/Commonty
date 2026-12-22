// Why the app's Status page has no fresh answer (docs/design/uptime.md): what
// it says, told apart, so a fault of its own is never taken for a quiet line
export const PROBLEMS = {
  waiting: 'Asking for status…',
  offline: 'No connection to the status page.',
  refused: 'The status page’s answer was refused.',
  old: 'The status page’s answer is too old to trust.',
  fault: 'Something in this page went wrong.',
};

// an error of the app's own fetch (service_status.rs): "offline: …" or
// "refused: …"; anything else is a fault here
export function problemOf(error) {
  const kind = String(error).split(':')[0];
  return kind === 'offline' || kind === 'refused' ? kind : 'fault';
}
