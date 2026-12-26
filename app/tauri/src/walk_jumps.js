// WALK_JUMPS=n (tests/movies/jumps.py): n jumps of a playing film, near by
// the keys and far by the bar, on and back, some on each other's heels and
// some while it is paused. The page only jumps and says when it was where;
// what was on the screen meanwhile is read from outside by jumps.py, which
// knows which picture belongs to which time. With HAND, the keys and the
// mouse are the display's own, pressed from outside: the page only says where.
(async () => {
  const st = window.__jumps = { done: false };
  let v = __mv.v();
  const note = (m) => window.__TAURI__.core.invoke("set_setting", { name: "walk-note", value: m });
  // of each picture the page copies from the film: how much of it is green or
  // holds nothing. A wrong picture on the screen is the copy's or the player's own
  const draw = CanvasRenderingContext2D.prototype.drawImage;
  const eye = Object.assign(document.createElement("canvas"), { width: 16, height: 9 }).getContext("2d", { willReadFrequently: true });
  let copies = [];
  CanvasRenderingContext2D.prototype.drawImage = function (from, ...a) {
    draw.call(this, from, ...a);
    if (!(from instanceof HTMLVideoElement)) return;
    eye.clearRect(0, 0, 16, 9);
    draw.call(eye, this.canvas, 0, 0, 16, 9);
    const d = eye.getImageData(0, 0, 16, 9).data;
    let green = 0, none = 0;
    for (let i = 0; i < d.length; i += 4) { green += d[i + 1] > d[i] + 24 && d[i + 1] > d[i + 2] + 24; none += !d[i + 3]; }
    copies.push([Date.now(), green, none]);
  };
  const pause = (ms) => new Promise((r) => setTimeout(r, ms));
  const drag = (t) => { const bar = document.querySelector(".mv-player .mv-seek"); bar.value = String(Math.round(t)); bar.dispatchEvent(new Event("input", { bubbles: true })); };
  const key = (k) => __mv.p().dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
  // the pictures are judged bare: the player's own shade and words over a
  // paused one have their steps in the walk
  const bare = new CSSStyleSheet();
  bare.replaceSync(".mv-player.paused::before, .mv-player .mv-now { display: none !important; } .mv-player .mv-p-top, .mv-player .mv-controls { background: none !important; }");
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, bare];
  // by hand: the arrows, tapped and held, the bar dragged and clicked, on and
  // back; ten of them while it plays, ten while it is paused
  const ask = (what) => note(`hand ${JSON.stringify(what)}`);
  const place = (t) => { const r = document.querySelector(".mv-player .mv-seek").getBoundingClientRect(); return [Math.round(r.x + r.width * Math.max(0.01, Math.min(0.97, t / v.duration))), Math.round(r.y + r.height / 2)]; };
  const byHand = async (i, at, len) => {
    const far = (at + len * (0.25 + (i * 0.17) % 0.5)) % (len - 12) + 2, near = (at + 25) % (len - 12) + 2;
    const k = i % 10;
    if (k === 0 || k === 1) await ask({ keys: [k ? "Left" : "Right"] });
    else if (k === 2 || k === 8) await ask({ drag: [place(at), place(far)] });
    else if (k === 3 || k === 6) await ask({ click: place(far) });
    else if (k === 4) await ask({ keys: at > len / 2 ? Array(5).fill("Left") : Array(5).fill("Right") });
    else if (k === 5) await ask({ drag: [place(at), place(far), place(near)] });
    else if (k === 7) await ask({ keys: at < 12 ? ["Right", "Left"] : ["Left", "Right"] });
    else await ask({ click: place(near) });
  };
  // every place it was sent to is said, also one it stood at for less than a look
  let seeks = 0, seen = [];
  const count = () => { seeks++; seen.push([Date.now(), Math.round(v.currentTime * 1000)]); };
  v.addEventListener("seeking", count);
  for (let i = 0; i < JUMPS; i++) {
    // now and then from the film's last seconds, all of it loaded: a jump back out of its end
    if (!HAND && i % 16 === 11 && !v.paused) {
      drag(v.duration - 6);
      for (let k = 0; k < 200 && !(!v.seeking && v.buffered.length && v.buffered.end(v.buffered.length - 1) > v.duration - 0.2); k++) await pause(30);
      await pause(900);
    }
    seen = [];
    const look = () => { seen.push([Date.now(), Math.round((__mv.v()?.currentTime ?? 0) * 1000)]); };
    const len = v.duration, at = v.currentTime, s0 = seeks, t0 = Date.now();
    look();
    const every = setInterval(look, 40);
    const kind = HAND ? i % 10 : at > len - 30 ? 5 : i % 8;
    if (HAND) await byHand(i, at, len);
    else if (kind === 0) key("ArrowRight");
    else if (kind === 1) key("ArrowLeft");
    else if (kind === 2) drag(at + (len - at - 15) * (0.3 + (i * 0.37) % 0.6));
    else if (kind === 3) drag(at * ((i * 0.41) % 0.8));
    else if (kind === 4) { for (let k = 0; k < 3; k++) { key("ArrowRight"); look(); await pause(40); } }
    else if (kind === 5) drag(3 + (i * 7) % 20);
    // to a key picture (the films have one at every even second)
    else if (kind === 6) drag(2 * Math.floor((len / 2 - 10) * ((i * 0.29) % 0.9)) + 2);
    // (and once the first has landed: the place gone on to is still held then)
    else { key("ArrowLeft"); look(); await pause([60, 250, 150, 300][(i >> 3) % 4]); key("ArrowRight"); }
    look();
    let landed = 0, again;
    while (Date.now() - t0 < 15000 && !(landed && Date.now() - landed > 700 && Date.now() - t0 > (HAND ? 1500 : 0))) {
      await pause(15);
      // begun again another way (the window's decoder stopped at the film): said, and the jump goes on in it
      if (__mv.v() && __mv.v() !== v) { v = __mv.v(); v.addEventListener("seeking", count); again = (window.__movies.trace ?? []).filter((x) => x.includes("cannot")).at(-1) ?? "?"; await note(`stopped: ${(window.__movies.trace ?? []).slice(-22).join(" | ")}`); }
      // gone on from there (a drag goes by many places)
      if (landed && v.seeking) landed = 0;
      if (!landed && seeks > s0 && !v.seeking && v.readyState >= 3) { landed = Date.now(); look(); }
    }
    clearInterval(every);
    if (!landed) await note(`stuck: ready ${v.readyState}, network ${v.networkState}, error ${v.error?.message}, at ${v.currentTime}, held ${Array.from({ length: v.buffered.length }, (_, k) => `${v.buffered.start(k).toFixed(3)}-${v.buffered.end(k).toFixed(3)}`).join(" ")}, ${(window.__movies.trace ?? []).slice(-22).join(' | ')}`);
    const r = v.getBoundingClientRect();
    await note(`jump ${JSON.stringify({ i, kind, t0, landed, again, paused: v.paused, from: Math.round(at * 1000), to: Math.round(v.currentTime * 1000), size: [v.videoWidth, v.videoHeight], steps: window.__movies.jump, copies: copies.splice(0), box: [r.x, r.y, r.width, r.height], seen })}`);
    if (HAND) { if (i % 10 === 9) { const was = v.paused; await ask({ keys: ["space"] }); for (let k = 0; k < 40 && v.paused === was; k++) await pause(50); await pause(300); } }
    else if (i % 5 === 4 && !v.paused) { key("k"); await pause(120); } else if (v.paused) { key("k"); await pause(80); }
  }
  st.done = true;
})();
