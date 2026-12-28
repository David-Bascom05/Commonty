//! The walk's steps of photos, and what its made-up account answers them.
//! Seconds: 228
use super::*;

pub(super) const PART: Part = Part {
    desktop: &[(200, || with_hands(desktop())), (500, desktop_video_hevc)],
    phone: &[(200, phone)],
    helpers: &[HELPERS, SCROLL_KIT, HANDS],
    answers,
    on_device,
    set,
};

// the page helpers only these steps use
const HELPERS: &str = "Object.assign(window.__w, {\
  /* a click on something that comes in its own time: waited for, then clicked */\
  async press(sel, text) { for (let i = 0; i < 1000 && ![...document.querySelectorAll(sel)].some((x) => !text || x.textContent.includes(text)); i++) await new Promise((done) => setTimeout(done, 20)); this.click(sel, text); },\
});";

fn desktop() -> Vec<Step> {
    vec![
        // Photos (photos.md, Browsing): David's targets, as failing checks
        s("Photos", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Photos'), 300)", "=document.querySelectorAll('.ph-tile :is(canvas, img)').length > 10 && window.__photos.first >= 0"),
        s("PhotosFirstPaint", "", "=(window.__note = `first paint ${Math.round(window.__photos.first)} ms (opened at ${Math.round(window.__photos.opened)}, ${window.__photos.asked} tiles asked, read ahead at ${Math.round(window.__photos.ahead)}, longest frame gap ${Math.round(window.__photos.gap)})`) && window.__photos.first < 100"),
        // the grid uses the whole window: its scroll bar at the window's
        // right edge and bottom, the photos inside it, clear of the bar
        s("PhotosEdge", "", "=(() => { const sc = document.querySelector('.ph-scroll'); const r = sc.getBoundingClientRect(); const tiles = [...sc.querySelectorAll('.ph-tile')].map((t) => t.getBoundingClientRect().right); const right = Math.max(...tiles); window.__note = `scroller ${Math.round(r.left)}-${Math.round(r.right)} of ${innerWidth}, bottom ${Math.round(r.bottom)} of ${innerHeight}, photos end at ${Math.round(right)}`; return r.right >= innerWidth - 1 && r.bottom >= innerHeight - 1 && right <= r.right - 12 && document.querySelector('#view').scrollHeight <= document.querySelector('#view').clientHeight; })()"),
        // camera raw files show their own pictures, never a marked tile
        s("PhotosRaw", "", "=(() => { const sc = document.querySelector('.ph-scroll'); const v = sc.getBoundingClientRect(); const on = [...sc.querySelectorAll('.ph-tile')].filter((t) => { const r = t.getBoundingClientRect(); const i = parseInt(t.dataset.id.slice(32), 16); return r.bottom > v.top && r.top < v.bottom && i % 41 === 7 && i % 37 !== 5; }); const drawn = on.filter((t) => !t.classList.contains('none') && (t.querySelector('canvas')?.width ?? t.querySelector('img')?.naturalWidth) > 0); window.__note = `${on.length} raw files on screen, ${drawn.length} with their own picture`; return on.length > 0 && drawn.length === on.length; })()"),
        // a fling at 50 photos a second for two seconds: no tile on screen
        // without its picture, and drawing never takes a frame
        s("PhotosFling", "(() => { window.__flung = false; window.__photos.blank = 0; window.__photos.drawMax = 0; const sc = document.querySelector('.ph-scroll'); const per = 50 / (sc.querySelectorAll('.ph-row')[0].children.length || 6) * sc.querySelector('.ph-tile').offsetHeight; const t0 = performance.now(); const step = () => { const t = performance.now() - t0; sc.scrollTop = t * per / 1000; if (t < 2000) requestAnimationFrame(step); else window.__flung = true; }; requestAnimationFrame(step); })()", "=(window.__note = `${window.__photos.blank} blank, longest draw ${window.__photos.drawMax.toFixed(1)} ms`) && window.__flung && window.__photos.blank === 0 && window.__photos.drawMax < 16"),
        // a long scroll through thousands of photos, judged on what the
        // grid did, the same on every machine (SCROLL_LOAD_OK)
        s("PhotosScrollLoad", SCROLL_LOAD, SCROLL_LOAD_OK),
        // each tile's canvas in memory, never on the GPU: those draw nothing
        // once the grid is shown again after the viewer (photos.js, cropOf).
        // This step sees the canvas's kind alone, not what is painted: on
        // Xvfb's software GL both kinds paint. That every tile is painted
        // after the viewer shows only on a GPU, looked at by hand (2026-12-24)
        s("PhotosTilesInMemory", "", "=(() => { const all = [...document.querySelectorAll('.ph-tile canvas')]; const gpu = all.filter((c) => c.getContext('2d')?.getContextAttributes?.().willReadFrequently !== true).length; window.__note = `${all.length} tiles, ${gpu} drawn on the GPU`; return all.length > 8 && gpu === 0; })()"),
        s("PhotosLateMonth", LATE_MONTH, "=(() => { const x = window.__late; if (!x) return false; window.__note = `${x.tiles} tiles on screen, ${x.before} without a picture before the late answer, ${x.after} after`; return x.tiles > 8 && x.before === 0 && x.after === 0; })()"),
        // a plain click on the photo on screen farthest from its middle, the
        // last the grid gets ready: no hover, as on a phone. Its picture was
        // decoded before the tap (`had`), and the tap comes once the grid has
        // made ready what it shows (asked since it last moved or changed
        // size, nothing left to decode). The layout checks between steps
        // resize the window, and the grid readied nothing after a resize:
        // every open was cold, 11-49 ms by what the device had fitted (58
        // once on CI, 2026-12-20)
        s("PhotoOpen", "(async () => { window.__gridReady = false; for (let i = 0; i < 2000; i++) { const p = window.__photos; if (p.aheadAt > p.scrolledAt && p.aheadAt > p.resizedAt && p.readying() === 0) { window.__gridReady = true; break; } await new Promise((done) => setTimeout(done, 10)); } const sc = document.querySelector('.ph-scroll').getBoundingClientRect(); const mx = (sc.left + sc.right) / 2, my = (sc.top + sc.bottom) / 2; const seen = [...document.querySelectorAll('.ph-tile')].filter((t) => { const r = t.getBoundingClientRect(); return r.top >= sc.top && r.bottom <= sc.bottom; }); const far = (t) => { const r = t.getBoundingClientRect(); return Math.hypot((r.left + r.right) / 2 - mx, (r.top + r.bottom) / 2 - my); }; seen.sort((a, b) => far(b) - far(a))[0].click(); })()", "=(window.__note = `open ${Math.round(window.__photoShown)} ms (${JSON.stringify(window.__photoPhases ?? {})})${window.__gridReady ? '' : ', the grid never got ready'}`) && window.__gridReady && window.__photoPhases?.had === 'decoded' && window.__photoShown >= 0 && window.__photoShown < 50 && document.querySelector('.ph-stage img') && document.querySelector('.ph-info .ph-fact')"),
        // the arrows come as the pointer moves, and go on to the next photo
        s("PhotoArrows", "(async () => { window.__arrows = -1; const m = await import('./app.js'); m.go('photo', { view: 'timeline', month: 202512, id: (202512).toString(16).padStart(32, '0') + (20).toString(16).padStart(32, '0') }); while (document.querySelectorAll('.ph-step:not([hidden])').length < 2 || !document.querySelector('.ph-stage img')) await new Promise((done) => setTimeout(done, 10)); const rest = document.querySelectorAll('.ph-left.awake').length; document.querySelector('.ph-stage').dispatchEvent(new PointerEvent('pointermove', { pointerType: 'mouse', bubbles: true })); window.__arrows = document.querySelectorAll('.ph-left.awake .ph-step').length - rest; document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true })); })()", "=window.__arrows === 2 && document.querySelector('.ph-stage img') && document.querySelector('.ph-info .ph-fact')"),
        // zoomed where it was double-clicked: the original's own pixels, one
        // for one, in pieces, none larger than one; 0 fits it again
        s("PhotoZoom", "(async () => { window.__zoomed = ''; const b = document.querySelector('.ph-stage').getBoundingClientRect(); document.querySelector('.ph-stage').dispatchEvent(new MouseEvent('dblclick', { clientX: b.left + b.width / 2, clientY: b.top + b.height / 2, bubbles: true })); const pieces = () => [...document.querySelectorAll('.ph-deep img')]; for (let i = 0; i < 500 && !(document.querySelector('.ph-much')?.textContent === '100 %' && pieces().length > 1 && pieces().every((p) => p.naturalWidth > 0)); i++) await new Promise((done) => setTimeout(done, 10)); window.__zoomed = `${document.querySelector('.ph-much')?.textContent}, ${pieces().length > 1 && pieces().every((p) => p.naturalWidth > 0 && p.naturalWidth <= 513) ? 'pieces' : 'no pieces'}, ${((off) => (off < 0.05 ? 'one for one' : `not one for one: ${off.toFixed(3)} of a pixel off`))(Math.max(...pieces().map((p) => { const r = p.getBoundingClientRect(), d = devicePixelRatio, on = (n) => Math.abs(n - Math.round(n)); return Math.max(Math.abs(r.width * d - p.naturalWidth), Math.abs(r.height * d - p.naturalHeight), on(r.left * d), on(r.top * d)); })))}`; document.dispatchEvent(new KeyboardEvent('keydown', { key: '0', bubbles: true })); })()", "=(window.__note = window.__zoomed) === '100 %, pieces, one for one' && document.querySelector('.ph-much').textContent === 'Fit' && (() => { const p = document.querySelector('.ph-pic').getBoundingClientRect(), t = document.querySelector('.ph-stage').getBoundingClientRect(); return p.width <= t.width + 1 && p.height <= t.height + 1; })()"),
        // all the way in by Ctrl and the wheel, then dragged across: the
        // window holds the pieces in sight and no more, and never stands still
        s("PhotoZoomFar", "(async () => { window.__far = null; const st = document.querySelector('.ph-stage'), r = st.getBoundingClientRect(), at = { clientX: r.left + r.width / 2, clientY: r.top + r.height / 2, bubbles: true, cancelable: true }, much = () => parseInt(document.querySelector('.ph-much').textContent.replace(/\\D/g, '')) || 0, frame = () => new Promise(requestAnimationFrame), pieces = () => [...document.querySelectorAll('.ph-deep img')]; let last = performance.now(), gap = 0, most = 0; const beat = async () => { await frame(); const n = performance.now(); gap = Math.max(gap, n - last); last = n; most = Math.max(most, pieces().length); }; for (let i = 0; i < 200 && much() < 400; i++) { st.dispatchEvent(new WheelEvent('wheel', { ...at, deltaY: -20, ctrlKey: true })); await beat(); } const far = much(); const touch = (type, x, y) => st.dispatchEvent(new PointerEvent(type, { ...at, clientX: at.clientX + x, clientY: at.clientY + y, pointerId: 1, pointerType: 'mouse', button: 0 })); for (let k = 0; k < 6; k++) { touch('pointerdown', 300, 0); for (let i = 1; i <= 30; i++) { touch('pointermove', 300 - 20 * i, 0); await beat(); } touch('pointerup', -300, 0); } for (let i = 0; i < 500 && !(pieces().length && pieces().every((p) => p.naturalWidth > 0)); i++) await beat(); window.__far = { far, most, gap: Math.round(gap), sharp: pieces().length > 0 && pieces().every((p) => p.naturalWidth > 0 && p.naturalWidth <= 513), still: document.querySelector('.ph-stage').classList.contains('zoomed') }; document.dispatchEvent(new KeyboardEvent('keydown', { key: '0', bubbles: true })); })()", "=(window.__note = JSON.stringify(window.__far)) && window.__far?.far >= 400 && window.__far.sharp && window.__far.still && window.__far.most <= 40 && window.__far.gap < 250 && !document.querySelector('.ph-stage.zoomed')"),
        // left before its original is there: said at once, and again when it is
        s("PhotoZoomLeft", "(async () => { window.__told = null; const { viewer } = await import('./shared/photo/viewer.js'); const told = []; let answer = null; const v = viewer({ actions: [], step() {}, again: async () => null, original: () => new Promise((done) => { answer = done; }), letGo: (id) => told.push(id) }); v.root.style.cssText = 'position: fixed; inset: 0; visibility: hidden'; document.body.append(v.root); const img = new Image(); img.src = document.querySelector('.ph-stage img').src; await img.decode(); v.show('a', img); const r = v.stage.getBoundingClientRect(); v.stage.dispatchEvent(new MouseEvent('dblclick', { clientX: r.left + r.width / 2, clientY: r.top + r.height / 2, bubbles: true })); for (let i = 0; i < 300 && !answer; i++) await new Promise(requestAnimationFrame); v.leave(); const first = told.length; answer?.({ w: 4000, h: 3000, url: () => '' }); await new Promise((done) => setTimeout(done, 50)); v.root.remove(); window.__told = [first, told.length]; })()", "=(window.__note = `said ${window.__told}`) && String(window.__told) === '1,2'"),
        // a touchpad's pinch, as the window gets it (PINCHES): the photo is
        // twice as large, on its bar too, and the page is as it was
        #[cfg(target_os = "linux")]
        s("PhotoPinch", PINCH, PINCHED),
        #[cfg(target_os = "linux")]
        s("PhotoPinchBar", PINCH, PINCHED),
        // the details are under the photo, which fills the window
        s("PhotoDetails", "document.dispatchEvent(new KeyboardEvent('keydown', { key: '0', bubbles: true })); window.__fit = !document.querySelector('.ph-stage.zoomed') && document.querySelector('.ph-stage').clientWidth === innerWidth; document.dispatchEvent(new KeyboardEvent('keydown', { key: 'i', bubbles: true }))", "=(() => { const f = document.querySelector('.ph-info .ph-fact')?.getBoundingClientRect(); const says = [...document.querySelectorAll('.ph-info .ph-fact')].map((r) => [...r.children].map((c) => c.textContent).join(': ')).join('; '); window.__note = says; return window.__fit && document.querySelector('.ph-viewer').scrollTop > 8 && f && f.top < innerHeight && ['Lens: NIKKOR Z DX 16-50mm f/3.5-6.3 VR, 35 mm (52 mm on 35 mm film)', 'Exposure: 1/125 s, f/6.3, ISO 400', 'Size: 6048 x 4024, 24 megapixels, 27.4 MB', 'Place: Near New York (40.7100, -74.0000)'].every((t) => says.includes(t)) && !says.includes('program'); })()"),
        // a video from the grid: playing from this device's opening seconds
        // at full quality, then a seek past them, to what the network brings
        s("VideoOpen", "__w.click('.ph-act[aria-label=Back]'); setTimeout(() => { const t = [...document.querySelectorAll('.ph-tile')].find((x) => x.querySelector('.ph-dur')); t.scrollIntoView({ block: 'center' }); setTimeout(() => t.click(), 400); }, 600)", "=(window.__note = `video starts ${Math.round(window.__videoStarted)} ms (${JSON.stringify(window.__videoPhases ?? {})}), ${document.querySelector('.ph-stage video')?.videoWidth}x${document.querySelector('.ph-stage video')?.videoHeight}, turned ${document.querySelector('.ph-stage video')?.dataset.turned ?? 'by the window'} ${document.querySelector('.ph-cannot')?.dataset.why ?? ''}`) && window.__videoStarted >= 0 && window.__videoStarted < 300 && ((v) => v.videoHeight > v.videoWidth || ['90', '270'].includes(v.dataset.turned))(document.querySelector('.ph-stage video'))"),
        s("VideoSeek", "(() => { window.__seeked = -1; window.__seekedAt = -1; const v = document.querySelector('.ph-stage video'); if (!v) return; const t = performance.now(); v.addEventListener('seeked', () => { window.__seeked = performance.now() - t; window.__seekedAt = v.currentTime; }, { once: true }); v.currentTime = 6; })()", "=(window.__note = `seek ${Math.round(window.__seeked)} ms, landed at ${window.__seekedAt?.toFixed(2)}`) && window.__seeked >= 0 && Math.abs(window.__seekedAt - 6) < 1"),
    ]
}

fn desktop_video_hevc() -> Vec<Step> {
    vec![
        // an iPhone's HEVC video plays in this window too
        s("VideoHevc", "(() => { window.__videoStarted = -1; import('./app.js').then((m) => m.go('photo', { view: 'timeline', id: '0'.repeat(60) + 'eeee', month: 202512, media: 1, tapped: performance.now() })); })()", "=(window.__note = `HEVC starts ${Math.round(window.__videoStarted)} ms, ${document.querySelector('.ph-stage video')?.videoWidth}x${document.querySelector('.ph-stage video')?.videoHeight} ${document.querySelector('.ph-cannot')?.dataset.why ?? ''}`) && window.__videoStarted >= 0 && window.__videoStarted < 300 && document.querySelector('.ph-stage video').videoWidth === 1280"),
        // a file this window cannot play says so and offers the original
        s("VideoCannot", "import('./app.js').then((m) => m.go('photo', { view: 'timeline', id: '0'.repeat(60) + 'ffff', month: 202512, media: 1 }))", "=[...document.querySelectorAll('.ph-cannot button')].some((b) => b.textContent === 'Download') && document.querySelector('.ph-cannot p').textContent === \"This video can't play here yet.\""),
        s("VideoBack", "__w.click('.ph-act[aria-label=Back]'); setTimeout(() => __w.click('.ph-tile'), 600)", ".ph-stage img"),
        s("PhotoEdit", "__w.click('.ph-act[aria-label=Edit]')", "=document.querySelector('.ph-ed-src > img') && document.querySelector('.ph-dial') && document.querySelector('.ph-act[aria-label=\"Turn right\"]')"),
        // turned a quarter, reverted where it stands, and that undone too
        s("PhotoRevert", "(async () => { const frame = document.querySelector('.ph-ed-frame'), wide = () => frame.offsetWidth > frame.offsetHeight; const seen = [wide()]; for (const press of [() => __w.click('.ph-act[aria-label=\"Turn right\"]'), () => __w.click('.ph-act[aria-label=Reset]'), () => __w.click('.ph-act[aria-label=Undo]'), () => __w.click('.ph-act[aria-label=Undo]')]) { press(); await new Promise((done) => setTimeout(done, 50)); seen.push(wide()); } window.__reverted = seen.join(); })()", "=(window.__note = `wide: ${window.__reverted}`) && window.__reverted === 'true,false,true,false,true' && document.querySelector('.ph-ed-src > img') && document.querySelector('.ph-act[aria-label=Undo]').disabled"),
        // closed with a turn not saved: asked first, and kept as it was
        s("PhotoClose", "__w.click('.ph-act[aria-label=\"Turn right\"]'); __w.click('.ph-act[aria-label=Cancel]')", "=document.querySelector('.ph-edit') && [...document.querySelectorAll('.c-popup-foot c-button')].map((b) => b.textContent).join() === 'Save,Discard,Keep editing'"),
        s("PhotoCloseKept", "__w.click('.c-popup-foot c-button button', 'Keep editing'); __w.click('.ph-act[aria-label=Undo]')", "=document.querySelector('.ph-edit') && !document.querySelector('.c-popup') && document.querySelector('.ph-act[aria-label=Undo]').disabled"),
        // Escape is the same way out; the question's own Escape is Keep editing
        s("PhotoEditEscape", "(() => { __w.click('.ph-act[aria-label=\"Turn right\"]'); const press = () => document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); press(); window.__asked = document.querySelector('.c-popup h2')?.textContent; press(); __w.click('.ph-act[aria-label=Undo]'); })()", "=document.querySelector('c-header').classList.contains('sub') && window.__asked === \"Save this photo's edits?\" && document.querySelector('.ph-edit') && !document.querySelector('.c-popup') && document.querySelector('.ph-act[aria-label=Undo]').disabled"),
        // Android's own back is that way out too; back again is Keep editing
        s("PhotoPhoneBack", "(() => { __w.click('.ph-act[aria-label=\"Turn right\"]'); const first = window.__back(); window.__asked = document.querySelector('.c-popup h2')?.textContent; window.__took = first && window.__back(); __w.click('.ph-act[aria-label=Undo]'); })()", "=window.__took === true && window.__asked === \"Save this photo's edits?\" && document.querySelector('.ph-edit') && !document.querySelector('.c-popup') && document.querySelector('.ph-act[aria-label=Undo]').disabled"),
        // the crop by hand: a corner drawn in cuts the photo and the frame then
        // fills the room, the rest of the photo dimmed round it; the photo is
        // dragged and zoomed under the frame; a shape holds the frame to it,
        // turning turns the crop too; and each is one step to undo
        s("PhotoCrop", "(async () => { window.__crop = null; const said = [], q = (s) => document.querySelector(s), wait = (n = 450) => new Promise((done) => setTimeout(done, n)); __w.click('.ph-ed-parts button', 'Crop'); await wait(100); const stage = q('.ph-ed-stage'), box = () => q('.ph-ed-frame').getBoundingClientRect(), all = () => q('.ph-ed-whole').getBoundingClientRect(), px = () => q('.ph-pixels').textContent.split(' × ').map(Number); const to = (type, x, y, o = {}) => stage.dispatchEvent(new PointerEvent(type, { clientX: x, clientY: y, pointerId: 1, pointerType: 'mouse', bubbles: true, ...o })); const near = (a, b, e = 3) => Math.abs(a - b) <= e, check = (name, ok, more = '') => { if (!ok) said.push(`${name} ${more}`); }; const [w, h] = px(), b0 = box(); check('handles', document.querySelectorAll('.ph-ed-cut i').length === 8 && getComputedStyle(q('.ph-ed-cut')).display === 'block'); to('pointerdown', b0.right, b0.bottom); to('pointermove', b0.left + b0.width * 0.8, b0.top + b0.height * 0.8); to('pointermove', b0.left + b0.width / 2, b0.top + b0.height * 0.75); check('under the hand', near(box().right, b0.left + b0.width / 2) && near(box().bottom, b0.top + b0.height * 0.75) && near(all().width, b0.width) && Number(getComputedStyle(q('.ph-ed-grid')).opacity) === 1, JSON.stringify(box())); to('pointerup', b0.left + b0.width / 2, b0.top + b0.height * 0.75); await wait(); const b1 = box(), s = stage.getBoundingClientRect(); check('cut', near(px()[0], w / 2, 4) && near(px()[1], h * 0.75, 4), px()); check('fills the room', near(b1.left - s.left, s.right - b1.right) && b1.height > b0.height * 0.9 && near(all().width, b1.width * 2, 6), JSON.stringify(b1)); const a1 = all(); to('pointerdown', b1.left + 100, b1.top + 100); to('pointermove', b1.left + 60, b1.top + 100); to('pointerup', b1.left + 60, b1.top + 100); await wait(); check('dragged under it', near(all().left, a1.left - 40) && near(box().left, b1.left) && near(px()[0], w / 2, 4), `${a1.left} ${all().left}`); for (let i = 0; i < 4; i++) stage.dispatchEvent(new WheelEvent('wheel', { deltaY: -60, clientX: b1.left + 50, clientY: b1.top + 50, bubbles: true, cancelable: true })); await wait(900); check('zoomed under it', px()[0] < w * 0.4 && near(box().width, b1.width) && near(px()[0] / px()[1], (w / 2) / (h * 0.75), 0.02), px()); __w.click('.ph-shapes [aria-label=Square]'); await wait(); check('square', near(px()[0], px()[1], 1) && near(box().width, box().height), px()); const b2 = box(); to('pointerdown', b2.left, b2.top + b2.height / 2); to('pointermove', b2.left + 50, b2.top + b2.height / 2); to('pointerup', b2.left + 50, b2.top + b2.height / 2); await wait(); check('stays square', near(px()[0], px()[1], 1), px()); __w.click('.ph-shapes [aria-label=\"16:9\"]'); await wait(); check('16:9', near(px()[0] / px()[1], 16 / 9, 0.02), px()); const wide = px(); __w.click('.ph-act[aria-label=\"Turn right\"]'); await wait(); check('turned with it', near(px()[0], wide[1], 1) && near(px()[1], wide[0], 1) && q('.ph-shapes [aria-label=\"16:9\"]').ariaPressed === 'true', px()); __w.click('.ph-act[aria-label=\"Turn the frame on its side\"]'); await wait(); check('on its side', near(px()[0] / px()[1], 16 / 9, 0.02), px()); __w.click('.ph-act[aria-label=Mirror]'); await wait(); let steps = 0; while (!q('.ph-act[aria-label=Undo]').disabled && steps < 20) { __w.click('.ph-act[aria-label=Undo]'); steps++; } await wait(100); check('undone', steps === 9 && px()[0] === w && px()[1] === h && near(box().width, b0.width), `${steps} steps, ${px()}`); window.__crop = said; })()", "=window.__crop && (window.__note = window.__crop.join('; ')) === ''"),
        // under another tab only the crop is seen, larger; back in Crop the rest
        // of the photo is round it again. It ends with no crop: the photo runs
        // past the window round one, and the layout is looked at after it
        s("PhotoCropKept", "(async () => { const q = (s) => document.querySelector(s), wait = () => new Promise((done) => setTimeout(done, 450)), stage = q('.ph-ed-stage'), b = q('.ph-ed-frame').getBoundingClientRect(); const to = (type, x, y) => stage.dispatchEvent(new PointerEvent(type, { clientX: b.left + b.width * x, clientY: b.top + b.height * y, pointerId: 1, pointerType: 'mouse', bubbles: true })); for (const [x, y, u, v] of [[0, 0, 0.3, 0.2], [1, 1, 0.8, 0.9]]) { to('pointerdown', x, y); to('pointermove', u, v); to('pointerup', u, v); await wait(); } const px = q('.ph-pixels').textContent, over = []; for (const tab of ['Adjust', 'Crop']) { __w.click('.ph-ed-parts button', tab); await wait(); over.push(getComputedStyle(q('.ph-ed-frame')).overflow, getComputedStyle(q('.ph-ed-cut')).display, q('.ph-ed-whole').offsetWidth > q('.ph-ed-frame').offsetWidth * 1.2); } window.__kept = [...over, q('.ph-pixels').textContent === px, !q('.ph-act[aria-label=Undo]').disabled].join(' '); while (!q('.ph-act[aria-label=Undo]').disabled) __w.click('.ph-act[aria-label=Undo]'); })()", "=(window.__note = window.__kept) === 'hidden none true visible block true true true' && document.querySelector('.ph-act[aria-label=Undo]').disabled"),
        // the dial goes by tenths of a degree, over a fine grid
        s("PhotoDial", "(() => { const d = document.querySelector('.ph-dial'); d.focus(); for (const key of ['ArrowRight', 'ArrowRight', 'ArrowRight']) d.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true })); window.__dial = [d.ariaValueNow, document.querySelector('.ph-ed-stage').classList.contains('turning'), /rotate\\(0.3deg\\)/.test(document.querySelector('.ph-ed-src').style.transform)].join(' '); setTimeout(() => { while (!document.querySelector('.ph-act[aria-label=Undo]').disabled) __w.click('.ph-act[aria-label=Undo]'); }, 700); })()", "=window.__dial === '0.3 true true' && document.querySelector('.ph-dial').ariaValueNow === '0' && document.querySelector('.ph-act[aria-label=Undo]').disabled"),
        // its four adjustments; the editor's controls are measured at each size
        // (walk_layout.js): none is pressed flat
        s("PhotoAdjust", "__w.click('.ph-ed-parts button', 'Adjust')", "=[...document.querySelectorAll('.ph-ed-strip .ph-act')].map((b) => b.ariaLabel).join() === 'Brightness,Contrast,Warmth,Saturation' && document.querySelectorAll('.ph-ed-strip c-slider input[type=range]').length === 1"),
        // each adjustment by its symbol, marked once it is not at 0; every tab
        // and tool a symbol with a tooltip; and the ways out never move,
        // whatever the tab
        s("PhotoEditorBar", "(async () => { const wrong = [], wait = () => new Promise((done) => setTimeout(done, 60)); const outs = () => ['Cancel', 'Undo', 'Redo', 'Reset'].map((n) => document.querySelector(`.ph-ed-top .ph-act[aria-label=${n}]`)).concat([...document.querySelectorAll('.ph-ed-top c-button')].filter((b) => b.textContent === 'Save')).map((b) => { const r = b.getBoundingClientRect(); return `${Math.round(r.left)},${Math.round(r.top)}`; }).join(' '); for (const name of ['Contrast', 'Saturation']) { __w.click(`.ph-ed-strip .ph-act[aria-label=${name}]`); const i = document.querySelector('.ph-ed-strip c-slider input'); if (!document.querySelector('.ph-ed-strip c-slider').textContent.includes(name)) wrong.push(`${name}: another slider`); i.value = '40'; i.dispatchEvent(new Event('input')); i.dispatchEvent(new Event('change')); await wait(); if (!document.querySelector(`.ph-act[aria-label=${name}]`).classList.contains('set')) wrong.push(`${name}: not marked`); } if (!/contrast\\(1.4\\) saturate\\(1.4\\)/.test(document.querySelector('.ph-ed-src').style.filter)) wrong.push(document.querySelector('.ph-ed-src').style.filter); const first = outs(); for (const tab of document.querySelectorAll('.ph-ed-parts button')) { tab.click(); await wait(); if (!tab.querySelector('.icon')) wrong.push(`${tab.textContent}: no symbol`); if (outs() !== first) wrong.push(`${tab.textContent}: ${outs()}, not ${first}`); for (const b of document.querySelectorAll('.ph-ed-strip .ph-act, .ph-ed-top .ph-act')) if (!b.title || !b.querySelector('.icon, .ph-shape, canvas')) wrong.push(`${b.ariaLabel}: no symbol or no tooltip`); } __w.click('.ph-ed-parts button', 'Adjust'); for (let i = 0; i < 2; i++) __w.click('.ph-act[aria-label=Undo]'); await wait(); if (document.querySelector('.ph-act.set')) wrong.push('undone, and still marked'); window.__bars = wrong; })()", "=window.__bars && (window.__note = window.__bars.join('; ')) === '' && document.querySelector('.ph-act[aria-label=Undo]').disabled"),
        // the filters, each seen on a small picture of this photo as it is
        // adjusted; one picked is over the adjustments, by its strength, one
        // step each. (Their pixels cannot be read back, the photo comes by the
        // app's own scheme: what is drawn on each is watched instead.)
        s("PhotoFilters", "(async () => { window.__looks = null; const said = [], q = (s) => document.querySelector(s), wait = (n = 80) => new Promise((done) => setTimeout(done, n)), check = (name, ok, more = '') => { if (!ok) said.push(`${name} ${more}`); }; const look = () => q('.ph-ed-src').style.filter, slide = async (v) => { const i = q('.ph-ed-strip c-slider input'); i.value = v; i.dispatchEvent(new Event('input')); i.dispatchEvent(new Event('change')); await wait(); }; __w.click('.ph-ed-parts button', 'Adjust'); __w.click('.ph-ed-strip .ph-act[aria-label=Brightness]'); await slide('20'); const drawn = [], g = CanvasRenderingContext2D.prototype, draws = g.drawImage; g.drawImage = function (from, ...at) { drawn.push({ from: from.src ?? from, on: this.canvas }); return draws.call(this, from, ...at); }; const t = performance.now(); __w.click('.ph-ed-parts button', 'Filters'); const took = performance.now() - t; g.drawImage = draws; const tiles = [...document.querySelectorAll('.ph-look')]; check('ten of them', tiles.length === 10, tiles.length); check('this photo in each', drawn.length === 11 && drawn[0].from === q('.ph-ed-src > img').src && tiles.every((b, i) => drawn[i + 1].from === drawn[0].on && drawn[i + 1].on === b.querySelector('canvas')), drawn.length); check('adjusted too, no two alike', new Set(tiles.map((b) => b.querySelector('canvas').style.filter)).size === 10 && tiles.every((b) => b.querySelector('canvas').style.filter.startsWith('brightness(1.2)'))); check('none has no strength', q('.ph-ed-strip c-slider input').disabled); __w.click('.ph-look[aria-label=Mono]'); await wait(); check('over the adjustments', /^brightness\\(1.2\\).*grayscale\\(1\\)$/.test(look()), look()); await slide('50'); check('by its strength', /grayscale\\(0.5\\)$/.test(look()), look()); check('picked', q('.ph-look[aria-pressed=true]').ariaLabel === 'Mono' && !q('.ph-ed-strip c-slider input').disabled); __w.click('.ph-look[aria-label=\"No filter\"]'); await wait(); check('and off', !look().includes('grayscale'), look()); let steps = 0; while (!q('.ph-act[aria-label=Undo]').disabled && steps < 9) { __w.click('.ph-act[aria-label=Undo]'); steps++; } check('undone', steps === 4 && look().startsWith('brightness(1)'), steps); window.__took = Math.round(took); window.__looks = said; })()", "=window.__looks && (window.__note = `filters up in ${window.__took} ms ${window.__looks.join('; ')}`) && !window.__looks.length"),
        // the eyedropper's glass, and the colour it took and copied (the walk's
        // press is no person's, which the clipboard asks for: what is written is read here)
        s("PhotoDropper", "(async () => { window.__copied = ''; Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { write: async ([item]) => { window.__copied = await (await item.getType('text/plain')).text(); } } }); __w.click('.ph-ed-parts button', 'Markup'); __w.click('.ph-mk .ph-act[aria-label=\"Pick a colour from the photo\"]'); const r = document.querySelector('.ph-ed-frame').getBoundingClientRect(); const to = (type) => document.querySelector('.ph-ed-stage').dispatchEvent(new PointerEvent(type, { clientX: r.left + r.width * 0.3, clientY: r.top + r.height * 0.4, pointerId: 1, pointerType: 'mouse', bubbles: true })); to('pointermove'); while (!/^#/.test(document.querySelector('.ph-lens span').textContent)) await new Promise((done) => setTimeout(done, 10)); window.__glass = document.querySelector('.ph-lens span').textContent; to('pointerdown'); to('pointerup'); })()", "=/^#[0-9A-F]{6}$/.test(window.__glass ?? '') && window.__copied === window.__glass && (window.__told ||= document.querySelector('.ph-ed-waits').textContent === `${window.__glass} copied`) && !document.querySelector('.ph-lens') && (() => { __w.click('.ph-chip'); const took = document.querySelector('.c-col-numbers input[aria-label=HEX]')?.value; __w.click('.ph-chip'); return took === window.__glass; })()"),
        // drawn, moved, its colour typed, saved for the account, deleted, undone;
        // Revert takes the words being typed too
        s("PhotoMarkup", "(async () => { window.__marked = null; const wait = (n) => new Promise((done) => setTimeout(done, n)); const stage = document.querySelector('.ph-ed-stage'), r = document.querySelector('.ph-ed-frame').getBoundingClientRect(); const to = (type, x, y) => stage.dispatchEvent(new PointerEvent(type, { clientX: r.left + r.width * x, clientY: r.top + r.height * y, pointerId: 1, pointerType: 'mouse', bubbles: true })); const key = (key, o = {}) => stage.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, ...o })); const px = (x, y) => { const c = document.querySelector('.ph-mark'), b = c.getBoundingClientRect(); return [...c.getContext('2d').getImageData(Math.round((r.left + r.width * x - b.left) * devicePixelRatio), Math.round((r.top + r.height * y - b.top) * devicePixelRatio), 1, 1).data].join(); }; __w.click('.ph-mk [aria-label=Rectangle]'); to('pointerdown', 0.2, 0.2); to('pointermove', 0.4, 0.4); to('pointerup', 0.4, 0.4); __w.click('.ph-mk [aria-label=Select]'); to('pointerdown', 0.2, 0.3); to('pointermove', 0.3, 0.3); to('pointerup', 0.3, 0.3); __w.click('.ph-chip'); const hex = document.querySelector('.c-col-numbers input[aria-label=HEX]'); hex.value = '#1D5C42'; hex.dispatchEvent(new Event('change')); __w.click('.c-col-add'); const kept = document.querySelectorAll('.c-col-saved input').length; __w.click('.ph-chip'); key('Escape'); await wait(50); const moved = px(0.3, 0.3), left = px(0.2, 0.3); to('pointerdown', 0.3, 0.3); to('pointerup', 0.3, 0.3); key('Delete'); await wait(50); const gone = px(0.3, 0.3); key('z', { ctrlKey: true }); await wait(50); const back = px(0.3, 0.3); __w.click('.ph-mk [aria-label=Text]'); to('pointerdown', 0.5, 0.5); document.querySelector('.ph-words').value = 'typing'; __w.click('.ph-act[aria-label=Reset]'); await wait(50); const c = document.querySelector('.ph-mark'), clear = !c.getContext('2d').getImageData(0, 0, c.width, c.height).data.some((v) => v); window.__marked = [moved, left, gone, back, kept, clear].join(' '); while (!document.querySelector('.ph-act[aria-label=Undo]').disabled) __w.click('.ph-act[aria-label=Undo]'); })()", "=(window.__note = `marks: ${window.__marked}`) && window.__marked === '29,92,66,255 0,0,0,0 0,0,0,0 29,92,66,255 1 true'"),
        // the colour menu with six colours saved, all of it inside the stage:
        // taller than a low window, it scrolls and nothing in it is pressed
        // flat (walk_layout.js); then removed again
        // a line, a blur and the eraser, by the pointer as a hand does it: the
        // blur is a pane of the photo over just that part, the eraser cuts the
        // line in two and takes the blur whole, and each is one step to undo
        s("PhotoMarkupMore", "(async () => { window.__more = null; const wait = () => new Promise((done) => setTimeout(done, 60)); const stage = document.querySelector('.ph-ed-stage'), r = document.querySelector('.ph-ed-frame').getBoundingClientRect(); const to = (type, x, y) => stage.dispatchEvent(new PointerEvent(type, { clientX: r.left + r.width * x, clientY: r.top + r.height * y, pointerId: 1, pointerType: 'mouse', bubbles: true })); const drag = async (tool, ...at) => { __w.click(`.ph-mk [aria-label=${tool}]`); to('pointerdown', ...at[0]); for (const p of at.slice(1)) to('pointermove', ...p); to('pointerup', ...at.at(-1)); await wait(); }; const inked = (x, y) => { const c = document.querySelector('.ph-mark'), b = c.getBoundingClientRect(); return c.getContext('2d').getImageData(Math.round((r.left + r.width * x - b.left) * devicePixelRatio), Math.round((r.top + r.height * y - b.top) * devicePixelRatio), 1, 1).data[3] > 0; }; const panes = () => document.querySelectorAll('.ph-blur').length, said = []; await drag('Line', [0.1, 0.3], [0.9, 0.3]); said.push(inked(0.2, 0.3), inked(0.5, 0.3)); await drag('Blur', [0.4, 0.5], [0.6, 0.8]); const p = document.querySelector('.ph-blur').getBoundingClientRect(); said.push(Math.abs(p.left - r.left - r.width * 0.4) < 2 && Math.abs(p.width - r.width * 0.2) < 2 && Math.abs(p.height - r.height * 0.3) < 2, /blur\\([\\d.]+px\\)/.test(document.querySelector('.ph-blur > div').style.filter), document.querySelector('.ph-chip').disabled); await drag('Eraser', [0.5, 0.2], [0.5, 0.6]); said.push(inked(0.2, 0.3), inked(0.5, 0.3), inked(0.8, 0.3), panes()); __w.click('.ph-act[aria-label=Undo]'); await wait(); said.push(inked(0.5, 0.3), panes()); for (let i = 0; i < 2; i++) __w.click('.ph-act[aria-label=Undo]'); await wait(); said.push(inked(0.2, 0.3), panes()); __w.click('.ph-mk [aria-label=Pen]'); window.__more = said.join(' '); })()", "=(window.__note = window.__more) === 'true true true true true true false true 0 true 1 false 0' && document.querySelector('.ph-act[aria-label=Undo]').disabled"),
        // the eyedropper stands beside the colour, to be seen without opening it
        s("PhotoMarkupTools", "", "=[...document.querySelectorAll('.ph-mk .ph-act')].map((b) => b.ariaLabel).join() === 'Select,Pen,Highlighter,Arrow,Line,Rectangle,Ellipse,Text,Blur,Eraser,Pick a colour from the photo,Delete' && document.querySelector('.ph-chip').nextElementSibling.ariaLabel === 'Pick a colour from the photo' && !document.querySelector('.c-col-numbers')"),
        // the editor at every size of window, tab by tab: nothing stands in
        // Monty's corner or on another control, nothing is squashed or cut,
        // and the photo keeps a place to be seen. Looked at as the window
        // takes each size (SIZES), so the last step has them all
        s("PhotoRoomCrop", "(() => { window.__room = {}; const look = () => { const said = [], w = innerWidth, h = innerHeight, box = (e) => e.getBoundingClientRect(), row = document.querySelector('.ph-looks')?.getBoundingClientRect(); const all = [...document.querySelectorAll('.ph-edit button, .ph-edit input:not([type=range]), .ph-edit c-slider')].filter((e) => e.offsetParent && !(row && e.closest('.ph-looks') && (box(e).right > row.right || box(e).left < row.left))); const name = (e) => e.ariaLabel || e.textContent.trim() || e.localName; const meet = (a, b) => Math.min(a.right, b.right) - Math.max(a.left, b.left) > 1 && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 1; const his = { left: w - 86, right: w, top: h - 72, bottom: h - 20 }; all.forEach((e, i) => { const r = box(e); if (meet(r, his)) said.push(`${name(e)} is under Monty`); if (r.left < -1 || r.right > w + 1 || r.bottom > h + 1) said.push(`${name(e)} is cut by the window`); if (e.localName === 'button' && (r.width < 30 || r.height < 30 || e.scrollWidth > e.clientWidth + 1)) said.push(`${name(e)} is squashed: ${Math.round(r.width)}x${Math.round(r.height)}`); for (const o of all.slice(i + 1)) if (!e.contains(o) && !o.contains(e) && meet(r, box(o))) said.push(`${name(e)} on ${name(o)}`); }); const f = box(document.querySelector('.ph-ed-frame')); if (f.height < 90) said.push(`the photo is ${Math.round(f.height)} high`); window.__room[`${window.__roomTab} ${w}x${h}`] = said.join(', '); }; window.__roomLook = () => requestAnimationFrame(() => requestAnimationFrame(look)); addEventListener('resize', window.__roomLook); window.__roomAt = (tab) => { window.__roomTab = tab; __w.click('.ph-ed-parts button', tab); window.__roomLook(); }; window.__roomAt('Crop'); })()", "=Object.keys(window.__room).length === 1"),
        s("PhotoRoomAdjust", "window.__roomAt('Adjust')", "=window.__roomTab === 'Adjust' && document.querySelector('.ph-ed-strip c-slider')"),
        s("PhotoRoomFilters", "window.__roomAt('Filters')", "=window.__roomTab === 'Filters' && document.querySelector('.ph-looks')"),
        s("PhotoRoomMarkup", "window.__roomAt('Markup'); __w.click('.ph-mk [aria-label=Text]')", "=document.querySelector('.ph-mk [aria-label=Text]')?.ariaPressed === 'true'"),
        s("PhotoRoom", "removeEventListener('resize', window.__roomLook); __w.click('.ph-mk [aria-label=Select]')", "=(() => { const seen = Object.entries(window.__room), wrong = seen.filter(([, said]) => said), sizes = (tab) => seen.filter(([at]) => at.startsWith(tab)).length; window.__note = `${seen.length} looked at; ${wrong.map((x) => x.join(': ')).join('; ')}`; return !wrong.length && document.querySelector('.ph-mk [aria-label=Select]')?.ariaPressed === 'true' && ['Crop', 'Adjust', 'Filters', 'Markup'].every((tab) => sizes(tab) >= 6); })()"),
        s("PhotoColour", "(async () => { __w.click('.ph-chip'); const hue = document.querySelector('.c-col-rail.hue'); for (let i = 0; i < 6; i++) { hue.value = String(20 + i * 50); hue.dispatchEvent(new Event('input')); hue.dispatchEvent(new Event('change')); __w.click('.c-col-add'); document.activeElement.blur(); } __w.click('.c-colour c-tabs button', 'HSL'); await new Promise((done) => setTimeout(done, 100)); const m = document.querySelector('.c-colour').getBoundingClientRect(), st = document.querySelector('.ph-ed-stage').getBoundingClientRect(); window.__menu = [m.top - st.top, st.bottom - m.bottom].map(Math.round); })()", "=(window.__note = `menu ${window.__menu} px inside the stage`) && window.__menu?.every((n) => n >= 0) && document.querySelectorAll('.c-col-saved > div').length >= 6 && document.querySelectorAll('.c-col-numbers input').length === 4"),
        s("PhotoColourGone", "(async () => { while (document.querySelector('.c-col-x')) { __w.click('.c-col-x'); } __w.click('.ph-chip'); })()", "=!document.querySelector('.c-colour') && delete navigator.clipboard"),
        // the other tools as they are in hand, for the check of every control's
        // height at each size: words being typed, then a mark picked with the
        // eyedropper on
        s("PhotoTyping", "(() => { __w.click('.ph-mk [aria-label=Text]'); const r = document.querySelector('.ph-ed-frame').getBoundingClientRect(); document.querySelector('.ph-ed-stage').dispatchEvent(new PointerEvent('pointerdown', { clientX: r.left + r.width * 0.2, clientY: r.top + r.height * 0.3, pointerId: 1, pointerType: 'mouse', bubbles: true })); const words = document.querySelector('.ph-words'); words.value = 'Lake'; words.dispatchEvent(new Event('input')); })()", "=document.querySelector('.ph-words')?.value === 'Lake' && document.querySelector('.ph-mk c-slider').textContent.includes('Size')"),
        s("PhotoPicked", "(() => { const words = document.querySelector('.ph-words'); words.value = ''; words.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); const stage = document.querySelector('.ph-ed-stage'), r = document.querySelector('.ph-ed-frame').getBoundingClientRect(); const to = (type, x, y) => stage.dispatchEvent(new PointerEvent(type, { clientX: r.left + r.width * x, clientY: r.top + r.height * y, pointerId: 1, pointerType: 'mouse', bubbles: true })); __w.click('.ph-mk [aria-label=Ellipse]'); to('pointerdown', 0.2, 0.2); to('pointermove', 0.4, 0.4); to('pointerup', 0.4, 0.4); __w.click('.ph-mk [aria-label=Select]'); to('pointerdown', 0.2, 0.3); to('pointerup', 0.2, 0.3); __w.click('.ph-mk .ph-act[aria-label=\"Pick a colour from the photo\"]'); })()", "=!document.querySelector('.ph-words') && !document.querySelector('.ph-mk [aria-label=Delete]').disabled && document.querySelector('.ph-ed-stage').classList.contains('picking')"),
        s("PhotoPickedGone", "(() => { __w.click('.ph-mk .ph-act[aria-label=\"Pick a colour from the photo\"]'); __w.click('.ph-mk [aria-label=Delete]'); })()", "=document.querySelector('.ph-mk [aria-label=Delete]').disabled && !document.querySelector('.ph-lens')"),
        // words placed in the editor export as the editor drew them: its own
        // canvas (over white) against the device's export of the saved recipe
        // (photos-render's `edited`, on a white picture of the same size).
        // Both are the device's renderer, so only the export's JPEG differs
        // The device draws the words within 2 ms (its own time on a CPU,
        // reported with them), and they are on the page within 100 ms of
        // asking, as every interaction here: the trip there and back waits
        // on the page's painting, which a runner with no GPU does in
        // software. The steps between wait on what they need (the words
        // drawn, the save made), never on a set time
        s("PhotoEditText", "(async () => { window.__textDiff = null;\
            __w.click('.ph-mk [aria-label=Text]');\
            const mark = document.querySelector('.ph-mark'); const r = document.querySelector('.ph-ed-frame').getBoundingClientRect();\
            const [bx, by] = [r.left - mark.getBoundingClientRect().left, r.top - mark.getBoundingClientRect().top].map((n) => Math.round(n * devicePixelRatio));\
            document.querySelector('.ph-ed-stage').dispatchEvent(new PointerEvent('pointerdown', { clientX: r.left + r.width * 0.08, clientY: r.top + r.height * 0.55, pointerId: 1, pointerType: 'mouse', bubbles: true }));\
            const words = document.querySelector('.ph-words'); words.value = 'Lake house, AVA 2025';\
            words.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));\
            document.querySelector('.ph-ed-stage').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));\
            await new Promise((done) => setTimeout(done, 50));\
            while ((window.__wordsDrawn ?? 0) < (window.__wordsAsked ?? 0)) await new Promise((done) => setTimeout(done, 10));\
            const [W, H] = [r.width, r.height].map((n) => Math.round(n * devicePixelRatio));\
            const over = (draw) => { const c = document.createElement('canvas'); c.width = W; c.height = H; const g = c.getContext('2d'); g.fillStyle = '#fff'; g.fillRect(0, 0, W, H); draw(g); return c; };\
            const png = (c) => c.toDataURL('image/png').split(',')[1];\
            const reference = over((g) => g.drawImage(mark, -bx, -by));\
            __w.click('.ph-ed-top c-button button', 'Save');\
            while (document.querySelector('.ph-edit')) await new Promise((done) => setTimeout(done, 10));\
            const got = await window.__TAURI__.core.invoke('photos', { action: { do: 'walkTextExport', original: png(over(() => {})), reference: png(reference) } });\
            const bytes = Uint8Array.from(atob(got.export), (c) => c.charCodeAt(0));\
            const made = await createImageBitmap(new Blob([bytes], { type: 'image/jpeg' }));\
            const exported = over((g) => g.drawImage(made, 0, 0));\
            const a = reference.getContext('2d').getImageData(0, 0, W, H).data, b = exported.getContext('2d').getImageData(0, 0, W, H).data;\
            let ink = 0, inkA = 0, inkB = 0, sum = 0, far = 0;\
            for (let i = 0; i < a.length; i += 4) {\
              const da = Math.max(255 - a[i], 255 - a[i + 1], 255 - a[i + 2]) > 16, db = Math.max(255 - b[i], 255 - b[i + 1], 255 - b[i + 2]) > 16;\
              if (!da && !db) continue;\
              const d = Math.max(Math.abs(a[i] - b[i]), Math.abs(a[i + 1] - b[i + 1]), Math.abs(a[i + 2] - b[i + 2]));\
              ink++; inkA += da; inkB += db; sum += d; far += d > 96;\
            }\
            window.__textDiff = { ink, inkA, inkB, mean: sum / Math.max(1, ink), far: far / Math.max(1, ink), size: `${W}x${H}` };\
          })().catch((e) => window.__errors.push('walk: ' + e))",
          "=(window.__note = `text export ${JSON.stringify(window.__textDiff)}, words drawn by the device in ${window.__wordsRenderMs?.toFixed(2)} ms, on the page ${Math.round(window.__wordsMs)} ms after asking`) && window.__textDiff && window.__textDiff.inkA > 2000 && Math.abs(window.__textDiff.inkB / window.__textDiff.inkA - 1) < 0.1 && window.__textDiff.mean < 12 && window.__textDiff.far < 0.01 && window.__wordsRenderMs > 0 && window.__wordsRenderMs < 2 && window.__wordsMs < 100"),
        // a rectangle, a line and a blur, then the photo cropped, straightened or
        // turned, and saved: the export is what the editor showed; opened again
        // and that undone, all three are where they were drawn
        s("PhotoMarksCropped", CROP_MARKS, "=(window.__note = window.__cropped)?.startsWith('all as drawn')"),
        // A large import running (the real library adding 12-megapixel
        // photos): Photos still paints its first screen under 100 ms, says
        // how far the import is, and shows the photos it brings with no
        // empty places between months
        // nothing kept on this device: the first screen's packs read from
        // the boxes as they are drawn, the visible screen first
        s("PhotosFirstPaintCold", "__w.world({ photosCold: true }); __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Photos'), 1500)", "=(window.__note = `first paint ${Math.round(window.__photos.first)} ms with nothing kept, each month's tiles read from the boxes (opened at ${Math.round(window.__photos.opened)}, ${window.__photos.asked} tiles asked)`) && document.querySelectorAll('.ph-tile :is(canvas, img)').length > 10 && window.__photos.first >= 0 && window.__photos.first < 100"),
        s("PhotosImportPaint", "__w.world({ photosCold: false, photosImport: true }); __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Photos'), 1500)", "=(window.__note = `first paint ${Math.round(window.__photos.first)} ms during an import (opened at ${Math.round(window.__photos.opened)}, longest frame gap ${Math.round(window.__photos.gap)}), ${document.querySelector('.ph-note')?.textContent}`) && document.querySelectorAll('.ph-tile :is(canvas, img)').length > 10 && window.__photos.first >= 0 && window.__photos.first < 100 && /^Importing/.test(document.querySelector('.ph-note')?.textContent ?? '')"),
        s("PhotosImportGaps", "(() => { window.__gapsAt = -1; const start = document.querySelector('.ph-count').textContent; const look = () => { const now = document.querySelector('.ph-count').textContent; if (now === start || !now.startsWith((12 * 300 + 21).toLocaleString())) return setTimeout(look, 200); window.__gapsAt = 0; }; look(); __w.world({ photosArrive: true }); })()", "=(() => { const sc = document.querySelector('.ph-scroll'); const heads = [...sc.querySelectorAll('.ph-month')]; const h = heads.find((e) => e.offsetTop === window.__photos.months?.[1]); if (window.__gapsAt < 0 || !h) { const at = window.__photos.months?.[1]; if (window.__gapsAt >= 0 && at > 0) sc.scrollTop = Math.max(0, at - sc.clientHeight / 2); window.__note = `looking: ${document.querySelector('.ph-count')?.textContent}, ${heads.length} months and ${sc.querySelectorAll('.ph-row').length} rows near, at ${Math.round(sc.scrollTop)} of ${sc.scrollHeight}`; return false; } const rows = [...sc.querySelectorAll('.ph-row')].sort((a, b) => a.offsetTop - b.offsetTop); const full = Math.max(...rows.map((r) => r.children.length)); const empty = rows.filter((r) => r.children.length === 0).length; const short = rows.filter((r, i) => r.children.length < full && rows[i + 1] && rows[i + 1].offsetTop === r.offsetTop + r.offsetHeight).length; const above = rows.filter((r) => r.offsetTop < h.offsetTop).pop(); const space = above ? h.offsetTop - (above.offsetTop + above.offsetHeight) : -1; window.__note = `${document.querySelector('.ph-count').textContent}, ${rows.length} rows near, ${empty} empty, ${short} short inside a month, ${space} px between a month's last row and the next month`; return rows.length > 0 && empty === 0 && short === 0 && space === 0; })()"),
        // the device cannot answer: the grid as last read stays, with a quiet word
        s("PhotosOpenFails", "__w.world({ photosOpenFails: true, photosImport: false }); __w.click('.ph-nav button', 'Favourites'); setTimeout(() => __w.click('.ph-nav button', 'Photos'), 600)", "=(window.__note = `${document.querySelectorAll('.ph-tile :is(canvas, img)').length} photos shown, ${document.querySelector('.ph-note')?.textContent}`) && document.querySelector('.ph-head h1')?.textContent === 'Photos' && document.querySelectorAll('.ph-tile :is(canvas, img)').length > 10 && document.querySelector('.ph-note')?.textContent === 'Not up to date'"),
        s("PhotosImportDone", "__w.world({ photosOpenFails: false })", "=document.querySelectorAll('.ph-tile :is(canvas, img)').length > 10 && document.querySelector('.ph-note')?.textContent === ''"),
        // a month whose newest photos and videos have no picture the grid
        // can draw (videos, HEIC: David's library, 2026-12-14, a screen of
        // empty space under its first month): each drawn as what it is,
        // nothing on screen left empty
        s("PhotosNoTiles", "__w.world({ photosNoTiles: true }).then(() => import('./screens/photos/photos.js')).then((m) => { m.forgetSession(); m.forgetMonths(); __w.click('.ph-nav button', 'Favourites'); setTimeout(() => __w.click('.ph-nav button', 'Photos'), 600); })", "=(() => { const sc = document.querySelector('.ph-scroll'); if (!sc || sc.scrollTop > 0) return false; const v = sc.getBoundingClientRect(); const on = [...sc.querySelectorAll('.ph-tile')].filter((t) => { const r = t.getBoundingClientRect(); return r.bottom > v.top && r.top < v.bottom; }); const none = on.filter((t) => t.classList.contains('none')); window.__note = `${on.length} tiles on screen, ${none.length} without a picture`; return on.length > 10 && none.length > 10 && on.every((t) => t.querySelector('canvas, img') || (t.classList.contains('none') && getComputedStyle(t).backgroundColor !== 'rgba(0, 0, 0, 0)' && t.querySelector('.icon'))) && none.some((t) => t.querySelector('.ph-dur')); })()"),
        s("PhotosNoTilesDone", "__w.world({ photosNoTiles: false }).then(() => import('./screens/photos/photos.js')).then((m) => { m.forgetSession(); m.forgetMonths(); __w.click('.ph-nav button', 'Favourites'); setTimeout(() => __w.click('.ph-nav button', 'Photos'), 600); })", "=document.querySelectorAll('.ph-tile :is(canvas, img)').length > 10 && !document.querySelector('.ph-tile.none')"),
        s("PhotoAlbums", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Photos'), 300); setTimeout(() => __w.click('.ph-nav button', 'Albums'), 900)", "=document.querySelectorAll('.ph-album:not([data-album])').length === 2 && document.querySelector('.ph-cover img')"),
        // shared albums (photos.md, Sharing): the list, an album, a photo,
        // adding and taking out photos, and who sees it, each timed
        s("SharedAlbums", "", "=(window.__note = `shared covers ${Math.round(window.__albums.first)} ms`) && document.querySelector('.ph-album[data-album] .ph-cover img') && window.__albums.first >= 0 && window.__albums.first < 100"),
        s("SharedOpen", "__w.click('.ph-album[data-album]')", "=(window.__note = `album paint ${Math.round(window.__shared.first)} ms`) && document.querySelectorAll('.ph-sq img').length >= 12 && window.__shared.first >= 0 && window.__shared.first < 100"),
        s("SharedPhoto", "(() => { window.__sp = -1; const t = performance.now(); __w.click('.ph-sq'); const tick = () => { if (document.querySelector('.ph-shared-stage img')) window.__sp = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(tick); }; tick(); })()", "=(window.__note = `shared photo ${Math.round(window.__sp)} ms`) && window.__sp >= 0 && window.__sp < 100"),
        // a shared video plays as the library's do, from the adder's copy by
        // ranges, under 300 ms (photos.md, Browsing)
        s("SharedVideo", "(() => { window.__videoStarted = -1; __w.click('.ph-shared-view .ph-next'); })()", "=(window.__note = `shared video starts ${Math.round(window.__videoStarted)} ms ${document.querySelector('.ph-cannot')?.dataset.why ?? ''}`) && window.__videoStarted >= 0 && window.__videoStarted < 300 && document.querySelector('.ph-shared-stage video')"),
        // its arrows are the photo view's: they point apart, white on a dark
        // disc at the photo's sides, and the first photo has none before it
        s("SharedArrows", "(async () => { window.__arrows = null; const wait = () => new Promise((done) => setTimeout(done, 300)); const said = [], one = (n) => document.querySelector(`.ph-shared-view .ph-act[aria-label=${n}]`); __w.click('.ph-shared-view .ph-next'); await wait(); const view = document.querySelector('.ph-shared-view').getBoundingClientRect(); const way = (b) => { let x = 1; for (let e = b.querySelector('.icon'); e !== b.parentElement; e = e.parentElement) { const t = getComputedStyle(e).transform; if (t !== 'none') x *= new DOMMatrix(t).a; } return x; }; const [back, on] = ['Previous', 'Next'].map(one), [b, n] = [back, on].map((e) => e.getBoundingClientRect()); if (way(back) !== 1 || way(on) !== -1) said.push(`they point ${way(back)} and ${way(on)}`); for (const e of [back, on]) { const s = getComputedStyle(e); if (s.backgroundColor !== 'rgba(15, 31, 51, 0.7)' || s.color !== 'rgb(255, 255, 255)' || s.opacity !== '1') said.push(`${e.ariaLabel}: ${s.color} on ${s.backgroundColor}`); } if (Math.abs((b.left - view.left) - (view.right - n.right)) > 1 || Math.abs(b.top - n.top) > 1 || n.right > view.right) said.push('not side by side'); const albums = document.querySelector('.ph-head .ph-act[aria-label=Albums]'); if (getComputedStyle(albums).color !== getComputedStyle(document.querySelector('.ph-head h1')).color) said.push(`back to Albums is ${getComputedStyle(albums).color}`); for (let i = 0; i < 2; i++) { one('Previous').click(); await wait(); } if (!one('Previous').hidden || one('Next').hidden) said.push('one before the first'); for (let i = 0; i < 2; i++) { one('Next').click(); await wait(); } window.__arrows = said; })()", "=window.__arrows && (window.__note = window.__arrows.join('; ')) === '' && document.querySelector('.ph-shared-stage img')"),
        s("SharedAdd", "(async () => { window.__whole = ''; const tool = (text) => __w.press('.ph-tools-row .ph-btn', text); await tool('Back to album'); await tool('Add photos'); await __w.press('.ph-sq'); document.querySelectorAll('.ph-sq')[1].click(); await tool('Add 2 photos'); await __w.press('.ph-whole'); window.__whole = document.querySelector('.ph-whole').textContent; await tool('Add without the blur'); })()", "=window.__whole.startsWith('One of these photos has a blur.') && document.querySelector('.ph-count')?.textContent.startsWith('62 photos') && document.querySelectorAll('.ph-sq').length === 62"),
        s("SharedRemove", "__w.click('.ph-tools-row .ph-btn', 'Select'); setTimeout(() => { document.querySelector('.ph-sq').click(); __w.click('.ph-tools-row .ph-btn', 'Remove 1 from album'); }, 300)", "=document.querySelector('.ph-count')?.textContent.startsWith('61 photos') && !document.querySelector('.ph-sq.picked')"),
        s("SharedPeople", "__w.click('.ph-tools-row .ph-btn', 'People')", "=(window.__note = `people ${Math.round(window.__shared.people)} ms`) && document.querySelectorAll('.ph-person').length === 2 && window.__shared.people >= 0 && window.__shared.people < 100"),
        s("SharedInvite", "__w.click('.ph-invite .ph-btn', 'Add')", "=document.querySelectorAll('.ph-person').length === 3 && document.querySelector('.ph-person[data-key^=\"0404\"] .ph-btn')"),
        s("SharedUninvite", "__w.click('.ph-person[data-key^=\"0404\"] .ph-btn', 'Remove'); setTimeout(() => { if (document.querySelector('c-pin#album-pin-remove')) { __w.type('#album-pin-remove input', '123456'); __w.click('.ph-person .ph-btn', 'Confirm'); } }, 300)", "=document.querySelectorAll('.ph-person').length === 2"),
        // Hidden asks for the device's PIN on its own page, opens with it,
        // and locks again once left
        s("HiddenAsk", "window.__hiddenClosed = false; __w.world({ needsPin: true }).then(() => __w.click('.ph-nav button', 'Hidden'))", "=document.querySelector('.ph-ask c-pin#hidden-pin') && !document.querySelector('.ph-tile') && document.querySelectorAll('.ph-veil span').length >= 40 && !document.querySelector('.ph-veil img') && (() => { const a = document.querySelector('.ph-ask').getBoundingClientRect(), m = document.querySelector('.ph-locked').getBoundingClientRect(); return Math.abs((a.left + a.right) / 2 - (m.left + m.right) / 2) < 4 && Math.abs((a.top + a.bottom) / 2 - (m.top + m.bottom) / 2) < 4; })()"),
        s("HiddenOpen", "__w.type('#hidden-pin input', '123456'); __w.click('.ph-ask .ph-btn', 'Unlock')", "=document.querySelector('.ph-head h1')?.textContent === 'Hidden' && document.querySelector('.ph-tile :is(canvas, img)') && !document.querySelector('c-pin#hidden-pin')"),
        s("HiddenLockAgain", "__w.click('.ph-nav button', 'Photos'); setTimeout(() => __w.click('.ph-nav button', 'Hidden'), 600)", "=window.__hiddenClosed === true && document.querySelector('c-pin#hidden-pin')"),
        s("PhotoImport", "__w.click('.ph-nav button', 'Import')", "=(() => { const t = [...document.querySelectorAll('.ph-card:not([hidden]) h2')].map((h) => h.textContent); return t.join('|') === 'Ente|Google Photos' && !document.querySelector('.ph-main').textContent.includes('old system'); })()"),
        // Trash is emptied only once the question is answered
        s("PhotoTrashAsk", "(async () => { const inv = window.__TAURI__.core.invoke, pause = (ms) => new Promise((r) => setTimeout(r, ms)); window.__emptied = async () => (await inv('photos', { action: { do: 'walkEmptied' } })).times; window.__trash = null; __w.click('.ph-nav button', 'Trash'); await pause(600); __w.click('.ph-head .ph-btn', 'Empty Trash'); await pause(500); window.__trash = { times: await window.__emptied() }; })()", "=(window.__note = `emptied ${window.__trash?.times} times unasked`) && window.__trash?.times === 0 && /for good: [0-9,.]+ photos/.test(document.querySelector('.c-popup-text')?.textContent) && document.activeElement?.textContent === 'Cancel'"),
        s("PhotoTrashCancel", "(async () => { window.__trash = null; __w.click('.c-popup .c-btn', 'Cancel'); await new Promise((r) => setTimeout(r, 300)); window.__trash = { times: await window.__emptied() }; })()", "=window.__trash?.times === 0 && !document.querySelector('.c-popup') && document.querySelector('.ph-head h1')?.textContent === 'Trash'"),
        s("PhotoTrashEmpty", "(async () => { window.__trash = null; __w.click('.ph-head .ph-btn', 'Empty Trash'); await new Promise((r) => setTimeout(r, 300)); __w.click('.c-popup .c-btn', 'Empty Trash'); await new Promise((r) => setTimeout(r, 500)); window.__trash = { times: await window.__emptied() }; })()", "=window.__trash?.times === 1 && !document.querySelector('.c-popup')"),
        // the map (photos.md, Map): MapLibre from the app's own files, its
        // worker from the app's origin under the content policy, the
        // clusters drawn, and the page's own OpenStreetMap credit
        // the pointer comes to its button, then clicks
        s("PhotoMap", "(() => { window.__mapErrors = window.__errors.length; [...document.querySelectorAll('.ph-nav button')].find((b) => b.textContent.trim() === 'Map').dispatchEvent(new PointerEvent('pointerover', { bubbles: true })); setTimeout(() => __w.click('.ph-nav button', 'Map'), 400); })()", "=(window.__note = `map on screen ${Math.round(window.__map?.first)} ms after the click (${JSON.stringify(window.__mapPhases)}), drew ${document.querySelector('.ph-map')?.dataset.drawn}, errors ${window.__errors.slice(window.__mapErrors).join(' | ')}`) && window.__map.first >= 0 && window.__map.first < 300 && window.__mapPhases.photos >= window.__mapPhases.drawn && +document.querySelector('.ph-map')?.dataset.drawn >= 2 && window.__errors.length === window.__mapErrors && document.querySelector('.ph-map-credit')?.textContent === '© OpenStreetMap' && !document.querySelector('.maplibregl-ctrl-attrib')"),
        // a photo opened from the map is the library's like any other: its
        // month around it, and what is done to it is done
        s("PhotoMapOpen", "(() => { const c = document.querySelector('.ph-map canvas'), r = c.getBoundingClientRect(), rad = Math.PI / 180, m = (lat) => Math.log(Math.tan(Math.PI / 4 + lat * rad / 2)); const dx = (71.06 - 0.12) * rad, dy = m(51.5) - m(42.36), k = Math.min((r.width - 120) / dx, (r.height - 120) / dy); const at = { bubbles: true, cancelable: true, button: 0, clientX: r.left + r.width / 2 + dx * k / 2, clientY: r.top + r.height / 2 - dy * k / 2 }; for (const t of ['mousemove', 'mousedown', 'mouseup', 'click']) c.dispatchEvent(new MouseEvent(t, at)); })()", "=document.querySelector('.ph-viewer img, .ph-viewer canvas') && document.querySelector('.ph-facts')"),
        s("PhotoMapChange", "window.__was = window.__errors.length; document.querySelector('.ph-act[aria-label=Favourite]').click()", "=(window.__note = window.__errors.slice(window.__was).join(' | ')) === '' && /avourite/.test(document.querySelector('.c-toasts')?.textContent ?? '')"),
        // Back is to the library; the map is opened again for the steps after
        s("PhotoMapBack", "(() => { window.__back = false; document.querySelector('.ph-act[aria-label=Back]').click(); setTimeout(() => { window.__back = Boolean(document.querySelector('.ph-nav button')) && !document.querySelector('.ph-viewer'); __w.click('.ph-nav button', 'Map'); }, 400); })()", "=window.__back && document.querySelector('.ph-map canvas') && document.querySelector('.ph-map-zoom button')"),
        // the way back to it: the same map, where it was left
        s("PhotoMapAgain", "(() => { const box = document.querySelector('.ph-map'); window.__again = null; __w.click('.ph-map-zoom button[aria-label=\"Zoom in\"]'); setTimeout(() => { window.__left = box.dataset.zoom; __w.click('.ph-nav button', 'Photos'); setTimeout(() => { const off = [...document.querySelectorAll('link[href*=maplibre]')].every((l) => l.media === 'not all'); __w.click('.ph-nav button', 'Map'); setTimeout(() => { window.__again = off && document.querySelector('.ph-map') === box; }, 50); }, 500); }, 800); })()", "=(window.__note = `map again ${Math.round(window.__map?.first)} ms after the click, zoom ${window.__left}`) && window.__again === true && window.__map.first >= 0 && window.__map.first < 100 && document.querySelector('.ph-map').dataset.zoom === window.__left && document.querySelector('.ph-map canvas')"),
        // no planet on the fleet and no photo with a place (David
        // 2026-12-14: a blank map in 0.13): the world built into the app,
        // land drawn, and it zooms
        s("PhotoMapWorld", "__w.world({ photosNoPlaces: true }).then(() => { __w.click('.ph-nav button', 'Photos'); setTimeout(() => __w.click('.ph-nav button', 'Map'), 400); })", "=(window.__note = `land ${document.querySelector('.ph-map')?.dataset.land} from ${document.querySelector('.ph-map')?.dataset.from}`) && document.querySelector('.ph-map')?.dataset.from === 'world' && +document.querySelector('.ph-map').dataset.land > 0 && document.querySelector('.ph-map').dataset.drawn === '0' && document.querySelector('.ph-map canvas')"),
        s("PhotoMapZoom", "window.__z0 = +(document.querySelector('.ph-map').dataset.zoom ?? 1.5); __w.click('.ph-map-zoom button[aria-label=\"Zoom in\"]')", "=+document.querySelector('.ph-map').dataset.zoom > window.__z0 + 0.5"),
        s("PhotoTrashSettings", "__w.world({ photosNoPlaces: false }).then(() => __w.click('.ph-nav button', 'Backup and Trash'))", "=(window.__note = `shows ${document.querySelector('#trash-days')?.value} days of 90`) && document.querySelector('#trash-days')?.value === '90'"),
        s("PhotoTrashDays", "{ const d = document.querySelector('#trash-days'); d.value = '365'; d.dispatchEvent(new Event('change')); setTimeout(() => __w.click('.ph-nav button', 'Import'), 400); setTimeout(() => __w.click('.ph-nav button', 'Backup and Trash'), 800); }", "=document.querySelector('#trash-days')?.value === '365'"),
    ]
}

fn phone() -> Vec<Step> {
    vec![
        s("PhonePhotos", "__w.home('Photos')", "=(() => { const sc = document.querySelector('.ph-scroll'); if (!sc) return false; const v = sc.getBoundingClientRect(); const on = [...sc.querySelectorAll('.ph-tile:has(canvas, img)')].filter((t) => { const r = t.getBoundingClientRect(); return r.bottom > v.top && r.top < innerHeight && r.height > 0; }).length; window.__note = `${on} photos in the window, the grid ${Math.round(v.height)} high from ${Math.round(v.top)}`; return on > 2 && v.height > innerHeight / 2; })()"),
    ]
}

// where there is an X server to play them, the steps by hand, before `VideoOpen`
fn with_hands(steps: Vec<Step>) -> Vec<Step> {
    #[cfg(target_os = "linux")]
    {
        let mut steps = steps;
        let i = steps.iter().position(|st| st.name == "VideoOpen").unwrap_or(steps.len());
        steps.splice(i..i, HANDS_ON.iter().map(|(n, a, e)| s(n, a, e)));
        steps
    }
    #[cfg(not(target_os = "linux"))]
    steps
}

fn answers(command: &str, args: &Value) -> Result<Value, String> {
    match command {
        // Hidden asks for the device's PIN when the walk's world needs one
        "photos" if args["action"]["do"] == "openHidden" && world().needs_pin && args["pin"].as_str().unwrap_or("").is_empty() =>
            Err("type the device PIN".into()),
        "photos" => photos(&args["action"]),
        _ => Err(NOT_MINE.into()),
    }
}

// what the real app answers from the device alone (from_device in walk.rs)
fn on_device(command: &str, what: &str) -> bool {
    match command {
        "photos" => matches!(what, "open" | "month"),
        _ => false,
    }
}

// what a step sets of the made-up world
fn set(value: &Value) -> Result<Option<Value>, String> {
    if let Some(on) = value["photosImport"].as_bool() {
        walk_import(on);
    }
    if value["photosArrive"].as_bool() == Some(true) {
        walk_arrive();
    }
    if let Some(on) = value["photosOpenFails"].as_bool() {
        PHOTOS_OPEN_FAILS.store(on, Ordering::SeqCst);
    }
    if let Some(on) = value["photosMonthsLate"].as_bool() {
        MONTHS_LATE.0.lock().unwrap_or_else(|e| e.into_inner()).0 = on;
    }
    if value["photosMonthsCome"].as_bool() == Some(true) {
        MONTHS_LATE.0.lock().unwrap_or_else(|e| e.into_inner()).1 += 1;
        MONTHS_LATE.1.notify_all();
    }
    if let Some(on) = value["photosCold"].as_bool() {
        let mut c = PHOTOS_COLD.lock().unwrap_or_else(|e| e.into_inner());
        c.0 = on;
        c.1.clear();
    }
    if let Some(on) = value["photosEdited"].as_bool() {
        *SHOWN_EDIT.lock().unwrap_or_else(|e| e.into_inner()) = (on, None);
    }
    if let Some(on) = value["photosMany"].as_bool() {
        PHOTOS_MANY.store(on, Ordering::SeqCst);
    }
    if let Some(on) = value["photosNoPlaces"].as_bool() {
        PHOTOS_NO_PLACES.store(on, Ordering::SeqCst);
    }
    if let Some(on) = value["photosNoTiles"].as_bool() {
        PHOTOS_NO_TILES.store(on, Ordering::SeqCst);
    }
    Ok(None)
}

// a person's pointer, wheel and keys on Photos (walk_photos.js)
pub(super) const HANDS: &str = include_str!("../walk_photos.js");
pub(super) const SCROLL_KIT: &str = "window.__scroll = { inv: (d) => window.__TAURI__.core.invoke('photos', { action: { do: d } }),\
  reads() { let n = 0; const undo = []; const ours = (e) => e instanceof Element && (e.closest('.ph-page') || e.matches?.('.ph-scroll'));\
    const wrap = (proto, k) => { const d = Object.getOwnPropertyDescriptor(proto, k); if (!d) return; undo.push(() => Object.defineProperty(proto, k, d));\
      if (d.get) Object.defineProperty(proto, k, { ...d, get() { if (ours(this)) n++; return d.get.call(this); } });\
      else if (typeof d.value === 'function') Object.defineProperty(proto, k, { ...d, value(...a) { if (ours(this)) n++; return d.value.apply(this, a); } }); };\
    for (const k of ['clientWidth', 'clientHeight', 'clientTop', 'clientLeft', 'scrollTop', 'scrollLeft', 'scrollHeight', 'scrollWidth', 'getBoundingClientRect', 'getClientRects']) wrap(Element.prototype, k);\
    for (const k of ['offsetWidth', 'offsetHeight', 'offsetTop', 'offsetLeft', 'offsetParent', 'innerText']) wrap(HTMLElement.prototype, k);\
    return { count: () => n, stop: () => undo.forEach((f) => f()) }; },\
  async run(from, N) { const m = await import('./screens/photos/photos.js'); const sc = document.querySelector('.ph-scroll'); sc.scrollTop = from; await new Promise((r) => setTimeout(r, 600));\
    const s0 = { ...m.tileStats }; const c0 = await this.inv('walkCpu'); const reads = this.reads(); const gaps = []; let y = from, n = 0, last = 0;\
    await new Promise((done) => { const step = (t) => { if (n) gaps.push(t - last); last = t; n++; y += n <= N / 2 ? 40 : 120; sc.scrollTop = y; if (n < N) requestAnimationFrame(step); else done(); }; requestAnimationFrame(step); });\
    const read = reads.count(); reads.stop(); const c1 = await this.inv('walkCpu'); const d = Object.fromEntries(Object.keys(s0).map((k) => [k, m.tileStats[k] - s0[k]])); d.inFlightMost = m.tileStats.inFlightMost;\
    const imgs = [...sc.querySelectorAll('.ph-tile img')].length;\
    return { n, end: sc.scrollTop - from, gaps, read, imgs, ...d, cpu: c0 && c1 ? (c1.main - c0.main) / 1e6 / N : null }; },\
};";
// a few frames far down with the grid made to decode as <img> (what a
// window without bitmaps does), which must show in the counts: the step
// proves each time that it would catch that. Kept to one screen's tiles and
// let settle: with 60 frames of them (120 to 230 tiles), PhotoOpen after
// took 34 and 61 ms on CI, not 12 to 28. Then the long scroll from the top,
// which leaves the grid as the steps after it expect
pub(super) const SCROLL_LOAD: &str = "(async () => { window.__sl = null; window.__walkTilesByImage = true;\
  let back; try { back = await window.__scroll.run(40000, 4); } finally { window.__walkTilesByImage = false; } await new Promise((r) => setTimeout(r, 1500));\
  const r = await window.__scroll.run(0, 300); window.__sl = { r, back }; })()";
// Judged on counts, which are the same on every machine: tiles decoded, none
// an <img> in the grid (a canvas keeps its pixels; an <img> is decoded again
// as it paints), at most one draw a frame, the page asked where its elements
// are no more than the three reads of each draw, at most 6 decodes at once,
// no video read ahead in a fling; and the <img> way caught. CPU time and
// frame gaps are said, not judged: they are the machine's (2026-12-19: 5.32
// and 6.73 ms on two runners at once, against a 6.5 ms limit; 2026-12-24,
// the page decoding: 8.5 ms and gaps p50 21, p95 36, against the worker's
// 6.5 ms and p50 21, p95 41)
pub(super) const SCROLL_LOAD_OK: &str = "=(() => { const x = window.__sl; if (!x) return false; const { r, back } = x; const g = [...r.gaps].sort((a, b) => a - b); const q = (f) => g[Math.min(g.length - 1, Math.floor(g.length * f))].toFixed(1);\
  window.__note = `${r.n} frames to ${Math.round(r.end)} px: ${r.decodes} tiles decoded, ${r.imgs} <img> tiles, ${r.draws} draws, ${r.read} layout reads, ${r.inFlightMost} decodes at most at once, ${r.videosAhead} videos read ahead; as <img>: ${back.imgs} <img>; main thread ${r.cpu === null ? 'not read' : r.cpu.toFixed(2) + ' ms'} CPU a frame, gaps p50 ${q(0.5)} p95 ${q(0.95)} max ${g[g.length - 1].toFixed(1)} ms`;\
  return r.end > 20000 && r.decodes > 0 && r.imgs === 0 && r.draws <= r.n + 2 && r.read <= 3 * r.draws + 6 && r.inFlightMost <= 6 && r.videosAhead === 0 && back.imgs > 0; })()";

// Two syncs in a row build the grid twice, and the month the first one asked
// for is answered last: the rows it was for are gone, and the tiles on
// screen keep their pictures. Then the grid as the steps after it expect
pub(super) const LATE_MONTH: &str = "(async () => { window.__late = null; const wait = (ms) => new Promise((r) => setTimeout(r, ms));\
  const until = async (f) => { for (let i = 0; i < 1500 && !f(); i++) await wait(10); };\
  const { photos } = await import('./screens/photos/photos.js'); const sc = document.querySelector('.ph-scroll'); const s = sc.getBoundingClientRect();\
  const seen = () => [...document.querySelectorAll('.ph-tile')].filter((t) => { const r = t.getBoundingClientRect(); return r.bottom > s.top && r.top < s.bottom; });\
  const bare = () => seen().filter((t) => !t.firstElementChild).length;\
  sc.scrollTop = window.__photos.months[2] + 100; await until(() => seen().length && !bare());\
  await __w.world({ photosMonthsLate: true }); photos.changed(['photos']); await until(() => !seen().length); await wait(300);\
  await __w.world({ photosMonthsLate: false }); photos.changed(['photos']); await until(() => seen().length && !bare()); const before = bare();\
  await __w.world({ photosMonthsCome: true }); await wait(500); window.__late = { tiles: seen().length, before, after: bare() }; sc.scrollTop = 0; })()";

/// Photos as David used it (2026-12-25), by the X server's own pointer and
/// keys (walk_photos.js): + and - there while the photo is zoomed or the
/// pointer is on it, Escape out of an open photo from every state, and the
/// scroll bar dragged through 20,000 photos. Before the walk's `VideoOpen`
#[cfg(target_os = "linux")]
pub(super) const HANDS_ON: &[(&str, &str, &str)] = &[
    ("PhotoButtonsStay", "window.__h = null; window.__hands.buttons(1).then((w) => { window.__h = w; }, (e) => { window.__h = [String(e)]; })", HELD),
    ("PhotoButtonsStayZoomed", "window.__h = null; window.__hands.buttons(2).then((w) => { window.__h = w; }, (e) => { window.__h = [String(e)]; })", HELD),
    ("PhotoWheel", "window.__h = null; window.__hands.wheel().then((w) => { window.__h = w; }, (e) => { window.__h = [String(e)]; })", HELD),
    ("PhotoPercent", "window.__h = null; window.__hands.percent().then((w) => { window.__h = w; }, (e) => { window.__h = [String(e)]; })", HELD),
    ("PhotoEditShown", "window.__h = null; __w.world({ photosEdited: true }).then(() => window.__hands.edited()).then((w) => { window.__h = w; }, (e) => { window.__h = [String(e)]; })", HELD),
    ("PhotoEditShownDone", "window.__h = null; __w.world({ photosEdited: false }).then(async () => { (await import('./screens/photos/photos.js')).forgetMonths(); (await import('./app.js')).go('photos'); window.__h = []; })", HELD),
    ("PhotoEscape", "window.__h = null; window.__hands.escape(1).then((w) => { window.__h = w; }, (e) => { window.__h = [String(e)]; })", HELD),
    ("PhotoEscapeFocus", "window.__h = null; window.__hands.escape(2).then((w) => { window.__h = w; }, (e) => { window.__h = [String(e)]; })", HELD),
    ("PhotoEscapeVideo", "window.__h = null; window.__hands.escape(3).then((w) => { window.__h = w; }, (e) => { window.__h = [String(e)]; })", HELD),
    ("PhotosManyOpen", MANY_OPEN, MANY_OPEN_OK),
    ("PhotosBarNormal", "window.__bar = null; __w.world({ photosMany: true }).then(() => window.__hands.many()).then(() => window.__hands.bar('normal')).then((b) => { window.__bar = b; }, (e) => { window.__bar = { shown: -1, why: String(e) }; })", BAR_NORMAL),
    ("PhotosBarFast", "window.__bar = null; window.__hands.bar('fast').then((b) => { window.__bar = b; }, (e) => { window.__bar = { shown: -1, why: String(e) }; })", BAR_FAST),
    ("PhotosBarJump", "window.__bar = null; window.__hands.bar('jump').then((b) => { window.__bar = b; }, (e) => { window.__bar = { shown: -1, why: String(e) }; })", BAR_JUMP),
    ("PhotosBarDone", "window.__h = null; __w.world({ photosMany: false }).then(() => window.__hands.many()).then(() => { window.__h = []; })", "=window.__h && (window.__note = `${document.querySelector('.ph-count').textContent}, ${document.querySelectorAll('.ph-tile :is(canvas, img)').length} drawn`) && document.querySelector('.ph-count').textContent.replace(/\\D/g, '') === '3600' && document.querySelectorAll('.ph-tile :is(canvas, img)').length > 10"),
    // a photo open again, as the steps after these find it
    ("PhotosBarPhoto", "__w.click('.ph-tile')", ".ph-stage img"),
];
// Photos opened with 20,000 photos, from Home, from Trash and back from a
// photo: from the click until every place on the screen has its own picture,
// the longest wait for a frame meanwhile, and the grid where it was left.
// Then scrolled: the time between frames, and places passed without a picture
#[cfg(target_os = "linux")]
pub(super) const MANY_OPEN_OK: &str = "=window.__open20 && (window.__note = JSON.stringify(window.__open20)) && ['fromHome', 'fromTrash', 'fromPhoto'].every((k) => window.__open20[k]?.[1] < 100) && window.__open20.kept === 50 && window.__open20.scroll1500.blank === 0 && window.__open20.scroll6000.blank === 0";
#[cfg(target_os = "linux")]
pub(super) const MANY_OPEN: &str = r#"(async () => {
    window.__open20 = null;
    const q = (s) => document.querySelector(s), wait = (n) => new Promise((d) => setTimeout(d, n)), out = {};
    const until = async (f, most = 8000) => { const t = performance.now(); while (!f()) { if (performance.now() - t > most) throw new Error('waited: ' + f); await new Promise(requestAnimationFrame); } };
    await __w.world({ photosMany: true });
    await window.__hands.many();
    // every place on the screen with its own picture
    const full = () => { const s = q('.ph-scroll'); if (!s) return false; const v = s.getBoundingClientRect(); const on = [...s.querySelectorAll('.ph-tile')].filter((t) => { const r = t.getBoundingClientRect(); return r.bottom > v.top && r.top < v.bottom; }); return on.length > 8 && on.every((t) => t.classList.contains('none') || t.querySelector('img, canvas:not(.rough):not(.glance)')); };
    const visit = async (name, go) => { let longest = 0, last = performance.now(), on = true; const f = (t) => { longest = Math.max(longest, t - last); last = t; if (on) requestAnimationFrame(f); }; const t0 = performance.now(); requestAnimationFrame(f); go(); const task = performance.now() - t0; await wait(0); await until(full); out[name] = [Math.round(task), Math.round(performance.now() - t0), Math.round(longest)]; await wait(700); on = false; };
    __w.click('c-header .home'); await until(() => q('.home-page .app')); await wait(600);
    await visit('fromHome', () => __w.click('.home-page .app', 'Photos'));
    await visit('trash', () => __w.click('.ph-nav button', 'Trash'));
    await visit('fromTrash', () => __w.click('.ph-nav button', 'Photos'));
    const s = q('.ph-scroll'); s.scrollTop = s.scrollHeight / 2; await wait(1500);
    q('.ph-tile').click(); await until(() => q('.ph-stage img, .ph-stage canvas')); await wait(500);
    await visit('fromPhoto', () => q('.ph-act[aria-label=Back]').click());
    out.kept = Math.round(q('.ph-scroll').scrollTop / q('.ph-scroll').scrollHeight * 100);
    // scrolled steadily for two seconds, at a reading and at a searching pace
    for (const speed of [1500, 6000]) {
        const sc = q('.ph-scroll'), gaps = [], from = sc.scrollTop, t0 = performance.now(); let last = t0; window.__photos.blank = 0; window.__photos.drawMax = 0;
        await new Promise((done) => { const f = (t) => { gaps.push(t - last); last = t; sc.scrollTop = from + (t - t0) * speed / 1000; if (t - t0 < 2000) requestAnimationFrame(f); else done(); }; requestAnimationFrame(f); });
        gaps.sort((a, b) => a - b);
        out[`scroll${speed}`] = { p50: Math.round(gaps[gaps.length >> 1]), p95: Math.round(gaps[Math.floor(gaps.length * 0.95)]), max: Math.round(gaps.at(-1)), blank: window.__photos.blank, draw: Math.round(window.__photos.drawMax) };
        await wait(600);
    }
    window.__open20 = out;
})().catch((e) => { window.__open20 = { why: String(e) }; })"#;
#[cfg(target_os = "linux")]
pub(super) const HELD: &str = "=window.__h && (window.__note = window.__h.join('; ')) === ''";
#[cfg(target_os = "linux")]
pub(super) const BAR_NORMAL: &str = "=window.__bar && (window.__note = JSON.stringify(window.__bar)) && window.__bar.shown >= 0 && window.__bar.filled >= 90";
// `filled`: the share of the screen's places with something in them while it is
// dragged, a photo's 16 colours at least (18 to 29 % in a fast drag before
// they were there first, 98 to 100 % since). `pictures`: with a picture: 3 to 6 % and 41
// to 52 % with a read a tile, 14 to 28 % and 78 to 95 % by the screen's sheet,
// on an idle machine and on one with every core taken
#[cfg(target_os = "linux")]
pub(super) const BAR_FAST: &str = "=window.__bar && (window.__note = JSON.stringify(window.__bar)) && window.__bar.shown >= 0 && window.__bar.filled >= 90 && window.__bar.pictures >= 10";
#[cfg(target_os = "linux")]
pub(super) const BAR_JUMP: &str = "=window.__bar && (window.__note = JSON.stringify(window.__bar)) && window.__bar.shown >= 0 && window.__bar.filled >= 90 && window.__bar.pictures >= 65";

// fitted, then what the pinch makes of the photo and of the page, then fitted
// again; twice as large once ten events are in
#[cfg(target_os = "linux")]
pub(super) const PINCH: &str = "(async () => { const key = () => document.dispatchEvent(new KeyboardEvent('keydown', { key: '0', bubbles: true })), wide = () => document.querySelector('.ph-pic').getBoundingClientRect().width; window.__pinched = ''; key(); const one = wide(); for (let i = 0; i < 300 && !(wide() / one > 1.995); i++) await new Promise((done) => setTimeout(done, 10)); await new Promise((done) => setTimeout(done, 100)); window.__pinched = `${(wide() / one).toFixed(2)} times, the page ${visualViewport.scale}`; key(); })()";
#[cfg(target_os = "linux")]
pub(super) const PINCHED: &str = "=(window.__note = window.__pinched) === '2.00 times, the page 1' && !document.querySelector('.ph-stage.zoomed')";

// the steps with a touchpad's pinch, and where on the page: on the photo, on
// the bar over it
#[cfg(target_os = "linux")]
pub(super) const PINCHES: [(&str, f64, f64); 2] = [("PhotoPinch", 640.0, 400.0), ("PhotoPinchBar", 640.0, 90.0)];

pub(super) const CROP_MARKS: &str = r#"(async () => {
    window.__cropped = null;
    const q = (s) => document.querySelector(s), wait = (n) => new Promise((done) => setTimeout(done, n)), ask = (action) => window.__TAURI__.core.invoke('photos', { action });
    const until = async (f) => { while (!f()) await wait(20); };
    const open = async () => { __w.click('.ph-act[aria-label=Edit]'); await until(() => q('.ph-ed-src > img')); await wait(300); };
    const at = () => q('.ph-ed-frame').getBoundingClientRect(), tab = async (name) => { __w.click('.ph-ed-parts button', name); await wait(120); };
    const drag = async (x, y, u, v) => { const b = at(), to = (type, x, y) => q('.ph-ed-stage').dispatchEvent(new PointerEvent(type, { clientX: b.left + b.width * x, clientY: b.top + b.height * y, pointerId: 1, pointerType: 'mouse', bubbles: true })); to('pointerdown', x, y); to('pointermove', (x + u) / 2, (y + v) / 2); to('pointermove', u, v); to('pointerup', u, v); await wait(400); };
    const angle = async (v) => { const n = q('.ph-ed-strip input[type=number], .ph-ed-stage input[type=number], .ph-edit input[type=number]'); n.value = String(v); n.dispatchEvent(new Event('change', { bubbles: true })); await wait(300); };
    const turn = async (label) => { __w.click(`.ph-act[aria-label="${label}"]`); await wait(300); };
    // the picture as it stands on the page, over white, in small squares
    const small = (draw) => { const c = document.createElement('canvas'); c.width = 60; c.height = 60; const g = c.getContext('2d'); g.fillStyle = '#fff'; g.fillRect(0, 0, 60, 60); g.imageSmoothingQuality = 'high'; draw(g); return g.getImageData(0, 0, 60, 60).data; };
    const shown = () => { const c = q('.ph-mark'), o = c.getBoundingClientRect(), b = at(), k = devicePixelRatio; return small((g) => g.drawImage(c, (b.left - o.left) * k, (b.top - o.top) * k, b.width * k, b.height * k, 0, 0, 60, 60)); };
    const ink = (d) => { let n = 0; for (let i = 0; i < d.length; i += 4) n += d[i + 1] < 235; return n; };
    const apart = (a, b) => { let n = 0; for (let i = 0; i < a.length; i += 4) n += Math.abs(a[i + 1] - b[i + 1]) > 60; return n; };
    const picture = async (b64) => { const m = await createImageBitmap(new Blob([Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))], { type: 'image/jpeg' })); return small((g) => g.drawImage(m, 0, 0, 60, 60)); };
    const blurs = () => [...document.querySelectorAll('.ph-blur')].filter((n) => { const a = n.getBoundingClientRect(), b = at(); return a.right > b.left + 1 && a.left < b.right - 1 && a.bottom > b.top + 1 && a.top < b.bottom - 1 && a.width > 5; }).length;
    const said = [], wrong = [];
    const ways = { cropped: [() => drag(1, 0.5, 0.5, 0.5), () => drag(1, 0.5, 2.5, 0.5)], straightened: [() => angle(20), () => angle(0)], turned: [() => turn('Turn right'), () => turn('Turn left')] };
    for (const [name, [go, back]] of Object.entries(ways)) {
        await ask({ do: 'walkEditsKept', on: false }); await open(); await tab('Crop');
        const [fw, fh] = q('.ph-pixels').textContent.split(' × ').map(Number);
        await tab('Markup');
        for (const [tool, ...where] of [['Rectangle', 0.86, 0.04, 0.97, 0.14], ['Line', 0.55, 0.3, 0.97, 0.3], ['Blur', 0.86, 0.85, 0.97, 0.96]]) { __w.click(`.ph-mk [aria-label=${tool}]`); await drag(...where); }
        await tab('Adjust'); const drawn = shown(), hid = blurs();
        await tab('Crop'); await go(); await tab('Adjust');
        const seen = shown(), seenBlurs = blurs();
        __w.click('.ph-ed-top c-button button', 'Save'); await until(() => !q('.ph-edit'));
        const white = document.createElement('canvas'); white.width = 900; white.height = Math.round(900 * fh / fw); const g = white.getContext('2d'); g.fillStyle = '#fff'; g.fillRect(0, 0, white.width, white.height);
        const got = await ask({ do: 'walkTextExport', original: white.toDataURL('image/png').split(',')[1], reference: '' });
        const saved = apart(seen, await picture(got.export)), clean = ink(await picture(got.export));
        await ask({ do: 'walkEditsKept', on: true }); await open(); await ask({ do: 'walkEditsKept', on: false });
        const again = apart(seen, shown());
        await tab('Crop'); await back(); await tab('Adjust');
        const home = apart(drawn, shown()), hides = blurs();
        said.push(`${name}: ink ${ink(drawn)} to ${ink(seen)}, blurs ${hid} to ${seenBlurs}, export differs ${saved} (ink ${clean}), opened again ${again}, back ${home} blurs ${hides}`);
        const gone = name === 'cropped' ? ink(seen) === 0 && clean === 0 && seenBlurs === 0 : name === 'straightened' ? ink(seen) > 0 && seenBlurs === 0 : ink(seen) > 0 && seenBlurs === 1;
        if (!(ink(drawn) > 10 && hid === 1 && gone && saved <= 2 && again <= 2 && home <= 2 && hides === 1)) wrong.push(name);
        __w.click('.ph-ed-top .ph-act[aria-label=Cancel]'); await wait(150); if (q('.c-popup')) __w.click('.c-popup button', 'Discard'); await until(() => !q('.ph-edit'));
    }
    window.__cropped = `${wrong.length ? 'wrong: ' + wrong : 'all as drawn'}; ${said.join('; ')}`;
})()"#;

// the steps that show the photo editor's controls
#[cfg(not(target_os = "android"))]
pub(super) const EDITOR: [&str; 14] = ["PhotoEdit", "PhotoCrop", "PhotoCropKept", "PhotoDial", "PhotoAdjust", "PhotoEditorBar", "PhotoFilters", "PhotoDropper", "PhotoMarkup", "PhotoMarkupMore", "PhotoMarkupTools", "PhotoColour", "PhotoTyping", "PhotoPicked"];

// Photos' made-up library: 12 months of 300 photos, enough to fling through,
// and a few real pictures the `photo:` scheme answers with
// a year of 300 photos a month; with `photosMany`, ten of 167: 20,040
pub(super) static PHOTOS_MANY: AtomicBool = AtomicBool::new(false);
pub(super) fn months_and_each() -> (u32, u32) { if PHOTOS_MANY.load(Ordering::SeqCst) { (120, 167) } else { (12, 300) } }
pub(super) fn photo_id(month: u32, i: u32) -> String { format!("{:032x}{:032x}", month, i) }
// the newest month's photos: more as the walk's import brings them
pub(super) fn month_count(k: u32) -> u32 { let each = months_and_each().1; if k == 0 { each + IMPORTED.load(Ordering::SeqCst) } else { each } }
pub(super) fn walk_summary(month_of: impl Fn(u32) -> u32) -> Value {
    json!((0..months_and_each().0).map(|k| json!({ "month": month_of(k), "count": month_count(k) })).collect::<Vec<_>>())
}
pub(super) fn walk_month_of(k: u32) -> u32 { 202512 - (k / 12) * 100 - (k % 12) }
pub(super) fn walk_glances() -> Result<(Vec<u8>, &'static str, bool), String> {
    static OF: std::sync::OnceLock<Vec<Option<commonty_photos_render::Glance>>> = std::sync::OnceLock::new();
    // each kind of tile once: the made-up ones, a raw's, a video's
    let of = OF.get_or_init(|| walk_tiles(256).iter().map(|t| commonty_photos_render::glance(t))
        .chain([walk_raw().ok().and_then(|t| commonty_photos_render::glance(&t.0)), walk_frame().and_then(|t| commonty_photos_render::glance(&t.0))]).collect());
    let months = months_and_each().0;
    let mut out = months.to_le_bytes().to_vec();
    for k in 0..months { out.extend(walk_month_of(k).to_le_bytes()); out.extend(month_count(k).to_le_bytes()); }
    for k in 0..months {
        for i in 0..month_count(k) {
            let m = walk_month_of(k);
            let n = photo_id(m, i).bytes().fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
            let g = if no_tile(m, i) { None } else if i % 37 == 5 { of[17].or(of[n % 16]) } else if walk_raw_at(i) { of[16] } else { of[n % 16] };
            out.push(u8::from(g.is_some()));
            out.extend(g.unwrap_or([0; 48]));
        }
    }
    Ok((out, "application/octet-stream", false))
}
pub(super) fn walk_month(m: u32) -> Value {
    let n = month_count(u32::from(m != 202512));
    json!((0..n).map(|i| json!({ "id": photo_id(m, i), "taken": 1_764_000_000_i64 - i64::from(i) * 3600,
        "offset": 0, "w": 4000, "h": 3000, "media": if i % 37 == 5 || (no_tile(m, i) && i % 2 == 0) { 1 } else if walk_raw_at(i) { 2 } else { 0 }, "flags": u8::from(i % 11 == 0), "duration": 42_000,
        "tile": !no_tile(m, i) })).map(|mut e| {
            if let Some((_, n, r)) = walk_edit(e["id"].as_str().unwrap_or("")) { let (_, _, w, h) = r.frame(8640, 5760); (e["edit"], e["w"], e["h"]) = (json!(n), json!(w), json!(h)); }
            e
        }).collect::<Vec<_>>())
}
// months asked while `.0` are answered only when `.1` moves on
pub(super) static MONTHS_LATE: (Mutex<(bool, u64)>, std::sync::Condvar) = (Mutex::new((false, 0)), std::sync::Condvar::new());
pub(super) fn photos(action: &Value) -> Result<Value, String> {
    let month_of = walk_month_of;
    match action["do"].as_str().unwrap_or("") {
        "session" => Ok(json!({ "token": walk_token() })),
        "openHidden" | "closeHidden" => Ok(json!({ "ok": true })),
        "importState" => {
            let running = IMPORTING.load(Ordering::SeqCst);
            Ok(json!({ "folders": [], "records": null, "dump": null, "takeout": null, "running": running, "total": if running { IMPORT_TOTAL } else { 0 },
                "done": if running { IMPORTED.load(Ordering::SeqCst) } else { 0 }, "stage": if running { "Importing" } else { "" }, "failed": 0, "failures": [] }))
        }
        "open" if PHOTOS_OPEN_FAILS.load(Ordering::SeqCst) => Err("Photos is catching up with your other devices; try again in a moment".into()),
        "ahead" => {
            let ids: Vec<String> = action["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
            walk_fitted().ahead(&ids, action["fit"].as_str().and_then(commonty_app_photos::photos::fit_size));
            Ok(json!({ "ok": true }))
        }
        "deep" if action["edit"].is_i64() => walk_deep_edited(action["id"].as_str().unwrap_or("")).map(|d| { let (width, height) = d.size(); json!({ "width": width, "height": height }) }),
        "deep" => walk_deep().map(|d| { let (width, height) = d.size(); json!({ "width": width, "height": height }) }),
        "pixels" => {
            use base64::Engine;
            let (d, n) = (walk_deep()?, |k: &str| action[k].as_u64().unwrap_or(0) as u32);
            let ((width, height), (w, h, rgb)) = (d.size(), d.pixels(n("x"), n("y"), &serde_json::from_value(action["look"].clone()).unwrap_or_default())?);
            Ok(json!({ "width": width, "height": height, "w": w, "h": h, "rgb": base64::engine::general_purpose::STANDARD.encode(rgb) }))
        }
        // the account's colours, as photos-store answers them, none kept
        "colours" => Ok(json!({ "recent": [], "saved": [] })),
        "colourUsed" => Ok(json!({ "recent": [action["color"]], "saved": [] })),
        "colourForget" => Ok(json!({ "recent": [], "saved": [] })),
        "colourSave" => Ok(json!({ "recent": [], "saved": [{ "name": action["name"], "color": action["color"] }] })),
        // the editor's save, kept for the export below
        "edit" => {
            *LAST_EDIT.lock().unwrap_or_else(|e| e.into_inner()) = Some(action["recipe"].clone());
            let mut at = SHOWN_EDIT.lock().unwrap_or_else(|e| e.into_inner());
            if at.0 { at.1 = Some((action["id"].as_str().unwrap_or("").into(), at.1.as_ref().map_or(1, |e| e.1 + 1), serde_json::from_value(action["recipe"].clone()).unwrap_or_default())); }
            Ok(json!({ "ok": true, "edit": at.1.as_ref().map(|e| e.1) }))
        }
        "walkTextExport" => text_export(action),
        // how far from grey the picture at an address is: the page may not
        // read the pixels of what the scheme gave it
        "walkColour" => {
            let (bytes, _, _) = photo(action["path"].as_str().unwrap_or(""))?;
            let g = commonty_photos_render::glance(&bytes).ok_or("not a picture")?;
            Ok(json!(g.chunks(3).map(|c| c.iter().max().unwrap_or(&0) - c.iter().min().unwrap_or(&0)).max()))
        }
        "walkCpu" => Ok(web_cpu()),
        "emptyTrash" => { EMPTIED.fetch_add(1, Ordering::SeqCst); Ok(json!({ "gone": 0 })) }
        "download" => { DOWNLOADS.lock().map_err(|e| e.to_string())?.push(action["what"].clone()); Ok(json!({ "saved": true })) }
        // what each Download asked for, since it was last looked at
        "walkDownloads" => Ok(Value::Array(std::mem::take(&mut *DOWNLOADS.lock().map_err(|e| e.to_string())?))),
        "walkEmptied" => Ok(json!({ "times": EMPTIED.load(Ordering::SeqCst) })),
        "textLayer" => crate::commands::text_layer(action),
        "summary" => Ok(walk_summary(month_of)),
        "month" => {
            let mut late = MONTHS_LATE.0.lock().unwrap_or_else(|e| e.into_inner());
            if late.0 {
                let came = late.1;
                while late.1 == came { late = MONTHS_LATE.1.wait(late).unwrap_or_else(|e| e.into_inner()); }
            }
            drop(late);
            if action["month"].as_u64().is_none() { return Err("say which month".into()); }
            Ok(walk_month(action["month"].as_u64().unwrap_or(0) as u32))
        }
        "open" => Ok(json!({ "token": walk_token(), "summary": walk_summary(month_of), "first": { "month": month_of(0), "entries": walk_month(month_of(0)) } })),
        "edits" => {
            let kept = LAST_EDIT.lock().unwrap_or_else(|e| e.into_inner()).clone().filter(|_| EDITS_KEPT.load(Ordering::SeqCst));
            Ok(json!({ "edits": kept, "made": null, "apart": null, "draft": null }))
        }
        // the editor opens on what was last saved, or on nothing
        "walkEditsKept" => { EDITS_KEPT.store(action["on"] == true, Ordering::SeqCst); Ok(json!({ "ok": true })) }
        "details" => Ok(json!({ "id": action["id"], "taken": 1_764_000_000, "camera": "NIKON Z 50", "name": "DSC_6052.NEF",
            "width": 6048, "height": 4024, "bytes": 27_400_000, "place": { "lat": 40.71, "lon": -74.0 }, "near": commonty_app_photos::map::near(40.71, -74.0), "from": "a program", "caption": null })),
        "shot" => Ok(json!(commonty_photos_core::exif::Shot { lens: Some("NIKKOR Z DX 16-50mm f/3.5-6.3 VR".into()), exposure: Some(1.0 / 125.0), aperture: Some(6.3), iso: Some(400), focal: Some(35.0), focal35: Some(52) })),
        "trashKept" => Ok(json!({ "days": TRASH_DAYS.load(Ordering::SeqCst) })),
        "trashDays" => { TRASH_DAYS.store(action["days"].as_u64().unwrap_or(0), Ordering::SeqCst); Ok(json!({ "ok": true })) }
        "albums" => Ok(json!([{ "id": "a".repeat(32), "name": "Grandma 90", "count": 86, "cover": photo_id(202512, 3), "items": [] },
            { "id": "b".repeat(32), "name": "Acadia 2025", "count": 212, "cover": photo_id(202511, 9), "items": [] }])),
        d if d.starts_with("shared") => shared_album(action),
        // the map: five photos in Boston, close enough to cluster, and one in London
        "places" if PHOTOS_NO_PLACES.load(Ordering::SeqCst) => Ok(json!([])),
        "places" => Ok(json!((0..6).map(|i| if i < 5 {
            json!([photo_id(202512, i), 42.36 + f64::from(i) * 0.001, -71.06, 1_764_000_000_i64 - i64::from(i), 202_512])
        } else {
            json!([photo_id(202512, i + 1), 51.5, -0.12, 1_764_000_000_i64, 202_512])
        }).collect::<Vec<_>>())),
        // no planet on the walk's fleet: the page draws the built-in world
        "mapStatus" => Ok(json!({ "check": null, "planet": false })),
        _ => Ok(json!({ "ok": true })),
    }
}

pub(super) static LAST_EDIT: Mutex<Option<Value>> = Mutex::new(None);
// with the world's `photosEdited`, the photo saved last shows with its edits,
// drawn as the device draws them (photos.rs, with_edits): its id, which edit
pub(super) type ShownEdit = (String, i64, commonty_photos_core::recipe::Recipe);
pub(super) static SHOWN_EDIT: Mutex<(bool, Option<ShownEdit>)> = Mutex::new((false, None));
pub(super) fn walk_edit(id: &str) -> Option<ShownEdit> {
    let of = id.split('.').next().unwrap_or("");
    SHOWN_EDIT.lock().unwrap_or_else(|e| e.into_inner()).1.clone().filter(|e| e.0 == of)
}
pub(super) fn walk_edited(id: &str, picture: Vec<u8>) -> Result<Vec<u8>, String> {
    walk_edit(id).map_or(Ok(picture.clone()), |e| commonty_photos_render::edited(&picture, &e.2))
}
pub(super) static EDITS_KEPT: AtomicBool = AtomicBool::new(false);

// A large import running beside the walk's Photos steps: the real library
// (commonty-photos-store) adding 12-megapixel photos one at a time, as an
// import holds one file at a time, into storage held in memory, with the
// work an import does (renditions, the lossless JPEG form) on the import's
// own threads, as on a device; the newest month grows as photos arrive
pub(super) const IMPORT_TOTAL: u32 = 4550;
pub(super) static IMPORTING: AtomicBool = AtomicBool::new(false);
pub(super) static IMPORTED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub(super) static DOWNLOADS: Mutex<Vec<Value>> = Mutex::new(Vec::new());
pub(super) static EMPTIED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub(super) static PHOTOS_OPEN_FAILS: AtomicBool = AtomicBool::new(false);
// a library with no photo that has a place: the map still draws the world
pub(super) static PHOTOS_NO_PLACES: AtomicBool = AtomicBool::new(false);
// the newest month's first photos and videos with no grid picture (videos,
// HEIC): what David's library opened on
pub(super) static PHOTOS_NO_TILES: AtomicBool = AtomicBool::new(false);
pub(super) static TRASH_DAYS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(90);
pub(super) const NO_TILES: u32 = 120;
// an opening of its own while it lasts: no picture the window decoded
// before stands in for one the grid cannot have
pub(super) fn walk_token() -> &'static str { if PHOTOS_NO_TILES.load(Ordering::SeqCst) { "walk-nt" } else { "walk" } }
pub(super) fn no_tile(month: u32, i: u32) -> bool { PHOTOS_NO_TILES.load(Ordering::SeqCst) && month == 202512 && i < NO_TILES }
// A device that keeps nothing (photos.md, Browsing): each month's pack of
// tiles read from the boxes the first time it is drawn, PACK_FETCH each, as
// a device on the home network reads one; one read per pack, packs at once,
// every tile of a pack waiting for its read
pub(super) static PHOTOS_COLD: Mutex<(bool, std::collections::BTreeMap<String, std::time::Instant>)> = Mutex::new((false, std::collections::BTreeMap::new()));
pub(super) const PACK_FETCH: Duration = Duration::from_millis(25);

#[derive(Default)]
pub(super) struct MemBlobs(Mutex<std::collections::BTreeMap<String, Vec<u8>>>);
impl commonty_photos_store::Blobs for MemBlobs {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap_or_else(|e| e.into_inner()).get(name).cloned().ok_or_else(|| "not found".into()) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(name.into(), bytes.to_vec()); Ok(()) }
    fn delete(&self, name: &str) -> Result<(), String> { self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(name); Ok(()) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.0.lock().unwrap_or_else(|e| e.into_inner()).range(prefix.to_string()..).take_while(|(k, _)| k.starts_with(prefix)).map(|(k, v)| (k.clone(), v.len().to_string())).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
}

pub(super) fn walk_arrive() {
    // what the page sees arrive: seven photos a second for three seconds,
    // however fast this machine makes the real ones (walk_import), then the
    // page settles while the import's work goes on. Asked for by the step
    // that watches them come, so it never starts before that step looks
    std::thread::spawn(|| {
        while IMPORTING.load(Ordering::SeqCst) && IMPORTED.load(Ordering::SeqCst) < 21 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            IMPORTED.fetch_add(7, Ordering::SeqCst);
        }
    });
}

pub(super) fn walk_import(on: bool) {
    if !on {
        IMPORTING.store(false, Ordering::SeqCst);
        return;
    }
    if IMPORTING.swap(true, Ordering::SeqCst) { return; }
    IMPORTED.store(0, Ordering::SeqCst);
    std::thread::spawn(|| {
        let photos: Vec<Vec<u8>> = (0..4u8).map(|k| commonty_photos_render::sample(4000, 3000, 40 + k * 50)).collect();
        let mut n = 0u32;
        while IMPORTING.load(Ordering::SeqCst) {
            // a fresh library every so often: the walk keeps no 100 GB
            let dir = std::env::temp_dir().join(format!("walk-import-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let Ok(mut lib) = commonty_photos_store::Photos::open(&dir, [7; 32], [9; 32]) else { return };
            let blobs = MemBlobs::default();
            for k in 0..40 {
                if !IMPORTING.load(Ordering::SeqCst) { break; }
                n += 1;
                // each file its own bytes, as an import's are
                let mut bytes = photos[k % photos.len()].clone();
                bytes.extend_from_slice(&n.to_be_bytes());
                let up = commonty_photos_store::library::Upload { name: format!("IMG_{n:05}.jpg"), bytes, from: Some("walk".into()), modified: 1_764_000_000, given: Default::default() };
                if let Err(e) = lib.add(&blobs, vec![up], 1_764_000_000) { eprintln!("walk: import: {e}"); }
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    });
}

// The CPU time the window's web process has had, in ns: its main thread
// (the page's scripts, style, layout and paint) and all its threads. Read
// by PhotosScrollLoad around a scroll and said beside its counts: the
// thread's own work, not judged (it varies by machine). Null where
// it cannot be read (not Linux, or no such process seen). The busiest,
// should there be more than one
pub(super) fn web_cpu() -> Value {
    #[cfg(target_os = "linux")]
    {
        let ns = |task: &std::path::Path| std::fs::read_to_string(task.join("schedstat")).ok()
            .and_then(|s| s.split_whitespace().next().and_then(|n| n.parse::<u64>().ok()));
        // the app's descendants (the sandbox puts a launcher between)
        let mut parent = std::collections::HashMap::new();
        for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else { continue };
            let Ok(stat) = std::fs::read_to_string(e.path().join("stat")) else { continue };
            let Some(rest) = stat.rfind(')').map(|i| &stat[i + 1..]) else { continue };
            if let Some(pp) = rest.split_whitespace().nth(1).and_then(|p| p.parse::<u32>().ok()) {
                parent.insert(pid, pp);
            }
        }
        let me = std::process::id();
        let ours = |mut p: u32| { for _ in 0..8 { match parent.get(&p) { Some(&pp) if pp == me => return true, Some(&pp) if pp > 1 => p = pp, _ => return false } } false };
        let mut best: Option<(u64, u64)> = None;
        for &pid in parent.keys() {
            let dir = std::path::PathBuf::from(format!("/proc/{pid}"));
            let comm = std::fs::read_to_string(dir.join("comm")).unwrap_or_default();
            if !comm.starts_with("WebKitWebProces") || !ours(pid) {
                continue;
            }
            let Some(main) = ns(&dir.join("task").join(pid.to_string())) else { continue };
            let all: u64 = std::fs::read_dir(dir.join("task")).into_iter().flatten().flatten().filter_map(|t| ns(&t.path())).sum();
            if best.is_none_or(|(m, _)| main > m) {
                best = Some((main, all));
            }
        }
        if let Some((main, all)) = best {
            return json!({ "main": main, "all": all });
        }
    }
    Value::Null
}

// The walk's shared album (photos_albums.rs, made up): the family's, with
// photos Lingyun and David added; Ravi may be asked in
pub(super) struct SharedWalk { entries: Vec<(String, &'static str)>, ravi: Option<&'static str> }
pub(super) static SHARED_WALK: Mutex<Option<SharedWalk>> = Mutex::new(None);
pub(super) const WALK_ALBUM: &str = "f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";
pub(super) fn shared_album(action: &Value) -> Result<Value, String> {
    let mut g = SHARED_WALK.lock().unwrap_or_else(|e| e.into_inner());
    let w = g.get_or_insert_with(|| SharedWalk {
        entries: (0..60).map(|i| (photo_id(202507, 900 + i), if i % 3 == 0 { "You" } else { "lingyun" })).collect(),
        ravi: None,
    });
    let view = |w: &SharedWalk| json!({ "album": WALK_ALBUM, "name": "Lake house 2025", "org": "f0".repeat(32), "orgName": "Our family",
        "canAdd": true, "canManage": true,
        "entries": w.entries.iter().enumerate().map(|(i, (id, by))| json!({ "id": id, "tile": &id[48..], "taken": 1_752_000_000 - i as i64 * 3600,
            // the second a phone's video (WALK_VIDEO), as a shared one plays
            "media": u8::from(i == 1), "duration": if i == 1 { 12_000 } else { 0 }, "width": 4000, "height": 3000, "by": by })).collect::<Vec<_>>() });
    let ids = || action["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect::<Vec<_>>()).unwrap_or_default();
    let members = |w: &SharedWalk| {
        let mut m = vec![
            json!({ "key": "01".repeat(32), "username": "david", "me": true, "rung": "write", "invited": false, "canRemove": false }),
            json!({ "key": "02".repeat(32), "username": "lingyun", "me": false, "rung": "write", "invited": false, "canRemove": false }),
        ];
        if let Some(r) = w.ravi { m.push(json!({ "key": "04".repeat(32), "username": "ravi", "me": false, "rung": r, "invited": true, "canRemove": true })); }
        let others = if w.ravi.is_some() { json!([]) } else { json!([{ "key": "04".repeat(32), "username": "ravi" }]) };
        json!({ "members": m, "others": others, "canManage": true })
    };
    match action["do"].as_str().unwrap_or_default() {
        "sharedList" | "sharedRefresh" => Ok(json!([{ "album": WALK_ALBUM, "name": "Lake house 2025", "org": "f0".repeat(32), "orgName": "Our family",
            "count": w.entries.len(), "cover": w.entries.first().map(|e| e.0.clone()), "coverTile": w.entries.first().map(|e| e.0[48..].to_string()) }])),
        "sharedOpen" | "sharedSync" | "sharedNew" => Ok(view(w)),
        "sharedAdd" => {
            // one of them has a blur: asked first, as the device does
            if action["whole"] != true { return Ok(json!({ "blurred": 1 })); }
            for id in ids().into_iter().rev() { w.entries.insert(0, (id, "You")); }
            Ok(view(w))
        }
        "sharedRemove" => {
            let gone = ids();
            w.entries.retain(|(id, _)| !gone.contains(id));
            Ok(view(w))
        }
        "sharedMembers" => Ok(members(w)),
        "sharedInvite" => { w.ravi = Some(if action["rung"] == "write" { "write" } else { "read" }); Ok(members(w)) }
        "sharedUninvite" => { w.ravi = None; Ok(members(w)) }
        _ => Err("not a Photos request".into()),
    }
}

// said once: a step asked for the walk's video, and no file was named for it
pub(super) static NO_VIDEO: std::sync::Once = std::sync::Once::new();

/// Part of the walk's video ("/walk/m/<id>", or a shared album's), the file WALK_VIDEO names (the
/// app check makes one with ffmpeg): its opening seconds at once, as from
/// this device's disk, and anything later after a slow network's delay.
pub fn video(path: &str, start: u64, len: u64) -> Result<commonty_app_photos::photos::Played, String> {
    static FILE: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
    static HEVC: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
    // the library's, a movie's, or a shared album's ("/walk/a/<album>/m/<id>")
    let shared = path.strip_prefix("/walk/a/").and_then(|r| r.split_once('/')).is_some_and(|(_, r)| r.starts_with("m/"));
    if !path.starts_with("/walk/m/") && !path.starts_with("/walk/mv/") && !shared { return Err("no such video".into()); }
    // a video no window can play: bytes that are not one
    if path.ends_with("ffff") {
        let junk = vec![7u8; 64 << 10];
        let at = (start as usize).min(junk.len());
        let to = at.saturating_add(len.min(1 << 20) as usize).min(junk.len());
        if at >= to { return Err("past the video's end".into()); }
        return Ok(commonty_app_photos::photos::Played { bytes: junk[at..to].to_vec(), start, total: junk.len() as u64 });
    }
    // an iPhone's HEVC video, for ids ending "eeee"; a Pixel's H.264 for the rest
    let file = if path.ends_with("eeee") { &HEVC } else { &FILE }
        .get_or_init(|| std::env::var_os(if path.ends_with("eeee") { "WALK_VIDEO_HEVC" } else { "WALK_VIDEO" }).and_then(|p| std::fs::read(p).ok()))
        .as_ref().ok_or_else(|| {
            NO_VIDEO.call_once(|| eprintln!("walk: WALK_VIDEO or WALK_VIDEO_HEVC names no file that can be read, so no video can play (app/check-native-ui.sh makes both)"));
            "no video in this walk"
        })?;
    let total = file.len() as u64;
    if start >= total { return Err("past the video's end".into()); }
    let len = len.min(commonty_photos_store::library::MOST_READ).min(total - start);
    let opening = commonty_photos_store::library::head_len(total, commonty_photos_core::mp4::duration_ms(file).unwrap_or(0));
    if start + len > opening { std::thread::sleep(Duration::from_millis(250)); }
    let at = start as usize;
    Ok(commonty_app_photos::photos::Played { bytes: file[at..at + len as usize].to_vec(), start, total })
}

pub(super) fn walk_screen(size: commonty_photos_core::pack::Size) -> &'static Vec<u8> {
    static SCREEN: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    static HALF: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    if size == commonty_photos_core::pack::Size::Half { HALF.get_or_init(|| commonty_photos_render::sample(1280, 853, 120)) }
    else { SCREEN.get_or_init(|| commonty_photos_render::sample(2560, 1706, 120)) }
}

// the walk's fitted pictures, made as the device makes them (photos_fit.rs)
pub(super) fn walk_fitted() -> &'static std::sync::Arc<commonty_app_photos::photos_fit::Fitted> {
    static F: std::sync::OnceLock<std::sync::Arc<commonty_app_photos::photos_fit::Fitted>> = std::sync::OnceLock::new();
    F.get_or_init(|| commonty_app_photos::photos_fit::Fitted::new(192 << 20, Box::new(|_, size| Some(std::sync::Arc::new(walk_screen(size).clone())))))
}

/// A picture for the walk: "/walk/<size>/<id>" or "/walk/v/<w>x<h>/<id>",
/// from a few made once, as the device's own `photo_bytes` answers.
// the grid's made-up tiles, sixteen of each size
pub(super) fn walk_tiles(px: u32) -> &'static Vec<Vec<u8>> {
    static PICS: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
    static PICS2: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
    let lock = if px == 256 { &PICS } else { &PICS2 };
    lock.get_or_init(|| (0..16u8).map(|k| commonty_photos_render::sample(px, px, k * 16)).collect())
}

// the walk's camera raw files (NEF-shaped, a JPEG in a SubIFD, turned a
// quarter by the raw's orientation) and their grid tiles
pub(super) fn walk_raw_at(i: u32) -> bool { i % 41 == 7 && i % 37 != 5 }
pub(super) type Tiles = (Vec<u8>, Vec<u8>);
pub(super) fn walk_raw() -> Result<&'static Tiles, String> {
    static R: std::sync::OnceLock<Result<Tiles, String>> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let nef = commonty_photos_core::raw::sample(&commonty_photos_render::sample(1600, 1200, 220), 6, "2025:12:01 10:00:00");
        commonty_photos_render::make(&nef).map(|r| (r.grid, r.grid2x))
    }).as_ref().map_err(Clone::clone)
}

// the walk's video's first frame as grid tiles (photos_mend.rs), where
// this computer has ffmpeg
pub(super) fn walk_frame() -> Option<&'static (Vec<u8>, Vec<u8>)> {
    static F: std::sync::OnceLock<Option<(Vec<u8>, Vec<u8>)>> = std::sync::OnceLock::new();
    F.get_or_init(|| {
        let bytes = std::fs::read(std::env::var_os("WALK_VIDEO")?).ok()?;
        let n = bytes.len() as u64;
        let r = commonty_photos_render::make(&commonty_app_movies::movies_convert::frame_of(bytes, n)?).ok()?;
        Some((r.grid, r.grid2x))
    }).as_ref()
}

/// The walk's pictures, made before its steps as a device's are made at
/// upload: making them is no part of what a step measures.
pub(super) fn walk_pictures() {
    walk_tiles(256);
    walk_tiles(512);
    walk_frame();
    walk_screen(commonty_photos_core::pack::Size::Screen);
    walk_screen(commonty_photos_core::pack::Size::Half);
}

// the original the walk zooms into: 50 megapixels, as today's phones make,
// of the screen picture's shape, and larger than walk_month's record of it, so
// 100 % is the file's own
pub(super) fn walk_deep() -> Result<&'static commonty_photos_render::Deep, String> {
    static D: std::sync::OnceLock<Result<commonty_photos_render::Deep, String>> = std::sync::OnceLock::new();
    D.get_or_init(|| commonty_photos_render::Deep::open(&commonty_photos_render::sample(8640, 5760, 90))).as_ref().map_err(Clone::clone)
}

// the same with the edits it shows with
pub(super) fn walk_deep_edited(id: &str) -> Result<std::sync::Arc<commonty_photos_render::Deep>, String> {
    type Made = Option<(i64, std::sync::Arc<commonty_photos_render::Deep>)>;
    static D: Mutex<Made> = Mutex::new(None);
    let (_, n, r) = walk_edit(id).ok_or("no edits")?;
    let mut d = D.lock().unwrap_or_else(|e| e.into_inner());
    if d.as_ref().is_none_or(|d| d.0 != n) {
        *d = Some((n, std::sync::Arc::new(commonty_photos_render::Deep::edited(&commonty_photos_render::sample(8640, 5760, 90), &r)?)));
    }
    Ok(d.as_ref().ok_or("no edits")?.1.clone())
}

pub fn photo(path: &str) -> Result<(Vec<u8>, &'static str, bool), String> {
    let mut parts = path.trim_start_matches('/').splitn(3, '/');
    if !parts.next().is_some_and(|t| t.starts_with("walk")) { return Err("no such picture".into()); }
    let size = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("");
    // the page's own time on a CPU, asked and waited for (`work` in HELPERS)
    if rest == "cpu" { return Ok((web_cpu().to_string().into_bytes(), "application/json", true)); }
    let id = rest.rsplit('/').next().unwrap_or("");
    let n = id.split('.').next().unwrap_or("").bytes().fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
    match size {
        "g" | "g2" => {
            let num = |h: Option<&str>| h.and_then(|h| u32::from_str_radix(h.split('.').next()?, 16).ok());
            if let (Some(m), Some(i)) = (num(id.get(..32)), num(id.get(32..))) {
                if no_tile(m, i) { return Err("no tile for that photo".into()); }
            }
            let ready = {
                // the pack's month: the id's first half (photo_id)
                let mut c = PHOTOS_COLD.lock().unwrap_or_else(|e| e.into_inner());
                let pack = format!("{size}/{}", id.get(..32).unwrap_or(id));
                if c.0 { Some(*c.1.entry(pack).or_insert_with(|| std::time::Instant::now() + PACK_FETCH)) } else { None }
            };
            if let Some(at) = ready { std::thread::sleep(at.saturating_duration_since(std::time::Instant::now())); }
            // a video's tile: a frame of the walk's own video, made by
            // ffmpeg in its sandbox as the mending pass makes one
            let video = num(id.get(32..)).is_some_and(|i| i % 37 == 5);
            if let Some((g, g2)) = video.then(walk_frame).flatten() { return Ok((if size == "g" { g.clone() } else { g2.clone() }, "image/jpeg", true)); }
            // a camera raw file's tile: made from the JPEG it carries, as
            // an import makes it
            if num(id.get(32..)).is_some_and(walk_raw_at) {
                let (g, g2) = walk_raw()?;
                return Ok((if size == "g" { g.clone() } else { g2.clone() }, "image/jpeg", true));
            }
            let pics = walk_tiles(if size == "g" { 256 } else { 512 });
            Ok((walk_edited(id, pics[n % pics.len()].clone())?, "image/jpeg", true))
        }
        // a view's photos in 16 colours each, as photos_glance.rs gives them
        "gl" => walk_glances(),
        // a screen of tiles as one small picture, as photos.rs makes it
        "gs" => {
            let tiles: Vec<_> = rest.split('-').map(|id| photo(&format!("/walk/g/{id}")).ok().map(|t| t.0)).collect();
            Ok((commonty_photos_render::sheet(&tiles)?, "image/jpeg", false))
        }
        "s" => Ok((walk_screen(commonty_photos_core::pack::Size::Screen).clone(), "image/jpeg", true)),
        "d" => {
            let mut at = rest.split(['/', '-']).filter_map(|n| n.parse().ok());
            let (Some(level), Some(c), Some(r)) = (at.next(), at.next(), at.next()) else { return Err("no such picture".into()) };
            if id.contains('.') { return Ok((walk_deep_edited(id)?.piece(level as usize, c, r)?, "image/jpeg", false)); }
            Ok((walk_deep()?.piece(level as usize, c, r)?, "image/jpeg", false))
        }
        // the map's built-in world, as the app serves it
        "w" => Ok((commonty_app_photos::map::world_tile(rest)?, "application/x-protobuf", true)),
        // a shared album's tile or screen picture
        "a" if rest.contains("/t/") => Ok((walk_tiles(512)[n % 16].clone(), "image/jpeg", true)),
        "a" if rest.contains("/s/") => Ok((walk_screen(commonty_photos_core::pack::Size::Screen).clone(), "image/jpeg", true)),
        // a catalogue's record in Music, and an item of the Archive (walk_music.rs)
        "mr" | "mu" => Ok((walk_tiles(512)[n % 16].clone(), "image/jpeg", true)),
        // Movies' posters, backdrops and stills
        "ma" => Ok((walk_screen(commonty_photos_core::pack::Size::Half).clone(), "image/jpeg", true)),
        "v" => {
            let size = rest.split_once('/').and_then(|(d, _)| commonty_app_photos::photos::fit_size(d)).ok_or("no such picture")?;
            Ok((walk_fitted().get(id, size, |s| walk_edited(id, walk_screen(s).clone()))?.to_vec(), "image/jpeg", true))
        }
        _ => Err("no such picture".into()),
    }
}
