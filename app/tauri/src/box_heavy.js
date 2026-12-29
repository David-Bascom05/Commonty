// Whether the window stays usable while Monty's sealed box (app/web/monty/box)
// has as much to do as it lets a program do: heavy strokes, long dashes, all
// the memory it may have. Run by `--smoke` (Windows, Mac, Linux) and by the
// walk (Android too). Gives a line for each: how it ended, and the longest the
// page stood still; it begins with "usable" when none was longer than half a second
(async () => {
  const { play } = await import(new URL("./monty/box/box.js", location.href).href);
  const programs = {
    strokes: "function draw(t) { front.lineWidth = 60; front.beginPath(); for (let i = 0; i < 1500; i++) front.lineTo(-90 + (i * 37) % 130, -110 + (i * 53) % 150 + t); for (let i = 0; i < 6; i++) front.stroke(); }",
    dashes: "function draw(t) { front.setLineDash([1, 1]); front.lineWidth = 30; front.lineDashOffset = t; front.beginPath(); for (let i = 0; i < 10; i++) { front.moveTo(-480, i * 9 - 90); front.lineTo(480, i * 9 - 90); front.closePath(); } front.stroke(); }",
    memory: "const all = []; let i = 0; function draw(t) { front.fillRect(t, 0, 9, 9); while (i % 300 < 299) { i++; all.push('a'.padStart(1900) + i); } i++; }",
  };
  const said = [];
  let worst = 0;
  for (const [name, code] of Object.entries(programs)) {
    let last = performance.now(), still = 0, drawn = 0, on = true;
    const at = Object.assign(document.createElement("div"), { style: "position:fixed;left:50%;top:50%;width:52px;height:52px;z-index:9;pointer-events:none" });
    const tick = () => { const now = performance.now(); still = Math.max(still, now - last); last = now; if (on) setTimeout(tick, 5); };
    tick();
    const it = play({ code, open: () => true, seed: 1, season: "winter", hour: 12, poses: (p) => { if (p) drawn++; } });
    at.append(it.behind, it.front);
    document.body.append(at);
    const why = await Promise.race([it.over, new Promise((r) => { setTimeout(() => r("played on"), 2500); })]);
    // what it left to be drawn counts too
    await new Promise((r) => { setTimeout(r, 200); });
    on = false;
    it.end();
    at.remove();
    worst = Math.max(worst, still);
    said.push(`${name}: ${why || "over"}, ${drawn} pictures, stood still ${Math.round(still)} ms`);
  }
  window.__heavy = `${worst < 500 ? "usable" : "not usable"}; ${said.join("; ")}`;
})().catch((e) => { window.__heavy = `not usable; ${e}`; });
