//! The walk's steps of passwords, and what its made-up account answers them.
//! Seconds: 143
use super::*;

pub(super) const PART: Part = Part {
    desktop: &[(1500, desktop)],
    phone: &[(600, phone)],
    answers,
    ..Part::NONE
};

fn desktop() -> Vec<Step> {
    vec![
        // Passwords (docs/design/passwords.md): on Home from the start, before it is turned on; its first
        // use sets it up in the app (the PIN, then the list, with a one-time code read off the page); its
        // settings are its own page (no tab in Settings, the old link opens it); turning it off here
        // leaves the tile and the next use is a first one again
        still("PasswordsOff", "import('./app.js').then((m) => m.go('home'))", "=!!document.querySelector('.apps .app[data-key=passwords]')", "the section starts from Home, where Passwords is"),
        s("PasswordsFirstUse", "__w.click('.apps .app[data-key=passwords]')", "=document.querySelector('.locked.over .state')?.textContent.includes('Set up Passwords') && !!document.querySelector('.locked.over form c-button')"),
        // the first use holds nothing: the first screen with its three actions, the sidebar with All picked and no
        // Items, Sends or Emergency; a login is added from it, the list and its detail follow, search that
        // finds nothing says so, "/" goes to the search, and the settings page holds Emergency access
        s("PasswordsStarted", "__w.type('.locked.over c-pin input', '123456'); __w.click('.locked.over form c-button button')", "=document.querySelector('.pw-first h1')?.textContent === 'Your passwords start here' && document.querySelectorAll('.pw-act').length === 3 && new Set([...document.querySelectorAll('.pw-act')].map((c) => Math.round(c.getBoundingClientRect().top))).size === 1 && getComputedStyle(document.querySelector('.pw-listcol')).display === 'none' && document.querySelector('c-sidenav [aria-selected=true]')?.textContent.includes('All') && !/\\b(Items|Sends|Emergency)\\b/.test(document.querySelector('.pw').innerText) && !document.querySelector('.locked.over')"),
        s("PasswordsAddLogin", "__w.click('.pw-act c-button', 'Add a login')", "=!!document.querySelector('.pw-name-input')"),
        s("PasswordsSaved", "__w.type('.pw-name-input', 'Bank'); __w.click('.pw-ihead c-button', 'Save')", "=/^\\d{3} \\d{3}$/.test(document.querySelector('.pw-totp')?.textContent ?? '') && document.querySelector('c-listitem[aria-selected=true] .title')?.textContent === 'Bank' && document.querySelector('c-sidenav [aria-selected=true] .count')?.textContent === '1'"),
        s("PasswordsSearchNone", "__w.type('#pw-search input', 'zzzz')", "=document.querySelector('c-empty b')?.textContent === 'Nothing matches “zzzz”' && !!document.querySelector('c-empty c-button')"),
        s("PasswordsSearchClear", "__w.click('c-empty c-button')", "=!!document.querySelector('c-listitem') && !document.querySelector('c-empty')"),
        // edit in place, the generator beside the password: its panel holds a generated password, Use this
        // puts it in the field (20 characters), and Cancel leaves the item as it was
        still("PasswordsPick", "__w.click('c-listitem')", "=document.querySelector('c-listitem[aria-selected=true] .title')?.textContent === 'Bank' && !!document.querySelector('.pw-ihead c-button')", "Passwords opens with its first item picked: a click on it keeps it"),
        s("PasswordsEdit", "__w.click('.pw-ihead c-button', 'Edit')", "=document.querySelectorAll('.pw-form c-field').length >= 5 && !!document.querySelector('.pw-pwrow c-button') && !document.querySelector('.pw-genpanel')"),
        s("PasswordsGenerate", "__w.click('.pw-pwrow c-button')", "=document.querySelector('.pw-genpanel .pw-gen')?.textContent.length === 20 && !!document.querySelector('.pw-genpanel c-slider') && !!document.querySelector('.pw-genpanel c-meter')"),
        s("PasswordsUse", "__w.click('.pw-genpanel c-button', 'Use this')", "=!document.querySelector('.pw-genpanel') && document.querySelector('.pw-pwrow c-field').value.length === 20 && !document.querySelector('.pw-unsaved').hidden"),
        // the password was changed by Use this, so Cancel asks; Discard leaves the item as it was
        s("PasswordsCancel", "__w.click('.pw-ihead c-button', 'Cancel')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsCancelDiscard", "__w.click('.c-popup c-button', 'Discard')", "=!document.querySelector('.c-popup') && !document.querySelector('.pw-form') && document.querySelector('c-listitem[aria-selected=true] .title')?.textContent === 'Bank'"),
        // the keys: n starts a new item (its name field is there), the arrows and Enter move along the list
        // saving an edit: Edit, Save puts the item back to its detail with a "Saved" said
        s("PasswordsEditSave", "__w.click('.pw-ihead c-button', 'Edit')", "=!!document.querySelector('.pw-form')"),
        s("PasswordsSaveDone", "__w.click('.pw-ihead c-button', 'Save')", "=!document.querySelector('.pw-form') && !!document.querySelector('c-copyfield') && /Saved/.test(document.body.innerText)"),
        s("PasswordsKeyN", "document.activeElement?.blur(); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'n', bubbles: true }))", "=!!document.querySelector('.pw-name-input') && !document.querySelector('c-listitem[aria-selected=true]')"),
        s("PasswordsKeyNCancel", "__w.click('.pw-ihead c-button', 'Cancel')", "=!document.querySelector('.pw-form')"),
        still("PasswordsKeyEnter", "document.activeElement?.blur(); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))", "=document.querySelector('c-listitem[aria-selected=true] .title')?.textContent === 'Bank'", "Cancel picked the item again: Enter must leave it picked"),
        // c copies the picked item's password, really, and it is gone after its time; one copied by another
        // program meanwhile stays
        s("PasswordsKeyC", "document.activeElement?.blur(); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'c', bubbles: true })); window.__clip = (put) => import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'walk_clipboard', put } })); setTimeout(() => __clip().then((t) => { window.__had = t; }), 500)", "=/Password copied/.test(document.body.innerText) && typeof __had === 'string' && __had.length > 5"),
        s("PasswordsCopyGone", "window.__now = 1; setTimeout(() => __clip().then((t) => { window.__now = t; }), 2600)", "=__now === null"),
        s("PasswordsCopyOthers", "window.__now = 1; document.dispatchEvent(new KeyboardEvent('keydown', { key: 'c', bubbles: true })); setTimeout(() => __clip('from elsewhere'), 500); setTimeout(() => __clip().then((t) => { window.__now = t; }), 3200)", "=__now === 'from elsewhere'"),
        // u the username, by the page: the walk's page may refuse the clipboard, so either answer proves the key
        // reached copy(), and the toast names what was copied
        s("PasswordsKeyU", "document.activeElement?.blur(); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'u', bubbles: true }))", "=/Username (copied|could not be copied)/.test(document.body.innerText)"),
        // the arrows: the walk's world holds one item, so ArrowDown and ArrowUp keep it picked (they stop at the ends)
        still("PasswordsArrows", "document.activeElement?.blur(); for (const k of ['ArrowDown', 'ArrowDown', 'ArrowUp']) document.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true }))", "=document.querySelector('c-listitem[aria-selected=true] .title')?.textContent === 'Bank' && document.querySelectorAll('c-listitem').length === 1", "one item: the arrows stop at the ends and keep it picked"),
        // two logins (Cafe is asked for): ArrowDown moves to the next, ArrowUp back, and they stop at the ends
        s("PasswordsMore", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'more' } }).then(() => m.go('home')))", "=!!document.querySelector('.apps .app[data-key=passwords]')"),
        s("PasswordsTwoItems", "__w.click('.apps .app[data-key=passwords]')", "=document.querySelectorAll('c-listitem').length === 2"),
        s("PasswordsArrowDown", "document.activeElement?.blur(); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true })); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }))", "=document.querySelector('c-listitem[aria-selected=true] .title')?.textContent === 'Cafe'"),
        s("PasswordsArrowUp", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true }))", "=document.querySelector('c-listitem[aria-selected=true] .title')?.textContent === 'Bank'"),
        s("PasswordsSlash", "document.activeElement?.blur(); document.dispatchEvent(new KeyboardEvent('keydown', { key: '/', bubbles: true }))", "=!!document.activeElement?.closest('#pw-search')"),
        // an entry or a Send being typed and not saved: leaving it any way asks first (Save, Discard, Keep
        // editing); nothing changed asks nothing; another app and back keeps it, the Passwords closing drops it
        still("PasswordsPickBank", "__w.click('c-listitem', 'Bank')", "=document.querySelector('.pw-it h1')?.textContent === 'Bank'", "ArrowUp picked it: a click on it keeps it"),
        // an item's file goes where the person says
        s("PasswordsAttachment", "__w.kept('key.txt'); [...document.querySelectorAll('.pw c-row')].find((r) => r.querySelector('.title').textContent === 'key.txt').querySelectorAll('.act').forEach((b) => { if (b.textContent === 'Save') b.click(); })", "=window.__kept?.text === 'the spare key'"),
        s("PasswordsCleanEdit", "__w.click('.pw-ihead c-button', 'Edit')", "=!!document.querySelector('.pw-name-input')"),
        s("PasswordsCleanCancel", "__w.click('.pw-ihead c-button', 'Cancel')", "=!document.querySelector('.pw-name-input') && !document.querySelector('.c-popup')"),
        s("PasswordsTyped", "__w.click('.pw-ihead c-button', 'Edit'); __w.type('.pw-name-input', 'Bank 2')", "=document.querySelector('.pw-name-input')?.value === 'Bank 2'"),
        s("PasswordsCancelAsks", "__w.click('.pw-ihead c-button', 'Cancel')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?' && ['Save', 'Discard', 'Keep editing'].every((t) => [...document.querySelectorAll('.c-popup c-button')].some((b) => b.textContent.trim() === t)) && document.querySelector('.pw-name-input')?.value === 'Bank 2'"),
        s("PasswordsKeep", "__w.click('.c-popup c-button', 'Keep editing')", "=!document.querySelector('.c-popup') && document.querySelector('.pw-name-input')?.value === 'Bank 2'"),
        s("PasswordsNewAsks", "__w.click('.pw-top c-button', 'New')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?' && document.querySelector('.pw-name-input')?.value === 'Bank 2'"),
        s("PasswordsKeepNew", "__w.click('.c-popup c-button', 'Keep editing')", "=!document.querySelector('.c-popup')"),
        s("PasswordsTabAsks", "__w.click('c-sidenav button', 'Logins')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsKeepTab", "__w.click('.c-popup c-button', 'Keep editing')", "=!document.querySelector('.c-popup') && document.querySelector('c-sidenav [aria-selected=true]')?.textContent.includes('All')"),
        s("PasswordsLockAsks", "import('./app.js').then((m) => m.lock())", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsKeepLock", "__w.click('.c-popup c-button', 'Keep editing')", "=!document.querySelector('.c-popup') && !!document.querySelector('.pw-name-input')"),
        s("PasswordsCloseAsks", "window.dispatchEvent(new CustomEvent('commonty-leaving', { detail: 'close' }))", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsKeepClose", "__w.click('.c-popup c-button', 'Keep editing')", "=!document.querySelector('.c-popup') && !!document.querySelector('.pw-name-input')"),
        s("PasswordsAnotherApp", "import('./app.js').then((m) => m.go('home'))", "=!document.querySelector('.c-popup') && !!document.querySelector('.apps .app[data-key=passwords]')"),
        s("PasswordsBack", "__w.click('.apps .app[data-key=passwords]')", "=document.querySelector('.pw-name-input')?.value === 'Bank 2' && !document.querySelector('.c-popup')"),
        s("PasswordsDiscardAsk", "__w.click('.pw-ihead c-button', 'Cancel')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsDiscard", "__w.click('.c-popup c-button', 'Discard')", "=!document.querySelector('.c-popup') && !document.querySelector('.pw-name-input') && document.querySelector('.pw-it h1')?.textContent === 'Bank'"),
        s("PasswordsTypedAgain", "__w.click('.pw-ihead c-button', 'Edit'); __w.type('.pw-name-input', 'Bank 3'); __w.click('.pw-ihead c-button', 'Cancel')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsSaveIt", "__w.click('.c-popup c-button', 'Save')", "=!document.querySelector('.c-popup') && !document.querySelector('.pw-name-input') && /Saved/.test(document.body.innerText)"),
        s("PasswordsSendTyped", "__w.click('c-sidenav button', 'Shared links')", "=!!document.querySelector('#pw-list c-empty c-button')"),
        s("PasswordsSendNew", "__w.click('#pw-list c-empty c-button')", "=!!document.querySelector('.pw-name-input')"),
        s("PasswordsSendTypedText", "__w.type('.pw-name-input', 'Note'); __w.click('.pw-ihead c-button', 'Cancel')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this Send?' && !!document.querySelector('.pw-name-input')"),
        s("PasswordsSendDiscard", "__w.click('.c-popup c-button', 'Discard')", "=!document.querySelector('.c-popup') && !document.querySelector('.pw-name-input')"),
        s("PasswordsItemsTab", "__w.click('c-sidenav button', 'All')", "=document.querySelector('c-sidenav [aria-selected=true]')?.textContent.includes('All') && !!document.querySelector('.pw-ihead c-button')"),
        // a save that worked counts as saved though the list cannot be read again; two questions are one; typed during
        // a slow save stays (a new entry's second save carries the id the first one got); Save pressed twice saves once
        s("PasswordsEditForFail", "__w.click('.pw-ihead c-button', 'Edit'); __w.type('.pw-name-input', 'Bank 7'); import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'breakItems' } }))", "=document.querySelector('.pw-name-input')?.value === 'Bank 7'"),
        s("PasswordsTabAsksAgain", "__w.click('c-sidenav button', 'Logins')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsSaveListFails", "__w.click('.c-popup c-button', 'Save')", "=!document.querySelector('.c-popup') && !document.querySelector('.pw-name-input') && document.querySelector('c-sidenav [aria-selected=true]')?.textContent.includes('Logins')"),
        s("PasswordsBackToItems", "__w.click('c-sidenav button', 'All')", "=document.querySelector('c-sidenav [aria-selected=true]')?.textContent.includes('All') && !!document.querySelector('.pw-ihead c-button')"),
        s("PasswordsOneQuestion", "__w.click('.pw-ihead c-button', 'Edit'); __w.type('.pw-name-input', 'Bank 8'); for (let i = 0; i < 3; i++) window.dispatchEvent(new CustomEvent('commonty-leaving', { detail: 'lock' }))", "=document.querySelectorAll('.c-popup').length === 1 && document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsOneAnswer", "__w.click('.c-popup c-button', 'Keep editing')", "=document.querySelectorAll('.c-popup').length === 0 && document.querySelector('.pw-name-input')?.value === 'Bank 8'"),
        s("PasswordsDiscardEight", "__w.click('.pw-ihead c-button', 'Cancel')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsDiscardEightDone", "__w.click('.c-popup c-button', 'Discard')", "=!document.querySelector('.c-popup') && !document.querySelector('.pw-name-input')"),
        still("PasswordsSlowOn", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'slow', on: true } }))", "=true", "only the walk's storage grows slow: nothing on the page says so"),
        s("PasswordsNewForSlow", "__w.click('.pw-top c-button', 'New')", "=!!document.querySelector('.pw-name-input')"),
        s("PasswordsSlowSave", "__w.type('.pw-name-input', 'N1'); __w.click('.pw-ihead c-button', 'Save'); __w.click('.pw-ihead c-button', 'Save'); __w.type('.pw-name-input', 'N1!')", "=/Saved/.test(document.body.innerText) && document.querySelector('.pw-name-input')?.value === 'N1!'"),
        s("PasswordsSlowCounts", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'counts' } }).then((c) => { document.body.dataset.saves = c.saves; document.body.dataset.lastId = c.lastId; }))", "=document.body.dataset.lastId === '' && Number(document.body.dataset.saves) >= 1"),
        s("PasswordsSlowStillDirty", "document.body.dataset.before = document.body.dataset.saves; __w.click('.pw-ihead c-button', 'Cancel')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsSlowSaveAgain", "__w.click('.c-popup c-button', 'Save')", "=!document.querySelector('.c-popup') && !document.querySelector('.pw-name-input')"),
        s("PasswordsSlowCountsAgain", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'counts' } }).then((c) => { document.body.dataset.saves = c.saves; document.body.dataset.lastId = c.lastId; }))", "=document.body.dataset.lastId === '44444444-4444-4444-8444-444444444444' && Number(document.body.dataset.saves) === Number(document.body.dataset.before) + 1"),
        s("PasswordsSlowOff", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'slow', on: false } })); __w.click('c-listitem', 'Bank')", "=!!document.querySelector('.pw-ihead c-button')"),
        // the lock pressed with another app on screen (here() is none): Save from the question really stores the
        // entry and the lock goes on; a save that fails leaves the app unlocked with the text still there
        s("PasswordsHomeTyped", "__w.click('.pw-ihead c-button', 'Edit'); __w.type('.pw-name-input', 'Bank 6')", "=document.querySelector('.pw-name-input')?.value === 'Bank 6'"),
        s("PasswordsHomeGo", "import('./app.js').then((m) => m.go('home'))", "=!!document.querySelector('.home-page .apps') && !document.querySelector('.pw')"),
        s("PasswordsHomeLock", "import('./app.js').then((m) => m.lock())", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?' && !document.querySelector('.pw')"),
        s("PasswordsHomeSave", "__w.click('.c-popup c-button', 'Save')", ".locked c-pin#pin"),
        s("PasswordsHomeUnlock", "__w.type('#pin input', '123456'); __w.click('.locked c-button button')", ".home-page .apps"),
        s("PasswordsHomeStored", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'counts' } })).then((c) => { document.body.dataset.stored = c.lastName; })", "=document.body.dataset.stored === 'Bank 6'"),
        s("PasswordsFailOpen", "__w.click('.apps .app[data-key=passwords]')", "=!!document.querySelector('.locked.over c-pin input') || !!document.querySelector('.pw-ihead')"),
        still("PasswordsFailUnlock", "if (document.querySelector('.locked.over c-pin input')) { __w.type('.locked.over c-pin input', '123456'); __w.click('.locked.over form c-button button'); }", "=!!document.querySelector('.pw-ihead c-button') && !document.querySelector('.locked.over')", "the PIN is typed only where Passwords had locked itself"),
        s("PasswordsFailTyped", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'failSave', on: true } })).then(() => { __w.click('.pw-ihead c-button', 'Edit'); __w.type('.pw-name-input', 'Bank 7'); })", "=document.querySelector('.pw-name-input')?.value === 'Bank 7'"),
        s("PasswordsFailGo", "import('./app.js').then((m) => m.go('home'))", "=!!document.querySelector('.home-page .apps') && !document.querySelector('.pw')"),
        s("PasswordsFailLock", "import('./app.js').then((m) => m.lock())", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsFailSave", "__w.click('.c-popup c-button', 'Save')", "=!document.querySelector('.c-popup') && !document.querySelector('.locked') && !!document.querySelector('.home-page .apps')"),
        s("PasswordsFailBack", "__w.click('.apps .app[data-key=passwords]')", "=document.querySelector('.pw-name-input')?.value === 'Bank 7'"),
        s("PasswordsFailOff", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'failSave', on: false } })).then(() => __w.click('.pw-ihead c-button', 'Cancel'))", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsFailDiscard", "__w.click('.c-popup c-button', 'Discard')", "=!document.querySelector('.c-popup') && !document.querySelector('.pw-name-input')"),
        s("PasswordsClosedDrops", "__w.click('.pw-ihead c-button', 'Edit'); __w.type('.pw-name-input', 'Bank 4'); window.dispatchEvent(new CustomEvent('commonty-passwords-closed'))", "=!document.querySelector('.pw')"),
        // closed by itself while typing: what was typed is kept sealed, and the form opens again where it was
        s("PasswordsReopen", "__w.click('.apps .app[data-key=passwords]')", "=document.querySelector('.pw-name-input')?.value === 'Bank 4' && !document.querySelector('.pw-unsaved').hidden && !document.querySelector('.c-popup')"),
        s("PasswordsReopenCancel", "__w.click('.pw-ihead c-button', 'Cancel')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsReopenDiscard", "__w.click('.c-popup c-button', 'Discard')", "=!document.querySelector('.pw-name-input') && !document.querySelector('.c-popup')"),
        // Close now (in Passwords' own settings, pressed by hand) asks too
        still("PasswordsPickAgain", "__w.click('c-listitem:not(.pw-unfinished)', 'Bank')", "=!!document.querySelector('.pw-ihead c-button')", "Discard went back to it: a click on it keeps it"),
        s("PasswordsTypedForClose", "__w.click('.pw-ihead c-button', 'Edit'); __w.type('.pw-name-input', 'Bank 5')", "=document.querySelector('.pw-name-input')?.value === 'Bank 5'"),
        s("PasswordsToSettings", "import('./app.js').then((m) => m.go('passwordsSettings'))", "=!!document.querySelector('.pw-set-head')"),
        s("PasswordsCloseNowAsks", "__w.click('.pw-set c-row .act', 'Close')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsCloseNowDiscard", "__w.click('.c-popup c-button', 'Discard')", "=!document.querySelector('.c-popup')"),
        s("PasswordsHomeAgain", "import('./app.js').then((m) => m.go('home'))", "=!!document.querySelector('.apps .app[data-key=passwords]')"),
        s("PasswordsUnlockAgain", "__w.click('.apps .app[data-key=passwords]')", "=!!document.querySelector('.locked.over c-pin input')"),
        s("PasswordsOpenedAgain", "__w.type('.locked.over c-pin input', '123456'); __w.click('.locked.over form c-button button')", "=!!document.querySelector('.pw c-sidenav') && !document.querySelector('.locked.over')"),
        // the entry discarded at Close now is gone, not back as an unfinished one
        still("PasswordsDiscardedStaysGone", "new Promise((r) => setTimeout(r, 600))", "=document.querySelectorAll('.pw c-listitem').length > 0 && !document.querySelector('.pw-unfinished') && !document.querySelector('.pw-name-input')", "what must not come back"),
        // what is typed and not saved is kept as it is typed (draft.rs) and is there again after a lock: the form
        // opens where it was, "Not saved yet", nothing of it in the page's storage; Discard drops it
        s("PasswordsDraftNew", "__w.click('.pw-top c-button', 'New')", ".pw-name-input"),
        s("PasswordsDraftType", "__w.type('.pw-name-input', 'Half done')", "=document.querySelector('.pw-name-input')?.value === 'Half done' && document.querySelector('.pw-unsaved') && !document.querySelector('.pw-unsaved').hidden"),
        s("PasswordsDraftWait", "import('./app.js').then(async (m) => { window.__draft = false; for (;;) { const r = await m.invoke('passwords', { action: { do: 'draftRead' } }); if (r.drafts.some((d) => d.item.name === 'Half done')) break; await new Promise((n) => setTimeout(n, 100)); } window.__draft = true; }); window.__draft = false", "=window.__draft && !!document.querySelector('.pw-name-input')"),
        s("PasswordsDraftLock", "import('./app.js').then(async (a) => { await a.invoke('lock'); await a.refresh(); })", ".locked c-pin#pin"),
        s("PasswordsDraftHome", "__w.type('#pin input', '123456'); __w.click('.locked c-button button')", ".home-page .apps"),
        s("PasswordsDraftBack", "__w.click('.apps .app[data-key=passwords]')", "=document.querySelector('.pw-name-input')?.value === 'Half done' && !document.querySelector('.pw-unsaved').hidden && ![...Object.values(localStorage), ...Object.values(sessionStorage)].some((v) => String(v).includes('Half done'))"),
        s("PasswordsDraftCancel", "__w.click('.pw-ihead c-button', 'Cancel')", ".pw-ask"),
        s("PasswordsDraftDiscard", "__w.click('.pw-ask c-button', 'Discard')", "=!document.querySelector('.pw-name-input') && !document.querySelector('.pw-unfinished')"),
        // a draft is lost only by Save or Discard of that draft: Passwords closing by itself while a NEW entry is typed
        // opens it again by itself; New item and Cancel without typing leave an older draft alone
        s("PasswordsDraftSeed", "window.__seeded = false; import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'seedDraft', name: 'older-1', item: { type: 1, name: 'Older one', login: { username: 'x', password: 'seeded-pass' } } } })).then(() => { window.__seeded = true; })", "=window.__seeded"),
        s("PasswordsDraftNewer", "__w.click('.pw-top c-button', 'New')", ".pw-name-input"),
        s("PasswordsDraftNewerType", "__w.type('.pw-name-input', 'Newer one')", "=document.querySelector('.pw-name-input')?.value === 'Newer one'"),
        s("PasswordsDraftNewerWait", "import('./app.js').then(async (m) => { window.__draft = false; for (;;) { const r = await m.invoke('passwords', { action: { do: 'draftRead' } }); if (r.drafts.some((d) => d.item.name === 'Newer one')) break; await new Promise((n) => setTimeout(n, 100)); } window.__draft = true; }); window.__draft = false", "=window.__draft && !!document.querySelector('.pw-name-input')"),
        s("PasswordsDraftClosedByItself", "window.dispatchEvent(new CustomEvent('commonty-passwords-closed'))", "=!document.querySelector('.pw')"),
        s("PasswordsDraftReopen", "__w.click('.apps .app[data-key=passwords]'); new Promise((r) => setTimeout(r, 600))", "=document.querySelector('.pw-name-input')?.value === 'Newer one' && !document.querySelector('.pw-unsaved').hidden && document.querySelector('.pw-unfinished .title')?.textContent === 'Older one'"),
        s("PasswordsDraftNewerCancel", "__w.click('.pw-ihead c-button', 'Cancel')", ".pw-ask"),
        s("PasswordsDraftNewerDiscard", "__w.click('.pw-ask c-button', 'Discard')", "=!document.querySelector('.pw-name-input') && document.querySelector('.pw-unfinished .title')?.textContent === 'Older one'"),
        s("PasswordsDraftBlankNew", "__w.click('.pw-top c-button', 'New')", ".pw-name-input"),
        s("PasswordsDraftBlankCancel", "__w.click('.pw-ihead c-button', 'Cancel')", "=!document.querySelector('.pw-name-input') && !document.querySelector('.c-popup') && document.querySelector('.pw-unfinished .title')?.textContent === 'Older one'"),
        s("PasswordsDraftStillKept", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'draftRead' } })).then((r) => { document.body.dataset.kept = r.drafts.map((d) => d.name).join(','); })", "=document.body.dataset.kept === 'older-1'"),
        s("PasswordsDraftOpenOlder", "__w.click('.pw-unfinished')", "=document.querySelector('.pw-name-input')?.value === 'Older one'"),
        s("PasswordsDraftOlderCancel", "__w.click('.pw-ihead c-button', 'Cancel')", ".pw-ask"),
        s("PasswordsDraftOlderDiscard", "__w.click('.pw-ask c-button', 'Discard')", "=!document.querySelector('.pw-name-input') && !document.querySelector('.pw-unfinished')"),
        s("PasswordsDraftNoneLeft", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'draftRead' } })).then((r) => { document.body.dataset.kept = String(r.drafts.length); })", "=document.body.dataset.kept === '0'"),
        // another folder alone is a change like what is typed: marked, and kept
        still("PasswordsDraftFolderEdit", "__w.click('c-listitem', 'Bank')", "=document.querySelector('.pw-it h1')?.textContent === 'Bank'", "Discard went back to it: a click on it keeps it"),
        s("PasswordsDraftFolder", "__w.click('.pw-ihead c-button', 'Edit'); { const f = document.querySelector('.pw-form c-select select'); f.value = 'f1'; f.dispatchEvent(new Event('change', { bubbles: true })); }", "=document.querySelector('.pw-unsaved') && !document.querySelector('.pw-unsaved').hidden"),
        s("PasswordsDraftFolderWait", "import('./app.js').then(async (m) => { window.__draft = false; for (;;) { const r = await m.invoke('passwords', { action: { do: 'draftRead' } }); if (r.drafts.some((d) => d.item.folderId === 'f1')) break; await new Promise((n) => setTimeout(n, 100)); } window.__draft = true; }); window.__draft = false", "=window.__draft && !!document.querySelector('.pw-name-input')"),
        s("PasswordsDraftFolderKept", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'draftRead' } })).then((r) => { document.body.dataset.folder = String(r.drafts[0]?.item.folderId); })", "=document.body.dataset.folder === 'f1'"),
        s("PasswordsDraftFolderCancel", "__w.click('.pw-ihead c-button', 'Cancel')", ".pw-ask"),
        s("PasswordsDraftFolderDiscard", "__w.click('.pw-ask c-button', 'Discard')", "=!document.querySelector('.pw-name-input') && !document.querySelector('.pw-unfinished')"),
        // a browser asks for a card, over whatever shows: what is given, and whose site gets it, however long its name
        s("PasswordsCardAsk", "__w.world({ agentAskCard: 'shop.example' })", "=document.querySelector('#agent-ask .words')?.textContent === 'Chromium wants to give shop.example your card \u{201c}Everyday\u{201d}: number, expiry date and security code' && document.querySelector('#agent-ask .ask-site b')?.textContent === 'shop.example' && document.querySelector('#agent-ask .path')?.textContent === '/usr/bin/chromium'"),
        s("PasswordsCardAllow", "setTimeout(() => __w.click('#agent-ask button', 'Allow'), 1200); setTimeout(() => window.dispatchEvent(new CustomEvent('commonty-agent')), 1600)", "=!document.querySelector('#agent-ask')"),
        // a payment company's frame in a shop: the company is the one that gets it
        s("PasswordsCardFrame", "__w.world({ agentAskCard: 'js.pay.example', agentCardOn: 'www.shop.example' })", "=document.querySelector('#agent-ask .words')?.textContent === 'Chromium wants to give js.pay.example, shown on www.shop.example, your card \u{201c}Everyday\u{201d}: number, expiry date and security code' && document.querySelector('#agent-ask .ask-site b')?.textContent === 'pay.example'"),
        s("PasswordsCardFrameDeny", "__w.click('#agent-ask button', 'Deny'); setTimeout(() => window.dispatchEvent(new CustomEvent('commonty-agent')), 400)", "=!document.querySelector('#agent-ask')"),
        s("PasswordsCardLongName", "__w.world({ agentAskCard: 'www.known-shop.com.' + 'checkout-secure-pay.'.repeat(9) + 'xn--pypal-4ve.example' })", "=(() => { const b = document.querySelector('#agent-ask .ask-site b'), c = document.querySelector('#agent-ask .agent-card'); if (b?.textContent !== 'xn--pypal-4ve.example') return false; const r = b.getBoundingClientRect(), k = c.getBoundingClientRect(); return r.left >= k.left && r.right <= k.right && r.top >= k.top && r.bottom <= Math.min(k.bottom, innerHeight) && c.scrollWidth <= c.clientWidth && document.querySelector('#agent-ask .words').textContent.includes('www.known-shop.com.checkout-secure-pay.'); })()"),
        s("PasswordsCardDeny", "__w.click('#agent-ask button', 'Deny'); setTimeout(() => window.dispatchEvent(new CustomEvent('commonty-agent')), 400)", "=!document.querySelector('#agent-ask')"),
        s("PasswordsSettings", "document.activeElement?.blur(); __w.menu('Passwords settings')", "=document.querySelector('.pw-set-head h1')?.textContent === 'Passwords settings' && ['Stay open after unlock', 'Website icons', 'Bitwarden apps', 'Import and export', 'Emergency access', 'Turn off on this device'].every((t) => [...document.querySelectorAll('.pw-set c-row .title')].some((r) => r.textContent === t))"),
        // the Bitwarden apps' server and certificate: said first, and nothing done after a no
        s("PasswordsAppsAsk", "[...document.querySelectorAll('.pw-set c-row')].find((r) => r.querySelector('.title').textContent === 'Bitwarden apps').querySelector('.act').click()", "=__w.popped('Set up the Bitwarden apps?') && document.querySelector('.c-popup-text').textContent.includes('certificate')"),
        s("PasswordsAppsNo", "[...document.querySelectorAll('.c-popup-foot button')].find((b) => b.textContent === 'Cancel').click()", "=!document.querySelector('.c-popup') && [...document.querySelectorAll('.pw-set c-row')].find((r) => r.querySelector('.title').textContent === 'Bitwarden apps')?.querySelector('.act').textContent === 'Set up'"),
        // an export asks where in the system's own dialog (walk_dialog.rs is the hand in it), is on the disk
        // there and says so; the dialog closed says nothing and keeps the password typed
        s("PasswordsExportPage", "[...document.querySelectorAll('.pw-set c-row')].find((r) => r.querySelector('.title').textContent === 'Import and export').querySelector('.act').click()", "=!!document.querySelector('#export-password input')"),
        s("PasswordsExportNowhere", "window.__TAURI__.core.invoke('passwords', { action: { do: 'walk_save', cancel: true } }).then(() => { __w.type('#export-password input', 'open sesame'); __w.click('c-button', 'Export as JSON'); setTimeout(async () => { window.__asked = await window.__TAURI__.core.invoke('passwords', { action: { do: 'walk_saved' } }); }, 4000); })", "=window.__asked?.dialogs === 1 && document.querySelector('#export-password').value === 'open sesame' && !document.querySelector('.c-toast')"),
        s("PasswordsExported", "window.__TAURI__.core.invoke('passwords', { action: { do: 'walk_save' } }).then(() => { __w.kept('commonty-passwords.json'); __w.click('c-button', 'Export as JSON'); })", "=window.__kept?.text === '{\"protected\":true}' && document.querySelector('#export-password').value === ''"),
        s("PasswordsExportedZip", "__w.kept('commonty-passwords.zip'); __w.click('c-button', 'Export with attachments (zip)')", "=window.__kept?.text === 'PK zip'"),
        s("PasswordsOldLink", "window.__left = false; import('./app.js').then((m) => { m.go('home'); window.__left = !document.querySelector('.pw-set-head'); m.go('settings', { tab: 'passwords' }); })", "=window.__left && !!document.querySelector('.pw-set-head h1')"),
        s("PasswordsNoTab", "import('./app.js').then((m) => m.go('settings', { tab: 'device' }))", "=!!document.querySelector('c-sidenav') && !document.querySelector('c-sidenav').tabs.some((t) => t.label === 'Passwords')"),
        // the app's mark is the padlock where the apps are listed too, and the Lock action is not it
        s("PasswordsAppsRow", "import('./app.js').then((m) => m.go('settings', { tab: 'apps' }))", "=[...document.querySelectorAll('c-row')].find((r) => r.querySelector('.title')?.textContent === 'Passwords')?.querySelector('.icon')?.classList.contains('i-padlock')"),
        s("PasswordsTurnOff", "import('./app.js').then((m) => m.go('passwordsSettings')).then(() => new Promise((r) => setTimeout(r, 400))).then(() => __w.click('.pw-set c-row .act', 'Turn off'))", ".pw-set c-row .act.danger"),
        s("PasswordsOffAgain", "__w.click('.pw-set c-row .act.danger')", "=!!document.querySelector('.home-page .apps .app[data-key=passwords]')"),
        s("PasswordsFirstAgain", "__w.click('.apps .app[data-key=passwords]')", "=document.querySelector('.locked.over .state')?.textContent.includes('Set up Passwords')"),
        s("PasswordsCancelled", "__w.click('.locked.over .link')", "=!document.querySelector('.locked.over') && !!document.querySelector('.home-page .apps')"),
    ]
}

fn phone() -> Vec<Step> {
    vec![
        // Passwords with nothing in it: the first screen is what a phone shows first, and the picked section stands out
        s("PhonePasswords", "import('./app.js').then((m) => m.go('passwords'))", "=document.querySelector('.locked.over .state')?.textContent.includes('Set up Passwords')"),
        s("PhonePasswordsStarted", "__w.type('.locked.over c-pin input', '123456'); __w.click('.locked.over form c-button button')", "=(() => { const h = document.querySelector('.pw-first h1')?.getBoundingClientRect(), on = document.querySelector('.pw-side [aria-selected=true]'), off = document.querySelector('.pw-side [aria-selected=false]'); return !document.querySelector('.locked.over') && h?.height > 0 && h.bottom < innerHeight / 2 && on.textContent.includes('All') && getComputedStyle(on).backgroundColor !== getComputedStyle(off).backgroundColor; })()"),
        s("PhonePasswordsLogins", "__w.click('.pw-side c-sidenav button', 'Logins')", "=(() => { const e = document.querySelector('.pw-list'), on = document.querySelector('.pw-side [aria-selected=true]'), off = document.querySelector('.pw-side [aria-selected=false]'); return e?.getBoundingClientRect().height > 0 && e.textContent.includes('No logins yet') && on.textContent.includes('Logins') && getComputedStyle(on).backgroundColor !== getComputedStyle(off).backgroundColor; })()"),
        // an entry stands in the list's place, and Back leads to the list (the walk's made-up app answers a save with its Bank)
        s("PhonePasswordsAdd", "__w.click('.pw-list c-button', 'Add a login')", ".pw-name-input"),
        s("PhonePasswordsName", "__w.type('.pw-name-input', 'Phone one')", "=document.querySelector('.pw-name-input')?.value === 'Phone one'"),
        s("PhonePasswordsSaved", "__w.click('.pw-ihead c-button', 'Save')", "=document.querySelector('.pw-it h1')?.textContent === 'Bank' && !document.querySelector('#pw-list c-listitem')?.checkVisibility()"),
        s("PhonePasswordsBack", "__w.click('.pw-view c-button', 'Back')", "=document.querySelector('#pw-list c-listitem')?.checkVisibility() && document.querySelector('#pw-list').textContent.includes('Bank') && !document.querySelector('.pw-it h1')?.checkVisibility()"),
        s("PhonePasswordsLeft", "window.__TAURI__.core.invoke('passwords', { action: { do: 'turn', on: false } }).then(() => import('./app.js')).then((m) => m.go('home'))", ".home-page .apps"),
    ]
}

fn answers(command: &str, args: &Value) -> Result<Value, String> {
    match command {
        // files saved, in the system's own dialog (walk_save.rs)
        "passwords" if args["action"]["do"] == "walk_save" => crate::walk_save::next(&args["action"]),
        "passwords" if args["action"]["do"] == "walk_saved" => crate::walk_save::saved(),
        "passwords" if crate::save::of_passwords(&args["action"]).is_some() => {
            let made = crate::walk_passwords::passwords(&args["action"])?;
            crate::walk_save::save(crate::save::of_passwords(&args["action"]).unwrap_or_default(), &crate::save::bytes_of(&made)?, "PasswordsSaveDialog")
        }
        // the clipboard is the real one, Xvfb's; two seconds stand for the ninety
        #[cfg(desktop)]
        "passwords" if args["action"]["do"] == "copy" => match (APP.get(), args["action"]["text"].as_str()) {
            (Some(app), Some(t)) => crate::copying::copy(app, zeroize::Zeroizing::new(t.to_string()), std::time::Duration::from_secs(2)).map(|()| json!({ "copied": true })),
            _ => Err("copy what".into()),
        },
        #[cfg(desktop)]
        "passwords" if args["action"]["do"] == "walk_clipboard" => APP.get().ok_or("no window".to_string()).and_then(|a| crate::copying::walk_clipboard(a, args["action"]["put"].as_str())),
        "passwords" => crate::walk_passwords::passwords(&args["action"]),
        _ => Err(NOT_MINE.into()),
    }
}
