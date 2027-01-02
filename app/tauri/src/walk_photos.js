// The walk's hands on Photos (walk.rs): the X server's own pointer, wheel
// and keys (xdotool), as a person's, never events the page makes itself.
// Each function plays one thing David did and gives back what went wrong.
window.__hands = (() => {
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const until = async (f, most = 5000) => { const t0 = performance.now(); while (!f()) { if (performance.now() - t0 > most) return false; await wait(20); } return true; };
  const $ = (q) => document.querySelector(q);
  const hand = (...a) => __w.world({ hand: a.map(String) });
  // where the page is on the screen: learnt from the pointer itself
  let off = null;
  const place = async () => {
    if (off) return;
    await hand("search", "--onlyvisible", "--name", "^Commonty$", "windowfocus", "--sync");
    let at = null;
    const hear = (e) => { at = [e.clientX, e.clientY]; };
    document.addEventListener("pointermove", hear, true);
    await hand("mousemove", 600, 400, "sleep", 0.1, "mousemove", 700, 500);
    await wait(300);
    document.removeEventListener("pointermove", hear, true);
    if (!at) throw new Error("the page hears no pointer");
    off = [700 - at[0], 500 - at[1]];
  };
  const on = (x, y) => [Math.round(x + off[0]), Math.round(y + off[1])];
  const middle = (e) => { if (!e) throw new Error("nothing there to point at"); const r = e.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; };
  const to = (x, y) => hand("mousemove", ...on(x, y), "sleep", 0.05);
  const click = async (e) => { await to(...middle(e)); await hand("click", 1); };
  const key = (k) => hand("key", k);
  const named = (n, scope) => $(`${scope} [aria-label="${n}"]`);
  // where a long step is, for when it runs out of time
  const timed = () => { const began = performance.now(), past = []; return (what) => { past.push(`${what} ${((performance.now() - began) / 1000).toFixed(1)} s`); window.__at = past.join(", "); }; };

  const viewer = () => $(".ph-viewer"), picture = () => $(".ph-stage .ph-pic img");
  const zoomed = () => Boolean($(".ph-stage.zoomed"));
  const size = () => $(".ph-pic").getBoundingClientRect().width;
  // on top where it stands, so seen and pressed: what the page says of its
  // own style is not enough (the zoomed photo once lay over the buttons)
  const top = (e) => { const [x, y] = middle(e); return e.contains(document.elementFromPoint(x, y)); };
  const buttons = () => { const z = $(".ph-zoom"); if (!z || z.hidden) return false; const s = getComputedStyle(z), r = z.getBoundingClientRect(), v = window.visualViewport;
    return s.opacity === "1" && s.pointerEvents !== "none" && r.width > 0 && r.right <= innerWidth && r.bottom <= innerHeight && v.scale === 1
      && [...z.querySelectorAll("button"), $('.ph-bar [aria-label="Back"]')].every(top); };
  const grid = async () => {
    if (!$(".ph-timeline")) { (await import(new URL("./app.js", location.href).href)).go("photos"); }
    await until(() => document.querySelectorAll(".ph-tile :is(canvas, img)").length > 10);
    await wait(300);
  };
  // the photo in the grid's middle, pressed
  const opened = async (video = false) => {
    await grid();
    const b = $(".ph-scroll").getBoundingClientRect();
    const t = [...document.querySelectorAll(".ph-tile")].filter((x) => { const r = x.getBoundingClientRect(); return r.top >= b.top && r.bottom <= b.bottom && x.firstElementChild && Boolean(x.querySelector(".ph-dur")) === video; });
    const tile = t[Math.floor(t.length / 2)];
    if (!tile) throw new Error(`no ${video ? "video" : "photo"} to press`);
    await click(tile);
    if (!await until(() => (video ? $(".ph-stage video") : picture()))) throw new Error("did not open");
    await wait(200);
  };
  const LONG = 2400; // longer than anything on the photo waits before it goes

  return {
    async place() { await place(); },
    // + and -: there while something moves and while the pointer is on them,
    // gone with the bar once it rests on the photo, zoomed or not
    async buttons(part) {
      await place();
      const wrong = [], must = (what) => { if (!buttons()) wrong.push(what); };
      // at rest they are gone, and a move of the pointer brings them: to
      // another place each time, for one to where it is already is no move
      let aside = 40;
      const rests = async (what) => { await wait(LONG); if (buttons()) wrong.push(`${what}: still there`); const [x, y] = middle($(".ph-stage")); aside = 100 - aside; await to(x + aside, y + 40); await wait(250); must(`${what}, then moved`); };
      const zoom = (name) => $(`.ph-zoom [aria-label="${name}"]`);
      if (part === 1) {
        await opened();
        await rests("opened, the pointer resting where it pressed");
        await to(...middle($(".ph-stage"))); await rests("the pointer resting on the photo");
        for (let i = 1; i <= 3; i++) {
          const was = size();
          await click(zoom("Zoom in")); await wait(250);
          if (!(size() > was)) wrong.push(`+ pressed ${i} times: not larger`);
          must(`+ pressed ${i} times`);
        }
        await wait(LONG); must("+ pressed, the pointer resting on it");
        const was = size();
        await click(zoom("Zoom in")); await wait(250);
        if (!(size() > was)) wrong.push("+ pressed again after a rest: not larger");
        await click(zoom("Zoom out")); await wait(LONG); must("- pressed, the pointer resting on it");
      } else {
        if (!viewer()) await opened();
        await key("0"); await until(() => !zoomed());
        await to(...middle($(".ph-stage")));
        await hand("keydown", "ctrl", "click", "--repeat", 4, "--delay", 40, 4, "keyup", "ctrl");
        if (!await until(zoomed, 1500)) wrong.push("the wheel did not zoom");
        must("the wheel"); await rests("the wheel, then a rest");
        await key("0"); await until(() => !zoomed()); await wait(400);
        await hand("click", "--repeat", 2, "--delay", 80, 1);
        if (!await until(zoomed, 1500)) wrong.push("a double click did not zoom");
        must("a double click"); await rests("a double click, then a rest");
        const [x, y] = middle($(".ph-stage"));
        await hand("mousemove", ...on(x, y), "mousedown", 1, "sleep", 0.05, "mousemove", ...on(x - 60, y - 30), "sleep", 0.05, "mousemove", ...on(x - 120, y - 60), "mouseup", 1);
        await rests("dragged, then a rest");
        await to(...middle($('.ph-bar [aria-label="Back"]'))); await wait(LONG); must("zoomed, the pointer on Back");
      }
      // the photo as it was, for the check of the page's layout
      await key("0"); await until(() => !zoomed());
      return wrong;
    },
    // the plain wheel: up zooms in at the pointer, down out again as far as
    // "Fit", and only a turn of its own goes on to the details and back
    async wheel() {
      await place();
      const wrong = [], must = (ok, what) => { if (!ok) wrong.push(what); };
      if (!viewer()) await opened();
      await key("0"); await until(() => !zoomed());
      viewer().scrollTop = 0; await wait(300);
      const turn = (way, n) => hand("click", "--repeat", n, "--delay", 40, way === "up" ? 4 : 5), down = () => viewer().scrollTop;
      const pic = () => $(".ph-pic").getBoundingClientRect(), st = $(".ph-stage").getBoundingClientRect();
      const [x, y] = [st.left + st.width * 0.4, st.top + st.height * 0.6];
      const at = () => { const r = pic(); return [(x - r.left) / r.width, (y - r.top) / r.height]; };
      await to(x, y);
      const was = at(), wide = size();
      await turn("up", 3); await wait(400);
      must(size() > wide * 1.5, `turned up: ${(size() / wide).toFixed(2)} times as large`);
      must(Math.hypot(at()[0] - was[0], at()[1] - was[1]) < 0.01, `what was under the pointer moved: ${was.map((n) => n.toFixed(3))} to ${at().map((n) => n.toFixed(3))}`);
      must(down() === 0 && window.visualViewport.scale === 1 && scrollY === 0, "turned up: the page moved");
      must(buttons(), "+ and - are not there, zoomed by the wheel");
      await turn("down", 12); await wait(400);
      must(!zoomed(), "turned down: not fitted"); must(down() === 0, "turned down: ran on into the details");
      await turn("down", 4); await wait(600);
      must(down() > 8 && !zoomed(), "turned down on the fitted photo: no details");
      await turn("up", 12); await wait(600);
      must(down() === 0 && !zoomed(), "turned up from the details: not the fitted photo");
      await turn("up", 2); await wait(400); must(zoomed(), "turned up again: not zoomed");
      await key("0"); await until(() => !zoomed());
      return wrong;
    },
    // The number between - and +: the photo's own pixels to the screen's,
    // whichever way it was zoomed, with + and - there and the page as it was
    async percent() {
      await place();
      const wrong = [];
      if (!viewer()) await opened();
      await key("0"); await until(() => !zoomed());
      const own = 8640; // walk.rs, walk_deep
      const right = async (what) => {
        if (!await until(() => $(".ph-deep img") && !$(".ph-waits").textContent)) { wrong.push(`${what}: its own pixels did not come`); return; }
        await wait(250);
        const is = Math.round((100 * size() * devicePixelRatio) / own), says = $(".ph-much").textContent;
        if (says !== `${is} %`) wrong.push(`${what}: says ${says}, is ${is} %`);
        if (!buttons()) wrong.push(`${what}: + and - went`);
        if (visualViewport.scale !== 1 || $("c-header").getBoundingClientRect().height !== head) wrong.push(`${what}: the app was zoomed`);
      };
      const head = $("c-header").getBoundingClientRect().height;
      await to(...middle($(".ph-stage")));
      for (const [what, k, n] of [["the + key", "plus", 2], ["the - key", "minus", 1]]) { for (let i = 0; i < n; i++) await key(k); await right(what); }
      await click($('.ph-zoom [aria-label="Zoom in"]')); await right("+ pressed");
      await to(...middle($(".ph-stage"))); await hand("click", "--repeat", 2, "--delay", 40, 4); await right("the wheel");
      await hand("keydown", "ctrl", "click", "--repeat", 2, "--delay", 40, 4, "keyup", "ctrl"); await right("Ctrl and the wheel");
      await key("0"); await until(() => !zoomed()); await wait(400);
      if ($(".ph-much").textContent !== "Fit") wrong.push(`fitted, says ${$(".ph-much").textContent}`);
      await hand("click", "--repeat", 2, "--delay", 80, 1); await until(zoomed); await right("a double click");
      if ($(".ph-much").textContent !== "100 %") wrong.push(`a double click: ${$(".ph-much").textContent}, not 100 %`);
      await key("0"); await until(() => !zoomed());
      return wrong;
    },
    // A square cut by hand and a filter without colour, saved: the photo, its
    // own pixels and its place in the grid are what was saved
    async edited() {
      await place();
      const wrong = [];
      if (!viewer()) await opened();
      const id = () => $(".ph-stage .ph-pic img").src.split("/").pop().split(".")[0];
      const which = id(), was = picture(), shape = was.naturalWidth / was.naturalHeight;
      // how far from grey the picture's middle is
      const colour = async (of) => {
        if (of.tagName === "IMG") return window.__TAURI__.core.invoke("photos", { action: { do: "walkColour", path: new URL(of.src).pathname } });
        const d = of.getContext("2d").getImageData(0, 0, of.width, of.height).data; let most = 0;
        for (let i = 0; i < d.length; i += 4) most = Math.max(most, Math.max(d[i], d[i + 1], d[i + 2]) - Math.min(d[i], d[i + 1], d[i + 2]));
        return most;
      };
      if (await colour(was) < 20) wrong.push("the photo has no colour to begin with");
      // Download gives one without edits at once, one with them as picked
      const downloads = () => window.__TAURI__.core.invoke("photos", { action: { do: "walkDownloads" } }).then(String);
      // what was saved once the system's dialog is answered and gone
      const saved = async () => { for (let i = 0; i < 80; i++) { const got = await downloads(); if (got) { await wait(300); return got; } await wait(100); } return "nothing"; };
      const choices = () => [...document.querySelectorAll(".c-menu [role=menuitem]")];
      const down = async () => { await click($('.ph-viewer [aria-label="More"]')); const line = () => choices().find((b) => b.textContent.trim() === "Download"); if (!await until(line)) throw new Error("no Download under More"); await wait(200); await click(line()); await wait(300); };
      await downloads();
      await down();
      if (choices().length || await saved() !== "edited") wrong.push("one without edits is not saved at once");
      const edit = $('.ph-viewer [aria-label="Edit"]');
      await click(edit);
      if (!await until(() => $(".ph-ed-src > img") && $(".ph-shapes"))) throw new Error("no editor");
      await wait(400);
      const press = async (words, scope = ".ph-edit") => { const b = [...document.querySelectorAll(`${scope} button, ${scope} [role=tab]`)].find((x) => [x.textContent.trim(), x.ariaLabel, x.title].some((t) => t === words || t?.startsWith(`${words} (`))); if (!b) throw new Error(`no ${words}`); await click(b); await wait(300); };
      await press("Square"); await press("Filters"); await press("Mono"); await press("Save");
      if (!await until(() => viewer() && picture() && picture() !== was)) throw new Error("not back at the photo");
      await wait(500);
      const now = picture(), sides = now.naturalWidth / now.naturalHeight;
      if (id() !== which) wrong.push("another photo is shown");
      if (Math.abs(sides - 1) > 0.02) wrong.push(`the photo shows ${sides.toFixed(2)} wide for 1 high, was ${shape.toFixed(2)}: not cropped`);
      if (await colour(now) > 8) wrong.push(`the photo shows its colours: ${await colour(now)}`);
      for (const [n, what] of ["edited", "original"].entries()) {
        await down();
        const said = choices().map((c) => c.textContent).join("|");
        if (said !== "With your edits|Original, without them") { wrong.push(`Download offers ${said || "nothing"}`); break; }
        if (await downloads() !== "") wrong.push("saved before anything was picked");
        await click(choices()[n]);
        const got = await saved();
        if (got !== what) wrong.push(`the choice ${n + 1} of Download saved ${got}`);
      }
      const r = $(".ph-pic").getBoundingClientRect(), st = $(".ph-stage").getBoundingClientRect();
      if (Math.max(r.width / st.width, r.height / st.height) < 0.97) wrong.push(`the photo does not fill its place: ${Math.round(r.width)} of ${Math.round(st.width)}`);
      await to(...middle($(".ph-stage"))); await hand("click", "--repeat", 2, "--delay", 80, 1);
      if (!await until(() => zoomed() && $(".ph-deep img") && !$(".ph-waits").textContent)) wrong.push("its own pixels did not come");
      await wait(400);
      const is = Math.round((100 * size() * devicePixelRatio) / 5760);
      if ($(".ph-much").textContent !== `${is} %` || is !== 100) wrong.push(`zoomed in, says ${$(".ph-much").textContent}, is ${is} %`);
      const bright = (await Promise.all([...document.querySelectorAll(".ph-deep img")].map(colour))).filter((c) => c > 8);
      if (bright.length) wrong.push(`zoomed in, it shows its colours: ${bright}`);
      await key("Escape");
      if (!await until(() => !viewer() && $(`.ph-tile[data-id="${which}"] :is(canvas:not(.glance):not(.rough), img)`))) throw new Error("not in the grid");
      await wait(300);
      const tile = $(`.ph-tile[data-id="${which}"] :is(canvas, img)`);
      if (await colour(tile) > 8) wrong.push(`the grid shows its colours: ${await colour(tile)}`);
      return wrong;
    },
    // What David looks for in a photo and its editor, one after the other:
    // the arrows, the details, the tabs and their symbols, every shape, the
    // dial, the filters, the eyedropper, a colour saved and there again
    // in two halves, each a step: 1 the viewer, 2 the editor and the caption
    async list(half) {
      await place();
      // (what went wrong by then is said too, where the step's time runs out)
      const wrong = (this.wrong = []), must = (ok, what) => { if (!ok) wrong.push(what); };
      // (one part that cannot be played says so, and what went wrong before it)
      try { await this[half === 1 ? "listed" : "editorListed"](wrong, must); } catch (e) { wrong.push(`${e}, at ${[...String(e.stack).matchAll(/:(\d+):\d+/g)].map((m) => m[1]).slice(0, 5)}`); }
      return wrong;
    },
    async listed(wrong, must) {
      const now = timed();
      now("the arrows");
      if (!viewer()) await opened();
      const id = () => $(".ph-stage .ph-pic img")?.src.split("/").pop().split(".")[0];
      // the arrows between photos, by press and by key, each pointing its way
      await to(...middle($(".ph-stage")));
      const first = id();
      for (const [there, back, what] of [[() => click(named("Next", ".ph-viewer")), () => click(named("Previous", ".ph-viewer")), "the arrows"], [() => key("Right"), () => key("Left"), "the arrow keys"]]) {
        await there(); must(await until(() => id() && id() !== first), `${what}: no next photo`); await wait(300);
        await back(); must(await until(() => id() === first), `${what}: not back at the first`); await wait(300);
      }
      const points = (n) => new DOMMatrix(getComputedStyle(named(n, ".ph-viewer")).transform).a * new DOMMatrix(getComputedStyle(named(n, ".ph-viewer").querySelector(".icon")).transform).a;
      must(points("Next") === -points("Previous"), "both arrows point one way");
      // the details below, by the wheel
      now("the details");
      await to(...middle($(".ph-stage"))); await hand("click", "--repeat", 4, "--delay", 40, 5);
      if (await until(() => viewer().scrollTop > 8 && document.querySelectorAll(".ph-fact").length > 6, 3000)) {
        const facts = $(".ph-facts").textContent;
        for (const [k, v] of [["Camera", "NIKON Z 50, "], ["", "f/6.3, 1/125, ISO 400"], ["Lens", "NIKKOR"], ["Size", "6048 x 4024, 24 megapixels, 27"], ["Place", ""], ["File", "DSC_6052"]]) must(facts.includes(k + v), `the details lack ${k} ${v}`);
        must(!/program|from:/i.test(facts), "the details say where it came from");
        // its land is seen, and not only a canvas there
      const landed = () => {
        const c = $(".ph-little[data-drawn] canvas");
        if (!(c?.clientHeight > 100)) return false;
        const small = Object.assign(document.createElement("canvas"), { width: 16, height: 8 }), g = small.getContext("2d");
        g.drawImage(c, 0, 0, 16, 8);
        const d = g.getImageData(0, 0, 16, 8).data, of = new Set();
        for (let i = 0; i < d.length; i += 4) of.add(d[i + 3] ? `${d[i] >> 4},${d[i + 1] >> 4},${d[i + 2] >> 4}` : "none");
        return of.size > 1;
      };
      must(await until(landed, 8000), "no small map");
      } else wrong.push(`no details: ${$(".ph-facts")?.textContent}`);
      await hand("click", "--repeat", 6, "--delay", 40, 4); await until(() => viewer().scrollTop === 0); await wait(300);
      await key("0"); await until(() => !zoomed());
    },
    async editorListed(wrong, must) {
      const now = timed();
      const enter = async () => { now("Edit"); await click(named("Edit", ".ph-viewer")); if (!await until(() => $(".ph-ed-src > img") && $(".ph-shapes"))) throw new Error("no editor"); await wait(400); };
      const tab = async (n) => { now(n); await click([...document.querySelectorAll(".ph-ed-parts button")].find((b) => b.textContent.trim() === n)); await wait(250); };
      const leave = async () => { await click([...document.querySelectorAll(".ph-edit button")].find((b) => [b.textContent.trim(), b.ariaLabel].includes("Cancel"))); if (await until(() => [...document.querySelectorAll("button")].some((b) => b.textContent.trim() === "Discard"), 1000)) await click([...document.querySelectorAll("button")].find((b) => b.textContent.trim() === "Discard")); if (!await until(() => viewer() && picture())) throw new Error("not back at the photo"); await wait(300); };
      await enter();
      const tabs = [...document.querySelectorAll(".ph-ed-parts button")];
      must(tabs.map((b) => b.textContent.trim()).join() === "Crop,Adjust,Filters,Remove,Markup" && tabs.every((b) => b.querySelector(".icon") && top(b)), "the tabs and their symbols");
      for (const n of ["Crop", "Adjust", "Markup"]) {
        await tab(n);
        for (const b of document.querySelectorAll(".ph-ed-strip .ph-act")) must(b.title && b.querySelector(".icon, .ph-shape") && b.getBoundingClientRect().width >= 24, `${n}: ${b.ariaLabel} has no symbol or name`);
      }
      // each shape, seen in the frame as in the pixels it says
      await tab("Crop");
      const says = () => $(".ph-pixels").textContent.split(" × ").map(Number), frame = () => { const r = $(".ph-ed-cut").getBoundingClientRect(); return r.width / r.height; };
      const [w0, h0] = says();
      for (const [n, v] of [["Square", 1], ["4:3", 4 / 3], ["3:2", 3 / 2], ["16:9", 16 / 9], ["Original", w0 / h0]]) {
        await click(named(n, ".ph-shapes")); await wait(500);
        const [w, h] = says(), is = w / h, on = h0 > w0 && n !== "Original" ? 1 / v : v;
        must(Math.abs(is / on - 1) < 0.01 && Math.abs(frame() / on - 1) < 0.02, `${n}: ${w} by ${h}, the frame ${frame().toFixed(2)}`);
      }
      await click(named("16:9", ".ph-shapes")); await wait(400); const lying = frame();
      await click(named("Turn the frame on its side", ".ph-shapes")); await wait(500);
      must(Math.abs(frame() * lying - 1) < 0.03, "the frame did not turn on its side");
      await click(named("Free", ".ph-shapes")); await wait(300);
      const r = $(".ph-ed-cut").getBoundingClientRect(), was = says();
      await hand("mousemove", ...on(r.right - 2, r.bottom - 2), "mousedown", 1, "sleep", 0.05, "mousemove", ...on(r.right - 40, r.bottom - 50), "sleep", 0.05, "mousemove", ...on(r.right - 80, r.bottom - 100), "sleep", 0.05, "mouseup", 1); await wait(500);
      must(says()[0] < was[0] && says()[1] < was[1], "a corner dragged: not smaller");
      // the dial: named, dragged, with its lines meanwhile
      const dial = named("Straighten", ".ph-ed-strip");
      must(dial && $(".ph-angle").textContent.includes("Straighten") && $(".ph-angle > span").offsetWidth > 0, "the dial is not named Straighten");
      if (dial) {
        const [x, y] = middle(dial);
        await hand("mousemove", ...on(x, y), "mousedown", 1, "sleep", 0.05, "mousemove", ...on(x - 50, y), "sleep", 0.05, "mousemove", ...on(x - 100, y)); await wait(150);
        must($(".ph-ed-stage").classList.contains("turning") && Math.abs(Number(dial.ariaValueNow) - 5) < 0.2, `the dial dragged says ${dial.ariaValueNow}`);
        await hand("mouseup", 1); await wait(300);
        must($(".ph-ed-src > img, .ph-ed-src").closest(".ph-ed-stage") && Number($(".ph-angle input").value) === Number(dial.ariaValueNow), "the degrees beside it");
        await key("ctrl+z"); await wait(300); must(Number(named("Straighten", ".ph-ed-strip").ariaValueNow) === 0, "the dial is not undone");
      }
      // a look and how strong: the device draws both, and another picture is shown
      await tab("Filters"); await until(() => document.querySelectorAll(".ph-looks button").length > 20);
      const looks = [...document.querySelectorAll(".ph-looks button")], shown = () => $(".ph-ed-src > img")?.src;
      must(looks.length > 20, `${looks.length} looks`);
      const taken = shown(), mono = looks.find((b) => b.ariaLabel === "Mono");
      mono.scrollIntoView(); await wait(150); await click(mono);
      must(await until(() => shown() !== taken), "a look picked shows nothing");
      await wait(300);
      const strong = shown(), slide = $(".ph-ed-strip c-slider input").getBoundingClientRect();
      await to(slide.left + slide.width / 4, slide.top + slide.height / 2); await hand("click", 1);
      must(await until(() => shown() !== strong) && shown() !== taken, "its strength shows nothing");
      // the eyedropper, beside the colour without opening it
      await tab("Markup");
      const drop = named("Pick a colour from the photo", ".ph-mk"), chip = $(".ph-chip"), a = chip.getBoundingClientRect(), b = drop.getBoundingClientRect();
      must(top(drop) && b.left - a.right < 24 && Math.abs(a.top + a.height / 2 - b.top - b.height / 2) < 4, "the eyedropper is not beside the colour");
      await click(drop); const f = $(".ph-ed-frame").getBoundingClientRect();
      await to(f.left + f.width * 0.4, f.top + f.height * 0.4);
      await until(() => /^#/.test($(".ph-lens span")?.textContent ?? ""));
      const seen = $(".ph-lens span")?.textContent;
      await hand("click", 1); must(await until(() => !$(".ph-lens")), "the eyedropper took nothing");
      await wait(300);
      must(seen && chip.style.background.includes(seen), `the colour is not ${seen}: ${chip.style.background}`);
      // a colour saved by a name, there again in an editor opened anew
      await click(chip); await until(() => $(".c-col-add")); $(".c-col-add").scrollIntoView(); await wait(150);
      await click($(".c-col-add")); await hand("type", "Wall"); await key("Return"); await wait(200);
      await click(chip); await wait(200); must(!$(".c-colour"), "the colour menu stays");
      await leave(); await enter(); await tab("Markup"); await click($(".ph-chip")); await until(() => $(".c-colour"));
      const kept = named("Wall", ".c-col-saved");
      must(kept, "the colour saved is gone");
      if (kept) {
        kept.scrollIntoView(); await wait(150); await click(kept); await wait(200);
        must($(".ph-chip").style.background.includes(seen), "the colour saved is not the one it was");
        await click(named("Remove Wall", ".c-col-saved"));
      }
      await click($(".ph-chip")); await leave();
      // and the one it took was copied
      now("the caption");
      await key("i"); await until(() => viewer().scrollTop > 8 && $(".ph-caption textarea")); await wait(400);
      const words = $(".ph-caption textarea"); await click(words); await key("ctrl+v"); await wait(300);
      must(words.value.trim() === seen, `pasted "${words.value}", not ${seen}`);
      words.value = "";
      await key("Escape"); must(await until(() => !viewer() && $(".ph-timeline"), 2000), "Escape did not leave the photo");
      await opened();
    },
    // Escape leaves the photo for the grid it was opened from
    async escape(part) {
      await place();
      const wrong = [];
      const leaves = async (what, ready, video = false) => {
        if (!viewer()) await opened(video);
        try { await ready(); } catch (e) { wrong.push(`${what}: ${e.message}`); return; }
        await key("Escape");
        if (!await until(() => !viewer() && $(".ph-timeline"), 1500)) { wrong.push(what); (await import(new URL("./app.js", location.href).href)).go("photos"); await until(() => !viewer()); }
      };
      const nowhere = () => document.activeElement?.blur?.();
      if (part === 1) {
        await leaves("just opened", async () => {});
        await leaves("zoomed by +", async () => { await click($('.ph-zoom [aria-label="Zoom in"]')); await until(zoomed); });
        await leaves("zoomed by a double click", async () => { await to(...middle($(".ph-stage"))); await hand("click", "--repeat", 2, "--delay", 80, 1); await until(zoomed); });
        await leaves("a click on the photo", async () => { await click($(".ph-stage")); });
        await leaves("the focus nowhere", async () => { nowhere(); });
      } else if (part === 2) {
        await leaves("the details open", async () => { await key("i"); await until(() => viewer().scrollTop > 8); await wait(400); });
        await leaves("writing the caption", async () => { await key("i"); await until(() => viewer().scrollTop > 8 && $(".ph-caption textarea")); await wait(400); await click($(".ph-caption textarea")); await until(() => document.activeElement?.tagName === "TEXTAREA"); });
        for (const name of ["Favourite", "Next"]) await leaves(`the focus on ${name}`, async () => { const b = $(`.ph-viewer [aria-label="${name}"]`); b.focus(); if (document.activeElement !== b) throw new Error("no focus"); });
        await leaves("after the editor", async () => {
          const [x, y] = middle($('.ph-viewer [aria-label="Edit"]')); await to(x, y); await hand("click", 1);
          if (!await until(() => $(".ph-edit"))) throw new Error("no editor");
          await wait(300);
          const out = [...document.querySelectorAll(".ph-edit button")].find((b) => ["Cancel", "Close", "Save"].includes(b.textContent.trim() || b.ariaLabel));
          if (!out) throw new Error("no way out of the editor");
          await click(out);
          if (!await until(() => viewer() && picture())) throw new Error("not back at the photo");
        });
      } else {
        await leaves("a video", async () => {}, true);
        await leaves("a click on a video", async () => { await click($(".ph-stage")); }, true);
      }
      return wrong;
    },
    // An album as a person makes one: the plus, a name, photos picked and
    // added, one taken out, named again, deleted and had back
    async album() {
      await place();
      const wrong = [], see = (what, ok) => { if (!ok) wrong.push(what); };
      const titled = () => $(".ph-album-page c-inline-field input"), shown = () => document.querySelectorAll(".ph-album-page .ph-sq-grid .ph-sq").length;
      const called = (label, within = "") => [...document.querySelectorAll(`${within} button`)].find((b) => (b.ariaLabel || b.textContent.trim()) === label && b.getClientRects().length);
      const press = async (label, within) => { if (!await until(() => called(label, within) && !called(label, within).disabled)) throw new Error(`no ${label} to press`); await click(called(label, within)); };
      const type = (text) => hand("type", "--delay", 15, text);
      const cards = () => [...document.querySelectorAll(".ph-album[data-own] .name")].map((n) => n.textContent);
      (await import(new URL("./app.js", location.href).href)).go("photoAlbums");
      await until(() => $(".ph-album[data-own]"));
      const plus = called("New album", ".ph-main");
      let ms = -1;
      plus.addEventListener("click", () => { const t0 = performance.now(); until(titled).then(() => { ms = Math.round(performance.now() - t0); }); }, { once: true, capture: true });
      await click(plus);
      see("the plus opens the album's page", await until(titled) && titled().value === "New album");
      await until(() => ms >= 0);
      see(`the page opens at once (${ms} ms)`, ms >= 0 && ms < 100);
      see("its name is ready to be typed", document.activeElement === titled());
      await type("Maine"); await key("Return"); await wait(100);
      await press("Add photos", ".ph-main");
      if (!await until(() => document.querySelectorAll(".ph-pick").length > 5)) throw new Error("no photos to pick");
      for (const i of [0, 1, 2]) await click(document.querySelectorAll(".ph-pick")[i]);
      see("three are picked", $(".ph-pick-bar h2").textContent === "3 selected");
      await press("Add", ".ph-pick-bar");
      see("three are in it", await until(() => shown() === 3) && titled().value === "Maine");
      await press("Select", ".ph-album-bar");
      await until(() => $(".ph-pick"));
      await click($(".ph-pick"));
      await press("Remove", ".ph-pick-bar");
      see("one is out", await until(() => titled() && shown() === 2));
      // one of its photos, and Esc back to it
      await click($(".ph-album-page .ph-sq"));
      see("a photo of it opens", await until(viewer));
      await wait(300); await key("Escape");
      see("Esc goes back to the album", await until(() => titled()?.value === "Maine" && shown() === 2));
      await click(titled()); await key("ctrl+a"); await type("Acadia"); await key("Return"); await wait(100);
      await press("Albums", ".ph-album-bar");
      see(`it is named again (${cards()})`, await until(() => cards().includes("Acadia") && !cards().includes("Maine")));
      const drop = async () => {
        await click([...document.querySelectorAll(".ph-album[data-own]")].find((c) => c.querySelector(".name").textContent === "Acadia"));
        await until(titled);
        await press("More", ".ph-album-bar");
        const item = () => [...document.querySelectorAll('[role="menuitem"]')].find((x) => x.textContent.trim() === "Delete album");
        if (!await until(item)) throw new Error("no Delete album in the menu");
        await click(item());
        return until(() => $(".ph-albums") && !titled() && cards().length && !cards().includes("Acadia"));
      };
      see("deleted, it is gone", await drop());
      await press("Undo");
      see("Undo brings it back", await until(() => cards().includes("Acadia")));
      see("and deleted again", await drop());
      window.__note = `the album's page ${ms} ms after the plus`;
      return wrong;
    },
    // the library read again, at the size the walk's world gives it now
    async many() {
      const p = await import(new URL("./screens/photos/photos.js", location.href).href), app = await import(new URL("./app.js", location.href).href);
      p.forgetMonths(); app.go("home"); await wait(300); app.go("photos");
      await grid();
    },
    // The scroll bar's thumb dragged by hand through 20,000 photos. While it
    // is dragged and after: the frames' gaps, and how long the screen where it
    // stopped waits for its last picture
    async bar(kind) {
      await place();
      const sc = $(".ph-scroll"), r = sc.getBoundingClientRect(), long = sc.scrollHeight, x = r.right - 4;
      const thumb = () => { const h = $(".ph-hand").getBoundingClientRect(); return h.top + h.height / 2; };
      sc.scrollTop = 0; await wait(600);
      // the share of the photos due on the screen that are drawn
      const drawn = (sharp, picture) => { const v = sc.getBoundingClientRect(); const seen = [...sc.querySelectorAll(".ph-tile")].filter((t) => { const q = t.getBoundingClientRect(); return q.bottom > v.top && q.top < v.bottom; }); return seen.filter((t) => t.firstElementChild && !(sharp && t.querySelector(".rough, .glance")) && !(picture && t.firstElementChild.className === "glance")).length / Math.max(1, window.__photos.due(), seen.length); };
      // every 4 px of the bar are screens of photos
      const way = { normal: { by: 1, every: 0.033, n: 90 }, fast: { by: 6, every: 0.016, n: 70 }, jump: { by: 380, every: 0.05, n: 1 } }[kind];
      // how the pictures come, whatever the machine's speed: `alone`, the
      // share of the photos passed that were read one by one and not with
      // their screen; and `late`, the frames with a photo still standing
      // without the picture that had come for it
      const { fetch, createImageBitmap } = window, of = new Map(), brought = new Set(), single = new Set(), due = new Set();
      const bare = (e) => !e.firstElementChild || e.firstElementChild.className === "glance";
      let late = 0, moving = true;
      window.fetch = async (url, ...more) => {
        const [, size, ids] = String(url).match(/\/(gs?|g2)\/([^/]+)$/) ?? [];
        if (moving && ids && size !== "gs" && !brought.has(ids)) single.add(ids);
        const list = size === "gs" ? ids.split("-") : [], at = [...sc.querySelectorAll(".ph-tile")].filter((e) => list.includes(e.dataset.id));
        const a = await fetch.call(window, url, ...more);
        if (list.length) { const blob = a.blob.bind(a); a.blob = async () => { const b = await blob(); of.set(b, [list, at]); return b; }; }
        return a;
      };
      window.createImageBitmap = async (from, ...more) => { const b = await createImageBitmap.call(window, from, ...more); const [list, at] = of.get(from) ?? [[], []]; for (const id of list) brought.add(id); for (const e of at) due.add(e); return b; };
      const y0 = thumb(), acts = [];
      for (let i = 1; i <= way.n; i++) acts.push("mousemove", ...on(x, y0 + i * way.by), "sleep", way.every);
      await hand("mousemove", ...on(x, y0), "sleep", 0.1, "mousedown", 1, "sleep", 0.05);
      const gaps = []; let last = performance.now(), going = true, filled = 0, pictures = 0, least = 1, frames = 0;
      const beat = (t) => { gaps.push(t - last); last = t; frames++; const f = drawn(); filled += f; least = Math.min(least, f); pictures += drawn(false, true); late += [...due].some((e) => e.isConnected && bare(e)); if (going) requestAnimationFrame(beat); };
      requestAnimationFrame((t) => { last = t; requestAnimationFrame(beat); });
      await hand(...acts);
      moving = false;
      const alone = Math.round((100 * single.size) / Math.max(1, new Set([...single, ...brought]).size));
      const top = sc.scrollTop, stop = performance.now();
      const small = (await until(() => sc.scrollTop > 0 && drawn(false, true) === 1, 10000)) ? Math.round(performance.now() - stop) : -1;
      const came = await until(() => sc.scrollTop > 0 && drawn(true) === 1, 10000);
      const wait1 = performance.now() - stop;
      going = false;
      Object.assign(window, { fetch, createImageBitmap });
      await hand("mouseup", 1);
      gaps.sort((a, b) => a - b);
      const q = (f) => Math.round(gaps[Math.min(gaps.length - 1, Math.floor(gaps.length * f))]);
      return { kind, px: Math.round(top), of: long, frames, p50: q(0.5), p95: q(0.95), max: q(1), filled: Math.round((100 * filled) / frames), least: Math.round(100 * least), pictures: Math.round((100 * pictures) / frames), alone, late, small, shown: came ? Math.round(wait1) : -1 };
    },
  };
})();
