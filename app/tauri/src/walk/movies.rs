//! The walk's steps of movies, and what its made-up account answers them.
//! Seconds: 231
use super::*;

pub(super) const PART: Part = Part {
    desktop: &[(400, desktop)],
    helpers: &[PREP_KIT],
    answers,
    on_device,
    set,
    ..Part::NONE
};

fn desktop() -> Vec<Step> {
    vec![
        // Movies (movies.md, Instant): the library drawn from this device,
        // a show opened in the ribbon, Play on its next episode, a seek
        s("Movies", "window.__movies = { first: -1, play: -1, seek: -1 }; import('./app.js').then((m) => m.go('movies'))", "=document.querySelector('.mv-hero') && document.querySelectorAll('.mv-card').length > 8 && window.__movies.first >= 0"),
        s("MoviesFirstPaint", "", "=(window.__note = `first paint ${Math.round(window.__movies.first)} ms`) && window.__movies.first < 100"),
        s("MoviesRibbon", "[...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t').textContent === 'Severance').click()", "=document.querySelectorAll('.mv-title .mv-ep').length === 6 && document.querySelector('.mv-ep[aria-current=true] .n')?.textContent === '4'"),
        s("MoviesPlay", "setTimeout(() => [...document.querySelectorAll('.mv-t-actions button')].find((b) => b.textContent === 'Start over').click(), 500)", "=(window.__note = `play starts ${Math.round(window.__movies.play)} ms`) && window.__movies.play >= 0 && window.__movies.play < 300 && document.querySelector('.mv-player video').videoWidth > 0"),
        s("MoviesSeek", "(() => { window.__movies.seek = -1; document.querySelector('.mv-player video').currentTime = 2; })()", "=(window.__note = `seek ${Math.round(window.__movies.seek)} ms`) && window.__movies.seek >= 0 && window.__movies.seek < 100"),
        // a video without subtitles says so in the Subtitles menu
        s("MoviesNoCaptions", "document.querySelector('.mv-player [aria-label=Subtitles]').click()", "=(window.__note = document.querySelector('.mv-player .mv-menu')?.textContent) === 'No captions in this episode'"),
        s("MoviesClose", "document.querySelector('.mv-player .mv-p-top button').click()", "=!document.querySelector('.mv-player') && document.querySelector('.mv-title')"),
        // closed while a seek's bytes are still on their way: the window's
        // player is let go at once (2026-12-12: closed players kept their
        // decoders and sound output running, about 40 MB each)
        s("MoviesCloseMidRead", "(async () => { window.__mvClosed = null; [...document.querySelectorAll('.mv-t-actions button')].find((b) => b.textContent === 'Start over').click(); for (let i = 0; i < 500 && !(document.querySelector('.mv-player video')?.currentTime > 0.1); i++) await new Promise((r) => setTimeout(r, 10)); const v = document.querySelector('.mv-player video'); v.currentTime = 7; window.__mvClosed = v; document.querySelector('.mv-player .mv-p-top button').click(); })()", "=window.__mvClosed && !document.querySelector('.mv-player') && document.querySelector('.mv-title') && !window.__mvClosed.getAttribute('src') && window.__mvClosed.networkState === HTMLMediaElement.NETWORK_EMPTY"),
        s("MoviesSettings", "__w.menu('Movies settings')", "=document.querySelector('.aset[data-app=movies] .aset-head h1')?.textContent === 'Movies settings' && document.querySelectorAll('.aset c-row').length >= 5 && document.querySelector('.aset-head c-button button')?.textContent.trim() === '← Movies'"),
        s("MoviesSettingsBack", "__w.click('.aset-head c-button button')", "=!!document.querySelector('.mv-head')"),
        // Movies never blank (2026-12-11: an empty library stayed blank while
        // the client was out on a sync): TMDB slow then failing changes
        // nothing drawn and says nothing; a library slow to open shows its
        // head and Import at once and says it is waiting; one that does not
        // open says so, with Try again; an empty one offers Import
        s("MoviesTmdbDown", "__w.world({ tmdbDown: true }).then(() => import('./screens/movies/movies.js')).then((m) => { m.forgetSession(); window.__movies = { first: -1, shell: -1, play: -1, seek: -1 }; window.__mvAt = performance.now(); return import('./app.js'); }).then((m) => m.go('movies'))", "=(window.__note = `first paint ${Math.round(window.__movies.first)} ms with TMDB down`) && performance.now() - window.__mvAt > 2500 && document.querySelector('.mv-hero') && document.querySelectorAll('.mv-card').length > 8 && !document.querySelector('.mv-status') && !document.querySelector('.c-toast')"),
        s("MoviesSlowOpen", "__w.world({ tmdbDown: false, moviesOpenMs: 6000 }).then(() => import('./screens/movies/movies.js')).then((m) => { m.forgetSession(); window.__movies = { first: -1, shell: -1, play: -1, seek: -1 }; __w.click('c-header .home'); setTimeout(() => import('./app.js').then((a) => a.go('movies')), 300); })", "=(window.__note = `head drawn in ${Math.round(window.__movies.shell)} ms, the library waited on`) && window.__movies.shell >= 0 && window.__movies.shell < 100 && window.__movies.first < 0 && [...document.querySelectorAll('.mv-head button')].some((b) => b.textContent === 'Import') && document.querySelector('.mv-status')?.textContent === 'Still opening the library…'"),
        s("MoviesSlowOpened", "", "=document.querySelectorAll('.mv-card').length > 8 && !document.querySelector('.mv-status') && window.__movies.first >= 0"),
        s("MoviesOpenFails", "__w.world({ moviesOpenMs: 0, moviesOpenFails: true, moviesEmpty: true }).then(() => import('./screens/movies/movies.js')).then((m) => { m.forgetSession(); __w.click('c-header .home'); setTimeout(() => import('./app.js').then((a) => a.go('movies')), 300); })", "=[...document.querySelectorAll('.mv-head button')].some((b) => b.textContent === 'Import') && document.querySelector('.mv-status span')?.textContent === 'The library did not open: locked' && [...document.querySelectorAll('.mv-status button')].some((b) => b.textContent === 'Try again') && !document.querySelector('.mv-main c-empty')"),
        s("MoviesEmpty", "__w.world({ moviesOpenFails: false }).then(() => __w.click('.mv-status button', 'Try again'))", "=document.querySelector('.mv-main c-empty')?.textContent === 'Nothing here yetImport films and shows.' && [...document.querySelectorAll('.mv-head button')].some((b) => b.textContent === 'Import') && !document.querySelector('.mv-status') && !document.querySelector('.mv-card')"),
        s("MoviesFull", "__w.world({ moviesEmpty: false }).then(() => import('./screens/movies/movies.js')).then((m) => { m.forgetSession(); return import('./app.js'); }).then((a) => a.go('movies'))", "=document.querySelectorAll('.mv-card').length > 8"),
        // an entry that did not come: said, the rest shown, and asked for
        // again by itself until it comes
        s("MoviesUnread", "__w.world({ moviesUnread: 1 }).then(() => import('./screens/movies/movies.js')).then((m) => { m.forgetSession(); __w.click('c-header .home'); setTimeout(() => import('./app.js').then((a) => a.go('movies')), 300); })", "=document.querySelector('.mv-status')?.textContent.startsWith('One entry could not be read yet. The rest of the library is up to date.') && document.querySelectorAll('.mv-card').length > 8"),
        s("MoviesUnreadCame", "__w.world({ moviesUnread: 0 })", "=!document.querySelector('.mv-status') && document.querySelectorAll('.mv-card').length > 8"),
        // Add to Movies (David 2026-12-14): a popup over the library, the
        // library drawn behind it, the header above the veil and working;
        // Esc closes it
        s("MoviesImportOpen", "__w.click('.mv-head button', 'Import')", "=(() => { const p = document.querySelector('.mv-pop'); if (!p || p.querySelector('h2')?.textContent !== 'Add to Movies') return false; const v = document.querySelector('.c-veil').getBoundingClientRect(), h = document.querySelector('c-header').getBoundingClientRect(), r = p.getBoundingClientRect(); const lib = document.querySelector('.mv-main'); return Math.abs(v.top - h.bottom) < 2 && getComputedStyle(lib).visibility === 'visible' && getComputedStyle(lib).filter.includes('blur') && lib.inert && document.elementFromPoint(h.left + h.width / 2, h.top + h.height / 2)?.closest('c-header') && Math.abs((r.left + r.right) / 2 - innerWidth / 2) < 4 && document.querySelector('.mv-drop')?.textContent.includes('Drop films or a show folder') && document.querySelector('.mv-pop .c-popup-foot')?.textContent.includes('Uploads keep going if you close this'); })()"),
        s("MoviesImportEsc", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))", "=!document.querySelector('.mv-pop') && !document.querySelector('.mv-main').inert"),
        s("MoviesImportPicked", "__w.click('.mv-head button', 'Import'); setTimeout(() => __w.click('.mv-drop button', 'Choose files'), 300)", "=document.querySelectorAll('.mv-import li').length === 2 && [...document.querySelectorAll('.mv-pop .c-popup-foot button')].some((b) => b.textContent === 'Add 2 films') && document.querySelector('.mv-import .file')?.textContent === 'Sintel.2010.1080p.mkv · 1.1 GB · Film'"),
        // added, then closed: the upload goes on, its progress on the covers
        s("MoviesImportAdding", "__w.click('.mv-pop .c-popup-foot button', 'Add 2 films')", "=!document.querySelector('.mv-pop') && document.querySelectorAll('.mv-shelf.adding .mv-card.adding .mv-progress i').length === 2"),
        s("MoviesImportProgress", "", "=(() => { const w = [...document.querySelectorAll('.mv-card.adding .mv-progress i')].map((i) => parseFloat(i.style.width)); return w.length === 2 && w.every((x) => x > 10); })()"),
        s("MoviesImportDone", "__w.world({ moviesArrived: true })", "=!document.querySelector('.mv-shelf.adding') && document.querySelectorAll('.mv-card').length > 8"),
        // a title's ribbon over the library: the same veil, below the header
        s("MoviesRibbonVeil", "[...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t')?.textContent === 'Charade').click()", "=(() => { const v = document.querySelector('.mv-ribbon-wrap > .mv-veil')?.getBoundingClientRect(), h = document.querySelector('c-header').getBoundingClientRect(); return v && Math.abs(v.top - h.bottom) < 2 && getComputedStyle(document.querySelector('.mv-main')).visibility === 'visible' && getComputedStyle(document.querySelector('.mv-main')).filter.includes('blur') && document.querySelector('.mv-title'); })()"),
        s("MoviesRibbonEsc", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))", "=!document.querySelector('.mv-title') && !document.querySelector('.mv-main').inert"),
        s("MoviesRibbonFilm", "[...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t')?.textContent === 'Charade').click()", "=document.querySelector('.mv-title .mv-t-copy h2')?.textContent === 'Charade' && document.activeElement?.classList.contains('white') && Math.abs(document.querySelector('.mv-title').getBoundingClientRect().width - 880) < 2"),
        s("MoviesRibbonClosed", "document.querySelector('.mv-t-close').click()", "=!document.querySelector('.mv-title')"),
        // a film removed comes back with Undo, and from Trash in Movies' settings
        s("MoviesRemoved", "[...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t')?.textContent === 'Charade').click(); setTimeout(() => __w.click('.mv-title button', 'Remove from library'), 500)", "=!document.querySelector('.mv-title') && document.querySelectorAll('.mv-card').length > 6 && ![...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t')?.textContent === 'Charade') && [...document.querySelectorAll('.c-toast')].some((t) => t.textContent.includes('Charade moved to Trash') && t.textContent.includes('Undo'))"),
        s("MoviesRemoveUndone", "__w.click('.c-toast:last-child button', 'Undo')", "=Boolean([...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t')?.textContent === 'Charade'))"),
        s("MoviesRemovedAgain", "[...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t')?.textContent === 'Charade').click(); setTimeout(() => __w.click('.mv-title button', 'Remove from library'), 500)", "=!document.querySelector('.mv-title') && document.querySelectorAll('.mv-card').length > 6 && ![...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t')?.textContent === 'Charade')"),
        s("MoviesTrash", "import('./app.js').then((a) => a.go('settings', { tab: 'movies' }))", "=[...document.querySelectorAll('.movies-trash c-row')].length === 1 && [...document.querySelectorAll('.movies-trash c-row')][0].textContent.includes('Charade (1963)') && [...document.querySelectorAll('.movies-trash c-row')][0].textContent.includes('Removed') && [...document.querySelectorAll('.movies-trash c-row')][0].scrollWidth <= [...document.querySelectorAll('.movies-trash c-row')][0].clientWidth"),
        s("MoviesTrashRestored", "__w.click('.movies-trash c-button button', 'Restore')", "=[...document.querySelectorAll('.movies-trash c-row')].length === 1 && [...document.querySelectorAll('.movies-trash c-row')][0].textContent.includes('Trash is empty')"),
        s("MoviesRestored", "import('./app.js').then((a) => a.go('movies'))", "=Boolean([...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t')?.textContent === 'Charade'))"),
        // The player, on a film as films come (WALK_MOVIE, Matroska with
        // AC-3, chapters and subtitles), rewrapped by ffmpeg here as the app
        // does it: what is here ahead shows on the bar, the controls and the
        // cursor go while it plays and come back, a click pauses and a
        // double click is the whole screen, paused shows a play button and
        // the controls, a pause holds, the sound mutes and keeps its level,
        // no TV shows nothing, subtitles show and leave the sound alone, and
        // where it stopped comes back as Continue watching and Resume
        s("PlayerOpen", r#"(() => { const q = (x) => document.querySelector(x); if (!window.__append) { window.__append = SourceBuffer.prototype.appendBuffer; SourceBuffer.prototype.appendBuffer = function (d) { window.__sb = this; window.__piece = d; return window.__append.call(this, d); }; } window.__mv = { p: () => q('.mv-player'), v: () => q('.mv-player video'), b: (l) => q(`.mv-player [aria-label="${l}"]`), card: (sel) => q(`${sel} .mv-card[data-id="00000000000000000000000000000009"]`) }; window.__movies.play = -1; __mv.card('.mv-shelf').click(); setTimeout(() => { [...document.querySelectorAll('.mv-t-actions button')].find((b) => b.textContent === 'Play').click(); const t0 = performance.now(), log = window.__mvOpenLog = []; const look = () => { const v = __mv.v(); if (!v || log.length >= 40 || window.__movies.play >= 0) return; const b = v.buffered, r = []; for (let i = 0; i < b.length; i++) r.push(`${b.start(i).toFixed(3)}-${b.end(i).toFixed(1)}`); log.push(`${Math.round(performance.now() - t0)}:r${v.readyState}n${v.networkState}${v.paused ? 'p' : ''}${v.seeking ? 's' : ''}@${v.currentTime.toFixed(3)}[${r.join(',')}]f${v.getVideoPlaybackQuality?.().totalVideoFrames}v${v.webkitVideoDecodedByteCount}a${v.webkitAudioDecodedByteCount}`); setTimeout(look, 500); }; look(); }, 800); })()"#,
            r#"=(window.__note = `film starts ${Math.round(window.__movies.play)} ms (${JSON.stringify(window.__movies.stages ?? {})}), ${__mv.v()?.videoWidth}x${__mv.v()?.videoHeight} ${document.querySelector('.mv-player .mv-note')?.textContent ?? ''}${window.__movies.play < 0 || window.__movies.play > 1000 ? ' waited: ' + (window.__mvOpenLog ?? []).join(' ') : ''}`) && __mv.v()?.currentTime > 2 && !__mv.v().paused && __mv.v().videoWidth > 0 && __mv.b('Play on a TV').hidden && !document.querySelector('.mv-player .mv-note').textContent"#),
        s("PlayerBuffered", "", r#"=(() => { const w = (c) => parseFloat(document.querySelector(`.mv-bar .${c}`).style.width); window.__note = `played ${w('played').toFixed(1)}%, here ${w('buffered').toFixed(1)}%`; return w('buffered') > w('played') + 0.3; })()"#),
        // the bar at the top holds the way out, at the right, and no name: the film's is on its own pages
        s("PlayerBarHasNoName", "", r#"=(() => { const bar = document.querySelector('.mv-player .mv-p-top'), close = bar?.querySelector('button'), p = __mv.p().getBoundingClientRect(), c = close?.getBoundingClientRect(); window.__note = `bar says "${bar?.textContent.trim()}", button ${close?.getAttribute('aria-label')} at ${Math.round(c?.left ?? -1)} of ${Math.round(p.width)}`; return !!bar && bar.textContent.trim() === '' && close?.getAttribute('aria-label') === 'Close' && !bar.querySelector('b') && !!c && c.left > p.width / 2 && p.right - c.right < 60; })()"#),
        s("PlayerIdle", "", r#"=__mv.p().classList.contains('idle') && getComputedStyle(document.querySelector('.mv-controls')).opacity === '0' && getComputedStyle(__mv.p()).cursor === 'none' && !__mv.v().paused"#),
        s("PlayerWake", r#"window.__slept = false; (async () => { while (!__mv.p().classList.contains('idle')) await new Promise((r) => setTimeout(r, 50)); window.__slept = true; __mv.p().dispatchEvent(new PointerEvent('pointermove', { bubbles: true, clientX: 400, clientY: 300 })); })()"#,
            r#"=window.__slept && !__mv.p().classList.contains('idle') && getComputedStyle(document.querySelector('.mv-controls')).opacity === '1'"#),
        s("PlayerClickPause", r#"(() => { window.__mvAt = performance.now(); __mv.v().click(); })()"#,
            r#"=performance.now() - window.__mvAt > 3600 && __mv.v().paused && __mv.p().classList.contains('paused') && !__mv.p().classList.contains('idle') && getComputedStyle(document.querySelector('.mv-big')).display !== 'none' && getComputedStyle(document.querySelector('.mv-controls')).opacity === '1' && __mv.b('Play').querySelector('.i-play')"#),
        // a play from elsewhere (a player readied ahead starting, a stream
        // begun again) does not undo the person's pause
        s("PlayerPauseHolds", r#"(() => { window.__mvT = __mv.v().currentTime; __mv.v().play().catch(() => {}); })()"#,
            r#"=__mv.v().paused && Math.abs(__mv.v().currentTime - window.__mvT) < 0.3 && __mv.p().classList.contains('paused')"#),
        s("PlayerClickPlay", "document.querySelector('.mv-big').click()", r#"=!__mv.v().paused && !__mv.p().classList.contains('paused') && getComputedStyle(document.querySelector('.mv-big')).display === 'none'"#),
        // Space pauses whatever control was last used, never presses it again
        s("PlayerSpaceOnButton", r#"(() => { const b = __mv.b('On 10 seconds'); b.focus(); window.__mvT = __mv.v().currentTime; b.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true, cancelable: true })); })()"#,
            r#"=__mv.v().paused && Math.abs(__mv.v().currentTime - window.__mvT) < 3"#),
        s("PlayerSpacePlays", r#"__mv.b('On 10 seconds').dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true, cancelable: true }))"#, "=!__mv.v().paused"),
        // the bar dragged across the film and back, sixty moves a moment
        // apart: one seek at a time is made, the last where the bar was let
        // go, and the page keeps answering (seeks on the heels of seeks hung
        // the window's player now and then, GStreamer 1.24, 2026-12-17)
        s("PlayerScrub", r#"(async () => { const v = __mv.v(), bar = document.querySelector('.mv-player .mv-seek'), pause = (ms) => new Promise((r) => setTimeout(r, ms)); window.__mvBack = v.currentTime; window.__scrub = { moves: 0, overlaps: 0, open: false, seeks: 0, at: [] }; const sk = () => { if (window.__scrub.open) window.__scrub.overlaps++; window.__scrub.open = true; window.__scrub.seeks++; window.__scrub.at.push(Math.round(v.currentTime)); }, sd = () => { window.__scrub.open = false; window.__scrub.landed = performance.now(); }; v.addEventListener('seeking', sk); v.addEventListener('seeked', sd); for (let i = 0; i < 60; i++) { const f = i < 30 ? i / 30 : (60 - i) / 30; bar.value = String(Math.round(20 + f * (v.duration - 40))); bar.dispatchEvent(new Event('input', { bubbles: true })); window.__scrub.moves = i + 1; await pause(15 + (i * 7) % 30); } bar.value = String(Math.round(window.__mvBack)); bar.dispatchEvent(new Event('input', { bubbles: true })); await pause(3000); v.removeEventListener('seeking', sk); v.removeEventListener('seeked', sd); window.__scrub.done = true; })()"#,
            r#"=(window.__note = `${window.__scrub?.moves} moves, ${window.__scrub?.overlaps} seeks on seeks (${window.__scrub?.seeks} made: ${window.__scrub?.at?.slice(-4).join(' ')}; still seeking ${__mv.v().seeking}, ready ${__mv.v().readyState}), at ${__mv.v().currentTime.toFixed(1)} of ${window.__mvBack?.toFixed(1)}; ${(window.__movies.trace ?? []).slice(-30).join(' | ')}`) && window.__scrub?.done && window.__scrub.overlaps === 0 && Math.abs(__mv.v().currentTime - window.__mvBack) < 6 && !__mv.v().paused"#),
        s("PlayerSeekPause", r#"(() => { const v = __mv.v(); window.__movies.seek = -1; window.__mvLen = v.duration; window.__mvTo = Math.min(v.duration - 30, v.currentTime + 70); v.currentTime = window.__mvTo; setTimeout(() => v.click(), 30); window.__mvAt = performance.now(); })()"#,
            r#"=(window.__note = `seek past what is here ${Math.round(window.__movies.seek)} ms, landed at ${__mv.v().currentTime.toFixed(1)} of ${__mv.v().duration.toFixed(1)}; ${(window.__movies.trace ?? []).slice(-20).join(' | ')}`) && performance.now() - window.__mvAt > 4000 && Math.abs(__mv.v().currentTime - window.__mvTo) < 1 && Math.abs(__mv.v().duration - window.__mvLen) < 1 && window.__movies.seek >= 0 && window.__movies.seek < 5000 && __mv.v().paused && !__mv.v().seeking && __mv.v().readyState >= 2"#),
        s("PlayerSeekPlay", "document.querySelector('.mv-big').click()", "=!__mv.v().paused && __mv.v().readyState >= 3"),
        // played on for eight seconds with the next pieces here: it never
        // waits for data, and the picture keeps its clock
        s("PlayerSmooth", r#"(() => { const v = __mv.v(); window.__mvSmooth = { at: v.currentTime, t: performance.now(), waiting: window.__mvStats.waiting }; })()"#,
            r#"=(() => { const v = __mv.v(), s = window.__mvSmooth, q = v.getVideoPlaybackQuality?.(); const ran = (performance.now() - s.t) / 1000, went = v.currentTime - s.at; window.__note = `${went.toFixed(2)} s played in ${ran.toFixed(2)} s, ${window.__mvStats.waiting - s.waiting} waits, frames ${q?.totalVideoFrames} dropped ${q?.droppedVideoFrames}`; return ran > 8 && went > ran - 1 && window.__mvStats.waiting === s.waiting; })()"#),
        // a seek on the bar past what is here (the middle of the longest
        // stretch not here), the pieces coming as from a box over a home's
        // Wi-Fi: it lands where asked, and the first picture there and one a
        // second and a half on are the film's own frames (PSNR against
        // ffmpeg's whole decode of them). Each stage is timed and said, and
        // the note never throws: a target that could not be found and a
        // check that threw once read as a bare "did not hold" (#319). A
        // fast runner may have the whole film here by then (CI: 56 of 60
        // scrub seeks landed at once, then 0.0-180.0 here): a stretch is
        // let go, as a window short of memory does, and the seek goes there.
        // The note says which frame matched best: the window shows the
        // frame two before the one at the time it reports (83 ms; the
        // rewrap's fragments are timed from their first picture, not their
        // first decoding), so the best of the frames around it is judged.
        // A window with its compositor gives a paused film's new picture up
        // to 0.3 s after it says the seek has landed (450 paused seeks,
        // three windows at once, none without one): read once it is given,
        // three seconds at most, and judged the same
        s("PlayerSeekClean", r#"(async () => { const v = __mv.v(), pause = (ms) => new Promise((r) => setTimeout(r, ms)), c = window.__mvClean = { stage: 'start', from: v.currentTime, t0: performance.now(), ms: {} }; const mark = (stage) => { c.stage = stage; c.ms[stage] = Math.round(performance.now() - c.t0); }; try { const len = v.duration; let spans = [[10, len - 30]]; for (let i = 0; i < v.buffered.length; i++) { const [a, b] = [v.buffered.start(i) - 5, v.buffered.end(i) + 5]; spans = spans.flatMap(([x, y]) => [[x, Math.min(y, a)], [Math.max(x, b), y]]).filter(([x, y]) => y - x > 1); } let span = spans.sort((p, q) => (q[1] - q[0]) - (p[1] - p[0]))[0]; if (!span && window.__sb && !window.__sb.updating) { const cut = c.from < len / 2 ? [len / 2, len - 10] : [10, len / 2]; c.evicted = cut.map((x) => x.toFixed(1)).join('-'); window.__sb.remove(cut[0], cut[1]); await new Promise((r) => window.__sb.addEventListener('updateend', r, { once: true })); span = [cut[0] + 5, cut[1] - 5]; } if (!span) { const r = []; for (let i = 0; i < v.buffered.length; i++) r.push(`${v.buffered.start(i).toFixed(1)}-${v.buffered.end(i).toFixed(1)}`); throw new Error(`no place past what is here (length ${len}, here ${r.join(',')}, ready ${v.readyState}, network ${v.networkState}, players ${document.querySelectorAll('video').length})`); } c.to = (span[0] + span[1]) / 2; const grab = async (k) => { const w = v.videoWidth, h = v.videoHeight, cv = document.createElement('canvas'); cv.width = w; cv.height = h; const g = cv.getContext('2d'); mark(`${k} drawing`); g.drawImage(v, 0, 0, w, h); for (const t0 = performance.now(); !g.getImageData(w >> 1, h >> 1, 1, 1).data[3] && performance.now() - t0 < 3000; ) { await pause(20); g.drawImage(v, 0, 0, w, h); } mark(`${k} drawn`); const d = g.getImageData(0, 0, w, h).data, y = new Uint8Array(w * h); mark(`${k} read`); for (let i = 0; i < w * h; i++) y[i] = Math.round(0.299 * d[4 * i] + 0.587 * d[4 * i + 1] + 0.114 * d[4 * i + 2]); let s = ''; for (let i = 0; i < y.length; i += 8192) s += String.fromCharCode(...y.subarray(i, i + 8192)); const at = v.currentTime; mark(`${k} asking`); return { at, ...(await window.__TAURI__.core.invoke('movies', { action: { space: null, do: 'walkFrame', gray: btoa(s), width: w, height: h, at } })) }; }; await __w.world({ boxLink: true }); mark('seek'); c.ev = []; const evs = ['seeking', 'seeked', 'timeupdate', 'waiting', 'playing', 'pause', 'play', 'canplay']; const on = (e) => { if (c.ev.length < 40) c.ev.push(`${Math.round(performance.now() - c.t0)}${e.type[0]}${e.type[1]}${v.currentTime.toFixed(2)}`); }; evs.forEach((e) => v.addEventListener(e, on)); setTimeout(() => evs.forEach((e) => v.removeEventListener(e, on)), 6000); const bar = document.querySelector('.mv-player .mv-seek'); __mv.b('Pause').click(); bar.value = String(Math.round(c.to)); bar.dispatchEvent(new Event('input', { bubbles: true })); while (v.seeking || v.readyState < 2 || Math.abs(v.currentTime - c.to) > 15) await pause(50); mark('landed'); c.land = { now: v.currentTime }; await pause(300); c.first = await grab('first'); mark('first'); __mv.b('Play').click(); await pause(1500); __mv.b('Pause').click(); await pause(300); c.later = await grab('later'); mark('later'); await __w.world({ boxLink: false }); __mv.b('Play').click(); mark('done'); } catch (e) { c.stage = `threw at ${c.stage}: ${e}`; __w.world({ boxLink: false }); } })()"#,
            r#"=(() => { const c = window.__mvClean, f = (r) => r ? `${r.psnr.toFixed(1)} dB at ${r.at.toFixed(2)}, best ${r.frame} frames off (${r.tried})` : 'none'; window.__note = c && `${c.evicted ? `all of it here, ${c.evicted} let go; ` : ''}${c.stage} (${Object.entries(c.ms).map(([k, x]) => k + ' ' + x).join(', ')}): from ${c.from?.toFixed(1)} to ${c.to?.toFixed(1)}, landed at ${c.land?.now?.toFixed(2)}, events ${(c.ev ?? []).join(' ')}, first picture ${f(c.first)}, 1.5 s on ${f(c.later)}`; return c?.stage === 'done' && c.first.psnr >= 30 && c.later.psnr >= 30 && !__mv.v().paused; })()"#),
        // jumps timed from the key or the bar to the new picture (the frame the window draws after it landed), five
        // of each, all said; judged are the ones the page holds to: a far jump after the pointer rested, 300 ms, and
        // a jump back inside what is loaded, 150 (the goals are 100 and 300; a far jump the pointer did not rest
        // for pays the conversion's start, and is said)
        s("PlayerJumpTimes", r#"(async () => { try { await __w.world({ moviesRtt: Number(new URLSearchParams(location.search).get('rtt') || window.__rtt || 0) }); const v = __mv.v(), p = __mv.p(), bar = document.querySelector('.mv-player .mv-seek'), pause = (ms) => new Promise((r) => setTimeout(r, ms));
            if (v.paused) { __mv.b('Play').click(); await pause(500); }
            const key = (k) => p.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true }));
            const jump = (act, target) => new Promise((done) => { const t0 = performance.now(); act(); const tick = () => { if (!v.seeking && v.readyState >= 2 && Math.abs(v.currentTime - target) < 2.5) requestAnimationFrame(() => done(performance.now() - t0)); else if (performance.now() - t0 > 6000) done(6000); else requestAnimationFrame(tick); }; requestAnimationFrame(tick); });
            const med = (a) => [...a].sort((x, y) => x - y)[a.length >> 1];
            const out = {};
            const bars = (to) => () => { bar.value = String(Math.round(to)); bar.dispatchEvent(new Event('input', { bubbles: true })); };
            const log = (name, ms, to) => (window.__jumpLog ??= []).push(`${name}: ${ms} (to ${to.toFixed(1)}, at ${v.currentTime.toFixed(1)})${name === 'far forward' ? (window.__farStages = JSON.stringify(window.__movies.stages ?? {}), '') : ''}${ms > 1500 ? ' ' + (window.__movies.trace ?? []).slice(-16).join(' | ') : ''}`);
            // three rounds, each from a place of its own that nothing has loaded: on to it
            // (not timed), then a key ten seconds on and back (inside what is loaded), the bar
            // far on (past it), and the bar back to the place it was (what was played)
            const times = { 'near forward': [], 'near back': [], 'far forward': [], 'far after resting': [], 'far back': [] };
            // (the film is three minutes: a third round has no place of its own left to go far to)
            for (const [origin, away] of [[10, 130], [50, 165], [90, null]]) {
              await jump(bars(origin), origin); await pause(1800);
              const o = v.currentTime;
              let to = o + 10; let ms = Math.round(await jump(() => key('ArrowRight'), to)); times['near forward'].push(ms); log('near forward', ms, to);
              await pause(700); to = v.currentTime - 10; ms = Math.round(await jump(() => key('ArrowLeft'), to)); times['near back'].push(ms); log('near back', ms, to);
              if (away === null) continue;
              // the pointer rests on the bar where it will click: the stream is begun ahead
              const rest = (to) => { const r = bar.getBoundingClientRect(); bar.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, clientX: r.left + (to / v.duration) * r.width, clientY: r.top + 4 })); };
              await pause(700); to = away; ms = Math.round(await jump(bars(to), to)); times['far forward'].push(ms); log('far forward', ms, to);
              await pause(1200); const o2 = v.currentTime, w2 = Math.max(5, o2 - 40); rest(w2); await pause(1200); ms = Math.round(await jump(bars(w2), w2)); times['far after resting'].push(ms); log('far after resting', ms, w2);
              await pause(1200); to = o; ms = Math.round(await jump(bars(o), o)); times['far back'].push(ms); log('far back', ms, to);
            }
            for (const [k, t] of Object.entries(times)) out[k] = { times: t, median: med(t) };
            window.__jumps = out; } catch (e) { window.__jumpErr = String(e); } })()"#,
            r#"=(() => { const j = window.__jumps; window.__note = (window.__jumpErr ?? '') + (window.__jumpLog ?? []).join(' | '); if (!j) return false; window.__note = Object.entries(j).map(([k, x]) => `${k} ${x.median} ms (${x.times.join(' ')})`).join('; ') + `; far forward spent (ms from the ask): ${window.__farStages}`; return j['far after resting'].median <= 300 && j['near back'].median <= 150; })()"#),
        s("PlayerDoubleClick", r#"(() => { const p = __mv.p(), v = __mv.v(); window.__fs = 0; p.requestFullscreen = () => { window.__fs++; return Promise.resolve(); }; window.__mvWas = v.paused; v.click(); v.click(); v.dispatchEvent(new MouseEvent('dblclick', { bubbles: true })); })()"#,
            "=window.__fs === 1 && __mv.v().paused === window.__mvWas"),
        s("PlayerMute", "__mv.b('Mute').click()", "=__mv.v().muted && document.querySelector('.mv-sound .i-mute') && __mv.b('Sound on')"),
        s("PlayerVolume", r#"(() => { const r = document.querySelector('.mv-volume'); r.value = '0.4'; r.dispatchEvent(new Event('input', { bubbles: true })); r.dispatchEvent(new Event('change', { bubbles: true })); })()"#,
            r#"=!__mv.v().muted && Math.abs(__mv.v().volume - 0.4) < 0.01 && document.querySelector('.mv-sound .i-sound') && __mv.b('Mute')"#),
        // the film's own subtitles: a menu of its languages (no other
        // button), one chosen shows on the picture, and the sound goes on
        s("PlayerSubtitles", r#"(async () => { const v = __mv.v(); window.__mvSound = [v.muted, v.volume, v.webkitAudioDecodedByteCount ?? -1]; window.__mvCue = null; __mv.b('Subtitles').click(); await new Promise((r) => setTimeout(r, 300)); const items = [...document.querySelectorAll('.mv-menu .item')]; window.__mvItems = items.map((i) => i.textContent).join(', '); items.find((i) => i.textContent === 'English').click(); const ask = (a) => window.__TAURI__.core.invoke('movies', { action: { space: null, ...a } }); const t = await ask({ do: 'title', id: '00000000000000000000000000000009' }); const n = t.videos[0].subs.indexOf('eng'); const r = await ask({ do: 'subtitle', video: t.videos[0].id, n }); const at = v.currentTime; const cue = r.vtt.split('\n\n').map((b) => b.split('\n')).filter((l) => l[0].includes('-->')).map((l) => ({ from: l[0].split(' --> ')[0].split(':').reduce((a, x) => a * 60 + Number(x), 0), text: l[1] })).find((c) => c.from > at + 4); __mv.b('Pause').click(); v.currentTime = cue.from + 0.3; window.__mvCue = cue.text; })().catch((e) => window.__errors.push('walk: ' + e))"#,
            r#"=(window.__note = `menu ${window.__mvItems}; shows ${document.querySelector('.mv-subs')?.textContent} at ${__mv.v().currentTime.toFixed(2)}, wants ${window.__mvCue}; sound decoded ${window.__mvSound?.[2]} then ${__mv.v().webkitAudioDecodedByteCount}`) && window.__mvCue && document.querySelector('.mv-subs')?.textContent === window.__mvCue && __mv.v().muted === window.__mvSound[0] && __mv.v().volume === window.__mvSound[1] && ![...document.querySelectorAll('.mv-player button')].some((b) => b.textContent === 'Aa') && __mv.b('Subtitles').ariaPressed === 'true'"#),
        s("PlayerSubtitleSize", r#"(() => { __mv.b('Subtitles').click(); setTimeout(() => document.querySelector('.mv-menu .sizes [aria-label=large]').click(), 300); })()"#,
            r#"=__mv.p().dataset.subs === 'large' && parseFloat(getComputedStyle(document.querySelector('.mv-subs span') || document.body).fontSize) > 30"#),
        // played on with them: the picture goes on, the sound as it was
        s("PlayerSubtitlesPlay", "document.querySelector('.mv-menu') && __mv.b('Subtitles').click(); __mv.b('Play').click()",
            r#"=!__mv.v().paused && __mv.v().muted === window.__mvSound[0] && __mv.v().volume === window.__mvSound[1]"#),
        // what the file holds and this cannot read is in the menu, said, and not a choice
        s("PlayerCaptionsUnread", r#"(async () => { __mv.b('Subtitles').click(); await new Promise((r) => setTimeout(r, 300)); const u = document.querySelector('.mv-menu .item.unread'); window.__mvUnread = [u?.textContent, u?.getAttribute('aria-disabled'), document.querySelector('.mv-menu .item[aria-checked=true]')?.textContent]; u?.click(); await new Promise((r) => setTimeout(r, 200)); window.__mvUnread.push(!!document.querySelector('.mv-menu'), document.querySelector('.mv-menu .item[aria-checked=true]')?.textContent); __mv.b('Subtitles').click(); })()"#,
            r#"=(window.__note = `unread ${JSON.stringify(window.__mvUnread)}`) && /French.*bzip2 compression/.test(window.__mvUnread?.[0] ?? '') && window.__mvUnread[1] === 'true' && window.__mvUnread[2] === 'English' && window.__mvUnread[3] === true && window.__mvUnread[4] === 'English' && !document.querySelector('.mv-menu')"#),
        // a jump while it plays: the line of where it lands, soon after
        s("PlayerCaptionsJump", r#"(() => { window.__capAt = performance.now(); __mv.v().currentTime = 100.4; })()"#,
            r#"=(() => { const v = __mv.v(), want = (t) => { const n = Math.floor(t / 2); return n >= 1 && n <= 89 && t - 2 * n < 1.8 ? `eng line ${n}` : ''; }; const got = document.querySelector('.mv-subs')?.textContent ?? ''; window.__note = `at ${v.currentTime.toFixed(2)} shows "${got}"`; return performance.now() - window.__capAt > 1200 && v.currentTime > 100 && v.currentTime < 108 && got !== '' && [0, 0.3, 0.5].some((d) => got === want(v.currentTime - d)); })()"#),
        // a subtitle read that answers slowly never holds the player: the controls
        // answer at once, and the lines come when it does
        s("PlayerCaptionsSlow", r#"(async () => { await __w.world({ subtitleLag: 3000 }); window.__capSlow = { t0: performance.now() }; __mv.b('Subtitles').click(); await new Promise((r) => setTimeout(r, 300)); [...document.querySelectorAll('.mv-menu .item')].find((i) => i.textContent === 'German').click(); const t = performance.now(); __mv.b('Pause').click(); window.__capSlow.paused = await new Promise((r) => { const tick = () => (__mv.v().paused ? r(performance.now() - t) : performance.now() - t > 1500 ? r(-1) : requestAnimationFrame(tick)); tick(); }); __mv.b('Play').click(); window.__capSlow.at = performance.now(); })()"#,
            r#"=(window.__note = `pause answered in ${Math.round(window.__capSlow?.paused)} ms; shows "${document.querySelector('.mv-subs')?.textContent}" ${Math.round(performance.now() - (window.__capSlow?.at ?? 0))} ms after`) && window.__capSlow?.paused >= 0 && window.__capSlow.paused < 400 && /^ger line/.test(document.querySelector('.mv-subs')?.textContent ?? '')"#),
        // refused (storage busy): said plainly in the player, playback goes on
        // untouched, and the next choice reads again
        s("PlayerCaptionsRefused", r#"(async () => { await __w.world({ subtitleLag: 0, subtitleRefused: true }); __mv.b('Subtitles').click(); await new Promise((r) => setTimeout(r, 300)); [...document.querySelectorAll('.mv-menu .item')].find((i) => i.textContent === 'English').click(); await new Promise((r) => setTimeout(r, 600)); window.__capRefused = { said: document.querySelector('.mv-note')?.textContent, playing: !__mv.v().paused && !__mv.v().error, line: document.querySelector('.mv-subs')?.textContent }; await __w.world({ subtitleRefused: false }); __mv.b('Subtitles').click(); await new Promise((r) => setTimeout(r, 300)); [...document.querySelectorAll('.mv-menu .item')].find((i) => i.textContent === 'English').click(); })()"#,
            r#"=(window.__note = `refused: ${JSON.stringify(window.__capRefused)}; then "${document.querySelector('.mv-subs')?.textContent}"`) && /could not be loaded/.test(window.__capRefused?.said ?? '') && window.__capRefused.playing && window.__capRefused.line === '' && /^eng line/.test(document.querySelector('.mv-subs')?.textContent ?? '') && !document.querySelector('.mv-menu')"#),
        // a seek past what is here, its stream begun while a piece is still
        // being appended (a 1080p film's pieces append slowly): it lands and
        // plays. The stream's start is held until a long append is under
        // way; its abort's end was taken for the end of its removal, and the
        // offset set mid-removal threw, so the seek never landed (2026-12-17).
        // The stream playing goes on appending until the new one answers, so
        // the long append is made the moment the buffer is free
        s("PlayerSeekWhileAppending", r#"(async () => { const v = __mv.v(), sb = window.__sb, pause = (ms) => new Promise((r) => setTimeout(r, ms)); window.__mvTo = null; await __w.world({ convertHold: true }); window.__mvTo = Math.min(v.duration - 20, v.currentTime + 70); v.currentTime = window.__mvTo; await pause(300); while (sb.updating) await pause(1); const times = Math.max(2, Math.min(60, Math.floor(24e6 / window.__piece.byteLength))), big = new Uint8Array(window.__piece.byteLength * times); for (let i = 0; i < times; i++) big.set(new Uint8Array(window.__piece), i * window.__piece.byteLength); window.__append.call(sb, big); window.__mvLong = sb.updating; await __w.world({ convertHold: false }); window.__mvAt = performance.now(); })().catch((e) => { __w.world({ convertHold: false }); window.__errors.push('walk: ' + e); })"#,
            r#"=(window.__note = `long append ${window.__mvLong}, at ${__mv.v().currentTime.toFixed(1)} of ${window.__mvTo?.toFixed(1)}, ready ${__mv.v().readyState}`) && window.__mvLong && performance.now() - window.__mvAt > 1500 && __mv.v().currentTime > window.__mvTo && __mv.v().currentTime < window.__mvTo + 10 && !__mv.v().paused && __mv.v().readyState >= 3"#),
        // a seek to where nothing is here, then back into what is here before its
        // stream has begun (the bar dragged on and back): the stream asked
        // for first never takes away the place the player went back to, and
        // it plays on without waiting. It cleared it, and a seek there
        // waited for good (PlayerScrub, "still seeking", 2026-12-21)
        s("PlayerSeekBackWhileStarting", r#"(async () => { const v = __mv.v(), pause = (ms) => new Promise((r) => setTimeout(r, ms)); window.__mvAt = 0; window.__mvBack = v.currentTime; await __w.world({ convertHold: true }); const b = v.buffered, gaps = []; let from = 0; for (let i = 0; i < b.length; i++) { gaps.push([from, b.start(i)]); from = b.end(i); } gaps.push([from, v.duration]); const g = gaps.sort((x, y) => (y[1] - y[0]) - (x[1] - x[0]))[0]; window.__mvAway = (g[0] + g[1]) / 2; v.currentTime = window.__mvAway; await pause(300); v.currentTime = window.__mvBack; await pause(700); window.__mvWaits = window.__mvStats.waiting; await __w.world({ convertHold: false }); window.__mvAt = performance.now(); })().catch((e) => { __w.world({ convertHold: false }); window.__errors.push('walk: ' + e); })"#,
            r#"=(window.__note = `away to ${window.__mvAway?.toFixed(1)} and back: at ${__mv.v().currentTime.toFixed(1)} of ${window.__mvBack?.toFixed(1)}, seeking ${__mv.v().seeking}, ready ${__mv.v().readyState}, ${window.__mvStats.waiting - window.__mvWaits} waits; ${(window.__movies.trace ?? []).slice(-12).join(' | ')}`) && window.__mvAt && window.__mvStats.waiting === window.__mvWaits && performance.now() - window.__mvAt > 3000 && !__mv.v().seeking && __mv.v().currentTime > window.__mvBack && __mv.v().currentTime < window.__mvBack + 10 && !__mv.v().paused && __mv.v().readyState >= 3"#),
        // forty seconds in, then closed: the title behind says where it
        // stopped, and Continue watching has it at once, without leaving
        s("PlayerStop", r#"(() => { document.querySelector('.mv-menu') && __mv.b('Subtitles').click(); __mv.v().currentTime = 40; window.__mvAt = performance.now(); })()"#,
            r#"=(window.__note = `at ${__mv.v().currentTime.toFixed(1)}, ${__mv.v().paused ? 'paused' : 'playing'}, ready ${__mv.v().readyState}, length ${__mv.v().duration?.toFixed(1)} of ${window.__mvLen?.toFixed(1)}`) && performance.now() - window.__mvAt > 2000 && __mv.v().currentTime > 41 && __mv.v().currentTime < 45 && !__mv.v().paused && Math.abs(__mv.v().duration - window.__mvLen) < 1"#),
        s("PlayerClosedRibbon", "document.querySelector('.mv-player .mv-p-top button').click()",
            r#"=(window.__note = document.querySelector('.mv-t-actions .mv-btn.white')?.textContent) && !document.querySelector('.mv-player') && /^Resume at 0:4\d$/.test(document.querySelector('.mv-t-actions .mv-btn.white')?.textContent) && [...document.querySelectorAll('.mv-t-actions button')].some((b) => b.textContent === 'Start over') && document.querySelector('.mv-title .mv-progress')"#),
        s("PlayerContinueRow", "document.querySelector('.mv-t-close').click()",
            r#"=!document.querySelector('.mv-title') && [...document.querySelectorAll('.mv-shelf')].find((x) => x.querySelector('h2')?.textContent === 'Continue watching')?.querySelector('.mv-card[data-id="00000000000000000000000000000009"] .mv-progress')"#),
        // resumed from the title, with a TV now on the network; the sound as left
        s("PlayerResume", r#"__w.world({ tv: true }).then(() => { [...document.querySelectorAll('.mv-shelf')].find((x) => x.querySelector('h2')?.textContent === 'Continue watching').querySelector('.mv-card[data-id="00000000000000000000000000000009"]').click(); setTimeout(() => document.querySelector('.mv-t-actions .mv-btn.white').click(), 800); })"#,
            r#"=!__mv.v().paused && __mv.v().currentTime >= 39 && Math.abs(__mv.v().volume - 0.4) < 0.01 && !__mv.b('Play on a TV').hidden"#),
        // the choice stays chosen: English was the last, and the film opened
        // again has English on, with no one asking
        s("PlayerCaptionsRemembered", "",
            r#"=(window.__note = `opened again, shows "${document.querySelector('.mv-subs')?.textContent}", button ${__mv.b('Subtitles').ariaPressed}`) && __mv.b('Subtitles').ariaPressed === 'true' && /^eng line/.test(document.querySelector('.mv-subs')?.textContent ?? '')"#),
        // the controls are one set of icons: no text button, each named for those who hear it
        s("PlayerIconButtons", "", r#"=(() => { const bs = [...document.querySelectorAll('.mv-player .mv-c-row button, .mv-player .mv-p-top button')]; window.__note = bs.map((b) => `${b.getAttribute('aria-label')}${b.querySelector('.icon') ? '' : ' (no icon)'}${b.textContent.trim() ? ` "${b.textContent.trim()}"` : ''}`).join(', '); return bs.length >= 8 && bs.every((b) => b.querySelector('.icon') && b.textContent.trim() === '' && b.getAttribute('aria-label')) && ['Back 10 seconds', 'On 10 seconds', 'Subtitles', 'Speed', 'Whole screen', 'Close'].every((n) => bs.some((b) => b.getAttribute('aria-label') === n)); })()"#),
        // the keys of the players people know: j and l ten seconds, 0 to 9 a tenth of the film each,
        // < and > the speed, the arrows up and down the sound, c the captions, and the comma and the
        // full stop a frame at a time while it is paused
        s("PlayerKeys", r#"(async () => { try { const p = __mv.p(), v = __mv.v(), wait = (ms) => new Promise((r) => setTimeout(r, ms)), key = (k) => p.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true })), cc = () => __mv.b('Subtitles').ariaPressed; const r = {};
            if (v.paused) { __mv.b('Play').click(); await wait(400); }
            let t = v.currentTime; key('l'); await wait(1000); r.l = v.currentTime - t;
            t = v.currentTime; key('j'); await wait(1000); r.j = v.currentTime - t;
            key('5'); await wait(1500); r.five = v.currentTime / v.duration;
            key('2'); await wait(1500); r.two = v.currentTime / v.duration;
            const vol = v.volume; key('ArrowUp'); r.up = v.volume - vol; key('ArrowDown'); r.down = v.volume - vol;
            key('>'); r.fast = v.playbackRate; key('<'); r.slow = v.playbackRate;
            const on = cc(); key('c'); await wait(300); r.off = cc(); key('c'); await wait(300); r.on = cc(); r.was = on;
            key(' '); await wait(500); t = v.currentTime; key('.'); await wait(400); r.frame = v.currentTime - t; t = v.currentTime; key(','); await wait(400); r.frameBack = v.currentTime - t;
            key(' '); await wait(300); window.__keys = r; } catch (e) { window.__keys = { error: String(e) }; } })()"#,
            r#"=(() => { const r = window.__keys; if (!r) return false; window.__note = JSON.stringify(r); return !r.error && r.l > 8.5 && r.l < 12 && r.j < -7.5 && r.j > -11.5 && Math.abs(r.five - 0.5) < 0.04 && Math.abs(r.two - 0.2) < 0.04 && Math.abs(r.up - 0.05) < 0.011 && Math.abs(r.down) < 0.011 && r.fast === 1.25 && r.slow === 1 && r.was === 'true' && r.off === 'false' && r.on === 'true' && r.frame > 0.02 && r.frame < 0.15 && r.frameBack < -0.02 && r.frameBack > -0.15 && !__mv.v().paused; })()"#),
        // paused, the picture steps back behind the film's name, what is known of it and what it is
        // about; playing again with the pointer still, only the picture is left
        s("PlayerTitlePaused", r#"(async () => { const wait = (ms) => new Promise((r) => setTimeout(r, ms)), look = () => { const n = document.querySelector('.mv-player .mv-now'), h = n?.querySelector('h2'), a = n?.querySelector('.about'), b = h?.getBoundingClientRect(); return { shown: !!n && getComputedStyle(n).display !== 'none', name: h?.textContent, size: h ? parseFloat(getComputedStyle(h).fontSize) : 0, facts: [...(n?.querySelectorAll('.facts span') ?? [])].map((x) => x.textContent), about: !!a && getComputedStyle(a).display !== 'none' && a.textContent.length > 0, seen: getComputedStyle(document.querySelector('.mv-controls')).opacity === '1', low: !!b && b.top > innerHeight / 2 && b.left < innerWidth / 4 }; }; __mv.b('Pause').click(); await wait(600); const paused = look(); __mv.b('Play').click(); await wait(300); const playing = look(); for (let i = 0; i < 60 && !__mv.p().classList.contains('idle'); i++) await wait(100); await wait(500); window.__now = { paused, playing, still: getComputedStyle(document.querySelector('.mv-controls')).opacity + getComputedStyle(document.querySelector('.mv-p-top')).opacity }; __mv.p().dispatchEvent(new PointerEvent('pointermove', { bubbles: true, clientX: 400, clientY: 300 })); })()"#,
            r#"=(() => { const n = window.__now; if (!n) return false; window.__note = JSON.stringify(n); return n.paused.name?.length > 2 && n.paused.size >= 26 && n.paused.facts.length >= 2 && /^\d{4}$/.test(n.paused.facts[0]) && n.paused.about && n.paused.seen && n.paused.low && !n.playing.shown && n.still === '00'; })()"#),
        // a finger: a tap shows and hides the controls and never pauses; two on a side jump ten seconds
        s("PlayerTouch", r#"(async () => { const wait = (ms) => new Promise((r) => setTimeout(r, ms)), p = __mv.p(), v = __mv.v(), tap = (x) => { const at = { bubbles: true, clientX: innerWidth * x, clientY: innerHeight * 0.3 }; v.dispatchEvent(new PointerEvent('pointerdown', { ...at, pointerType: 'touch' })); v.dispatchEvent(new MouseEvent('click', at)); }; const r = {}; tap(0.5); await wait(400); r.hidden = p.classList.contains('idle'); tap(0.5); await wait(400); r.shown = !p.classList.contains('idle'); r.plays = !v.paused; let t = v.currentTime; tap(0.85); await wait(80); tap(0.85); await wait(1000); r.on = v.currentTime - t; t = v.currentTime; tap(0.15); await wait(80); tap(0.15); await wait(1000); r.back = v.currentTime - t; r.stillPlays = !v.paused; v.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'mouse' })); window.__touch = r; })()"#,
            r#"=(() => { const r = window.__touch; if (!r) return false; window.__note = JSON.stringify(r); return r.hidden && r.shown && r.plays && r.stillPlays && r.on > 8.5 && r.on < 12.5 && r.back < -7 && r.back > -11.5; })()"#),
        // the pointer over the bar says the time it is over
        s("PlayerHoverTime", r#"(async () => { const bar = document.querySelector('.mv-player .mv-seek'), v = __mv.v(), r = bar.getBoundingClientRect(), x = r.left + r.width * 0.6; bar.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, clientX: x, clientY: r.top + 4 })); await new Promise((d) => setTimeout(d, 150)); const h = document.querySelector('.mv-player .mv-hover'); const b = h?.getBoundingClientRect(); window.__hover = { text: h?.textContent, shown: !!h && getComputedStyle(h).opacity !== '0' && !h.hidden, left: b ? b.left + b.width / 2 : -1, x, want: v.duration * 0.6 }; bar.dispatchEvent(new PointerEvent('pointerleave', { bubbles: true })); await new Promise((d) => setTimeout(d, 200)); window.__hover.gone = !h || getComputedStyle(h).opacity === '0' || h.hidden; })()"#,
            r#"=(() => { const h = window.__hover; if (!h) return false; window.__note = JSON.stringify(h); const m = (h.text ?? '').match(/^(?:(\d+):)?(\d+):(\d+)$/); const secs = m ? (Number(m[1] ?? 0) * 3600 + Number(m[2]) * 60 + Number(m[3])) : -1; return h.shown && Math.abs(secs - h.want) < 2 && Math.abs(h.left - h.x) < 40 && h.gone; })()"#),
        // a skip is shown: a mark by the side it goes to, for a moment
        s("PlayerSkipMark", r#"(async () => { const wait = (ms) => new Promise((r) => setTimeout(r, ms)); __mv.b('On 10 seconds').click(); await wait(150); const m = document.querySelector('.mv-player .mv-mark'); window.__mark = { shown: !!m && getComputedStyle(m).opacity !== '0', right: !!m && m.classList.contains('fwd') && m.getBoundingClientRect().left > innerWidth / 2, text: m?.querySelector('.icon') ? 'icon' : m?.textContent.trim(), hidden: m?.getAttribute('aria-hidden') }; await wait(1300); const g = document.querySelector('.mv-player .mv-mark'); window.__mark.gone = !g; })()"#,
            r#"=(() => { const m = window.__mark; if (!m) return false; window.__note = JSON.stringify(m); return m.shown && m.right && m.text === 'icon' && m.hidden === 'true' && m.gone; })()"#),
        // the wheel over the picture is the sound, and says how loud
        s("PlayerWheelVolume", r#"(async () => { const p = __mv.p(), v = __mv.v(), wait = (ms) => new Promise((r) => setTimeout(r, ms)); const before = v.volume; p.dispatchEvent(new WheelEvent('wheel', { deltaY: -100, bubbles: true, cancelable: true })); await wait(150); const h = document.querySelector('.mv-player .mv-hud'); window.__wheel = { gain: v.volume - before, said: h?.textContent.trim(), shown: !!h && getComputedStyle(h).opacity !== '0' }; p.dispatchEvent(new WheelEvent('wheel', { deltaY: 100, bubbles: true, cancelable: true })); await wait(1800); window.__wheel.back = Math.abs(v.volume - before) < 0.011; window.__wheel.gone = !document.querySelector('.mv-player .mv-hud'); })()"#,
            r#"=(() => { const w = window.__wheel; if (!w) return false; window.__note = JSON.stringify(w); return Math.abs(w.gain - 0.05) < 0.011 && /^\d+%$/.test(w.said ?? '') && w.shown && w.back && w.gone; })()"#),
        // the speed: a menu of the usual ones
        s("PlayerSpeedMenu", r#"(async () => { const wait = (ms) => new Promise((r) => setTimeout(r, ms)), v = __mv.v(); __mv.b('Speed').click(); await wait(250); const items = [...document.querySelectorAll('.mv-menu .item')].map((i) => i.textContent); const on = document.querySelector('.mv-menu .item[aria-checked=true]')?.textContent; [...document.querySelectorAll('.mv-menu .item')].find((i) => i.textContent === '1.5×')?.click(); await wait(250); window.__speed = { items, on, rate: v.playbackRate, closed: !document.querySelector('.mv-menu') }; __mv.b('Speed').click(); await wait(250); [...document.querySelectorAll('.mv-menu .item')].find((i) => i.textContent === '1×')?.click(); await wait(250); window.__speed.after = v.playbackRate; })()"#,
            r#"=(() => { const s = window.__speed; if (!s) return false; window.__note = JSON.stringify(s); return ['0.5×', '0.75×', '1×', '1.25×', '1.5×', '2×'].every((x, i) => s.items[i] === x) && s.on === '1×' && s.rate === 1.5 && s.closed && s.after === 1; })()"#),
        // the picture waiting is shown by a spinner, but not at once: a jump that lands in a moment shows none
        s("PlayerSpinnerLate", r#"(async () => { const wait = (ms) => new Promise((r) => setTimeout(r, ms)), v = __mv.v(), bar = document.querySelector('.mv-player .mv-seek'), spin = () => { const s = document.querySelector('.mv-player .mv-spin'); return !!s && getComputedStyle(s).opacity !== '0'; }; await __w.world({ convertHold: true }); const loaded = (t) => { for (let i = 0; i < v.buffered.length; i++) if (v.buffered.start(i) - 3 <= t && t < v.buffered.end(i) + 3) return true; return false; }; const to = [20, 60, 100, 140, 170].find((t) => !loaded(t) && Math.abs(t - v.currentTime) > 10) ?? 170; bar.value = String(Math.round(to)); bar.dispatchEvent(new Event('input', { bubbles: true })); await wait(150); const early = spin(); await wait(1100); const late = spin(); await __w.world({ convertHold: false }); for (let i = 0; i < 100 && (v.seeking || v.readyState < 3); i++) await wait(100); await wait(300); window.__spinner = { early, late, after: spin(), landed: !v.seeking }; })()"#,
            r#"=(() => { const s = window.__spinner; if (!s) return false; window.__note = JSON.stringify(s); return !s.early && s.late && !s.after && s.landed; })()"#),
        // the captions' look: the box behind the words, or an edge round them, or neither
        s("PlayerCaptionStyle", r#"(async () => { const wait = (ms) => new Promise((r) => setTimeout(r, ms)), p = __mv.p(), pick = async (label) => { __mv.b('Subtitles').click(); await wait(250); [...document.querySelectorAll('.mv-menu .bg button')].find((b) => b.getAttribute('aria-label') === label)?.click(); await wait(100); document.querySelector('.mv-menu') && __mv.b('Subtitles').click(); await wait(150); }; const css = async () => { while (!document.querySelector('.mv-subs span')) await wait(50); const c = getComputedStyle(document.querySelector('.mv-subs span')); return { bg: c.backgroundColor, shadow: c.textShadow }; }; const r = {}; await pick('Edge'); r.edge = [p.dataset.subsbg, await css()]; await pick('None'); r.none = [p.dataset.subsbg, await css()]; await pick('Box'); r.box = [p.dataset.subsbg, await css()]; window.__style = r; })()"#,
            r#"=(() => { const r = window.__style; if (!r) return false; window.__note = JSON.stringify(r); const clear = (c) => c === 'rgba(0, 0, 0, 0)' || c === 'transparent'; return r.edge?.[0] === 'edge' && clear(r.edge[1].bg) && r.edge[1].shadow !== 'none' && r.none?.[0] === 'none' && clear(r.none[1].bg) && r.none[1].shadow !== 'none' && r.box?.[0] === 'box' && !clear(r.box[1].bg); })()"#),
        // paused with every control showing, the TV's too, and a long film's
        // time held in place: the row fits the window here, and the layout
        // check after the step finds it fits at each size down to a phone's
        // (the Whole screen button was pushed past its edge, 2026-12-17). A
        // real window: the player's phone rules follow the window's width
        s("PlayerControlsFit", r#"(() => { __mv.b('Pause').click(); const t = document.querySelector('.mv-player .mv-time'), long = '1:14:48 / 1:58:02'; const hold = () => { if (t.textContent !== long) { t.textContent = long; t.title = long; } }; window.__mvHold = new MutationObserver(hold); window.__mvHold.observe(t, { childList: true, characterData: true, subtree: true }); hold(); setTimeout(() => document.querySelector('.mv-player .mv-volume').focus(), 300); })()"#,
            r#"=(() => { const p = __mv.p(), row = document.querySelector('.mv-c-row').getBoundingClientRect(), out = [...document.querySelectorAll('.mv-c-row > *')].filter((e) => !e.hidden && e.getBoundingClientRect().right > p.getBoundingClientRect().right + 1).map((e) => e.ariaLabel || e.className); window.__note = `${Math.round(row.width)} px row, past the edge: ${out.join(', ') || 'nothing'}`; return document.querySelector('.mv-player .mv-time').textContent === '1:14:48 / 1:58:02' && document.activeElement?.classList.contains('mv-volume') && __mv.v().paused && !__mv.b('Play on a TV').hidden && getComputedStyle(document.querySelector('.mv-controls')).opacity === '1' && !out.length; })()"#),
        s("PlayerControlsFitPlay", "window.__mvHold.disconnect(); __mv.b('Play').click()", "=!__mv.v().paused"),
        // past 95%: watched, and no longer to continue
        s("PlayerWatched", r#"(() => { const v = __mv.v(); v.currentTime = v.duration * 0.97; window.__mvAt = performance.now(); })()"#,
            r#"=performance.now() - window.__mvAt > 1500 && __mv.v().currentTime > __mv.v().duration * 0.965"#),
        s("PlayerWatchedClose", r#"(() => { document.querySelector('.mv-player .mv-p-top button').click(); setTimeout(() => document.querySelector('.mv-t-close')?.click(), 1500); })()"#,
            r#"=!document.querySelector('.mv-player') && !document.querySelector('.mv-title') && !document.querySelector('.mv-shelf .mv-card[data-id="00000000000000000000000000000009"] .mv-progress')"#),
        // a conversion that dies before its first picture: said, never a
        // black player waiting (its exit status in the note, its words in the log)
        s("PlayerConvertDies", r#"__w.world({ convertDies: true }).then(() => { __mv.card('.mv-shelf').click(); setTimeout(() => [...document.querySelectorAll('.mv-t-actions button')].find((b) => b.textContent === 'Play' || b.textContent.startsWith('Resume')).click(), 800); })"#,
            r#"=(window.__note = document.querySelector('.mv-player .mv-note')?.textContent) && /the conversion stopped: ffmpeg stopped before its first picture \(exit status: \d+\)/.test(window.__note)"#),
        // a conversion asked for ahead (the pointer resting on the bar) that fails after the click took it never fails the jump: asked again the ordinary way
        s("PlayerPreparedReopen", r#"(async () => { await __w.world({ convertDies: false, convertFails: 0, tv: true }); await __prep.reopen(); })()"#,
            r#"=!!document.querySelector('.mv-player') && !__mv.v().paused && !document.querySelector('.mv-player .mv-note')?.textContent"#),
        s("PlayerPreparedFails", r#"(async () => { const p = __prep; await __w.world({ convertFails: 1, moviesRtt: 500 }); const to = p.away(); p.rest(to); await p.wait(650); p.go(to); const ms = await p.landed(to); await __w.world({ convertFails: 0, moviesRtt: 0 }); window.__pf = { ms: Math.round(ms), said: document.querySelector('.mv-player .mv-note')?.textContent, playing: !__mv.v().paused && !__mv.v().error }; })()"#,
            r#"=(() => { const f = window.__pf; if (!f) return false; window.__note = JSON.stringify(f); return f.ms >= 0 && f.ms < 4000 && !f.said && f.playing; })()"#),
        // a box converts for others too: the pointer moving slowly along the bar starts no conversion after another
        s("PlayerPreparedPace", r#"(async () => { const p = __prep, c0 = await p.counts(); let most = 0; for (let i = 1; i <= 10; i++) { p.rest(i * 17); await p.wait(330); most = Math.max(most, (await p.counts()).running); } await p.wait(1500); const c1 = await p.counts(); window.__pace = { asked: c1.asked - c0.asked, most: most - c0.running, after: c1.running - c0.running }; })()"#,
            r#"=(() => { const x = window.__pace; if (!x) return false; window.__note = JSON.stringify(x); return x.asked <= 2 && x.most <= 1 && x.after <= 1; })()"#),
        // an error lets the one asked for ahead go at once
        s("PlayerPreparedGoesError", r#"(async () => { const p = __prep; await p.reopen(); const base = (await p.counts()).running; const to = p.away(); p.rest(to); await p.wait(1500); const resting = (await p.counts()).running; await __w.world({ convertFails: 1 }); p.go(p.away(to)); await p.wait(1000); window.__pg = { base, resting, after: (await p.counts()).running, said: document.querySelector('.mv-player .mv-note')?.textContent }; await __w.world({ convertFails: 0 }); })()"#,
            r#"=(() => { const g = window.__pg; if (!g) return false; window.__note = JSON.stringify(g); return g.resting === g.base + 1 && g.after <= g.base && !!g.said; })()"#),
        // casting lets it go at once
        s("PlayerPreparedGoesCast", r#"(async () => { const p = __prep; await p.reopen(); const base = (await p.counts()).running; const to = p.away(); p.rest(to); await p.wait(1500); const resting = (await p.counts()).running; __mv.b('Play on a TV').click(); await p.wait(1000); window.__pc = { base, resting, after: (await p.counts()).running }; })()"#,
            r#"=(() => { const g = window.__pc; if (!g) return false; window.__note = JSON.stringify(g); return g.resting === g.base + 1 && g.after <= g.base; })()"#),
        // closing the player, and next the lock (which ends the player), let it go at once
        s("PlayerPreparedGoesClose", r#"(async () => { const p = __prep; await p.reopen(); const to = p.away(); p.rest(to); await p.wait(1500); const resting = (await p.counts()).running; document.querySelector('.mv-player .mv-p-top button').click(); await p.wait(1000); window.__pk = { resting, after: (await p.counts()).running, closed: !document.querySelector('.mv-player') }; })()"#,
            r#"=(() => { const g = window.__pk; if (!g) return false; window.__note = JSON.stringify(g); return g.resting === 2 && g.after === 0 && g.closed; })()"#),
        s("PlayerPreparedGoesLock", r#"(async () => { const p = __prep; await p.reopen(); const to = p.away(); p.rest(to); await p.wait(1500); const resting = (await p.counts()).running; (await import('./screens/movies/movies.js')).forgetSession(); await p.wait(1000); window.__pl = { resting, after: (await p.counts()).running, closed: !document.querySelector('.mv-player') }; })()"#,
            r#"=(() => { const g = window.__pl; if (!g) return false; window.__note = JSON.stringify(g); return g.resting === 2 && g.after === 0 && g.closed; })()"#),
        s("PlayerDone", "window.__left = false; document.querySelector('.mv-player .mv-p-top button')?.click(); __w.world({ tv: false, moviesForget: true, convertDies: false }).then(() => import('./app.js')).then((a) => { a.go('home'); window.__left = !document.querySelector('.mv-card'); a.go('movies'); })", "=window.__left && document.querySelectorAll('.mv-card').length > 8 && !document.querySelector('.mv-player')"),
    ]
}

fn answers(command: &str, args: &Value) -> Result<Value, String> {
    match command {
        "movies" => crate::walk_movies::movies(&args["action"]),
        _ => Err(NOT_MINE.into()),
    }
}

// what the real app answers from the device alone (from_device in walk.rs)
fn on_device(command: &str, what: &str) -> bool {
    match command {
        "movies" => what == "open",
        _ => false,
    }
}

// what a step sets of the made-up world
fn set(value: &Value) -> Result<Option<Value>, String> {
    crate::walk_movies::set(value);
    Ok(None)
}

/// `WALK_FAR_SEEKS=n`, for finding what stops the player: after the Movies
/// steps that seek, n more far seeks of a playing film (the player's steps
/// in a loop, in one window), each timed from the seek to the picture; the
/// page says its count every 25 into the log (the walk's note lines), and
/// this thread asks it every 10 s, so a page that stopped answering is said
/// at once, whatever its process is doing. Ends the walk when done (2).
pub(super) fn far_seeks(win: &tauri::WebviewWindow, n: u32) {
    // `WALK_BACK_SEEKS=n`: the short path instead: a seek whose stream begins
    // while a long piece is being appended, then the bar on and back before
    // the next stream has begun (PlayerSeekWhileAppending, then
    // PlayerSeekBackWhileStarting)
    let js = if std::env::var_os("WALK_BACK_SEEKS").is_some() { format!(
        "(async () => {{ const v = __mv.v(), pause = (ms) => new Promise((r) => setTimeout(r, ms)), note = (m) => window.__TAURI__.core.invoke('set_setting', {{ name: 'walk-note', value: m }}); \
           const st = window.__far = {{ i: 0, stuck: 0, slow: 0, max: 0, done: false }}; \
           const landed = async (to) => {{ const t0 = performance.now(); while (v.seeking || v.readyState < 3 || Math.abs(v.currentTime - to) > 12) {{ if (performance.now() - t0 > 20000) return -1; await pause(20); }} return performance.now() - t0; }}; \
           const away = () => {{ const b = v.buffered, gaps = []; let from = 0; for (let i = 0; i < b.length; i++) {{ gaps.push([from, b.start(i)]); from = b.end(i); }} gaps.push([from, v.duration]); const g = gaps.sort((x, y) => (y[1] - y[0]) - (x[1] - x[0]))[0]; return (g[0] + g[1]) / 2; }}; \
           for (let i = 0; i < {n}; i++) {{ const sb = window.__sb; if (v.paused) await v.play().catch(() => {{}}); \
             await __w.world({{ convertHold: true }}); const to = away(); v.currentTime = to; await pause(300); while (sb.updating) await pause(1); \
             const piece = window.__piece, times = Math.max(2, Math.min(60, Math.floor(24e6 / piece.byteLength))), big = new Uint8Array(piece.byteLength * times); for (let k = 0; k < times; k++) big.set(new Uint8Array(piece), k * piece.byteLength); window.__append.call(sb, big); \
             await __w.world({{ convertHold: false }}); const a = await landed(to); await pause(200 + (i * 137) % 900); \
             await __w.world({{ convertHold: true }}); const back = v.currentTime; v.currentTime = away(); await pause(300); v.currentTime = back; await pause((i * 97) % 700); await __w.world({{ convertHold: false }}); const c = await landed(back); await pause(150); \
             st.i = i + 1; for (const ms of [a, c]) {{ if (ms < 0) st.stuck++; else {{ if (ms > 3000) st.slow++; st.max = Math.max(st.max, ms); }} }} \
             if (a < 0 || c < 0) await note(`round ${{i + 1}} did not land in 20 s (${{Math.round(a)}}, ${{Math.round(c)}}; seeking ${{v.seeking}}, ready ${{v.readyState}}): ${{(window.__movies.trace ?? []).slice(-14).join(' | ')}}`); \
             if ((i + 1) % 10 === 0) await note(`back seeks ${{i + 1}} of {n}: ${{st.stuck}} stuck, ${{st.slow}} over 3 s, slowest ${{Math.round(st.max)}} ms`); }} \
           st.done = true; }})().catch((e) => window.__TAURI__.core.invoke('set_setting', {{ name: 'walk-note', value: `back seeks threw ${{e}}` }}))"
    ) } else { format!(
        "(async () => {{ const v = __mv.v(), pause = (ms) => new Promise((r) => setTimeout(r, ms)), note = (m) => window.__TAURI__.core.invoke('set_setting', {{ name: 'walk-note', value: m }}); \
           const st = window.__far = {{ i: 0, stuck: 0, slow: 0, max: 0, done: false }}; \
           const landed = (to) => new Promise((res) => {{ const t0 = performance.now(); const tick = () => {{ if (!v.seeking && v.readyState >= 3 && Math.abs(v.currentTime - to) < 12) res(performance.now() - t0); else if (performance.now() - t0 > 20000) res(-1); else setTimeout(tick, 20); }}; tick(); }}); \
           if (v.paused) await v.play().catch(() => {{}}); \
           for (let i = 0; i < {n}; i++) {{ const d = v.duration, at = v.currentTime; \
             const to = at < d / 2 ? d * (0.62 + (i * 0.037) % 0.3) : d * (0.05 + (i * 0.041) % 0.3); \
             v.currentTime = to; const ms = await landed(to); st.i = i + 1; \
             if (ms < 0) {{ st.stuck++; await note(`far seek ${{i + 1}} to ${{to.toFixed(1)}} did not land in 20 s (seeking ${{v.seeking}}, ready ${{v.readyState}}, at ${{v.currentTime.toFixed(1)}})`); }} \
             else {{ if (ms > 3000) st.slow++; st.max = Math.max(st.max, ms); }} \
             if ((i + 1) % 25 === 0) await note(`far seeks ${{i + 1}} of {n}: ${{st.stuck}} stuck, ${{st.slow}} over 3 s, slowest ${{Math.round(st.max)}} ms`); \
             await pause(((i * 7) % 3) * 40); \
             if (i % 3 === 2) {{ v.pause(); await pause(30 + (i * 11) % 50); }} \
             if (v.paused) await v.play().catch(() => {{}}); }} \
           st.done = true; }})()"
    ) };
    let _ = win.eval(js);
    let start = std::time::Instant::now();
    loop {
        std::thread::sleep(Duration::from_secs(10));
        *STEP.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let _ = win.eval("window.__TAURI__.core.invoke('set_setting', { name: 'walk-step', value: window.__far?.done ? 'far-done' : 'far-ping' })");
        let said = {
            let mut seen = STEP.0.lock().unwrap_or_else(|e| e.into_inner());
            let t = std::time::Instant::now();
            while seen.is_none() && t.elapsed() < Duration::from_secs(25) {
                seen = STEP.1.wait_timeout(seen, Duration::from_secs(25)).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
            }
            seen.clone()
        };
        match said.as_deref() {
            None => {
                eprintln!("walk: far seeks not reported after {} s: the page stopped answering", start.elapsed().as_secs());
                // the stacks are taken meanwhile (check-native-ui.sh)
                std::thread::sleep(Duration::from_secs(90));
                crate::testexit::end(3);
            }
            Some("far-done") => {
                eprintln!("walk: far seeks done in {} s", start.elapsed().as_secs());
                crate::testexit::end(2);
            }
            _ => {}
        }
    }
}

// The Photos scroll (PhotosScrollLoad): `run` scrolls the grid N frames
// from `from`, the first half at a wheel's pace and the rest a fling (a
// set distance each frame, so the work is the same however fast the
// machine), and gives back what the grid did meanwhile (photos.js,
// tileStats), how often anything asked the page where an element of Photos
// is (each such read lays the page out again if it changed), the web
// process's main-thread CPU time a frame (walkCpu) and the frames' gaps
// What the steps of "a conversion asked for ahead" use (PlayerPrepared*): counting the conversions
// the walk's device runs, resting the pointer on the bar, jumping, opening the film again
pub(super) const PREP_KIT: &str = "window.__prep = { wait: (ms) => new Promise((r) => setTimeout(r, ms)),\
  ask: (a) => window.__TAURI__.core.invoke('movies', { action: { space: null, ...a } }),\
  counts() { return this.ask({ do: 'convertCounts' }); },\
  bar: () => document.querySelector('.mv-player .mv-seek'),\
  away(not = -999) { const v = __mv.v(); const loaded = (t) => { for (let i = 0; i < v.buffered.length; i++) if (v.buffered.start(i) - 3 <= t && t < v.buffered.end(i) + 3) return true; return false; }; return [20, 60, 100, 140, 170].find((t) => !loaded(t) && Math.abs(t - v.currentTime) > 10 && Math.abs(t - not) > 20) ?? 170; },\
  rest(to) { const bar = this.bar(), r = bar.getBoundingClientRect(); bar.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, clientX: r.left + (to / __mv.v().duration) * r.width, clientY: r.top + 4 })); },\
  go(to) { const bar = this.bar(); bar.value = String(Math.round(to)); bar.dispatchEvent(new Event('input', { bubbles: true })); },\
  async landed(to, most = 8000) { const v = __mv.v(), t0 = performance.now(); while (performance.now() - t0 < most) { if (!v.seeking && v.readyState >= 2 && Math.abs(v.currentTime - to) < 3) return performance.now() - t0; await this.wait(30); } return -1; },\
  async reopen() { document.querySelector('.mv-player .mv-p-top button')?.click(); await this.wait(700); __mv.card('.mv-shelf').click(); await this.wait(900); [...document.querySelectorAll('.mv-t-actions button')].find((b) => b.textContent === 'Play' || b.textContent.startsWith('Resume')).click(); await this.wait(3000); } };";

/// The film player's steps, which seek in a playing film, may be walked in a
/// window of their own (check-native-ui.sh; docs/design/app.md, "A playing
/// film hangs the window"): `WALK_PLAYER=apart` leaves them out, `only` walks
/// them, with the shell and Movies opened before them. Both together are the
/// whole walk; unset, one window walks it.
#[cfg(not(target_os = "android"))]
pub(super) fn walk_player() -> String {
    std::env::var("WALK_PLAYER").unwrap_or_default()
}

#[cfg(not(target_os = "android"))]
pub(super) fn player_part(steps: Vec<Step>, part: &str) -> Vec<Step> {
    let players = |st: &Step| st.name.starts_with("Player");
    match part {
        "" => steps,
        "apart" => steps.into_iter().filter(|st| !players(st)).collect(),
        "only" => {
            let end = steps.iter().rposition(players).map_or(0, |i| i + 1);
            steps.into_iter().take(end).filter(|st| st.name == "Movies" || !st.name.starts_with("Movies")).collect()
        }
        other => {
            eprintln!("walk: WALK_PLAYER is \"apart\" or \"only\", not {other:?}");
            crate::testexit::end(1);
        }
    }
}
