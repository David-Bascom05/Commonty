// A long page whose scroll bar's end moves up and part of the way down again
// (kit.css, .c-bar-ends), and what a move costs beside styling everything in
// the page once more. The title says it is ready, and that cost
const page = document.getElementById("page"), rows = document.getElementById("rows");
for (let i = 0; i < 400; i++) {
  const row = document.createElement("div");
  row.className = "row";
  for (let k = 0; k < 12; k++) row.append(Object.assign(document.createElement("span"), { textContent: `x${k}` }));
  rows.append(row);
}
const wait = (ms) => new Promise((f) => { setTimeout(f, ms); });
const middle = (a) => a.sort((x, y) => x - y)[a.length >> 1];
const ends = (px) => page.style.setProperty("--c-bar-end", `${px}px`);
// styled now: what `change` made old in the page
async function cost(change) {
  const took = [];
  for (let i = 0; i < 15; i++) {
    await wait(5);
    const t = performance.now();
    change(i);
    for (let k = 0; k < 4; k++) getComputedStyle(rows.children[k * 90].lastChild).color;
    took.push(performance.now() - t);
  }
  return middle(took);
}
await new Promise((f) => { if (document.readyState === "complete") f(); else addEventListener("load", f); });
page.classList.add("c-bar-ends");
page.style.transition = "none";
const all = await cost((i) => page.style.setProperty("--try", String(i)));
const move = await cost((i) => ends(100 + i % 2));
page.style.transition = "";
page.scrollTop = page.scrollHeight;
await wait(300);
ends(200);
await wait(600);
ends(40);
await wait(800);
document.title = `ready ${JSON.stringify({ all: Math.round(all), move: Math.round(move), end: 40, high: innerHeight, wide: innerWidth, bar: page.offsetWidth - page.clientWidth })}`;
