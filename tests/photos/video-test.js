// Each sample through Photos' player (app/web/screens/photos/video.js): it
// plays (its picture's size, from when) and seeks near its end, or it says
// it cannot play, with why. A sample that does neither in time fails.
//
// How fast it starts is told by what the player does before its first
// picture, which does not depend on the machine: the requests it makes, the
// bytes it asks for and gets, the parts it appends, and the order of its
// steps. Those are counted here (a wrapped fetch and appendBuffer) and held
// to exact limits by video-test.sh. The time is printed, and judged only
// against a bare <video> of the same file, in the same page and run.
const params = new URLSearchParams(location.search);
// the player under test; the script also runs its own deliberately slower copies (video-test.sh)
const { play } = await import(`./screens/photos/${params.get("player") ?? "video.js"}`);

const samples = params.get("s").split(",");
const late = params.has("late");
const wait = (cond, ms) => new Promise((ok) => { const t0 = performance.now(); const look = () => (cond() || performance.now() - t0 > ms ? ok(cond()) : setTimeout(look, 50)); look(); });

// what the player does, in order, with the time of each (for reading, not for limits)
let log = [];
const note = (what, more = {}) => log.push({ what, at: Math.round(performance.now() * 10) / 10, ...more });

const realFetch = window.fetch.bind(window);
window.fetch = (url, init) => {
  if (!String(url).includes("samples/")) return realFetch(url, init);
  const range = new Headers(init?.headers).get("range") ?? "";
  const m = /bytes=(\d+)-(\d*)/.exec(range);
  const asked = m ? [Number(m[1]), m[2] === "" ? null : Number(m[2])] : null;
  const n = log.filter((e) => e.what === "request").length + 1;
  note("request", { n, from: asked?.[0] ?? 0, to: asked?.[1] });
  return realFetch(url, init).then((r) => {
    const t = r.clone();
    t.arrayBuffer().then((ab) => note("response", { n, bytes: ab.byteLength, status: r.status }));
    return r;
  });
};
const realAdd = MediaSource.prototype.addSourceBuffer;
MediaSource.prototype.addSourceBuffer = function (mime) { note("track"); return realAdd.call(this, mime); };
const realAppend = SourceBuffer.prototype.appendBuffer;
SourceBuffer.prototype.appendBuffer = function (data) { note("append", { bytes: data.byteLength }); return realAppend.call(this, data); };

// the same file in a bare video element: what this machine can do at best, without our player
async function bare(name) {
  const video = document.createElement("video");
  video.muted = true;
  video.src = `samples/${name}`;
  document.body.append(video);
  const t0 = performance.now();
  let started = -1;
  video.addEventListener("playing", () => { if (started < 0) started = performance.now() - t0; }, { once: true });
  video.play().catch(() => {});
  await wait(() => started >= 0, 20000);
  video.remove();
  return Math.round(started);
}

async function check(name) {
  log = [];
  const source = new MediaSource();
  const video = document.createElement("video");
  video.muted = true;
  const open = () => { video.src = URL.createObjectURL(source); };
  if (!late) open();
  document.body.append(video);
  source.addEventListener("sourceopen", () => note("sourceopen"), { once: true });
  let cannot = null, started = -1;
  const t0 = performance.now();
  video.addEventListener("playing", () => { if (started < 0) { started = performance.now() - t0; note("playing"); } }, { once: true });
  for (const ev of ["loadedmetadata", "loadeddata", "canplay", "waiting"]) video.addEventListener(ev, () => note(ev, { state: video.readyState }), { once: true });
  note("play");
  const stop = play(video, source, `samples/${name}`, (why) => { cannot = why; });
  // a busy machine: the window opens the source well after the first bytes came
  if (late) { await wait(() => log.some((e) => e.what === "response"), 20000); await wait(() => false, 500); open(); }
  const playing = await wait(() => cannot !== null || (video.currentTime > 0.5 && video.videoWidth > 0), 20000);
  const out = { started: Math.round(started), width: video.videoWidth, height: video.videoHeight, cannot };
  out.log = log.map(({ what, at, ...more }) => ({ what, at, ...more }));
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
// a first play to start the engine, not counted; then the bare element, then the player
await bare(samples[0]);
for (const s of samples) {
  const r = await check(s);
  if (r.cannot === null) r.bare = await bare(s);
  results[s] = r;
}
await fetch("/result", { method: "POST", body: JSON.stringify(results) });
