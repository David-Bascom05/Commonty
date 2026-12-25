// Saving what a person types, by itself: after a pause, at least every
// `most` ms while they go on, never more often than that, and at once when
// asked (the screen left, the app hidden or locked)
"use strict";

// `read()` takes the text as it is now; `write(text)` saves it. Writes go
// one at a time, in order; a text read is written though the screen is gone.
// `idle()` is called each time nothing is left to write
export function keeps(read, write, { pause = 300, most = 1000, idle = () => {} } = {}) {
  let timer = 0, since = 0, last = 0, out = 0, chain = Promise.resolve();
  const run = () => {
    clearTimeout(timer);
    timer = 0;
    if (!since) return chain;
    since = 0;
    last = Date.now();
    const text = read();
    out++;
    chain = chain.then(() => write(text)).catch(() => {}).then(() => { out--; if (!since && !out) idle(); });
    return chain;
  };
  return {
    changed() {
      const now = Date.now();
      since ||= now;
      clearTimeout(timer);
      timer = setTimeout(run, Math.max(last + most, Math.min(now + pause, since + most)) - now);
    },
    now: run,
    // what was typed and is not written yet, or is being written
    get waiting() { return since > 0 || out > 0; },
    // nothing more is written; what is being written is waited for
    stop() {
      clearTimeout(timer);
      since = 0;
      return chain;
    },
  };
}
