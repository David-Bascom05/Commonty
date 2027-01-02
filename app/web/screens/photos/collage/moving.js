// A collage whose videos play (docs/design/photos.md, Collages: the spec):
// its page played over the stage as it will be saved, and the video under
// "Save as". Both are made by the device, by the code that draws the page
// (app/photos/src/photos_collage_film.rs).
"use strict";

import { el, icon } from "../../../kit/dom.js";
import { adopt } from "../../../kit/style.js";

adopt("ph-collage-moving", `
.co-video { position: absolute; z-index: 4; object-fit: fill; background: #000; } /* a video's own ground, whatever the app's colours */
`);

// `ask`, `it` (model.js) and `page()` as in collage.js; `button` is shown
// where something moves, `over()` whether the collage was left
export function moving({ ask, it, page, button, middle, waits, wrong, over }) {
  let moves = 0, can = false, asked = null, video = null, turn = 0, address = null;
  const shape = () => JSON.stringify(it.now.pages.map((p) => p.tiles.map((t) => [t.photo, t.edit, t.kept])));
  const shows = (playing) => { button.ariaLabel = button.title = playing ? "Stop" : "Play"; button.replaceChildren(icon(playing ? "x" : "play", 20)); };
  function stop() {
    turn++;
    video?.remove();
    video = null;
    if (address) URL.revokeObjectURL(address);
    address = null;
    waits.textContent = "";
    shows(false);
  }
  return {
    get on() { return moves > 0 && can; },
    get playing() { return Boolean(video || button.title === "Stop"); },
    stop,
    // asked again only where its photos are others, or edited
    look() {
      const now = shape();
      if (now === asked) return;
      asked = now;
      ask({ do: "collageMoves", collage: it.now }).then((r) => { if (now !== asked || over()) return; moves = r.moves; can = r.can; button.hidden = !(moves && can); }, wrong);
    },
    async play() {
      if (this.playing) return stop();
      const mine = ++turn, p = page();
      shows(true);
      waits.textContent = "Making the video…";
      try {
        const { mp4 } = await ask({ do: "collagePlay", collage: it.now, page: p.id });
        if (mine !== turn || over()) return;
        address = URL.createObjectURL(new Blob([Uint8Array.from(atob(mp4), (c) => c.charCodeAt(0))], { type: "video/mp4" }));
        const at = middle.querySelector(".co-page").getBoundingClientRect(), m = middle.getBoundingClientRect();
        video = el("video", { className: "co-video", autoplay: true, loop: true, muted: true, playsInline: true, src: address, onclick: stop, onerror: () => { stop(); wrong("This video can't be played here"); } });
        Object.assign(video.style, { left: `${at.left - m.left}px`, top: `${at.top - m.top}px`, width: `${at.width}px`, height: `${at.height}px` });
        middle.append(video);
        waits.textContent = "";
      } catch (e) { if (mine === turn) { stop(); wrong(e); } }
    },
  };
}
