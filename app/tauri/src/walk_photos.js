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
  const middle = (e) => { const r = e.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; };
  const to = (x, y) => hand("mousemove", ...on(x, y), "sleep", 0.05);
  const click = async (e) => { await to(...middle(e)); await hand("click", 1); };
  const key = (k) => hand("key", k);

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
    // + and -: seen for as long as the photo is zoomed, and while the pointer
    // is on it, however long that rests
    async buttons(part) {
      await place();
      const wrong = [], must = (what) => { if (!buttons()) wrong.push(what); };
      const zoom = (name) => $(`.ph-zoom [aria-label="${name}"]`);
      if (part === 1) {
        await opened();
        await wait(LONG); must("opened, the pointer resting where it pressed");
        await to(...middle($(".ph-stage"))); await wait(LONG); must("the pointer resting on the photo");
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
        await wait(LONG); must("the wheel, then a rest");
        await key("0"); await until(() => !zoomed()); await wait(400);
        await hand("click", "--repeat", 2, "--delay", 80, 1);
        if (!await until(zoomed, 1500)) wrong.push("a double click did not zoom");
        await wait(LONG); must("a double click, then a rest");
        const [x, y] = middle($(".ph-stage"));
        await hand("mousemove", ...on(x, y), "mousedown", 1, "sleep", 0.05, "mousemove", ...on(x - 60, y - 30), "sleep", 0.05, "mousemove", ...on(x - 120, y - 60), "mouseup", 1);
        await wait(LONG); must("dragged, then a rest");
        await to(innerWidth / 2, 12); await wait(LONG); must("zoomed, the pointer off the photo");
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
      await wait(LONG); must(buttons(), "+ and - went, zoomed by the wheel");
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
      const choices = () => [...document.querySelectorAll(".c-menu [role=menuitem]")];
      const down = async () => { await click($('.ph-viewer [aria-label="Download"]')); await wait(300); };
      await downloads();
      await down();
      if (choices().length || await downloads() !== "edited") wrong.push("one without edits is not saved at once");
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
        await click(choices()[n]); await wait(200);
        const got = await downloads();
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
      const thumb = () => r.top + (sc.scrollTop / (long - sc.clientHeight)) * (r.height - Math.max(20, (r.height * sc.clientHeight) / long)) + 8;
      sc.scrollTop = 0; await wait(600);
      // the share of the screen's photos that are drawn: a month's heading or
      // two may take a row, never more
      const full = Math.floor(sc.clientWidth / 184) * Math.floor(sc.clientHeight / 200);
      const drawn = (sharp, picture) => { const v = sc.getBoundingClientRect(); const seen = [...sc.querySelectorAll(".ph-tile")].filter((t) => { const q = t.getBoundingClientRect(); return q.bottom > v.top && q.top < v.bottom; }); return seen.filter((t) => t.firstElementChild && !(sharp && t.querySelector(".rough, .glance")) && !(picture && t.firstElementChild.className === "glance")).length / Math.max(full, seen.length); };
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
