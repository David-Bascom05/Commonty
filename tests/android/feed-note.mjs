// The storage Worker's side of the emulator's locked-preview test
// (tests/android/walk.sh): a preview of an album as a member's app sealed it
// (the app printed it), sealed once more to the phone's notify key with the
// Worker's own code, as its wakes put it in an FCM message's `n`. Printed
// for the test to hand to the app as the FCM data. The whole request path
// (handles, wakes, refusals) is workers/storage/worker.test.mjs's.
//   node feed-note.mjs <workers> <notify key, hex> <preview, hex>
const [dir, notify, note] = process.argv.slice(2);
const { sealNotify, NOTIFY_KEY, MOST_NOTE } = await import(`${dir}/storage/worker.js`);
if (!NOTIFY_KEY.test(notify)) throw new Error('not a notify key');
const unhex = (s) => Uint8Array.from(s.match(/../g) ?? [], (h) => parseInt(h, 16));
const preview = unhex(note);
if (preview.length > MOST_NOTE) throw new Error('a preview too long');
const sealed = await sealNotify(unhex(notify), 'wake', preview);
process.stdout.write(Buffer.from(sealed).toString('base64'));
