// The text of a picture that is open, or of a scanned page (docs/design/
// photos-text.md): read on this device, laid over the picture (over.js). An
// app hands over what it has and what it does with what is taken:
//
//   const reading = readings(invoke, { open, search, words });   words: its Translate (kit/translate.js)
//   const r = reading(told);       one file open; `told` when `r.has` or `r.can` changed
//   r.over(box, () => blob)        a picture, and its bytes
//   r.page(box, { session, page, scale }, host)   a page with no words of its own
//   r.press(); r.leave();
//
// Read by itself where what reads is on this device. Where it is not, it is
// fetched at a press, never for a picture that was only looked at
"use strict";

const AGAIN = 2000; // ms until it is asked again whether what reads is here
const MOST = 3072; // pixels of a picture's longer side: small print is still read

// a picture's bytes as the reader takes them: a JPEG, no larger than it needs
async function sent(blob) {
  const whole = await createImageBitmap(blob), by = Math.min(1, MOST / Math.max(whole.width, whole.height));
  const c = Object.assign(document.createElement("canvas"), { width: Math.max(1, Math.round(whole.width * by)), height: Math.max(1, Math.round(whole.height * by)) });
  const pen = c.getContext("2d");
  // what is clear is white, as on the page
  pen.fillStyle = "#fff"; pen.fillRect(0, 0, c.width, c.height);
  pen.drawImage(whole, 0, 0, c.width, c.height);
  whole.close();
  const url = c.toDataURL("image/jpeg", 0.92);
  c.width = c.height = 0;
  return url.slice(url.indexOf(",") + 1);
}

export function readings(invoke, acts = {}) {
  const ask = (action) => invoke("reading", { action });
  return (told = () => {}) => {
    let able = null, left = false, now = null, over = null, asked = false, turn = 0;
    const clear = () => { over?.leave(); over = null; };

    async function read() {
      const mine = ++turn, { box, what, shape, host } = now;
      const gone = () => left || mine !== turn || !box.isConnected;
      r.busy = asked;
      try {
        able = await ask({ do: "able" });
        if (gone() || !able.can) return;
        told();
        if (!able.here && !asked) return;
        const action = await what();
        let got;
        do {
          if (got) await new Promise((go) => { setTimeout(go, AGAIN); });
          if (gone()) return;
          got = await ask({ ...action, asked });
        } while (got.soon);
        if (gone()) return;
        r.none = !got.lines?.length;
        if (r.none) return;
        const { over: lay } = await import("./over.js");
        acts.words?.ready(); // (the text does not wait for it)
        if (gone()) return;
        over = lay(box, got.lines, { ...acts, host }, shape?.());
        if (asked) over.all();
      } catch (e) {
        // without its text the picture is as good
        console.info("reading:", e);
      } finally { if (mine === turn) { r.busy = asked = false; told(); } }
    }
    const begin = (next) => { clear(); now = next; r.none = false; read(); };
    const r = {
      busy: false,
      none: false,
      /** whether this device reads; known once something is open */
      get can() { return Boolean(able?.can && now); },
      get has() { return Boolean(over); },
      over(box, blob, { shape, host } = {}) { begin({ box, shape, host, what: async () => ({ do: "picture", picture: await sent(await blob()) }) }); },
      page(box, at, host) { begin({ box, host, what: async () => ({ do: "page", ...at }) }); },
      /** nothing of it is open any more, and something else may be next */
      shut() { if (!now) return; clear(); turn++; now = null; ask({ do: "stop" }).catch(() => {}); told(); }, // locked: it ended with that
      /** all of its text taken; read first, where it was not */
      press() {
        if (over) { over.all(); return; }
        if (!now || r.busy) return;
        asked = true;
        read();
        told();
      },
      leave() { left = true; r.shut(); },
    };
    return r;
  };
}
