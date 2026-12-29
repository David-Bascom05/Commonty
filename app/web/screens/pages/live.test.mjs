import test from "node:test";
import assert from "node:assert/strict";

import { mayShow, showing, showsHere, shapeOf } from "./live.js";

test("only a website by its name over https is shown", () => {
  assert.equal(mayShow("https://example.com/a?b#c"), "https://example.com/a?b#c");
  for (const no of ["http://example.com", "https://127.0.0.1/", "https://[::1]/", "https://2130706433/", "https://0x7f.1/", "https://localhost/", "https://tauri.localhost/", "https://box.local/", "https://nas.lan/", "https://a@example.com/", "https://a:b@example.com/", "https://example.com:8443/",
    "tauri://localhost", "javascript:alert(1)", "data:text/html,x", "blob:https://example.com/x", "file:///etc/passwd", "about:blank", "example.com", "", null]) assert.equal(mayShow(no), null, String(no));
});

test("a site's address for being shown", () => {
  const to = {
    "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=43s": "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?start=43",
    "https://youtu.be/dQw4w9WgXcQ": "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ",
    "https://m.youtube.com/shorts/dQw4w9WgXcQ": "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ",
    "https://vimeo.com/76979871": "https://player.vimeo.com/video/76979871",
    "https://www.loom.com/share/abc123": "https://www.loom.com/embed/abc123",
    "https://open.spotify.com/track/xyz?si=1": "https://open.spotify.com/embed/track/xyz",
    "https://codepen.io/ann/pen/AbCd": "https://codepen.io/ann/embed/AbCd?default-tab=result",
    "https://www.figma.com/design/k1/Plan": "https://www.figma.com/embed?embed_host=share&url=https%3A%2F%2Fwww.figma.com%2Fdesign%2Fk1%2FPlan",
    "https://www.google.com/maps/place/Eiffel+Tower/@48.8584,2.2945,17z/data=x": "https://www.google.com/maps?q=Eiffel%20Tower&z=17&output=embed",
    "https://www.google.com/maps/@48.8584,2.2945,15.5z": "https://www.google.com/maps?q=48.8584%2C2.2945&z=16&output=embed",
    "https://example.com/page": "https://example.com/page",
    "http://example.com/page": null,
  };
  for (const [from, want] of Object.entries(to)) assert.equal(showing(from), want, from);
  assert.match(showing("https://www.openstreetmap.org/#map=12/52.52/13.405"), /^https:\/\/www\.openstreetmap\.org\/export\/embed\.html\?bbox=13\.31\d+%2C52\.47\d+%2C13\.49\d+%2C52\.56\d+$/);
  // a name with something else in it is no film
  assert.equal(showing("https://youtu.be/%22%3E"), "https://youtu.be/%22%3E");
  assert.equal(shapeOf(showing("https://youtu.be/dQw4w9WgXcQ")), "film");
});

test("no website is shown in a page on Android, whatever its address", () => {
  assert.equal(showsHere("Mozilla/5.0 (Linux; Android 15; Pixel 8; wv) AppleWebKit/537.36"), false);
  for (const agent of ["Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)", "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)"]) assert.equal(showsHere(agent), true);
});
