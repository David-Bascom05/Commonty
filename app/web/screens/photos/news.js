// News from a shared album (docs/design/photos-shared-albums.md, News): its switch on this
// device, and that the person looked at it
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/iconbutton.js";
import { invoke, fail } from "../../app.js";

const ask = (what, album, more) => invoke("photos", { action: { do: what, album, ...more } });

/** what is on the screen now is no news: nothing is said of it */
export const looked = (album) => { ask("sharedLooked", album).catch(fail); };

/** the album's switch: pressed while its news is said */
export function bell(album) {
  const b = el("c-iconbutton", { icon: "bell", label: "News from this album", disabled: true });
  const took = (r) => { b.pressed = r.on; b.disabled = false; };
  b.addEventListener("click", () => {
    const on = !b.pressed;
    b.pressed = on;
    ask("sharedNewsSet", album, { on }).then(took, (e) => { b.pressed = !on; fail(e); });
  });
  ask("sharedNews", album).then(took, fail);
  return b;
}
