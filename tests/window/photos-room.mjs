// The editor at a phone's width, with a finger (a phone's own layout) and with a
// mouse (a computer's): with every tool of every tab the whole photo is seen, and
// it has nearly half (at least 9 in 20) of what it shares with the tools.
//   node photos-room.mjs <app/web> <chromium> [folder for pictures]
// The app's own pages with a made-up device (photos-device.mjs); nothing is
// asked of any network.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";
import { DEVICE } from "./photos-device.mjs";

const [web, chromium, pictures] = process.argv.slice(2);
const failed = [];
const hold = (ok, what) => { if (!ok) { failed.push(what); console.error(`NOT SO: ${what}`); } };
// two people found and every slider there is, each with all it can have beside
// it; the models that find things are there
const EDITOR = `(${() => {
  const core = window.__TAURI__.core, before = core.invoke;
  const person = (n, x) => ({ person: n, marks: [], found: { face: { x, y: 0.3, w: 0.12, h: 0.16 }, body: { x: x - 0.05, y: 0.25, w: 0.22, h: 0.7 } } });
  const groups = { skin: "smooth blemishes even light warmth match detail shine glow hairs forehead frown crow folds lips neck", plump: "cheeks forehead trough socket chin nose mouth", eyes: "under whites iris light lens red size tall wide apart up tilt corner lid lower pupil puff",
    body: "height legs waist belly hips seat chest lift muscle shoulders square trapezius neck slimneck back arms upper forearms thighs calves straight",
    teeth: "white stains", brows: "fill up thick arch tilt apart", hair: "colour strays silky gloss grease roots fill beard volume crown line frame", makeup: "lips lipline shadow liner lashes crease aegyo glitter foundation blush contour highlight nose freckles mark dimples mend clear",
    face: "width size v short cheekbones temples smooth even head jaw chin point under forehead middle philtrum lower turn nod lean", nose: "size wings tip bridge root up length", mouth: "full smile size up tilt bow" };
  const sliders = Object.entries(groups).flatMap(([group, names]) => names.split(" ").map((name) => ({ group, name, low: -100, sides: true, colours: group === "makeup" ? ["#a8323e", "#d06a6a", "#8a2a4a", "#c04040"] : [], own: false, styles: group === "makeup" ? ["matt", "satin", "gloss"] : [] })));
  const model = { offered: true, ready: true, size: 1, got: 1, getting: false };
  const answers = { edits: { edits: null }, portrait: { ready: true, sliders, shapes: ["Natural", "Slim", "Tall"].map((name) => ({ name, of: "body", set: {} })).concat(["Soft", "Small"].map((name) => ({ name, of: "face", set: {} }))), auto: { skin: { smooth: 40 } }, looks: ["Evening", "Day", "Fresh", "Soft"].map((name) => ({ name, set: {} })) },
    portraitPeople: { people: [person(1, 0.2), person(2, 0.6)] }, selectModel: { ...model, words: model, text: true }, selecting: { ok: true }, colours: { used: [], saved: [] }, look: { n: 1 }, graph: { levels: [0, 1, 2, 3].map((k) => Array.from({ length: 256 }, (_, i) => 100 + 80 * Math.sin((i + 40 * k) / 30))), lost: { dark: 0.01, bright: 0.02 } } };
  core.invoke = async (name, args) => (name === "photos" && answers[args?.action?.do]) || before(name, args);
}})();`;

const site = await serve(web), b = await browser(chromium);
for (const size of [{ width: 412, height: 870, coarse: true }, { width: 390, height: 844, coarse: true }, { width: 412, height: 870 }]) {
  const by = `${size.width}${size.coarse ? "" : " with a mouse"}`;
  const p = await page(b, { ...size, script: `${DEVICE({ photos: 60, years: 1 })}${EDITOR}` });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await p.run("window.__dev.ready.then(() => 0)");
  await p.run('window.__went = import("./app.js").then((m) => m.go("photoEdit", { id: window.__dev.all[0].id, view: "timeline" }))');
  await p.until("document.querySelector('.ph-ed-stage') && [...document.querySelectorAll('.ph-ed-stage img')].some((i) => i.complete && i.naturalWidth)", "the editor");
  const look = async (name) => {
    await p.rest();
    const r = await p.run(`(() => { const at = (q) => { const e = document.querySelector(q), r = e.getBoundingClientRect(); return { l: r.left, t: r.top, r: r.right, b: r.bottom, h: r.height }; };
      const q = ${size.coarse ? "'.pe-tools'" : "'.ph-ed-strip'"}, strip = document.querySelector(q); return { photo: at('.ph-ed-frame'), stage: at('.ph-ed-stage'), strip: strip.offsetHeight ? at(q) : null }; })()`);
    // (a phone's tools stand under the photo's box, a computer's on its foot)
    const all = size.coarse ? r.stage.h + (r.strip?.h ?? 0) : r.stage.h, end = Math.min(r.stage.b, r.strip?.t ?? r.stage.b);
    const room = end - r.stage.t;
    console.log(`${by} ${name}: the photo ${Math.round(r.photo.h)} px high in ${Math.round(room)} of ${Math.round(all)}, the tools ${Math.round(r.strip?.h ?? 0)}`);
    hold(r.photo.l >= 0 && r.photo.r <= size.width && r.photo.t >= r.stage.t - 1 && r.photo.b <= end + 1, `the whole photo is seen with ${name} at ${by}`);
    hold(room >= all * 0.45, `the photo has nearly half the stage with ${name} at ${by}: ${Math.round(room)} of ${Math.round(all)}`);
    if (pictures) { await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `room-${name.replaceAll(" ", "-")}-${size.width}${size.coarse ? "" : "-mouse"}.png`), await p.shot()); }
  };
  const tabs = await p.run("[...document.querySelectorAll('.ph-ed-parts button')].map((t) => t.textContent.trim())");
  hold(tabs.length === 6, `the six tabs, ${tabs}`);
  for (const [i, tab] of tabs.entries()) {
    await p.run(`document.querySelectorAll('.ph-ed-parts button')[${i}].click()`);
    await look(tab);
    if (tab === "Portrait") await p.until("document.querySelectorAll('.ph-portrait .ph-heads').length === 2", "Portrait's tools");
    // the groups of a tab, and where a tool has more of its own, each tool
    const all = { Adjust: ".ph-groups button", Portrait: ".ph-heads:not(:has(.ph-whom)) button" }[tab];
    const each = async (tools) => {
      for (let n = 0, of = await p.run(`${tools}.length`); n < of; n++) {
        const name = await p.run(`(() => { const t = ${tools}[${n}]; if (!t || t.disabled) return ""; t.click(); return t.textContent.trim() || t.ariaLabel; })()`);
        if (!name) continue;
        await look(`${tab} ${name}`);
        if (name === "Advanced") await each("[...document.querySelectorAll('.ph-adjusts button[aria-pressed]')]");
      }
    };
    if (all) await each(`[...document.querySelectorAll(${JSON.stringify(all)})]`);
    if (tab === "Markup") await each("[...document.querySelectorAll('.ph-mk > .ph-act[aria-pressed]')]");
  }
  await p.close();
}
b.close?.();
site.close();
console.log(failed.length ? `${failed.length} not so` : "The photo's room in the editor: as it should be");
process.exit(failed.length ? 1 : 0);
