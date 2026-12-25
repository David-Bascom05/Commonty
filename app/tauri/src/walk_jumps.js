// WALK_JUMPS=n (tests/movies/jumps.py): n jumps of a playing film, near by
// the keys and far by the bar, on and back, some on each other's heels and
// some while it is paused. The page only jumps and says when it was where;
// what was on the screen meanwhile is read from outside by jumps.py, which
// knows which picture belongs to which time.
(async () => {
  const st = window.__jumps = { done: false };
  let v = __mv.v();
  const note = (m) => window.__TAURI__.core.invoke("set_setting", { name: "walk-note", value: m });
  const pause = (ms) => new Promise((r) => setTimeout(r, ms));
  const drag = (t) => { const bar = document.querySelector(".mv-player .mv-seek"); bar.value = String(Math.round(t)); bar.dispatchEvent(new Event("input", { bubbles: true })); };
  const key = (k) => __mv.p().dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
  let seeks = 0;
  const count = () => { seeks++; };
  v.addEventListener("seeking", count);
  for (let i = 0; i < JUMPS; i++) {
    const seen = [], look = () => { seen.push([Date.now(), Math.round(v.currentTime * 1000)]); };
    const len = v.duration, at = v.currentTime, s0 = seeks, t0 = Date.now();
    look();
    const every = setInterval(look, 40);
    const kind = at > len - 30 ? 5 : i % 8;
    if (kind === 0) key("ArrowRight");
    else if (kind === 1) key("ArrowLeft");
    else if (kind === 2) drag(at + (len - at - 15) * (0.3 + (i * 0.37) % 0.6));
    else if (kind === 3) drag(at * ((i * 0.41) % 0.8));
    else if (kind === 4) { for (let k = 0; k < 3; k++) { key("ArrowRight"); look(); await pause(40); } }
    else if (kind === 5) drag(3 + (i * 7) % 20);
    // to a key picture (the films have one at every even second)
    else if (kind === 6) drag(2 * Math.floor((len / 2 - 10) * ((i * 0.29) % 0.9)) + 2);
    else { key("ArrowLeft"); look(); await pause(60); key("ArrowRight"); }
    look();
    let landed = 0, again;
    while (Date.now() - t0 < 15000 && !(landed && Date.now() - landed > 700)) {
      await pause(15);
      // begun again another way (the window's decoder stopped at the film): said, and the jump goes on in it
      if (__mv.v() && __mv.v() !== v) { v = __mv.v(); v.addEventListener("seeking", count); again = (window.__movies.trace ?? []).filter((x) => x.includes("cannot")).at(-1) ?? "?"; await note(`stopped: ${(window.__movies.trace ?? []).slice(-22).join(" | ")}`); }
      if (!landed && seeks > s0 && !v.seeking && v.readyState >= 3) { landed = Date.now(); look(); }
    }
    clearInterval(every);
    if (!landed) await note(`stuck: ready ${v.readyState}, network ${v.networkState}, error ${v.error?.message}, at ${v.currentTime}, held ${Array.from({ length: v.buffered.length }, (_, k) => `${v.buffered.start(k).toFixed(3)}-${v.buffered.end(k).toFixed(3)}`).join(" ")}, ${(window.__movies.trace ?? []).slice(-22).join(' | ')}`);
    const r = v.getBoundingClientRect();
    await note(`jump ${JSON.stringify({ i, kind, t0, landed, again, paused: v.paused, from: Math.round(at * 1000), to: Math.round(v.currentTime * 1000), size: [v.videoWidth, v.videoHeight], box: [r.x, r.y, r.width, r.height], seen })}`);
    if (i % 5 === 4 && !v.paused) { key("k"); await pause(120); } else if (v.paused) { key("k"); await pause(80); }
  }
  st.done = true;
})();
