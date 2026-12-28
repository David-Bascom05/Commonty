//! The walk's steps of computers, and what its made-up account answers them.
//! Seconds: 66
use super::*;

pub(super) const PART: Part = Part {
    desktop: &[(1300, desktop)],
    answers,
    on_device,
    set,
    ..Part::NONE
};

fn desktop() -> Vec<Step> {
    vec![
        // Computers (docs/design/compute.md): the cards with what each is
        // doing now and Trash, never a game server; New computer in a popup
        // over the blurred page with the header still working, the room of
        // each choice; a new one with its Connect, Now and Activity, up a
        // moment after; reset, stopped, to Trash, purged
        // the app just started, every ask 800 ms away: the last numbers at
        // once with their age, and the box's own after one ask, never
        // behind the controller's list
        s("ComputersFirstNumber", "__w.world({ netSlow: 800 }).then(async () => { const m = await import('./app.js'); const f = window.__cpFirst = { any: -1, fresh: -1 }; const t = performance.now(); m.go('computers'); const look = () => { const c = document.querySelector('.cp-card[data-id=\"0123456789abcdef\"]'); const said = c?.querySelector('.cp-bar-head .mono')?.textContent; const ms = performance.now() - t; if (f.any < 0 && /\\d%/.test(said ?? '')) { f.any = ms; f.age = c.querySelector('.cp-spec').textContent; } if (f.fresh < 0 && /^2\\d%/.test(said ?? '')) { f.fresh = ms; f.after = c.querySelector('.cp-spec').textContent; } if (f.fresh < 0 && ms < 6000) requestAnimationFrame(look); }; look(); })", "=(window.__note = `first number ${Math.round(window.__cpFirst?.any)} ms, fresh ${Math.round(window.__cpFirst?.fresh)} ms`) && window.__cpFirst.any >= 0 && window.__cpFirst.any < 300 && window.__cpFirst.age.endsWith('3 min ago') && window.__cpFirst.fresh < 1500 && !window.__cpFirst.after.includes('ago')"),
        // an idle machine is under 1%, never 0; a number its box did not
        // give is unknown, never 0
        s("ComputersIdle", "__w.world({ netSlow: 0, computersCpu: 0.003 }).then(() => import('./app.js')).then((m) => m.go('computer', { id: '0123456789abcdef' }))", "=document.querySelector('.cp-now .cp-bar-head .mono')?.textContent === 'under 1%' && document.querySelector('.cp-now .cp-track').ariaValueText === 'under 1%'"),
        s("ComputersUnknown", "__w.world({ computersCpu: 'unknown' }).then(() => import('./app.js')).then((m) => m.go('computers'))", "=document.querySelector('.cp-card[data-id=\"0123456789abcdef\"] .cp-bar-head .mono')?.textContent === 'unknown' && !document.querySelector('.cp-card[data-id=\"0123456789abcdef\"] .cp-track').hasAttribute('aria-valuenow')"),
        s("ComputersKnownAgain", "__w.world({ computersCpu: null }).then(() => import('./app.js')).then((m) => m.go('computers'))", "=(() => { const c = document.querySelector('.cp-card[data-id=\"0123456789abcdef\"]'), now = c?.querySelector('.cp-bar-head .mono').textContent; return /^\\d+%$/.test(now) && Number(c.querySelector('.cp-track').ariaValueNow) > 0; })()"),
        // the app just started and dev's box a second and a half from an answer,
        // dev working at 30%, then idle: every word its CPU says on the way,
        // with its age, is the last known one, 30%, then a little; never a 0
        // nor nothing while the box is waited for
        s("ComputersSlowBox", "__w.world({ computersBoxSlow: 1500, computersCpu: 0.3 }).then(async () => { const m = await import('./app.js'); (await import('./screens/computers/computers.js')).forgetSession(); const f = window.__cpSlow = { said: [] }; const t = performance.now(); m.go('computers'); const look = () => { const c = document.querySelector('.cp-card[data-id=\"0123456789abcdef\"]'); if (c) { const now = `${c.querySelector('.cp-bar-head .mono').textContent}${c.querySelector('.cp-spec').textContent.endsWith(' ago') ? ', ' + c.querySelector('.cp-spec').textContent.split(' · ').pop() : ''}`; if (f.said.at(-1)?.now !== now) f.said.push({ now, ms: Math.round(performance.now() - t) }); if (now === '30%' && !f.idle) { f.idle = true; __w.world({ computersCpu: 0.004 }); } } if (!f.over && performance.now() - t < 20000) requestAnimationFrame(look); }; look(); })", "=(() => { const f = window.__cpSlow, [a, b, c, more] = f?.said ?? []; window.__note = (f?.said ?? []).map((x) => `${x.now} at ${x.ms} ms`).join(', then '); if (!c) return false; f.over = true; return a.now === '61%, 3 min ago' && a.ms < 300 && b.now === '30%' && b.ms >= 1500 && b.ms < 2000 && c.now === 'under 1%' && !more; })()"),
        // the way a person does it: the app just started, Computers clicked at
        // home half a second before the app is connected, its box 700 ms from
        // an answer. The last numbers at once with their age, the first new
        // ones within two seconds, a second look soon after
        s("ComputersJustStarted", "__w.world({ computersBoxSlow: 700, computersCpu: 0.3 }).then(async () => { const m = await import('./app.js'); m.go('home'); (await import('./screens/computers/computers.js')).forgetSession(); await new Promise((r) => setTimeout(r, 400)); await __w.world({ computersConnect: 500 }); const f = window.__cpStart = { said: [] }; const t = performance.now(); __w.click('.home-page .app', 'Computers'); const look = () => { const c = document.querySelector('.cp-card[data-id=\"0123456789abcdef\"]'); if (c) { const old = c.querySelector('.cp-spec').textContent, now = `${c.querySelector('.cp-bar-head .mono').textContent}${old.endsWith(' ago') ? ', ' + old.split(' · ').pop() : ''}`; if (f.said.at(-1)?.now !== now) f.said.push({ now, ms: Math.round(performance.now() - t) }); if (now === '30%' && !f.next) { f.next = true; __w.world({ computersCpu: 0.42 }); } } if (!f.over && performance.now() - t < 20000) requestAnimationFrame(look); }; look(); })", "=(() => { const f = window.__cpStart, [a, b, c, more] = f?.said ?? []; window.__note = (f?.said ?? []).map((x) => `${x.now} at ${x.ms} ms`).join(', then '); if (!c) return false; f.over = true; return a.now === '61%, 3 min ago' && a.ms < 300 && b.now === '30%' && b.ms < 2000 && c.now === '42%' && c.ms - b.ms < 4500 && !more; })()"),
        // the box's own number again, not the 42% made up for the step before
        s("ComputersQuickBox", "__w.world({ computersBoxSlow: 0, computersCpu: null }).then(() => import('./app.js')).then((m) => m.go('computers'))", "=(() => { const c = document.querySelector('.cp-card[data-id=\"0123456789abcdef\"]'), now = c?.querySelector('.cp-bar-head .mono').textContent; return /^\\d+%$/.test(now) && now !== '42%' && Number(c.querySelector('.cp-track').ariaValueNow) > 0; })()"),
        // the app just started, the controller not answering: the cards
        // from the list kept on this device, at once; then its failure said
        // on the page with the cards kept
        s("ComputersFromKept", "__w.world({ computersHang: true }).then(async () => { const m = await import('./app.js'); window.__cpAt = -1; const t = performance.now(); m.go('computers'); const look = () => { if (document.querySelectorAll('.cp-page .cp-card:not(.cp-add)').length === 2) window.__cpAt = performance.now() - t; else if (performance.now() - t < 3000) requestAnimationFrame(look); }; look(); })", "=window.__cpAt >= 0 && window.__cpAt < 300"),
        s("ComputersFailed", "__w.world({ computersFail: 'the controller did not answer', computersHang: false })", "=document.querySelector('.cp-page .cp-error')?.textContent.includes('the controller did not answer') && document.querySelectorAll('.cp-page .cp-card:not(.cp-add)').length === 2"),
        s("ComputersAnswered", "__w.world({ computersFail: null }).then(() => import('./app.js')).then((m) => m.go('computers'))", "=!document.querySelector('.cp-page .cp-error:not([hidden])') && document.querySelectorAll('.cp-page .cp-card:not(.cp-add)').length === 2"),
        s("Computers", "", "=document.querySelectorAll('.cp-page .cp-card:not(.cp-add)').length === 2 && ![...document.querySelectorAll('.cp-name')].some((n) => n.textContent === 'mc') && document.querySelectorAll('.cp-trash c-row').length === 1 && document.querySelector('.cp-sum')?.textContent === '1 running · 4 cores · 8 GB in use' && Number(document.querySelector('.cp-card[data-id=\"0123456789abcdef\"] .cp-track')?.ariaValueNow) > 0 && document.querySelector('.cp-card .cp-ssh code')?.textContent === 'commonty computer ssh dev'"),
        // drawn from what is kept, then the controller's answer a moment
        // later: the card in focus and a Purge asked about are as they were
        s("ComputersStay", "__w.world({ netSlow: 800 }).then(() => import('./app.js')).then((m) => { m.go('computers'); const c = window.__card = document.querySelector('.cp-card:not(.cp-add)'); c.focus(); document.querySelector('.cp-trash').open = true; __w.click('.cp-trash c-row .act', 'Purge'); window.__stay = null; setTimeout(() => { window.__stay = [c.isConnected, document.activeElement === c, [...document.querySelectorAll('.cp-trash c-row .act')].some((b) => b.textContent === 'Keep')].join(); }, 1500); })", "=window.__stay === 'true,true,true'"),
        // the same of a computer's page and its open menu; the terminal of one
        // that does not run is not offered
        s("ComputerMenuStays", "import('./app.js').then((m) => { m.go('computer', { id: '0123456789abcdef' }); const more = document.querySelector('.cp-more'); setTimeout(() => __w.click('.cp-more button'), 200); window.__stay = null; setTimeout(() => { window.__stay = Boolean(document.querySelector('.c-menu')) && more.isConnected; document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); }, 2000); })", "=window.__stay === true && [...document.querySelectorAll('.cp-connect button')].some((b) => b.textContent === 'Open terminal' && !b.disabled)"),
        s("ComputerStopped", "__w.world({ netSlow: 0 }).then(() => import('./app.js')).then((m) => { m.go('computers'); setTimeout(() => __w.click('.cp-card .cp-name', 'ci'), 300); })", "=document.querySelector('.cp-one h1')?.textContent === 'ci' && [...document.querySelectorAll('.cp-connect button')].some((b) => b.textContent === 'Open terminal' && b.disabled)"),
        s("ComputersAgain", "import('./app.js').then((m) => m.go('computers'))", ".cp-page .cp-new-btn"),
        s("ComputerNewPopup", "__w.click('.cp-page .cp-new-btn')", "=(() => { const h = document.querySelector('c-header').getBoundingClientRect(); const top = document.elementFromPoint(h.left + h.width / 2, h.top + h.height / 2); return document.querySelector('.c-veil .c-popup h2')?.textContent === 'New computer' && document.querySelector('.cp-limit')?.textContent === 'up to 28 cores · 120 GB on home2' && !document.querySelector('.cp-new .cp-warn').hidden && document.querySelector('c-header').contains(top) && getComputedStyle(document.querySelector('.c-veil')).backdropFilter.includes('blur'); })()"),
        s("ComputerNewMine", "__w.click('.cp-new c-choice .opt', 'My hardware only')", "=document.querySelector('.cp-limit')?.textContent === 'up to 6 cores · 24 GB on home3' && document.querySelector('.cp-new .cp-warn').hidden && document.querySelector('.cp-foot-sum')?.textContent === 'NixOS · 2 cores · 4 GB · 32 GB disk'"),
        s("ComputerNewClosed", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))", "=!document.querySelector('.c-veil')"),
        s("ComputerNew", "__w.click('.cp-page .cp-add'); setTimeout(() => { __w.type('.cp-newname input', 'build'); const n = document.querySelectorAll('.cp-amount input[type=number]'); n[0].value = '3.5'; n[0].dispatchEvent(new Event('change', { bubbles: true })); n[2].value = '64'; n[2].dispatchEvent(new Event('change', { bubbles: true })); __w.click('.c-popup-foot button', 'Create'); }, 200)", "=document.querySelector('.cp-one h1')?.textContent === 'build' && document.querySelector('.cp-one .cp-spec')?.textContent === 'NixOS · 3.5 cores · 4 GB · on home2' && document.querySelector('.cp-cmd code')?.textContent === '$ commonty computer ssh build' && document.querySelector('.cp-addr')?.textContent === 'build.david.internal' && document.querySelector('.cp-one .cp-warn') && !document.querySelector('.c-veil')"),
        s("ComputerRunning", "setTimeout(() => { __w.click('.cp-one .cp-back button'); setTimeout(() => __w.click('.cp-card .cp-name', 'build'), 300); }, 1600)", "=document.querySelector('.cp-one .cp-pill')?.textContent.startsWith('Running · ') && [...document.querySelectorAll('.cp-now .cp-bar-head .mono')].some((m) => m.textContent === '6 of 16 GB') && document.querySelectorAll('.cp-activity li').length === 5 && document.querySelector('.cp-activity li .what')?.textContent === 'Connected from this device'"),
        s("ComputerTerminal", "__w.click('.cp-connect button', 'Open terminal'); window.__busy = document.querySelector('.cp-connect button[aria-busy=true]')?.textContent", "=window.__busy === 'Open terminal' && !document.querySelector('.cp-connect button').disabled && !document.querySelector('.c-toast.error')"),
        // no terminal opened: said, never nothing
        s("ComputerTerminalFails", "__w.world({ computerRefuses: true }).then(() => __w.click('.cp-connect button', 'Open terminal'))", "=document.querySelector('.c-toast.error:last-child') && document.querySelector('.c-toast:last-child').textContent.startsWith('Could not open a terminal: No terminal opened') && !document.querySelector('.cp-connect button').disabled"),
        // no terminal program here: in the app, whatever the setting says
        s("ComputerTerminalNone", "__w.world({ noTerminal: true }).then(() => { window.__cpTerm = document.querySelector('.cp-one h1').textContent; __w.click('.cp-connect button', 'Open terminal'); })", "=document.querySelector('.cp-terminal .c-term')?.textContent.includes('david@dev:~$')"),
        s("ComputerTerminalNoneOver", "__w.world({ noTerminal: false }).then(() => __w.click('.cp-term-head c-button button', 'Close terminal'))", "=document.querySelector('.cp-one h1')?.textContent === window.__cpTerm"),
        // Computers' own settings, over the window's width: what a new computer
        // starts with, kept and in the form; the terminal, a window on the
        // desktop until changed, and this device's key; the allowance and what
        // takes of it, a game server and a chip-in too
        s("ComputersSettings", "import('./app.js').then((m) => { m.go('computers'); __w.click('.cp-top c-button button', 'Computers settings'); })", "=document.querySelector('.cp-start')?.textContent === 'NixOS · 2 cores · 4 GB · 32 GB disk' && (() => { const p = document.querySelector('.cp-set > .page').getBoundingClientRect(), r = [...document.querySelectorAll('.cp-sects .card')].map((c) => c.getBoundingClientRect()); return Math.max(...r.map((x) => x.right)) > p.right - 80 && Math.min(...r.map((x) => x.left)) < p.left + 80; })()"),
        s("ComputersStartsKept", "(() => { const n = document.querySelectorAll('.cp-sects .cp-amount input[type=number]'); n[0].value = '3.5'; n[0].dispatchEvent(new Event('change', { bubbles: true })); __w.click('.cp-sects c-choice .opt', 'My hardware only'); setTimeout(() => import('./app.js').then((m) => { m.go('computers'); m.go('computersSettings'); __w.click('.cp-starts c-button button', 'New computer'); }), 900); })()", "=document.querySelector('.cp-start')?.textContent === 'NixOS · 3.5 cores · 4 GB · 32 GB disk' && document.querySelector('.c-popup .cp-foot-sum')?.textContent === 'NixOS · 3.5 cores · 4 GB · 32 GB disk' && document.querySelector('.c-popup .cp-limit').textContent.endsWith('on home3')"),
        s("ComputersAllowance", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })); __w.click('.cp-set c-sidenav button', 'Allowance')", "=[...document.querySelectorAll('.cp-meters .cp-bar-head .mono')].map((m) => m.textContent).join() === '9 cores used · 0.5 cores free,15 GB used · 1 GB free' && [...document.querySelectorAll('.cp-takes .title .text')].map((x) => x.textContent).join() === 'dev,build,valley,craft' && (() => { const p = document.querySelector('.cp-set > .page').getBoundingClientRect(), r = [...document.querySelectorAll('.cp-sects .card')].map((c) => c.getBoundingClientRect()); return Math.max(...r.map((x) => x.right)) > p.right - 80 && Math.min(...r.map((x) => x.left)) < p.left + 80; })()"),
        s("ComputersAccess", "__w.click('.cp-set c-sidenav button', 'Access')", "=document.querySelector('.cp-set c-select')?.value === 'own' && document.querySelector('.cp-copied .meta')?.textContent.startsWith('SHA256:') && document.querySelectorAll('.cp-set .cp-wide c-row').length >= 2 && (() => { const p = document.querySelector('.cp-set > .page').getBoundingClientRect(), r = [...document.querySelectorAll('.cp-sects .card')].map((c) => c.getBoundingClientRect()); return Math.max(...r.map((x) => x.right)) > p.right - 80 && Math.min(...r.map((x) => x.left)) < p.left + 80; })()"),
        s("ComputersSettingsHere", "(() => { const c = document.querySelector('.cp-set c-select'), i = c.querySelector('select') ?? c; i.value = 'here'; i.dispatchEvent(new Event('change', { bubbles: true })); })()", "=document.querySelector('.cp-set c-select')?.value === 'here'"),
        // one computer's: its size as its box says, in full; where it runs; how
        // to reach it, and the way back to its page
        s("ComputerSettings", "import('./app.js').then((m) => { m.go('computer', { id: '0123456789abcdef' }); setTimeout(() => __w.click('.cp-acts c-button button', 'Settings'), 300); })", "=[...document.querySelectorAll('.cp-part > b')].map((b) => b.textContent).join() === '4 cores,8 GB,16 GB,48 GB' && document.querySelector('.cp-parts').textContent.includes('6 GB used') && document.querySelector('.cp-set').textContent.includes('home2') && (() => { const p = document.querySelector('.cp-set > .page').getBoundingClientRect(), r = [...document.querySelectorAll('.cp-sects .card')].map((c) => c.getBoundingClientRect()); return Math.max(...r.map((x) => x.right)) > p.right - 80 && Math.min(...r.map((x) => x.left)) < p.left + 80; })()"),
        s("ComputerSettingsSame", "__w.click('.cp-made c-button button', 'New computer this size')", "=document.querySelector('.c-popup .cp-foot-sum')?.textContent === 'NixOS · 4 cores · 8 GB · 64 GB disk'"),
        s("ComputerSettingsAccess", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })); __w.click('.cp-set c-sidenav button', 'Access')", "=[...document.querySelectorAll('.cp-copied .meta')].map((m) => m.textContent).slice(0, 3).join() === 'commonty computer ssh dev,dev.david.internal,david' && document.querySelectorAll('.cp-copied').length === 4"),
        // in the app's own terminal, a real shell behind it: said at a
        // terminal of the size drawn, letters in their columns, markup as
        // letters; 5 MB printed with the page alive; another page and back; a
        // lock; and its end
        s("ComputerTerminalHere", "import('./app.js').then((m) => { m.go('computer', { id: '0123456789abcdef' }); setTimeout(() => __w.click('.cp-connect button', 'Open terminal'), 300); })", "=document.querySelector('.cp-terminal .c-term')?.textContent.includes('david@dev:~$')"),
        s("ComputerTerminalTyped", "(() => { const i = document.querySelector('.cp-terminal .c-term').querySelector('textarea'); i.value = \"stty size; echo '<b>中文</b>' $((6*7))\\n\"; i.dispatchEvent(new Event('input')); })()", "=(() => { const l = [...document.querySelector('.cp-terminal .c-term').querySelectorAll('.line')].map((x) => x.textContent); return l.includes('<b>中文</b> 42') && l.some((x) => /^\\d\\d \\d\\d+$/.test(x)) && !document.querySelector('.cp-terminal .c-term').querySelector('b'); })()"),
        // the way to it, as the shell there knows it: over ssh with WALK_SSHD
        s("ComputerTerminalWay", "(() => { const t = document.querySelector('.cp-terminal .c-term'); window.__t = { lines: () => [...t.querySelectorAll('.line')].map((x) => x.textContent), say: (what) => { const i = t.querySelector('textarea'); i.value = what; i.dispatchEvent(new Event('input')); } }; __t.say('echo way: ${SSH_CONNECTION:+ssh} on $(tty)\\n'); })()", "=(() => { const way = __t.lines().find((x) => /^way: (ssh )?on \\/dev\\/pts\\/\\d+$/.test(x)); window.__note = way; return Boolean(way); })()"),
        // the window narrower: the program there is told the size drawn, and
        // told again when it is back
        s("ComputerTerminalSized", "(() => { const t = document.querySelector('.cp-terminal .c-term'), fits = () => Math.floor(t.querySelector('.view').clientWidth / (t.querySelector('.size').getBoundingClientRect().width / 100)); const r = window.__sized = { wide: fits() }; t.style.width = '420px'; setTimeout(() => { r.narrow = fits(); __t.say('echo narrow $(stty size)\\n'); setTimeout(() => { t.style.width = ''; setTimeout(() => __t.say('echo wide $(stty size)\\n'), 600); }, 900); }, 600); })()", "=(() => { const of = (w) => Number(__t.lines().map((x) => x.match(new RegExp(`^${w} \\\\d+ (\\\\d+)$`))?.[1]).find(Boolean)), r = window.__sized; window.__note = `${of('narrow')} columns, then ${of('wide')}`; return r.narrow < r.wide && Math.abs(of('narrow') - r.narrow) <= 1 && Math.abs(of('wide') - r.wide) <= 1; })()"),
        s("ComputerTerminalColours", "__t.say(\"printf '\\\\033[1;31mred\\\\033[0m \\\\033[38;5;46mgreen\\\\033[0m \\\\033[4;48;2;1;2;3mpaper\\\\033[0m\\\\n'\\n\")", "=(() => { const l = [...document.querySelectorAll('.cp-terminal .c-term .line')].find((x) => x.textContent === 'red green paper'); const of = (w) => getComputedStyle([...l.querySelectorAll('span')].find((x) => x.textContent === w)); return Boolean(l) && of('red').color === 'rgb(240, 113, 103)' && Number(of('red').fontWeight) >= 600 && of('green').color === 'rgb(0, 255, 0)' && of('paper').backgroundColor === 'rgb(1, 2, 3)' && of('paper').textDecorationLine === 'underline'; })()"),
        // a word marked by two presses and copied; pasted at the shell there,
        // two lines and wide letters whole. Over when the shell asks
        // again: what is typed before that goes to the `cat` it was pasted at
        s("ComputerTerminalCopied", "(() => { __t.say(\"clear; echo 'mark-me/中文.txt beside'\\n\"); setTimeout(() => { const v = document.querySelector('.cp-terminal .c-term .view'), l = [...v.querySelectorAll('.line')].find((x) => x.textContent === 'mark-me/中文.txt beside').getBoundingClientRect(); const at = { button: 0, pointerId: 1, clientX: l.left + 20, clientY: l.top + 5, bubbles: true, cancelable: true }; v.setPointerCapture = () => {}; for (const what of ['pointerdown', 'pointerup', 'pointerdown', 'pointerup']) v.dispatchEvent(new PointerEvent(what, at)); delete v.setPointerCapture; const i = document.querySelector('.cp-terminal .c-term textarea'); const held = new DataTransfer(); i.dispatchEvent(new ClipboardEvent('copy', { clipboardData: held, bubbles: true, cancelable: true })); window.__copied = held.getData('text/plain'); __t.say('cat\\n'); setTimeout(() => { const from = new DataTransfer(); from.setData('text/plain', `one ${window.__copied}\\ntwo\\n`); i.dispatchEvent(new ClipboardEvent('paste', { clipboardData: from, bubbles: true, cancelable: true })); setTimeout(() => __t.say('\\u0004'), 500); }, 400); }, 1200); })()", "=(window.__note = JSON.stringify([window.__copied, __t.lines().filter(Boolean)])) && __t.lines().filter(Boolean).at(-1) !== 'two' && window.__copied === 'mark-me/中文.txt' && __t.lines().filter((x) => x === 'one mark-me/中文.txt').length === 2 && __t.lines().filter((x) => x === 'two').length === 2"),
        s("ComputerTerminalFlood", "(() => { const f = window.__flood = { most: 0, frames: 0, from: performance.now() }; let last = f.from; const look = (t) => { f.most = Math.max(f.most, t - last); last = t; f.frames++; if (!f.done) requestAnimationFrame(look); }; requestAnimationFrame(look); const i = document.querySelector('.cp-terminal .c-term').querySelector('textarea'); i.value = \"yes 'a line of a log that a program prints and prints, 80 letters or so of it' | head -c 5000000; echo; echo flood is over\\n\"; i.dispatchEvent(new Event('input')); })()", "=(() => { const f = window.__flood, l = __t.lines(), over = l.includes('flood is over'); if (over) f.done ??= performance.now(); window.__note = `${over ? '5 MB in' : 'not over after'} ${Math.round((f.done ?? performance.now()) - f.from)} ms, ${f.frames} frames, the longest ${Math.round(f.most)} ms${over ? '' : `; at the end: ${JSON.stringify(l.filter(Boolean).slice(-4))}`}`; return over && l.length < 120; })()"),
        s("ComputerTerminalBack", "import('./app.js').then((m) => { window.__left = false; m.go('computers'); setTimeout(() => { window.__left = !document.querySelector('.cp-terminal .c-term'); m.go('computerTerminal', { id: '0123456789abcdef', name: 'dev' }); }, 300); })", "=window.__left && [...document.querySelectorAll('.cp-terminal .c-term .line')].some((x) => x.textContent === 'flood is over')"),
        // a lock: what was on it is gone, and opened again it is a new one
        s("ComputerTerminalLocked", "(() => { window.dispatchEvent(new CustomEvent('commonty-locked')); window.__termGone = !document.querySelector('.cp-term').childElementCount; import('./app.js').then((m) => m.go('computerTerminal', { id: '0123456789abcdef', name: 'dev' })); })()", "=window.__termGone && document.querySelector('.cp-terminal .c-term')?.textContent.includes('david@dev:~$') && !document.querySelector('.cp-terminal .c-term').textContent.includes('flood is over')"),
        s("ComputerTerminalOver", "(() => { const i = document.querySelector('.cp-terminal .c-term').querySelector('textarea'); i.value = 'exit\\n'; i.dispatchEvent(new Event('input')); })()", "=document.querySelector('.cp-term-over:not([hidden])')?.textContent === 'The connection was closed'"),
        s("ComputerTerminalOwn", "import('./app.js').then(async (m) => { await m.invoke('set_setting', { name: 'terminalHere', value: false }); await m.refresh(); m.go('computers'); setTimeout(() => __w.click('.cp-card .cp-name', 'build'), 300); })", "=document.querySelector('.cp-one h1')?.textContent === 'build'"),
        s("ComputerReset", "window.__asked = ''; __w.click('.cp-more button'); setTimeout(() => { __w.click('.c-menu button', 'Reset system, keep my files'); setTimeout(() => { window.__asked = document.querySelector('.c-veil .c-popup h2')?.textContent; __w.click('.c-popup-foot button', 'Reset system'); }, 200); }, 200)", "=window.__asked === 'Reset system?' && !document.querySelector('.c-veil') && !document.querySelector('.c-menu')"),
        // a restart shows at once, and as one thing (the controller's stop,
        // then start) until it runs again; the pill's every word is kept
        s("ComputerRestarting", COMPUTER_RESTART, "=window.__cp?.clicked === 'Restarting…' && window.__cp.busy === 'Restart' && document.querySelector('.cp-one .cp-pill .c-spin') && [...document.querySelectorAll('.cp-acts > button')].every((b) => b.disabled)"),
        s("ComputerRestarted", "", "=(window.__note = window.__cp.said.join(' > ')) && document.querySelector('.cp-one .cp-pill')?.textContent.startsWith('Running · ') && window.__cp.said[0].startsWith('Running') && window.__cp.said[1] === 'Restarting…' && window.__cp.said.slice(2).every((w) => w.startsWith('Running')) && ![...document.querySelectorAll('.cp-acts > button')].some((b) => b.disabled || b.ariaBusy)"),
        s("ComputerRestartRefused", "__w.world({ computerRefuses: true }).then(() => __w.click('.cp-acts button', 'Restart'))", "=document.querySelector('.cp-one .cp-why')?.textContent === 'Could not restart build: that box has as many orders waiting as it takes; try again later' && document.querySelector('.c-toast.error:last-child')?.textContent.startsWith('Could not restart build') && document.querySelector('.cp-one .cp-pill')?.textContent.startsWith('Running') && ![...document.querySelectorAll('.cp-acts > button')].some((b) => b.disabled)"),
        s("ComputerStop", "__w.click('.cp-acts button', 'Stop'); window.__cp.stopping = document.querySelector('.cp-one .cp-pill')?.textContent", "=window.__cp.stopping === 'Stopping…' && document.querySelector('.cp-one .cp-pill')?.textContent === 'Stopped' && !document.querySelector('.cp-one .cp-why') && [...document.querySelectorAll('.cp-acts button')].every((b) => b.textContent !== 'Stop')"),
        s("ComputerStart", "__w.click('.cp-acts button', 'Start'); window.__cp.starting = document.querySelector('.cp-one .cp-pill')?.textContent", "=window.__cp.starting === 'Starting…' && document.querySelector('.cp-one .cp-pill')?.textContent.startsWith('Running') && [...document.querySelectorAll('.cp-acts > button')].some((b) => b.textContent === 'Stop' && !b.disabled)"),
        s("ComputerTrash", "__w.click('.cp-more button'); setTimeout(() => { __w.click('.c-menu button', 'Delete'); setTimeout(() => __w.click('.c-popup-foot button.danger', 'Delete'), 200); }, 200)", "=document.querySelectorAll('.cp-trash c-row').length === 2 && document.querySelectorAll('.cp-page .cp-card:not(.cp-add)').length === 2"),
        s("ComputerPurge", "document.querySelector('.cp-trash').open = true; __w.click('.cp-trash c-row .act', 'Purge'); setTimeout(() => __w.click('.cp-trash c-row .act.danger', 'Purge'), 200)", "=document.querySelectorAll('.cp-trash c-row').length === 1"),
    ]
}

fn answers(command: &str, args: &Value) -> Result<Value, String> {
    match command {
        "computers" => crate::walk_computers::computers(&args["action"]),
        _ => Err(NOT_MINE.into()),
    }
}

// what the real app answers from the device alone (from_device in walk.rs)
fn on_device(command: &str, what: &str) -> bool {
    match command {
        "computers" => what == "known",
        _ => false,
    }
}

// what a step sets of the made-up world
fn set(value: &Value) -> Result<Option<Value>, String> {
    // the controller's computer list not answering, or failing
    if let Some(on) = value["computersHang"].as_bool() {
        crate::walk_computers::LIST_HANGS.store(on, Ordering::SeqCst);
    }
    if let Some(e) = value.get("computersFail") {
        *crate::walk_computers::LIST_FAILS.lock().unwrap_or_else(|e| e.into_inner()) = e.as_str().map(String::from);
    }
    // the CPU the box says: a share, or "unknown"; null is its own again
    if let Some(c) = value.get("computersCpu") {
        *crate::walk_computers::CPU.lock().unwrap_or_else(|e| e.into_inner()) =
            if c.is_null() { None } else if c == "unknown" { Some(Value::Null) } else { Some(c.clone()) };
    }
    // a computer's box, alone, this slow to answer
    if let Some(ms) = value["computersBoxSlow"].as_u64() {
        crate::walk_computers::BOX_MS.store(ms, Ordering::SeqCst);
    }
    // the app connected to the boxes only this much later
    if let Some(ms) = value["computersConnect"].as_u64() {
        *crate::walk_computers::CONNECTS.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now() + Duration::from_millis(ms));
    }
    // no terminal program on this computer
    if let Some(on) = value["noTerminal"].as_bool() {
        crate::walk_computers::NO_TERMINAL.store(on, Ordering::SeqCst);
    }
    // the next change to a computer refused by the controller
    if let Some(on) = value["computerRefuses"].as_bool() {
        crate::walk_computers::REFUSES.store(on, Ordering::SeqCst);
    }
    Ok(None)
}

// Restart on a computer's page, after its reset is through: the pill as
// the click leaves it, the busy button, and each word the pill says after
pub(super) const COMPUTER_RESTART: &str = "setTimeout(() => { const pill = () => document.querySelector('.cp-one .cp-pill')?.textContent; window.__cp = { said: [pill()] };\
  new MutationObserver(() => { const p = pill(); if (p && p !== window.__cp.said.at(-1)) window.__cp.said.push(p); }).observe(document.querySelector('.cp-page'), { childList: true, subtree: true, characterData: true });\
  __w.click('.cp-acts button', 'Restart'); window.__cp.clicked = pill(); window.__cp.busy = document.querySelector('.cp-acts button[aria-busy=true]')?.textContent; }, 1600)";
