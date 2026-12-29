// The holiday notice (docs/design/email.md, Holiday notice): what a member's
// hold answers mail with while they are away, their devices off too. A device
// of theirs leaves the notice, signed; this service can read it, as whoever
// writes to them will, and no mail. When the answer goes, and to whom:
//
// - to a member: beside the answer to their app's /mail/deliver, with the
//   signature, which their app checks
// - to somebody outside: with Cloudflare's own reply to the mail that came,
//   and only once mail to people outside is switched on
import { hex, unhex } from './worker.js';

export const MOST_TEXT = 2000;
// so many senders are kept in mind; to more, nothing goes until the first may be answered again
export const MOST_ANSWERED = 1000;
/// one answer to each sender in this long, and one more to a new notice
export const AGAIN = 4 * 24 * 60 * 60;
const YEAR = 366 * 24 * 60 * 60;
const encoder = new TextEncoder();

// a notice as a device leaves it: `sig` is over `notice`, as text, for the
// members' apps. Null: none from now on. Throws on anything else
export function readNotice({ notice, sig }) {
  if (notice === null) return null;
  if (typeof notice !== 'string' || notice.length > 4 * MOST_TEXT || typeof sig !== 'string' || !/^[0-9a-f]{128}$/.test(sig)) throw new Error('not a notice');
  const n = JSON.parse(notice);
  const time = (t) => Number.isSafeInteger(t) && t >= 0;
  if (typeof n.text !== 'string' || !n.text.trim() || [...n.text].length > MOST_TEXT || /[\x00-\x08\x0b-\x1f\x7f]/.test(n.text)) throw new Error('its text');
  if (!time(n.from) || !time(n.until) || n.until <= n.from || n.until - n.from > YEAR || typeof n.outside !== 'boolean') throw new Error('its times');
  return n;
}

// Whether mail with this head is a person's to one of `addresses`, by RFC 3834
// and what lists and machines write: only that is answered
export function fromAPerson(fields, sender, addresses) {
  const all = (name) => fields.filter(([n]) => n.toLowerCase() === name).map(([, v]) => String(v).trim().toLowerCase());
  const has = (name) => all(name).length > 0;
  if (!sender || !/^[^@\s<>]+@[^@\s<>]+$/.test(sender)) return false;
  const local = sender.slice(0, sender.lastIndexOf('@')).toLowerCase();
  if (/^(mailer-daemon|postmaster|owner-.*|.*-(request|owner|bounces?)|bounces?([+=-].*)?|(no|do-?not)[-_.]?reply([+-].*)?|notifications?|newsletter|listserv|majordomo)$/.test(local)) return false;
  if (all('auto-submitted').some((v) => v.split(';')[0].trim() !== 'no')) return false;
  if (all('precedence').some((v) => ['bulk', 'junk', 'list'].includes(v)) || has('x-auto-response-suppress') || has('feedback-id')) return false;
  if (fields.some(([n]) => /^list-/i.test(n))) return false;
  // named in To or Cc, and not reached by a list or in secret
  const named = [...all('to'), ...all('cc'), ...all('resent-to')].join(',').match(/[^\s<>(),;:"]+@[^\s<>(),;:"]+/g) ?? [];
  return named.some((a) => addresses.includes(a));
}

// whose mail the person has in Spam or blocked, as their device leaves it:
// numbers (`skipped`), so many at most
export const MOST_SKIPPED = 1000;
export function readSkip(skip) {
  if (skip === undefined) return [];
  if (!Array.isArray(skip) || skip.length > MOST_SKIPPED || !skip.every((s) => typeof s === 'string' && /^[0-9a-f]{32}$/.test(s))) throw new Error('its senders to skip');
  return skip;
}

// an address, or "@" and its domain, as it stands in that list
export async function skipped(account, whom) {
  return hex(new Uint8Array(await crypto.subtle.digest('SHA-256', encoder.encode(`commonty mail away skip v1\n${account}\n${whom}`)))).slice(0, 32);
}

/// Whether `whom` is answered now, and the list of who was with them in it
export async function onceEach(secret, had, whom, at) {
  const left = Object.fromEntries(Object.entries(had ?? {}).filter(([, t]) => at - t < AGAIN));
  const n = await numberOf(secret, whom);
  if (left[n] !== undefined || Object.keys(left).length >= MOST_ANSWERED) return null;
  return { ...left, [n]: at };
}

// who was answered, as a number no one else can make: not their address
async function numberOf(secret, whom) {
  const key = await crypto.subtle.importKey('raw', unhex(secret), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  return hex(new Uint8Array(await crypto.subtle.sign('HMAC', key, encoder.encode(`commonty mail away v1\n${whom}`)))).slice(0, 32);
}

const b64 = (bytes) => btoa(Array.from(bytes, (b) => String.fromCharCode(b)).join(''));
const word = (s) => (/^[\x20-\x7e]*$/.test(s) ? s : [...s].reduce((parts, c) => {
  // at most 36 bytes a word, cut between characters (RFC 2047)
  const last = parts.at(-1);
  if (last && encoder.encode(last + c).length <= 36) parts[parts.length - 1] = last + c;
  else parts.push(c);
  return parts;
}, []).map((p) => `=?utf-8?B?${b64(encoder.encode(p))}?=`).join('\r\n '));

// the answer as an ordinary mail that says it is an automatic one
export function answerMail({ from, to, subject, inReplyTo, text, id, at }) {
  const lines = b64(encoder.encode(text.replace(/\r?\n/g, '\r\n'))).match(/.{1,76}/g).join('\r\n');
  return [
    `From: <${from}>`, `To: <${to}>`, `Subject: ${word(`Away: ${[...subject.replace(/[\x00-\x1f\x7f]+/g, ' ')].slice(0, 700).join('')}`.trim())}`,
    `Date: ${new Date(at * 1000).toUTCString().replace('GMT', '+0000')}`, `Message-ID: <${id}@${from.split('@')[1]}>`,
    `In-Reply-To: ${inReplyTo}`, 'Auto-Submitted: auto-replied', 'X-Auto-Response-Suppress: All',
    'MIME-Version: 1.0', 'Content-Type: text/plain; charset=utf-8', 'Content-Transfer-Encoding: base64', '', lines, '',
  ].join('\r\n');
}
