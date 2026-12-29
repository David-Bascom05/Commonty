// The walk's: something of Monty's own played in the sealed box
// (app/web/monty/box), in the middle of the window on a circle as large as he is
window.__box = async (code, first = true) => {
  const { play } = await import(new URL("./monty/box/box.js", location.href).href);
  document.getElementById("walk-box")?.remove();
  const at = Object.assign(document.createElement("div"), { id: "walk-box" }), him = document.createElement("div");
  Object.assign(at.style, { position: "fixed", left: "calc(50% - 26px)", top: "calc(50% - 26px)", width: "52px", height: "52px", zIndex: "9" });
  Object.assign(him.style, { position: "absolute", inset: "0", borderRadius: "50%", background: "var(--navy-2)" });
  const now = { poses: 0, over: null, about: null, drawn: 0 };
  window.__boxed = now;
  const it = play({ code, open: () => true, seed: 3, season: "winter", hour: 22, first, poses: (p) => { if (p) now.poses++; } });
  at.append(it.behind, him, it.front);
  document.body.append(at);
  now.end = it.end;
  // the px that show, so that a picture that never came is seen
  now.look = () => [it.behind, it.front].reduce((n, c) => {
    const p = Object.assign(document.createElement("canvas"), { width: c.width, height: c.height }), q = p.getContext("2d");
    q.drawImage(c, 0, 0);
    return n + q.getImageData(0, 0, c.width, c.height).data.filter((v, i) => i % 4 === 3 && v > 40).length;
  }, 0);
  it.about.then((a) => { now.about = a; });
  it.over.then((why) => { now.over = why; });
};
