// Each sample through Photos' player (app/web/screens/photos/video.js): it
// plays (its picture's size, from when) and seeks near its end, or it says
// it cannot play, with why. A sample that does neither in time fails.
import { play } from "./screens/photos/video.js";

const samples = new URLSearchParams(location.search).get("s").split(",");
const wait = (cond, ms) => new Promise((ok) => { const t0 = performance.now(); const look = () => (cond() || performance.now() - t0 > ms ? ok(cond()) : setTimeout(look, 50)); look(); });

async function check(name) {
  const source = new MediaSource();
  const video = document.createElement("video");
  video.muted = true;
  video.src = URL.createObjectURL(source);
  document.body.append(video);
  let cannot = null, started = -1;
  const t0 = performance.now();
  video.addEventListener("playing", () => { if (started < 0) started = performance.now() - t0; }, { once: true });
  const stop = play(video, source, `samples/${name}`, (why) => { cannot = why; });
  const playing = await wait(() => cannot !== null || (video.currentTime > 0.5 && video.videoWidth > 0), 20000);
  const out = { started: Math.round(started), width: video.videoWidth, height: video.videoHeight, cannot };
  if (playing && cannot === null) {
    let seeked = false;
    video.addEventListener("seeked", () => { seeked = true; }, { once: true });
    const to = Math.max(0, video.duration - 2);
    video.currentTime = to;
    out.seek = await wait(() => seeked && video.currentTime > to + 0.3, 20000);
    out.duration = Math.round(video.duration * 10) / 10;
  } else if (!playing) out.timeout = true;
  stop();
  video.remove();
  return out;
}

const results = {};
for (const s of samples) results[s] = await check(s);
await fetch("/result", { method: "POST", body: JSON.stringify(results) });
