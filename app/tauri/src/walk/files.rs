//! The walk's steps of files, and what its made-up account answers them.
//! Seconds: 154
use super::*;

pub(super) const PART: Part = Part {
    desktop: &[(600, desktop)],
    phone: &[(300, phone)],
    answers,
    on_device,
    ..Part::NONE
};

fn desktop() -> Vec<Step> {
    vec![
        s("Files", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Files'), 300)", ".fs-list .fs-row"),
        s("FilesInManager", "document.querySelector('.fs-act button[aria-label=\"Files settings\"]').click(); setTimeout(() => __w.click('.fs-pane c-button button', 'Show in the file manager'), 200)", "=document.querySelector('.files-page c-toggle') && document.querySelector('.files-page c-row').textContent.includes('fuse3')"),
        s("FilesInManagerBack", "__w.click('.files-page c-button button', 'Files')", ".fs-list .fs-row"),
        s("FilesPicked", "import('./screens/files/files.js').then((m) => m.files.look({ details: true })); setTimeout(() => __w.click('.fs-row', 'Lake house plan.md'), 200)", "=document.querySelector('.fs-pane h2')?.textContent === 'Lake house plan.md' && document.querySelectorAll('.fs-row.on').length === 1 && document.querySelector('.fs-act button[aria-label=Delete]')"),
        s("FilesNewFolder", "__w.world({ syncHolds: true }).then(() => { import('./screens/files/files.js').then((m) => m.files.look({ details: false })); __w.click('.fs c-sidebar c-button button'); setTimeout(() => __w.click('.c-menu button', 'Folder'), 200); setTimeout(() => { const f = document.querySelector('.fs-name'); f.value = 'Summer'; f.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); }, 500); })", "=[...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('Summer') && !document.querySelector('.fs-name') && document.querySelector('[data-id=Summer]').classList.contains('on')"),
        s("FilesRename", "(() => { const r = document.querySelector('[data-id=\"lake.jpg\"]'); r.click(); r.focus(); r.dispatchEvent(new KeyboardEvent('keydown', { key: 'F2', bubbles: true })); setTimeout(() => { const f = document.querySelector('.fs-name'); window.__sel = f.value.slice(f.selectionStart, f.selectionEnd); f.value = 'the lake.jpg'; f.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); }, 200) })()", "=window.__sel === 'lake' && [...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('the lake.jpg') && ![...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('lake.jpg')"),
        s("FilesDrag", "(() => { const ev = (t, el, r) => el.dispatchEvent(new PointerEvent(t, { bubbles: true, pointerType: 'mouse', button: 0, clientX: r.left + 90, clientY: r.top + 20 })); const at = (n) => document.querySelector(`[data-id=\"${n}\"]`); at('Budget 2027.csv').click(); at('the lake.jpg').dispatchEvent(new MouseEvent('click', { bubbles: true, ctrlKey: true })); const a = at('the lake.jpg'), to = at('Summer').getBoundingClientRect(); ev('pointerdown', a, a.getBoundingClientRect()); ev('pointermove', document.body, to); window.__ghost = document.querySelector('.fs-ghost')?.textContent + at('Summer').classList.contains('into'); ev('pointerup', document.body, to) })()", "=window.__ghost === '2true' && ![...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('the lake.jpg') && ![...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('Budget 2027.csv') && !document.querySelector('.fs-ghost')"),
        s("FilesInFolder", "document.querySelector('[data-id=Summer]').dispatchEvent(new MouseEvent('dblclick', { bubbles: true }))", "=[...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).join() === 'Summer/Budget 2027.csv,Summer/the lake.jpg' && document.querySelector('.fs-top h1').textContent === 'Summer'"),
        still("FilesSynced", "__w.world({ syncHolds: false })", "=[...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).join() === 'Summer/Budget 2027.csv,Summer/the lake.jpg'", "the folder looks the same once its changes are synced: nothing in it jumps"),
        s("FilesMovePane", "__w.click('.fs-row', 'the lake.jpg'); setTimeout(() => { document.querySelector('.fs-act button[aria-label=Move]').click(); setTimeout(() => __w.click('.fs-dir', 'My files'), 200); }, 200)", "=[...document.querySelectorAll('.fs-dir')].some((d) => d.textContent === 'Recipes')"),
        s("FilesMoved", "__w.click('.fs-pane c-button button')", "=[...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).join() === 'Summer/Budget 2027.csv' && !document.querySelector('.fs-pane .fs-dirs')"),
        s("FilesDelete", "__w.click('.fs-top .up', 'My files'); setTimeout(() => { __w.click('.fs-row', 'Lake house'); document.querySelector('[data-id=\"backup.py\"]').dispatchEvent(new MouseEvent('click', { bubbles: true, ctrlKey: true })); document.querySelector('[data-id=\"backup.py\"]').dispatchEvent(new KeyboardEvent('keydown', { key: 'Delete', bubbles: true })); }, 400)", "=document.querySelector('.fs-foot .t')?.textContent === '2 deleted' && ![...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('Lake house') && ![...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('backup.py')"),
        s("FilesUndo", "__w.click('.fs-foot button', 'Undo')", "=[...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('Lake house') && [...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('backup.py') && document.querySelector('.fs-foot').hidden"),
        s("FilesUploads", "window.dispatchEvent(new CustomEvent('commonty-drop', { detail: 'dropped' }))", "=document.querySelector('[data-id=\"birthday.mp4\"] .fs-bar')?.ariaValueNow === '50' && [...document.querySelectorAll('[data-id=\"bread.jpg\"] .fs-small')].map((b) => b.textContent).join() === 'Keep both,New version,Skip' && document.querySelector('.fs-sending b')?.textContent === '0 of 3'"),
        s("FilesUploadsStop", "document.querySelector('.fs-sending .fs-act button[aria-label=Stop]').click()", "=document.querySelector('.fs-sending').hidden && !document.querySelector('[data-id=\"birthday.mp4\"]')"),
        s("FilesMenu", "import('./screens/files/files.js').then((m) => m.files.pick(['Lake house plan.md', 'bread.jpg', 'dock at dawn.jpg'])); setTimeout(() => document.querySelector('[data-id=\"bread.jpg\"]').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 700, clientY: 380 })), 200)", "=[...document.querySelectorAll('.c-menu button')].map((b) => b.textContent).join() === 'Move,Delete'"),
        s("FilesGrid", "document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })); import('./screens/files/files.js').then((m) => { m.files.pick([]); m.files.look({ grid: true }); })", ".fs-grid .pic"),
        s("FilesTrash", "import('./screens/files/files.js').then((m) => m.files.look({ grid: false })); __w.click('.fs c-sidebar button', 'Trash')", "=document.querySelector('.fs-row .t')?.textContent === 'old list.txt' && document.querySelector('.fs-row .fs-small')?.textContent === 'Put back'"),
        s("FilesPutBack", "__w.click('.fs-row .fs-small', 'Put back')", "=document.querySelector('.fs-none b')?.textContent === 'Trash is empty'"),
        s("FilesSettings", "__w.click('.fs c-sidebar button', 'My files'); setTimeout(() => { document.querySelector('.fs-act button[aria-label=\"Files settings\"]').click(); setTimeout(() => document.querySelector('.fs-set c-toggle button').click(), 200); }, 400)", "=[...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('old list.txt') && ![...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('photos') && [...document.querySelectorAll('.fs c-sidebar button')].some((b) => b.textContent === \"Apps' folders\")"),
        s("FilesApps", "__w.click('.fs c-sidebar button', \"Apps' folders\")", "=[...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).join() === 'git,movies,photos' && document.querySelector('.fs-row .of')?.textContent === 'Git'"),
        s("FileMarkdown", "document.querySelector('.fs-set c-toggle button').click(); setTimeout(() => { import('./screens/files/files.js').then((m) => m.files.look({ set: false })); setTimeout(() => document.querySelector('[data-id=\"Lake house plan.md\"]').dispatchEvent(new MouseEvent('dblclick', { bubbles: true })), 300); }, 500)", "=document.querySelector('.fv-page.md h1')?.textContent === 'Lake house plan'"),
        s("FileCode", "import('./app.js').then((a) => a.go('file', { name: 'backup.py' }))", "=document.querySelectorAll('c-code.fv-page .line').length > 10"),
        s("FileOther", "import('./app.js').then((a) => a.go('file', { name: 'model.blend' }))", "=document.querySelector('.fv-other b')?.textContent === 'model.blend'"),
        // a PDF: its pages moved, turned, deleted, undone; not left without a word, and Save stays here
        s("FilePdf", "import('./app.js').then((a) => { a.go('files', { folder: 'Taxes 2026' }); setTimeout(() => document.querySelector('[data-id=\"Taxes 2026/lease.pdf\"]').dispatchEvent(new MouseEvent('dblclick', { bubbles: true })), 400); })", "=document.querySelectorAll('.pdfv-page').length === 4 && document.querySelector('.pdfv-tile')?.naturalWidth > 0 && document.querySelector('.pdfv').offsetWidth > innerWidth / 2"),
        // read: to a page, larger with the place kept, and a word found in view
        s("FilePdfZoom", "(() => { const i = document.querySelector('.pdfv-where input'); i.value = '3'; i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); const z = document.querySelector('.pdfv-group select'); const to = (v) => { z.value = v; z.dispatchEvent(new Event('change', { bubbles: true })); }; to('2'); window.__big = [document.querySelector('.pdfv-page').offsetWidth, document.querySelector('.pdfv-where input').value]; setTimeout(() => to('wide'), 300); })()", "=document.querySelector('.pdfv-where input').value === '3' && Math.abs(window.__big[0] - 595 * 2 * 96 / 72) < 2 && window.__big[1] === '3' && document.querySelector('.pdfv-pages').scrollWidth <= document.querySelector('.pdfv-pages').clientWidth && document.querySelector('.pdfv-count').textContent === 'of 4'"),
        // its links and its contents list lead on, and Back returns; the web is asked about first
        s("FilePdfList", "document.querySelector('.pdfv-tools button[aria-label=Contents]').click(); setTimeout(() => __w.click('.pdfv-side button', 'Signing'), 300)", "=document.querySelector('.pdfv-where input').value === '4' && document.querySelector('.pdfv-side [aria-current]')?.textContent === 'Signing' && document.querySelector('.pdfv-tools button[aria-label^=Back]').offsetWidth > 0"),
        s("FilePdfLink", "document.querySelector('.pdfv-tools button[aria-label^=Back]').click(); (() => { const i = document.querySelector('.pdfv-where input'); i.value = '1'; i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); })(); setTimeout(() => document.querySelector('.pdfv-links button[title^=https]').click(), 500)", "=document.querySelector('.c-popup h2')?.textContent === 'Open example.org?' && document.querySelector('.c-popup-text').textContent === 'https://example.org/lease'"),
        s("FilePdfLinked", "__w.click('.c-popup-foot button', 'Open'); setTimeout(() => document.querySelector('.pdfv-links button[title=\"Page 4\"]').click(), 300); setTimeout(() => document.querySelector('.pdfv-tools button[aria-label=Contents]').click(), 500)", "=document.querySelector('.pdfv-where input').value === '4' && !document.querySelector('.c-popup') && !document.querySelector('.pdfv c-notice') && document.querySelector('.pdfv-side').hidden"),
        s("FilePdfFind", "(() => { const i = document.querySelector('.pdfv-search input'); i.value = 'page 4'; i.dispatchEvent(new Event('input', { bubbles: true })); i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); })()", "=((m, v) => m && m.top >= v.top && m.bottom <= v.bottom)(document.querySelector('.pdfv-here mark')?.getBoundingClientRect(), document.querySelector('.pdfv-pages').getBoundingClientRect()) && document.querySelector('.pdfv-found').textContent === '1 of 1'"),
        s("FilePdfFirst", "document.querySelector('.pdfv-search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); (() => { const i = document.querySelector('.pdfv-where input'); i.value = '1'; i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); })()", "=!document.querySelector('.pdfv-text mark') && document.querySelector('.pdfv-found').textContent === '' && document.querySelector('.pdfv-where input').value === '1' && document.querySelector('.pdfv-page .pdfv-text')?.textContent === 'Page 1'"),
        s("FilePdfMore", "document.querySelector('.pdfv-acts button[aria-label=More]').click()", "=[...document.querySelectorAll('.c-menu button:enabled .words')].map((w) => w.textContent).join('|') === 'Save a copy|Edit text|Redact|Print'"),
        s("FilePdfPrint", "window.print = () => { window.__paper = [...document.querySelectorAll('.pdfv-print img')].filter((i) => i.naturalWidth > 1000).length; }; if (!document.querySelector('.c-menu')) document.querySelector('.pdfv-acts button[aria-label=More]').click(); setTimeout(() => __w.click('.c-menu button', 'Print'), 200)", "=window.__paper === 4 && !document.querySelector('.c-popup') && document.querySelector('.pdfv-print').offsetHeight === 0"),
        s("FilePdfPages", "__w.click('.pdfv-acts c-button button', 'Pages')", "=[...document.querySelectorAll('.pdfv-small')].map((t) => Number(t.dataset.key) + 1 + 'r' + t.dataset.turn).join(' ') === '1r0 2r0 3r0 4r0' && [...document.querySelectorAll('.pdfv-small img')].filter((i) => i.naturalWidth > 0).length === 4 && [...document.querySelectorAll('.pdfv-arrange c-button button')].map((b) => b.textContent + (b.disabled ? '-' : '')).join() === 'Undo-,Done,Save-,Pick all,Turn left-,Turn right-,Delete-,Add PDF,Save as new PDF-'"),
        s("FilePdfPicked", "(() => { const key = (o) => document.querySelector('.pdfv-small:focus').dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...o })); const t = document.querySelectorAll('.pdfv-small'); t[1].click(); t[2].dispatchEvent(new MouseEvent('click', { shiftKey: true, bubbles: true })); t[1].focus(); key({ key: 'ArrowLeft', altKey: true }); window.__order = [...document.querySelectorAll('.pdfv-small')].map((t) => Number(t.dataset.key) + 1).join(''); window.__kept = document.activeElement === t[1]; key({ key: 'z', ctrlKey: true }); key({ key: 'a', ctrlKey: true }); window.__all = document.querySelectorAll('.pdfv-small[aria-pressed=\"true\"]').length; key({ key: 'Escape' }); })()", "=window.__order === '2314' && window.__kept && window.__all === 4 && !document.querySelector('.pdfv-small[aria-pressed=\"true\"]') && [...document.querySelectorAll('.pdfv-small')].map((t) => Number(t.dataset.key) + 1).join('') === '1234'"),
        s("FilePdfExtracted", "(() => { const t = document.querySelectorAll('.pdfv-small'); t[1].click(); t[2].click(); __w.click('.pdfv-arrange c-button button', 'Save as new PDF'); })()", "=document.querySelector('.pdfv-arrange c-notice')?.textContent.includes('lease (pages 2 to 3).pdf') && !document.querySelector('.pdfv-small[aria-pressed=\"true\"]') && document.querySelectorAll('.pdfv-small').length === 4 && [...document.querySelectorAll('.pdfv-arrange c-button button')].some((b) => b.textContent === 'Done' && !b.disabled)"),
        s("FilePdfAdd", "__w.click('.pdfv-arrange c-button button', 'Add PDF')", "=[...document.querySelectorAll('.c-popup .pdfv-pdfs c-row .title')].map((t) => t.textContent).join() === 'lease.pdf,receipt.pdf,torn.pdf'"),
        s("FilePdfAddTorn", "document.querySelectorAll('.pdfv-pdfs c-row .act')[2].click()", "=document.querySelector('.c-popup c-notice.warn')?.textContent.includes('torn.pdf') && document.querySelectorAll('.pdfv-small').length === 4"),
        s("FilePdfAdded", "document.querySelectorAll('.pdfv-pdfs c-row .act')[1].click()", "=!document.querySelector('.c-popup') && [...document.querySelectorAll('.pdfv-small')].map((t) => t.ariaLabel).slice(4).join() === 'Page 5, page 1 of receipt.pdf,Page 6, page 2 of receipt.pdf' && document.querySelectorAll('.pdfv-small[aria-pressed=\"true\"]').length === 2 && [...document.querySelectorAll('.pdfv-small img')].filter((i) => i.naturalWidth > 0).length === 6"),
        s("FilePdfAddUndone", "__w.click('.pdfv-arrange c-button button', 'Undo')", "=document.querySelectorAll('.pdfv-small').length === 4 && [...document.querySelectorAll('.pdfv-arrange c-button button')].some((b) => b.textContent === 'Done' && !b.disabled)"),
        s("FilePdfMoved", "(() => { const t = document.querySelector('.pdfv-small'); t.focus(); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', altKey: true, bubbles: true })); document.querySelectorAll('.pdfv-small')[0].click(); __w.click('.pdfv-arrange c-button button', 'Turn right'); })()", "=[...document.querySelectorAll('.pdfv-small')].map((t) => Number(t.dataset.key) + 1 + 'r' + t.dataset.turn).join(' ') === '2r1 1r0 3r0 4r0' && document.querySelector('.pdfv-arrange').textContent.includes('Cancel')"),
        s("FilePdfDelete", "__w.click('.pdfv-small:nth-of-type(3)'); __w.click('.pdfv-small'); __w.click('.pdfv-arrange c-button button', 'Delete')", "=document.querySelector('.c-popup h2')?.textContent === 'Delete page 3?'"),
        s("FilePdfUndo", "__w.click('.c-popup-foot .danger'); setTimeout(() => { window.__gone = document.querySelectorAll('.pdfv-small').length; __w.click('.pdfv-arrange c-button button', 'Undo'); }, 200)", "=window.__gone === 3 && [...document.querySelectorAll('.pdfv-small')].map((t) => Number(t.dataset.key) + 1 + 'r' + t.dataset.turn).join(' ') === '2r1 1r0 3r0 4r0'"),
        // to the next file, with the pages changed: asked too
        s("FilePdfNext", "document.querySelector('.fv-bar .next button').click()", "=document.querySelector('.c-popup h2')?.textContent === 'Discard your changes?' && document.querySelector('.fv-bar .name').textContent === 'lease.pdf'"),
        s("FilePdfAsks", "__w.click('.c-popup-foot .quiet'); setTimeout(() => __w.click('c-header .home'), 200)", "=document.querySelector('.c-popup h2')?.textContent === 'Discard your changes?' && [...document.querySelectorAll('.pdfv-small')].map((t) => Number(t.dataset.key) + 1 + 'r' + t.dataset.turn).join(' ') === '2r1 1r0 3r0 4r0'"),
        s("FilePdfSaved", "__w.click('.c-popup-foot .quiet'); setTimeout(() => __w.click('.pdfv-arrange c-button button', 'Save'), 200)", "=document.querySelector('.pdfv-said')?.textContent === 'Saved' && [...document.querySelectorAll('.pdfv-small')].map((t) => Number(t.dataset.key) + 1 + 'r' + t.dataset.turn).join(' ') === '1r0 2r0 3r0 4r0' && !document.querySelector('.c-popup')"),
        s("FilePdfRead", "__w.click('.pdfv-arrange c-button button', 'Done')", "=document.querySelector('.pdfv-page .pdfv-text')?.textContent === 'Page 2' && document.querySelector('.pdfv-page').style.aspectRatio.replaceAll(' ', '') === '842/595' && document.querySelector('.pdfv-tile')?.naturalWidth > 0"),
        // a word highlighted by a click, saved, still there for reading
        s("FilePdfMark", "__w.click('.pdfv-acts c-button button', 'Mark'); setTimeout(() => { const t = document.querySelector('.pdfv-marks'); t.focus(); for (const key of ['ArrowRight', 'Enter']) t.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true })); }, 600)", "=document.querySelectorAll('.pdfv-mark').length === 1 && document.querySelector('.pdfv-mark i').offsetWidth > 20 && [...document.querySelectorAll('.pdfv-marking c-button button')].map((b) => b.textContent + (b.disabled ? '-' : '')).join() === 'Undo,Cancel,Save,Comment,Delete' && document.querySelector('.pdfv-marking c-tabs').offsetWidth > 0"),
        // a note put where the keyboard is, its words typed
        s("FilePdfNote", "__w.click('.pdfv-marking c-tabs button', 'Note'); setTimeout(() => { const t = document.querySelectorAll('.pdfv-marks')[1]; t.focus(); for (const key of ['ArrowRight', 'Enter']) t.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true })); setTimeout(() => { document.querySelector('.c-popup textarea').value = 'Ask Anna\\nabout this'; }, 200); }, 200)", "=document.querySelector('.c-popup textarea')?.value.includes('Anna') && document.querySelector('.c-popup h2').textContent === 'Note'"),
        s("FilePdfNoted", "__w.click('.c-popup-foot c-button button', 'Add')", "=document.querySelectorAll('.pdfv-sign').length === 1 && document.querySelector('.pdfv-sign').offsetWidth > 8 && !document.querySelector('.c-popup')"),
        s("FilePdfDrawn", "__w.click('.pdfv-marking c-tabs button', 'Draw'); setTimeout(() => { const l = document.querySelectorAll('.pdfv-marks')[1], r = l.getBoundingClientRect(); l.setPointerCapture = () => {}; const at = (type, x, y) => l.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, button: 0, clientX: r.left + x, clientY: r.top + y })); at('pointerdown', 40, 60); for (let i = 1; i < 20; i++) at('pointermove', 40 + i * 5, 60 + (i % 5) * 4); at('pointerup', 140, 60); }, 200)", "=document.querySelectorAll('.pdfv-marks svg polyline').length === 1 && document.querySelector('.pdfv-marks svg').getBoundingClientRect().width > 100"),
        s("FilePdfText", "__w.click('.pdfv-marking c-tabs button', 'Text'); setTimeout(() => { const t = document.querySelectorAll('.pdfv-marks')[1]; t.focus(); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); setTimeout(() => { document.querySelector('.c-popup textarea').value = 'Paid by Zoë'; __w.click('.c-popup-foot c-button button', 'Add'); }, 200); }, 200)", "=document.querySelector('.pdfv-marks text')?.textContent === 'Paid by Zoë' && !document.querySelector('.c-popup')"),
        s("FilePdfStamp", "__w.click('.pdfv-marking c-tabs button', 'Stamp'); setTimeout(() => { const t = document.querySelectorAll('.pdfv-marks')[1]; t.focus(); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); setTimeout(() => __w.click('.pdfv-ready c-button button', 'Paid'), 200); }, 200)", "=document.querySelector('.c-popup h2')?.textContent === 'Stamp' && document.querySelector('.c-popup c-field input').value === 'PAID' && document.querySelector('.c-popup c-check input').checked && document.querySelectorAll('.pdfv-ready c-button').length === 5"),
        s("FilePdfStamped", "__w.click('.c-popup-foot c-button button', 'Add')", "=document.querySelector('.pdfv-marks rect')?.getBoundingClientRect().width > 40 && document.querySelector('.pdfv-marks rect').parentElement.querySelectorAll('text').length === 2 && !document.querySelector('.c-popup')"),
        s("FilePdfSign", "__w.click('.pdfv-marking c-tabs button', 'Signature'); setTimeout(() => { const t = document.querySelectorAll('.pdfv-marks')[1]; t.focus(); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); setTimeout(() => { const l = document.querySelector('.pdfv-pad'), r = l.getBoundingClientRect(); l.setPointerCapture = () => {}; const at = (type, x, y) => l.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, button: 0, clientX: r.left + x, clientY: r.top + y })); at('pointerdown', 40, 90); for (let i = 1; i < 30; i++) at('pointermove', 40 + i * 8, 90 - (i % 6) * 9); at('pointerup', 280, 90); }, 200); }, 200)", "=document.querySelector('.pdfv-pad polyline')?.getBoundingClientRect().width > 150 && [...document.querySelectorAll('.c-popup-foot c-button button')].map((b) => b.textContent + (b.disabled ? '-' : '')).join() === 'Clear,Cancel,Add'"),
        s("FilePdfSigned", "__w.click('.c-popup-foot c-button button', 'Add')", "=document.querySelectorAll('.pdfv-marks svg polyline').length === 2 && !document.querySelector('.c-popup')"),
        s("FilePdfMarked", "__w.click('.pdfv-marking c-button button', 'Save'); setTimeout(() => __w.click('.pdfv-marking c-button button', 'Done'), 500)", "=document.querySelectorAll('.pdfv-mark').length === 6 && document.querySelector('.pdfv-says')?.ariaLabel.includes('Ask Anna') && !document.querySelector('.pdfv-marking') && document.querySelector('.pdfv-search').offsetWidth > 0"),
        s("FilePdfFill", "__w.click('.pdfv-acts c-button button', 'Fill in'); setTimeout(() => { __w.click('.pdfv-marking c-button button', 'Next'); setTimeout(() => { const i = document.activeElement; i.value = 'Zoë Vale'; i.dispatchEvent(new Event('input', { bubbles: true })); }, 700); }, 400)", "=document.querySelector('.pdfv-place input')?.ariaLabel === 'Full name' && document.querySelector('.pdfv-place input').offsetWidth > 60 && document.querySelector('.pdfv-said').textContent === '1 of 1 filled in' && [...document.querySelectorAll('.pdfv-marking c-button button')].map((b) => b.textContent + (b.disabled ? '-' : '')).join() === 'Undo,Next-,Cancel,Save'"),
        s("FilePdfFilled", "__w.click('.pdfv-marking c-button button', 'Save')", "=document.querySelector('.pdfv-said')?.textContent === 'Saved' && document.querySelector('.pdfv-place input').value === 'Zoë Vale' && !document.querySelector('.pdfv-kept') && ((p, i) => Math.abs(p.top - i.top) < 1 && Math.abs(p.bottom - i.bottom) < 1)(document.querySelector('.pdfv-place').getBoundingClientRect(), document.querySelector('.pdfv-place input').getBoundingClientRect())"),
        s("FilePdfRedact", "__w.click('.pdfv-marking c-button button', 'Done'); setTimeout(() => { document.querySelector('.pdfv-acts button[aria-label=More]').click(); setTimeout(() => __w.click('.c-menu button', 'Redact'), 200); }, 200); setTimeout(() => { const t = document.querySelectorAll('.pdfv-cover')[1]; t.focus(); for (const key of ['ArrowRight', 'Enter']) t.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true })); }, 1100)", "=document.querySelectorAll('.pdfv-covered').length === 1 && document.querySelector('.pdfv-covered').offsetWidth > 20 && document.querySelector('.pdfv-said').textContent === '1 covered, on 1 page' && [...document.querySelectorAll('.pdfv-marking c-button')].filter((b) => !b.hidden).map((b) => b.textContent).join() === 'Undo,Cancel,Save'"),
        s("FilePdfRedacted", "__w.click('.pdfv-marking c-button button', 'Save')", "=document.querySelector('.c-popup h2')?.textContent === 'Save the redacted PDF' && document.querySelector('.pdfv-left')?.textContent.includes('“Page” on page') && document.querySelector('.c-popup').textContent.includes('lease (redacted).pdf') && [...document.querySelectorAll('.c-popup-foot button')].map((b) => b.textContent).join() === 'Back,Replace original,Save'"),
        s("FilePdfRedactedKept", "__w.click('.c-popup-foot button', 'Save')", "=!document.querySelector('.c-popup') && !document.querySelector('.pdfv-cover') && document.querySelector('.pdfv-wrong c-notice')?.textContent.includes('lease (redacted).pdf') && document.querySelector('.pdfv-search').offsetWidth > 0"),
        // a line of the page's own text changed, seen on the page and then saved
        s("FilePdfRetype", "document.querySelector('.pdfv-acts button[aria-label=More]').click(); setTimeout(() => __w.click('.c-menu button', 'Edit text'), 200); setTimeout(() => document.querySelector('.pdfv-lines button').click(), 1200)", "=document.querySelector('.c-popup textarea')?.value.length > 2 && document.querySelector('.c-popup h2').textContent === 'Change this line' && document.querySelector('.pdfv-lines button').offsetWidth > 20"),
        s("FilePdfRetyped", "document.querySelector('.c-popup textarea').value = 'New words'; __w.click('.c-popup-foot c-button button', 'Change')", "=!document.querySelector('.c-popup') && document.querySelector('.pdfv-retyped')?.ariaLabel === 'New words' && document.querySelector('.pdfv-said').textContent === '1 line changed'"),
        s("FilePdfRetypedKept", "__w.click('.pdfv-marking c-button button', 'Save'); setTimeout(() => __w.click('.pdfv-marking c-button button', 'Done'), 1200)", "=!document.querySelector('.pdfv-marking') && !document.querySelector('.pdfv-lines') && document.querySelector('.pdfv-text')?.textContent.includes('New words')"),
        // and Delete in a PDF is its viewer's: the file is still there
        s("FilePdfLeft", "for (const key of ['Delete', 'ArrowRight', 'Escape']) document.querySelector('.pdfv').dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true })); document.querySelector('.fv-act button[aria-label=Back]').click()", "=!document.querySelector('.pdfv') && [...document.querySelectorAll('.fs-row.on')].map((r) => r.dataset.id).join() === 'Taxes 2026/lease.pdf'"),
        // Files looks through its own names from the header, as Git does
        s("FilesSearch", "__w.type('c-header .search input', 'lake'); document.querySelector('c-header .search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))", "=!!document.querySelector('.fs-body [data-id]') && [...document.querySelectorAll('.fs-body [data-id]')].every((r) => r.dataset.id.toLowerCase().includes('lake')) && !document.querySelector('.results')"),
        s("FilesBuckets", "import('./app.js').then((a) => { a.go('files'); setTimeout(() => __w.click('.fs c-sidebar button', 'Buckets'), 400); })", "=document.querySelectorAll('.buckets c-row').length >= 1 && document.querySelector('.buckets form')"),
        // and a screen with no search of its own looks through every app
        s("Search", "import('./app.js').then((a) => { a.go('settings'); setTimeout(() => { __w.type('c-header .search input', 'lake'); document.querySelector('c-header .search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' })); }, 400); })", ".results .hit"),
    ]
}

fn phone() -> Vec<Step> {
    vec![
        s("PhoneFiles", "__w.home('Files')", ".fs-list .fs-row"),
        s("PhoneFilesUploads", "window.dispatchEvent(new CustomEvent('commonty-drop', { detail: 'dropped' }))", ".fs-sending:not([hidden]) .fs-bar"),
        s("PhoneFilesPicked", "document.querySelector('.fs-sending .fs-act button[aria-label=Stop]').click(); import('./screens/files/files.js').then((m) => m.files.pick(['bread.jpg', 'Lease.pdf']))", "=document.querySelector('.fs-top .many')?.textContent === '2 selected'"),
        s("PhoneFilesMove", "document.querySelector('.fs-act button[aria-label=Move]').click()", "=[...document.querySelectorAll('.fs-dir')].some((d) => d.textContent === 'Recipes')"),
        s("PhoneFilesFolder", "__w.click('.fs-dir', 'Recipes'); setTimeout(() => { __w.click('.fs-pane c-button button'); setTimeout(() => document.querySelector('[data-id=Recipes]').dispatchEvent(new PointerEvent('click', { bubbles: true, pointerType: 'touch' })), 200); }, 200)", "=[...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('Recipes/Lease.pdf') && document.querySelector('c-header').classList.contains('sub')"),
        s("PhoneFilesDelete", "document.querySelector('[data-id=\"Recipes/bread.jpg\"] .fs-more').click(); setTimeout(() => __w.click('.c-menu button', 'Delete'), 200)", "=document.querySelector('.fs-foot .t')?.textContent === 'bread.jpg deleted'"),
        s("PhoneFilesGrid", "__w.click('.fs-foot button', 'Undo'); __w.click('c-header .home'); setTimeout(() => import('./screens/files/files.js').then((m) => { m.files.pick([]); m.files.look({ grid: true }); }), 400)", ".fs-grid .pic"),
        s("PhoneFile", "import('./screens/files/files.js').then((m) => m.files.look({ grid: false })); import('./app.js').then((a) => a.go('file', { name: 'Lake house plan.md' }))", ".fv-page.md h1"),
        s("PhoneFilePdf", "import('./app.js').then((a) => a.go('file', { name: 'Taxes 2026/lease.pdf' })); setTimeout(() => __w.click('.pdfv-acts c-button button', 'Pages'), 900)", "=[...document.querySelectorAll('.pdfv-small img')].some((i) => i.naturalWidth > 0) && document.documentElement.scrollWidth <= innerWidth"),
    ]
}

fn answers(command: &str, args: &Value) -> Result<Value, String> {
    let text = |k: &str| args[k].as_str().unwrap_or_default().to_string();
    match command {
        "list_things" => Ok(list_things(args["space"].as_str())),
        "open_thing" => open_thing(text("name")),
        "files" => {
            let space = world().space.clone();
            match space {
                Some(space) => Ok(json!({ "things": list_things(Some(&space)), "folders": [] })),
                None => crate::walk_files::files(&args["action"]),
            }
        }
        "open_pdf" | "open_mail_pdf" => crate::walk_pdf::open(),
        "pdf" => crate::walk_pdf::handle(&args["action"]),
        _ => Err(NOT_MINE.into()),
    }
}

// what the real app answers from the device alone (from_device in walk.rs)
fn on_device(command: &str, _what: &str) -> bool {
    matches!(command, "list_things" | "open_thing" | "files" | "open_pdf" | "open_mail_pdf" | "pdf")
}

pub(crate) fn files_apps() -> bool { world().files_apps }
pub(crate) fn held_by_a_sync() {
    while world().sync_holds { std::thread::sleep(std::time::Duration::from_millis(20)); }
}

pub(super) fn things() -> Value {
    if world().empty {
        return json!([]);
    }
    let day = 86400;
    let t = now();
    json!([
        { "name": "Photos/lake-sunset.jpg", "size": 4_200_000, "time": t - 600 },
        { "name": "Photos/dock.jpg", "size": 3_800_000, "time": t - 900 },
        { "name": "Taxes 2026/lease.pdf", "size": 880_000, "time": t - 22 * day },
        { "name": "notes.txt", "size": 1_200, "time": t - 2 * day },
        { "name": "budget.xlsx", "size": 64_000, "time": t - 31 * day },
    ])
}

pub(super) fn list_things(space: Option<&str>) -> Value {
    let picked = world().space.clone();
    match space.or(picked.as_deref()).filter(|s| !s.is_empty()) {
        None => things(),
        Some(id) if id == "b1".repeat(32) => json!([{ "name": "Design/overview.txt", "namespace": "d1".repeat(32), "size": 24, "time": now() }]),
        Some(_) => json!([]),
    }
}

/// The files of the shared space that is picked; None in one's own
pub(crate) fn of_a_space() -> Option<Value> {
    let picked = world().space.is_some();
    picked.then(|| list_things(None))
}

pub(super) fn open_thing(name: String) -> Result<Value, String> {
    if world().space.is_some() {
        return if name == "Design/overview.txt" { Ok(json!({ "name": name, "size": 24, "text": "Acme's private design" })) }
            else { Err("no such shared file".into()) };
    }
    match name.as_str() {
        n if crate::walk_files::text(n).is_some() => Ok(json!({ "name": name, "size": 900, "text": crate::walk_files::text(n) })),
        "notes.txt" => Ok(json!({ "name": name, "size": 1200, "text": "Box setup\n\n- plug in the stick\n- network cable\n- power\n" })),
        _ => Ok(json!({ "name": name, "size": 4_200_000, "text": null })),
    }
}
