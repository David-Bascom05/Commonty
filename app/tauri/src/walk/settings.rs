//! The walk's steps of settings, and what its made-up account answers them.
//! Seconds: 81
use super::*;

pub(super) const PART: Part = Part {
    desktop: &[(900, desktop)],
    phone: &[(700, phone)],
    helpers: &[HELPERS],
    answers,
    on_device,
    set,
};

// the page helpers only these steps use
const HELPERS: &str = "Object.assign(window.__w, {\
  homeWithout(...off) { return window.__home.filter((n) => !off.includes(n)).join(); },\
  homeGitAt(i) { const l = window.__home.filter((n) => n !== 'Git'); l.splice(i, 0, 'Git'); return l.join(); },\
});";

fn desktop() -> Vec<Step> {
    vec![
        s("SettingsAccount", "__w.menu('Settings')", "=document.querySelector('c-sidenav [aria-selected=true]')?.textContent === 'Account' && getComputedStyle(document.querySelector('.settings > .side')).display !== 'none' && getComputedStyle(document.querySelector('.settings > .page')).display !== 'none'"),
        s("SettingsKeys", "document.querySelector('c-sidenav [aria-selected=true]').focus(); document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }))", "=document.activeElement?.textContent === 'Apps' && document.activeElement.tabIndex === 0 && document.querySelector('c-sidenav [aria-selected=true]').tabIndex === -1"),
        s("SettingsRemove", "__w.click('c-row .act', 'Remove')", "c-row .act.danger"),
        s("SettingsAdmin", "__w.click('c-row .act', 'Keep'); __w.click('c-sidenav button', 'Admin')", "=document.querySelector('.invite-form') && document.activeElement === document.querySelector('c-sidenav [aria-selected=true]') && document.activeElement.textContent === 'Admin'"),
        s("StateToast", "__w.click('c-row .act', 'Make admin')", ".c-toast"),
        s("AdminInvites", "", "=[...document.querySelectorAll('.open-invites c-row')].some((r) => r.textContent.includes('sam@example.com') && r.querySelector('.meta')?.textContent.startsWith('Sent '))"),
        s("CancelInvite", "__w.click('.open-invites c-row .act', 'Cancel invite')", ".open-invites c-row .ask"),
        s("InviteCancelled", "__w.click('.open-invites c-row .act.danger')", "=!document.querySelector('.open-invites c-row')"),
        s("MakeMember", "__w.click('c-row .act', 'Make member')", "=[...document.querySelectorAll('c-row')].some((r) => r.textContent.startsWith('lingyun') && !r.querySelector('c-badge') && r.textContent.includes('Make admin'))"),
        s("RemoveMember", "__w.click('c-row .act', 'Ban uploads')", "c-row .ask"),
        s("MemberRemoved", "[...document.querySelectorAll('c-row')].find((r) => r.querySelector('.ask')).querySelector('.act.danger').click()", "=[...document.querySelectorAll('c-row')].some((r) => r.querySelector('.title .text')?.textContent === 'lingyun' && [...r.querySelectorAll('.act')].some((b) => b.textContent === 'Extend 30 days'))"),
        s("AdminBoxRecords", "", "=[...document.querySelectorAll('c-row')].some((r) => r.textContent.startsWith('Your key for box records') && [...r.querySelectorAll('.act')].some((b) => b.textContent === 'Publish')) && document.querySelectorAll('.fleet-boxes c-row').length === 2 && [...document.querySelectorAll('.fleet-boxes c-row .meta')].some((m) => m.textContent === 'Added by ann')"),
        s("AdminKeyPublished", "__w.click('c-row .act', 'Publish')", "=[...document.querySelectorAll('c-row')].some((r) => r.textContent.startsWith('Your key for box records') && r.querySelector('c-badge')?.textContent === 'Published')"),
        s("AdminRemoveBox", "[...document.querySelectorAll('.fleet-boxes c-row')].find((r) => r.textContent.includes('Added by ann')).querySelector('.act').click()", ".fleet-boxes c-row .ask"),
        s("AdminBoxRemoved", "document.querySelector('.fleet-boxes c-row .act.danger').click()", "=[...document.querySelectorAll('.fleet-boxes c-row')].some((r) => r.textContent.includes('Added by ann') && r.querySelector('c-badge')?.textContent === 'Removed')"),
        // the Admin tab opened again on a slow network: its box records and
        // the fleet's boxes drawn within 300 ms from what the device read
        // last, read again behind
        s("AdminBoxesSlow", "__w.world({ netSlow: 800 }).then(() => __w.click('c-sidenav button', 'Account'))", "=document.querySelector('c-sidenav [aria-selected=true]')?.textContent === 'Account'"),
        s("AdminBoxesCold", "(() => { window.__boxes = -1; const t = performance.now(); __w.click('c-sidenav button', 'Admin'); const tick = () => { if ([...document.querySelectorAll('.fleet-boxes c-row')].some((r) => r.textContent.includes('Added by ann') && r.querySelector('c-badge')?.textContent === 'Removed') && [...document.querySelectorAll('c-row')].some((r) => r.textContent.startsWith('Your key for box records') && r.querySelector('c-badge')?.textContent === 'Published')) window.__boxes = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(tick); }; tick(); })()", "=window.__boxes >= 0 && window.__boxes < 300"),
        still("AdminBoxesFast", "__w.world({ netSlow: 0 })", ".fleet-boxes c-row", "only the walk's network changes: the page stays as it is"),
        // Settings, Storage (David 2026-12-14: missing in 0.13): what the
        // account stores, what this device keeps, and its uploads as they go
        s("SettingsStorage", "__w.click('c-sidenav button', 'Storage')", "=document.querySelector('.storage-tab .storage:not([hidden]) .meter') && document.querySelector('.storage-tab c-row.uploads c-badge')?.textContent === 'Up to date' && [...document.querySelectorAll('.storage-tab select')].some((x) => x.ariaLabel === 'Keep recently viewed')"),
        s("SettingsUploadsWaiting", "__w.world({ uploadsWaiting: 3, uploadsError: 'box-9b1c did not answer' })", "=document.querySelector('.storage-tab c-row.uploads c-badge')?.textContent === '3 waiting' && document.querySelector('.storage-tab c-row.uploads .meta')?.textContent === 'box-9b1c did not answer'"),
        s("SettingsUploadsDone", "__w.world({ uploadsWaiting: 0 })", "=document.querySelector('.storage-tab c-row.uploads c-badge')?.textContent === 'Up to date' && !document.querySelector('.storage-tab c-row.uploads .meta')"),
        s("SettingsHardware", "__w.click('c-sidenav button', 'Hardware')", "=document.querySelector('.joined-boxes') && !document.querySelector('.storage .meter') && [...document.querySelectorAll('c-row')].some((r) => r.textContent.startsWith('attic') && r.textContent.includes('Keep it on') && !r.querySelector('.act'))"),
        s("FleetBoxes", "", "=document.querySelectorAll('.joined-boxes c-row').length === 1 && document.querySelector('.joined-boxes c-badge')?.textContent === 'Active' && document.querySelector('.joined-boxes .meta')?.textContent.startsWith('Last heard')"),
        s("FleetBoxPaused", "__w.click('.joined-boxes c-row .act', 'Pause')", "=document.querySelector('.joined-boxes c-badge')?.textContent === 'Paused' && [...document.querySelectorAll('.joined-boxes .act')].some((b) => b.textContent === 'Resume')"),
        s("FleetBoxResumed", "__w.click('.joined-boxes c-row .act', 'Resume')", "=document.querySelector('.joined-boxes c-badge')?.textContent === 'Active'"),
        s("HardwareRename", "__w.click('c-row .act', 'Rename')", "c-row input.rename"),
        s("HardwareRenamed", "__w.type('c-row input.rename', 'garage'); __w.click('c-row .act.save')", "=[...document.querySelectorAll('c-row .title .text')].some((t) => t.textContent === 'garage')"),
        s("AddBox", "__w.click('c-button button', 'Add a box')", "c-field#box-code"),
        s("BoxCodeWrong", "__w.type('#box-code input', 'ABC'); __w.click('.flow c-button button', 'Add to the fleet')", "=[...document.querySelectorAll('.flow c-notice')].some((n) => !n.hidden && n.textContent.includes('no box is showing that code'))"),
        s("BoxClaimed", "__w.type('#box-code input', 'K7D2 P4X9'); __w.click('.flow c-button button', 'Add to the fleet')", "c-field#box-name"),
        s("BoxAdded", "__w.type('#box-name input', 'box-9b1c'); __w.click('.flow c-button button', 'Add box')", "=[...document.querySelectorAll('c-row .title .text')].some((t) => t.textContent === 'box-9b1c') && document.querySelectorAll('.joined-boxes c-row').length === 2"),
        s("HardwareRemove", "__w.click('c-row .act', 'Remove')", "c-row .act.danger"),
        s("SettingsDeveloper", "__w.click('c-row .act', 'Keep'); __w.click('c-sidenav button', 'Developer settings')", "=document.querySelectorAll('.tab.developer c-row.program').length === 2 && [...document.querySelectorAll('.tab.developer c-row.program .act')].map((b) => b.textContent).join() === 'Stop'"),
        // no heading over nothing: on every page of Settings, each shown section has something under its heading
        s("SettingsNoEmptyHeading", "import('./app.js').then(async (a) => { window.__empty = null; const found = []; const none = (s) => ![...s.children].some((c) => !c.matches('h2, .sect-head') && !c.hidden && (c.children.length || c.textContent.trim())); for (const tab of ['account', 'apps', 'storage', 'hardware', 'monty', 'device', 'network', 'programs', 'developer']) { a.go('settings', { tab }); await new Promise((r) => setTimeout(r, 900)); for (const s of document.querySelectorAll('.sect')) if (!s.hidden && s.getClientRects().length && none(s)) found.push(`${tab}: ${s.querySelector('h2')?.textContent}`); } window.__empty = found; })", "=!!window.__empty && (window.__note = JSON.stringify(window.__empty)) && window.__empty.length === 0"),
        // drawn again from what was read, at once, while the app is slow
        // to answer (its client out on a long sync): never Loading
        s("DeveloperFromKept", "__w.world({ agentHang: true }).then(() => { __w.click('c-sidenav button', 'Account'); setTimeout(() => { window.__dev = -1; const t = performance.now(); __w.click('c-sidenav button', 'Developer settings'); if (document.querySelectorAll('.tab.developer c-row.program').length === 2) window.__dev = performance.now() - t; }, 300); })", "=window.__dev >= 0 && window.__dev < 100 && !document.querySelector('.tab.developer')?.textContent.includes('Loading')"),
        still("DeveloperAnswersAgain", "__w.world({ agentHang: false })", "=document.querySelectorAll('.tab.developer c-row.program').length === 2", "only the walk's agent answers again: the page stays as it is"),
        s("DeveloperAsk", "__w.world({ agentAsk: true })", "=document.querySelector('#agent-ask .words')?.textContent === 'kitty wants to use Git' && document.querySelector('#agent-ask .path')?.textContent === '/usr/bin/kitty'"),
        s("DeveloperAnswered", "window.__done = false; setTimeout(() => [...document.querySelectorAll('#agent-ask button')].find((b) => b.textContent.trim() === 'Allow').click(), 1200); setTimeout(() => { window.dispatchEvent(new CustomEvent('commonty-agent')); window.__done = true; }, 1500)", "=window.__done && !document.querySelector('#agent-ask')"),
        s("DeveloperStop", "__w.click('.tab.developer c-row.program .act', 'Stop')", "=!document.querySelector('.tab.developer c-row.program .act')"),
        // Photos is allowed with a scope chosen in the question: read only, one album
        s("DeveloperPhotosAsk", "__w.world({ agentAskPhotos: true })", "=document.querySelector('#agent-ask .words')?.textContent === 'darktable wants to use Photos' && document.querySelectorAll('#agent-ask .ask-choice input').length === 4"),
        s("DeveloperPhotosScope", "window.__done = false; __w.click('#agent-ask .ask-choice label', 'These albums'); setTimeout(() => __w.click('#agent-ask .ask-albums label', 'Grandma 90'), 200); setTimeout(() => [...document.querySelectorAll('#agent-ask button')].find((b) => b.textContent.trim() === 'Allow').click(), 1300); setTimeout(() => { window.dispatchEvent(new CustomEvent('commonty-agent')); window.__done = true; }, 1600)", "=window.__done && !document.querySelector('#agent-ask') && document.querySelector('.tab.developer')?.textContent.includes('Photos: read only, 1 album')"),
        // a login that asks for the PIN, filled in a browser: Allow is the PIN, and a wrong one leaves the question
        s("DeveloperPinAsk", "__w.world({ agentAskPin: true })", "=document.querySelector('#agent-ask .words')?.textContent.includes('Bank') && !!document.querySelector('#agent-ask c-pin') && document.activeElement?.closest('#agent-ask c-pin')"),
        s("DeveloperPinWrong", "setTimeout(() => { __w.type('#agent-ask c-pin input', '111111'); __w.click('#agent-ask button', 'Allow'); }, 1200)", "=document.querySelector('.c-toast')?.textContent.includes('wrong PIN') && document.querySelector('#agent-ask c-pin').value === ''"),
        s("DeveloperPinRight", "__w.type('#agent-ask c-pin input', '123456'); __w.click('#agent-ask button', 'Allow'); setTimeout(() => window.dispatchEvent(new CustomEvent('commonty-agent')), 300)", "=!document.querySelector('#agent-ask')"),
        // nothing viewed need be kept on this device (photos.md, Browsing)
        s("SettingsKeepNothing", "__w.click('c-sidenav button', 'Storage')", "=[...document.querySelectorAll('select')].find((x) => x.ariaLabel === 'Keep recently viewed')?.querySelector('option')?.textContent === 'Nothing'"),
        // what Monty remembers goes only by the question's own button
        s("SettingsMontyKept", "(async () => { const rest = () => new Promise((r) => setTimeout(r, 300)); window.__done = false; window.__asked = []; __w.click('c-sidenav button', 'Monty'); await rest(); for (const no of [() => document.activeElement.click(), () => document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), () => document.querySelector('.c-veil').dispatchEvent(new MouseEvent('mousedown', { bubbles: true }))]) { __w.click('.sect-head c-button button', 'Delete all'); await rest(); window.__asked.push(document.querySelector('.c-popup h2')?.textContent, document.activeElement.textContent); no(); await rest(); window.__asked.push(document.querySelector('.c-popup') === null); } window.__done = true; })()",
          "=window.__done && window.__asked.join() === 'Delete everything?,Cancel,true,Delete everything?,Cancel,true,Delete everything?,Cancel,true' && document.querySelectorAll('.monty-note').length === 2"),
        s("SettingsMontyForgot", "__w.click('.sect-head c-button button', 'Delete all'); __w.click('.c-popup .danger')", "=!document.querySelector('.c-popup') && document.querySelectorAll('.monty-note').length === 0 && [...document.querySelectorAll('.tab c-row')].some((r) => r.textContent.includes('Nothing yet'))"),
        s("SettingsDevice", "__w.click('c-sidenav button', 'This device')", "=document.querySelector('c-sidenav [aria-selected=true] .label')?.textContent === 'This device' && !!document.querySelector('c-toggle')"),
        // crash reports (app.md, Crash reports): off to start with, one
        // sentence of what goes; a report waiting is shown whole, then not sent
        s("CrashReportsOff", "", "=(() => { const r = [...document.querySelectorAll('.tab c-row')].find((x) => x.querySelector('.title')?.textContent === 'Send crash reports'); return r && r.querySelector('c-toggle button')?.ariaChecked === 'false' && r.querySelector('.meta')?.textContent.startsWith('After a crash, sends') && !document.querySelector('.crash-ask'); })()"),
        s("CrashReportsOn", "[...document.querySelectorAll('.tab c-row')].find((x) => x.querySelector('.title')?.textContent === 'Send crash reports').querySelector('c-toggle button').click()", "=[...document.querySelectorAll('.tab c-row')].find((x) => x.querySelector('.title')?.textContent === 'Send crash reports')?.querySelector('c-toggle button')?.ariaChecked === 'true' && !document.querySelector('.crash-ask')"),
        s("CrashAsked", "__w.world({ crashWaiting: 1 }).then(() => import('./app.js')).then((a) => a.refresh())", "=(() => { const p = document.querySelector('.crash-ask'); const t = p?.querySelector('pre.crash-report')?.textContent ?? ''; return p && JSON.parse(t).kind === 'panic' && JSON.parse(t).at === 'app/tauri/src/movies.rs:120:9' && [...p.querySelectorAll('.c-popup-foot button')].map((b) => b.textContent).join() === \"Don't send,Always send,Send\"; })()"),
        s("CrashNotSent", "__w.click('.crash-ask .c-popup-foot button', \"Don't send\")", "=!document.querySelector('.crash-ask')"),
        // each row of About opens its own page
        s("AboutRows", "(async () => { window.__about = []; const a = await import('./app.js'); for (const t of [\"What's new\", 'Licences', 'Report a bug']) { let r; while (!(r = [...document.querySelectorAll('.tab c-row')].find((x) => x.querySelector('.title')?.textContent === t))) await new Promise(requestAnimationFrame); r.querySelector('.act').click(); window.__about.push(document.querySelector('.licences .page-title')?.textContent); a.go('settings', { tab: 'device' }); } })()", "=window.__about?.join() === \"What's new,Licences,Report a bug\" && document.querySelector('.tab c-toggle')"),
        s("ChangePin", "__w.click('c-row .act', 'Change')", "c-pin#pin-new"),
        s("PinChanged", "__w.type('#pin-now input', '123456'); __w.type('#pin-new input', '654321'); __w.click('.flow c-button button', 'Save PIN')", "=document.querySelector('.c-toast') && document.querySelector('c-toggle')"),
        // the code shows at once; a device asks; No is the default
        s("AddDevice", "__w.click('c-sidenav button', 'Account'); setTimeout(() => __w.click('c-button button', 'Add a device'), 300)", "=document.querySelector('.adding canvas') && document.querySelector('.adding code')?.textContent === 'K7D2-P4X9-M2C8-QRTV' && document.querySelector('c-field#approve-code')"),
        s("AddDeviceAsks", "__w.world({ compared: true })", "=document.querySelector('.adding .check-number')?.textContent === '482 913' && document.activeElement?.textContent === 'No' && document.querySelector('.adding .who')?.textContent.includes('Pixel 9')"),
        s("AddDeviceAdded", "setTimeout(() => __w.click('.adding c-button button', 'Approve'), 1100)", "=document.querySelector('.adding c-notice')?.textContent.includes('Added')"),
        // the other direction: a phone reads the code a new device shows
        s("ScanCode", "__w.world({ camera: true, compared: false }).then(() => import('./app.js')).then((a) => a.refresh().then(() => { a.go('addDevice'); setTimeout(() => __w.click('.flow c-button button', 'Scan its code'), 600); }))", "=document.querySelector('.adding c-notice')?.textContent.includes('is asking')"),
        s("AddKey", "__w.world({ camera: false }).then(() => import('./app.js')).then((a) => a.refresh()).then(() => { __w.click('.back-link'); setTimeout(() => __w.click('c-button button', 'Add a security key'), 300); })", "c-field#manage-key-pin"),
        s("AddPasskey", "__w.click('.back-link'); setTimeout(() => __w.click('c-button button', 'Add a passkey'), 300)", "=document.querySelector('c-pin#again') && [...document.querySelectorAll('h1')].some((h) => h.textContent === 'Add a passkey')"),
        s("ChangePassword", "__w.click('.back-link'); setTimeout(() => __w.click('c-row .act', 'Change'), 300)", "c-field#new-password"),
        s("ReplaceRecovery", "__w.click('.back-link'); setTimeout(() => __w.click('c-row .act', 'Replace'), 300)", "c-field#current-recovery"),
        s("ReplaceRecoveryShown", "__w.type('#current-recovery input', 'CRK1-AAAAA'); __w.type('#again input', '123456'); __w.click('.flow c-button button', 'Continue')", ".flow c-codebox.print-this"),
        s("ReplaceRecoveryCheck", "__w.click('.flow c-button button', \"I've saved it\")", "c-field#group-4"),
        s("RecoveryReplaced", "__w.type('#group-1 input', 'QW3RT'); __w.type('#group-4 input', 'HJK9L'); __w.click('.flow c-button button', 'Replace')", "=document.querySelector('.c-toast') && document.querySelector('c-sidenav')"),
        // Settings, Apps (docs/design/app.md, Apps): Git turned off on a slow
        // network is gone from Home within 100 ms, from search and from its
        // own screen; a game server still running is asked about; all on
        // again after
        // every app but AI, which is turned on and off in itself
        s("AppsTab", "__w.click('c-sidenav button', 'Apps')", "=document.querySelectorAll('.apps-tab .sect:first-child c-row').length === window.__home.length - 1 && !document.querySelector('.apps-tab c-row[data-app=ai]') && [...document.querySelectorAll('.apps-tab .sect h2')].map((h) => h.textContent).join() === 'Your apps,In ourfamily,In acme' && [...document.querySelectorAll('.apps-tab c-toggle button')].every((b) => b.ariaChecked === 'true')"),
        s("AppsGitAsk", "__w.world({ netSlow: 800 }).then(() => document.querySelector('.apps-tab .sect:first-child c-row[data-app=git] c-toggle button').click())", "=document.querySelector('.apps-tab .app-ask:not([hidden]) .words')?.textContent === 'Git leaves Home and search on all your devices.' && document.querySelector('.apps-tab .app-ask:not([hidden]) .kept').textContent === 'Nothing is deleted: data, servers and sites are kept. Turning it back on restores it as it was.' && document.querySelector('.apps-tab .sect:first-child c-row[data-app=git] c-toggle button').ariaChecked === 'true'"),
        s("AppsGitOffHome", "(() => { window.__apps = -1; __w.click('.apps-tab .app-ask:not([hidden]) c-button.off button'); const t = performance.now(); __w.click('c-header .home'); setTimeout(() => { window.__apps = [...document.querySelectorAll('.home-page .app > span:last-child')].map((a) => a.textContent).join() === __w.homeWithout('Git') ? performance.now() - t : -1; }, 0); })()", "=window.__apps >= 0 && window.__apps < 100"),
        still("AppsGitScreen", "import('./app.js').then((m) => m.go('git'))", "=document.querySelector('.home-page') && !document.querySelector('.git-home') && document.querySelector('c-header .home span:last-child')?.textContent === 'Commonty'", "an app that is off has no screen: Home stays"),
        s("AppsSearch", "__w.type('.big-search input', 'lake'); document.querySelector('.big-search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))", ".results .hit"),
        s("AppsSearchOwn", "__w.click('.results c-tabs button', 'david')", "=[...document.querySelectorAll('.results .sect h2')].map((h) => h.textContent).join() === 'Mail,Games,Files' && document.querySelector('.results c-tabs [aria-selected=true]')?.textContent === 'david'"),
        s("AppsGamesAsk", "__w.menu('Settings'); setTimeout(() => document.querySelector('.apps-tab .sect:first-child c-row[data-app=games] c-toggle button').click(), 400)", "=document.querySelector('.apps-tab .app-ask:not([hidden]) .running')?.textContent === 'Still running: Valheim server. Stop it, or leave it running?' && document.querySelector('.apps-tab .app-ask:not([hidden]) c-button.leave') && document.querySelector('.apps-tab .app-ask:not([hidden]) c-button.stop')"),
        s("AppsGamesStopped", "__w.click('.apps-tab .app-ask:not([hidden]) c-button.stop button')", "=document.querySelector('.c-toast:last-child').textContent === 'Games is off, and what it ran is stopped' && document.querySelector('.apps-tab .sect:first-child c-row[data-app=games] c-toggle button').ariaChecked === 'false' && !document.querySelector('.apps-tab .app-ask:not([hidden])')"),
        s("AppsOnHome", "(() => { window.__apps = -1; document.querySelector('.apps-tab .sect:first-child c-row[data-app=git] c-toggle button').click(); document.querySelector('.apps-tab .sect:first-child c-row[data-app=games] c-toggle button').click(); const t = performance.now(); __w.click('c-header .home'); setTimeout(() => { window.__apps = [...document.querySelectorAll('.home-page .app > span:last-child')].map((a) => a.textContent).join() === __w.homeWithout() ? performance.now() - t : -1; }, 0); })()", "=window.__apps >= 0 && window.__apps < 100"),
        still("AppsFastNetwork", "__w.world({ netSlow: 0 })", ".home-page .apps", "only the walk's network changes: the page stays as it is"),
        // acme's owner hides Git in acme's space (its signed settings): gone
        // from acme's Home and screens, still in the person's own; shown again
        s("AppsSpaceAsk", "__w.menu('Settings'); setTimeout(() => document.querySelector('.apps-tab .sect:nth-child(3) c-row[data-app=git] c-toggle button').click(), 400)", "=document.querySelector('.apps-tab .app-ask:not([hidden]) .words')?.textContent === 'Git leaves Home and search in acme for everyone in it.' && document.querySelector('.apps-tab .app-ask:not([hidden]) .kept')"),
        s("AppsSpaceOff", "__w.click('.apps-tab .app-ask:not([hidden]) c-button.off button'); setTimeout(() => import('./space.js').then((m) => m.pickSpace('b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1')).then(() => __w.click('c-header .home')), 600)", "=[...document.querySelectorAll('.home-page .app > span:last-child')].map((a) => a.textContent).join() === 'Files,Movies'"),
        still("AppsSpaceScreen", "import('./app.js').then((m) => m.go('git'))", "=document.querySelector('.home-page') && !document.querySelector('.git-home')", "an app that is off has no screen: Home stays"),
        s("AppsSpaceOwn", "import('./space.js').then((m) => m.pickSpace(null)).then(() => __w.click('c-header .home'))", "=[...document.querySelectorAll('.home-page .app > span:last-child')].map((a) => a.textContent).join() === __w.homeWithout()"),
        s("AppsSpaceOn", "__w.menu('Settings'); setTimeout(() => document.querySelector('.apps-tab .sect:nth-child(3) c-row[data-app=git] c-toggle button').click(), 400)", "=document.querySelector('.apps-tab .sect:nth-child(3) c-row[data-app=git] c-toggle button')?.ariaChecked === 'true' && document.querySelector('.c-toast:last-child').textContent === 'Git is on in acme'"),
        s("AppsSpaceDone", "__w.click('c-header .home')", ".home-page .apps"),
        // a status read that began before a settings write and answers after
        // it (Home's order, the space): the write stands, the stale answer is
        // read again. Home's order and the space are put back after
        s("StatusRace", "(async () => { window.__race = null; const app = await import('./app.js'); const apps = await import('./apps.js'); const space = await import('./space.js'); const was = app.status.settings.homeOrder?.keys ?? []; await __w.world({ statusSlow: 500 }); const read = app.refresh(); await new Promise((r) => setTimeout(r, 100)); await apps.setHomeOrder(['git', 'mail']); const read2 = app.refresh(); await new Promise((r) => setTimeout(r, 100)); await space.pickSpace('b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1'); await Promise.all([read, read2]); const got = { order: app.status.settings.homeOrder?.keys?.join(), space: app.status.settings.space }; await __w.world({ statusSlow: 0 }); await apps.setHomeOrder(was); await space.pickSpace(null); await app.refresh(); window.__race = got; })().catch((e) => window.__errors.push('walk: ' + e))", "=(window.__note = `after the writes: ${JSON.stringify(window.__race)}`) && window.__race && window.__race.order === 'git,mail' && window.__race.space === 'b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1'"),
        still("StatusRaceDone", "__w.click('c-header .home')", "=[...document.querySelectorAll('.home-page .app > span:last-child')].map((a) => a.textContent).join() === __w.homeWithout()", "the race put Home back; the steps after start from it"),
        // Home arranged by hand (docs/design/app.md, Apps): Git dragged in
        // front of Mail, the others moving aside while it passes, drawn
        // within 50 ms, kept for the account; then back with the keyboard
        // ten times there and back: the slowest drag within 50 ms, whatever
        // the machine is doing (a drag reads no layout per move, arrange.js).
        // Each aimed where the tiles came to rest, as a person's hand does:
        // the drag places by the tiles' layout, not their slide under way
        s("HomeDrag", "(() => { window.__drag = -1; window.__mid = ''; const row = document.querySelector('.home-page .apps'); const names = () => [...row.querySelectorAll('.app')].map((b) => b.dataset.name).join(); const tile = (n) => [...row.querySelectorAll('.app')].find((b) => b.dataset.name === n); const ev = (t, el, x, y) => el.dispatchEvent(new PointerEvent(t, { bubbles: true, pointerId: 7, pointerType: 'mouse', button: 0, clientX: x, clientY: y })); const settle = () => row.getAnimations({ subtree: true }).forEach((a) => a.finish()); const drag = (to) => { const g = tile('Git').getBoundingClientRect(); const t = performance.now(); ev('pointerdown', tile('Git'), g.left + 40, g.top + 40); ev('pointermove', row, g.left + 20, g.top + 40); ev('pointermove', row, to.x, to.y); const mid = names() + (tile('Git').classList.contains('dragging') ? ' dragging' : ''); ev('pointerup', row, to.x, to.y); return [performance.now() - t, mid]; }; let worst = 0; for (let i = 0; i < 10; i++) { settle(); const m = tile('Mail').getBoundingClientRect(); const [a, mid] = drag({ x: m.left + 5, y: m.top + 40 }); worst = Math.max(worst, a); window.__mid = mid; if (i < 9) { settle(); const last = [...row.querySelectorAll('.app')].pop().getBoundingClientRect(); worst = Math.max(worst, drag({ x: last.right - 5, y: last.top + 40 })[0]); } } window.__drag = worst; })()", "=(window.__note = `slowest drag ${window.__drag.toFixed(1)} ms, ${window.__mid}`) && window.__mid === __w.homeGitAt(0) + ' dragging' && window.__drag >= 0 && window.__drag < 50 && [...document.querySelectorAll('.home-page .app')].map((b) => b.dataset.name).join() === __w.homeGitAt(0) && !document.querySelector('.home-page .app.dragging')"),
        s("HomeDragKept", "window.__left = window.__stayed = false; __w.click('.home-page .app', 'Files'); setTimeout(() => { window.__stayed = Boolean(document.querySelector('.home-page')); __w.click('.home-page .app', 'Files'); }, 100); setTimeout(() => { window.__left = !document.querySelector('.home-page'); __w.click('c-header .home'); }, 400)", "=window.__stayed && window.__left && [...document.querySelectorAll('.home-page .app')].map((b) => b.dataset.name).join() === __w.homeGitAt(0)"),
        s("HomeKeys", "(() => { const b = [...document.querySelectorAll('.home-page .app')].find((x) => x.dataset.name === 'Git'); b.focus(); for (let i = 0; i < 3; i++) document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', altKey: true, bubbles: true })); })()", "=[...document.querySelectorAll('.home-page .app')].map((b) => b.dataset.name).join() === __w.homeGitAt(3) && document.activeElement?.dataset.name === 'Git' && document.querySelector('.home-page .apps .sr')?.textContent === 'Git, 4 of ' + window.__home.length"),
    ]
}

fn phone() -> Vec<Step> {
    vec![
        s("PhoneSettings", "__w.menu('Settings')", "=document.querySelector('.settings:not(.open) c-sidenav') && getComputedStyle(document.querySelector('.settings > .page')).display === 'none' && !document.querySelector('c-header').classList.contains('sub')"),
        s("PhoneSettingsOpen", "__w.click('c-sidenav button', 'This device')", "=document.querySelector('.settings.open c-toggle') && document.querySelector('.settings .page-title').textContent === 'This device' && getComputedStyle(document.querySelector('.settings > .side')).display === 'none' && document.querySelector('c-header').classList.contains('sub')"),
        s("PhoneSettingsBack", "__w.click('c-header .home')", "=document.querySelector('.settings:not(.open) c-sidenav') && !document.querySelector('c-header').classList.contains('sub')"),
        s("PhoneApps", "__w.click('c-sidenav button', 'Apps')", "=document.querySelector('.settings.open .apps-tab') && document.querySelector('.settings .page-title').textContent === 'Apps' && document.querySelector('.apps-tab c-row[data-app=git] c-toggle').getBoundingClientRect().right <= 390"),
        s("PhoneAppsBack", "__w.click('c-header .home')", "=document.querySelector('.settings:not(.open) c-sidenav')"),
    ]
}

fn answers(command: &str, args: &Value) -> Result<Value, String> {
    let text = |k: &str| args[k].as_str().unwrap_or_default().to_string();
    match command {
        "manage" => manage(args["action"].clone()),
        "admin" => admin(args["action"].clone()),
        "my_boxes" => Ok(boxes().clone().into()),
        "control" => control(&args["action"]),
        "rename_box" => rename_box(&text("id"), &text("name")),
        "add_box" => {
            let id = text("id").trim().to_ascii_lowercase();
            commonty_storage::mine::check_box(&id).map_err(|e| e.to_string()).map(|_| {
                let b = json!({ "id": id, "name": id, "added": now(), "up": true });
                boxes().push(b.clone());
                b
            })
        }
        "remove_box" => {
            boxes().retain(|b| b["id"] != text("id"));
            Ok(Value::Null)
        }
        "storage_usage" => Ok(json!({ "used": 4_120_000_000_u64, "limit": 189_000_000_000_u64 })),
        "change_pin" => {
            let (now, new) = (text("pin"), text("newPin"));
            if now.is_empty() {
                Err("wrong PIN".into())
            } else {
                commonty_app_device::devkey::check_new_pin(&new).map(|_| Value::Null)
            }
        }
        "network" => crate::walk_games::network(&args["action"]),
        "buckets" => Ok(json!({ "address": "http://127.0.0.1:41731", "buckets": ["my-backups"], "made": null, "public": {}, "not_sent": null,
            "waiting": [{ "id": 1, "key": "Backups", "what": "Delete files in my-backups, starting with old/2025.tar" }], "keys": [{
            "id": "CMNTYEXAMPLE", "name": "Backups", "bucket": "my-backups", "ends": 1_800_000_000u64, "last_used": null,
            "actions": ["get", "head", "list", "put"] }] })),
        "git_keys" => {
            let key = |id: &str, name: &Value, repos: &Value| json!({ "id": id, "name": name, "repos": repos, "ends": 1_800_000_000u64, "lastUsed": null,
                "actions": ["create-branch", "fetch", "push"] });
            let mut keys = vec![key("CMNTYEXAMPLE", &json!("Build server"), &json!(["garden"]))];
            let asked = &args["action"];
            // one made here is a key of the repositories chosen, its secret shown the once
            let made = (asked["do"] == "key").then(|| {
                keys.push(key("CMNTYLAPTOP", &asked["name"], &asked["repos"]));
                json!({ "id": "CMNTYLAPTOP", "secret": "made-up-secret" })
            });
            Ok(json!({ "address": "http://127.0.0.1:41732/ann/", "repos": ["garden"], "made": made, "keys": keys }))
        }
        "agent" => {
            let began = std::time::Instant::now();
            while AGENT_HANGS.load(Ordering::SeqCst) && began.elapsed().as_secs() < 60 {
                std::thread::sleep(Duration::from_millis(50));
            }
            // the question with a PIN goes on waiting until it is right
            if AGENT_PIN.load(Ordering::SeqCst) && args["action"]["do"] == "answer" {
                if args["action"]["allow"] == true && args["pin"] != "123456" {
                    return Err("wrong PIN".into());
                }
                AGENT_PIN.store(false, Ordering::SeqCst);
            }
            Ok(agent(&args["action"]))
        }
        "monty" if args["action"]["do"].as_str().is_some_and(|d| d.starts_with("memory_")) => Ok(memory(&args["action"])),
        _ => Err(NOT_MINE.into()),
    }
}

// what the real app answers from the device alone (from_device in walk.rs)
fn on_device(command: &str, what: &str) -> bool {
    match command {
        "agent" => what == "state",
        "control" => what == "adminBoxesKept",
        _ => false,
    }
}

// what a step sets of the made-up world
fn set(value: &Value) -> Result<Option<Value>, String> {
    if value["agentAskPhotos"].as_bool() == Some(true) {
        AGENT_PHOTOS.lock().unwrap_or_else(|e| e.into_inner()).0 = true;
        if let Some(app) = APP.get() {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.eval("window.dispatchEvent(new CustomEvent('commonty-agent'));");
            }
        }
    }
    let card = value["agentAskCard"].as_str();
    if value["agentAsk"].as_bool() == Some(true) || value["agentAskPin"].as_bool() == Some(true) || card.is_some() {
        match value["agentAskPin"].as_bool() {
            Some(true) => AGENT_PIN.store(true, Ordering::SeqCst),
            _ if card.is_some() => *AGENT_CARD.lock().unwrap_or_else(|e| e.into_inner()) = card.map(|c| (c.to_string(), value["agentCardOn"].as_str().map(str::to_string))),
            _ => AGENT.lock().unwrap_or_else(|e| e.into_inner()).1 = true,
        }
        if let Some(app) = APP.get() {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.eval("window.dispatchEvent(new CustomEvent('commonty-agent'));");
            }
        }
    }
    // Developer settings' programs list not answering
    if let Some(on) = value["agentHang"].as_bool() {
        AGENT_HANGS.store(on, Ordering::SeqCst);
    }
    Ok(None)
}

// Developer settings, made up: on, two programs, a question when asked for
pub(super) static AGENT_HANGS: AtomicBool = AtomicBool::new(false);
pub(super) static AGENT: Mutex<(bool, bool, bool)> = Mutex::new((true, false, true));
// darktable asking for Photos, and what the person allowed it there
pub(super) static AGENT_PHOTOS: Mutex<(bool, Option<commonty_agent::proto::Grant>)> = Mutex::new((false, None));

// a browser fills a login that asks for the PIN (extension.md)
pub(super) static AGENT_PIN: AtomicBool = AtomicBool::new(false);
// a browser fills a card on a shop's page: the question in the app's own
// words, for this site
pub(super) static AGENT_CARD: Mutex<Option<(String, Option<String>)>> = Mutex::new(None);

pub(super) fn agent(action: &Value) -> Value {
    let mut a = AGENT.lock().unwrap_or_else(|e| e.into_inner());
    let mut ph = AGENT_PHOTOS.lock().unwrap_or_else(|e| e.into_inner());
    match action["do"].as_str() {
        Some("turnOn") => a.0 = true,
        Some("turnOff") => a.0 = false,
        Some("answer") if ph.0 => {
            ph.0 = false;
            if action["allow"] == true {
                ph.1 = Some(commonty_agent::proto::Grant { write: action["write"] == true,
                    albums: action["albums"].as_array().map(|x| x.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()) });
            }
        }
        Some("answer") if AGENT_CARD.lock().is_ok_and(|mut c| c.take().is_some()) => {}
        Some("answer") => a.1 = false,
        Some("stop") => a.2 = false,
        _ => {}
    }
    let question = if ph.0 {
        Some(json!({ "id": 2, "words": "darktable wants to use Photos", "path": "/usr/bin/darktable", "risk": false, "photos": true,
            "albums": [{ "id": "a".repeat(32), "name": "Grandma 90", "count": 86 }, { "id": "b".repeat(32), "name": "Acadia 2025", "count": 212 }] }))
    } else if AGENT_PIN.load(Ordering::SeqCst) {
        Some(json!({ "id": 3, "words": "Chromium wants to fill \u{201c}Bank\u{201d} on bank.example", "path": "/usr/bin/chromium", "risk": true, "pin": true }))
    } else if let Some((site, inside)) = AGENT_CARD.lock().ok().and_then(|c| c.clone()) {
        let risk = commonty_agent::proto::Risk::GiveDetails { name: "Everyday".into(), site, inside, card: true, pin: false, gives: ["number", "expiry date", "security code"].map(String::from).into() };
        Some(json!({ "id": 4, "words": format!("Chromium wants to {}", risk.words()), "site": risk.site(), "path": "/usr/bin/chromium", "risk": true, "pin": risk.proof() }))
    } else {
        a.1.then(|| json!({ "id": 1, "words": "kitty wants to use Git", "path": "/usr/bin/kitty", "risk": false }))
    };
    let mut programs = vec![
        json!({ "key": "4242-1", "name": "kitty", "path": "/usr/bin/kitty", "services": ["Git", "Files"], "last": now() - 120, "allowed": a.2 }),
        json!({ "key": "77-9", "name": "code", "path": "/usr/share/code/code", "services": ["Git"], "last": now() - 86400, "allowed": false }),
    ];
    if let Some(g) = &ph.1 {
        programs.insert(0, json!({ "key": "5150-3", "name": "darktable", "path": "/usr/bin/darktable", "services": ["Photos"], "last": now(), "allowed": true, "photos": g.words() }));
    }
    json!({
        "on": a.0,
        "programs": programs,
        "question": question,
        "left": [],
    })
}

pub(super) fn manage(action: Value) -> Result<Value, String> {
    match action["do"].as_str().unwrap_or_default() {
        "approve" => Ok(json!({ "fingerprint": "maple river ninety", "done": true })),
        "offer" => {
            let mut w = world();
            (w.compared, w.took) = (false, false);
            Ok(adding("waiting"))
        }
        "watch" => {
            let w = world();
            Ok(adding(if w.compared { "ready" } else if w.took { "asking" } else { "waiting" }))
        }
        "read" => {
            world().took = true;
            Ok(adding("asking"))
        }
        "allow" => Ok(adding("added")),
        "deny" => {
            world().compared = false;
            Ok(json!({ "done": false }))
        }
        // a made-up key in the shape sign-up shows
        "newRecovery" => Ok(json!({ "recovery": "CRK1-QW3RT-Y7UPA-SDF2G-HJK9L-ZXC4V-BNM8Q-W2E5R-T6YU7-IOP0A-SDF3G-HJ", "check": [1, 4], "done": false })),
        "replaceRecovery" if action["check"].as_str() != Some("QW3RT HJK9L") => Err("those groups are not the new recovery key's: check the key you saved".into()),
        _ => Ok(json!({ "done": true })),
    }
}

// the fleet as the made-up admin sees it: members, and invites still open
pub(super) static MEMBERS: Mutex<Vec<Value>> = Mutex::new(Vec::new());
pub(super) static INVITES: Mutex<Option<Vec<Value>>> = Mutex::new(None);

pub(super) fn admin(action: Value) -> Result<Value, String> {
    let mut members = MEMBERS.lock().unwrap_or_else(|e| e.into_inner());
    if members.is_empty() {
        members.extend([
            json!({ "key": "b1", "name": "david", "admin": true, "owner": true, "proposed": false, "me": true }),
            json!({ "key": "b2", "name": "lingyun", "admin": true, "owner": false, "proposed": false, "me": false }),
            json!({ "key": "b3", "name": "sam", "admin": false, "owner": false, "proposed": false, "me": false }),
        ]);
    }
    let mut invites = INVITES.lock().unwrap_or_else(|e| e.into_inner());
    let invites = invites.get_or_insert_with(|| vec![json!({ "key": "c1", "email": "sam@example.com", "sent": now() - 86400 })]);
    let key = action["key"].clone();
    let owner = members.iter().any(|m| m["key"] == key && m["owner"] == true);
    match action["do"].as_str().unwrap_or_default() {
        "members" => Ok(json!(*members)),
        "invites" => Ok(json!(*invites)),
        "makeAdmin" => Ok(json!({ "admin": true })),
        "cancelInvite" => {
            invites.retain(|i| i["key"] != key);
            Ok(json!({ "ok": true }))
        }
        "makeMember" | "remove" if owner => Err("the owner is never made a member or removed".into()),
        "makeMember" => {
            members.iter_mut().filter(|m| m["key"] == key).for_each(|m| m["admin"] = json!(false));
            Ok(json!({ "ok": true }))
        }
        // a ban, as the users log takes it: still listed, downloads for 30 days
        "remove" => {
            members.iter_mut().filter(|m| m["key"] == key).for_each(|m| m["exportDeadline"] = json!(now() + 30 * 86400));
            Ok(json!({ "ok": true }))
        }
        _ => Ok(json!({ "ok": true })),
    }
}

pub(super) static BOXES: Mutex<Vec<Value>> = Mutex::new(Vec::new());

pub(super) fn boxes() -> std::sync::MutexGuard<'static, Vec<Value>> {
    let mut b = BOXES.lock().unwrap_or_else(|e| e.into_inner());
    if b.is_empty() {
        b.push(json!({ "id": "box-7f3a", "name": "home1", "added": 1_796_000_000, "up": true }));
        b.push(json!({ "id": "box-c21e", "name": "cabin", "added": 1_796_100_000, "up": false }));
        b.push(json!({ "id": "box-90bd", "name": "attic", "added": 1_796_200_000, "up": true, "leaving": true }));
    }
    b
}

// the control Worker as the walk's world has it: a box this device added
// by its code, and the fleet's joined boxes as an admin sees them
pub(super) static JOINED: std::sync::Mutex<Vec<Value>> = std::sync::Mutex::new(Vec::new());
pub(super) static FLEET_BOXES: std::sync::Mutex<Option<(bool, Vec<Value>)>> = std::sync::Mutex::new(None);
// the fleet's boxes as last read, as the app keeps them
pub(super) static ADMIN_KEPT: std::sync::Mutex<Option<Value>> = std::sync::Mutex::new(None);
pub(super) const WALK_BOX: &str = "f209c1751e57d3c451286af649fe5b85ca69083aa43c5f33de37101fb382235a";
pub(super) const WALK_BOX2: &str = "3b91d2aa07c4e5f6a8b9c0d1e2f3a4b5c6d7e8f9a0b1c2d3e4f5a6b7c8d9e0f1";

pub(super) fn control(action: &Value) -> Result<Value, String> {
    let mut joined = JOINED.lock().unwrap_or_else(|e| e.into_inner());
    if joined.is_empty() {
        joined.push(json!({ "key": WALK_BOX, "added": now() - 3 * 86400, "lifecycle": "active", "seen": now() - 40, "release": 14, "placed": 2 }));
    }
    let mut fleet = FLEET_BOXES.lock().unwrap_or_else(|e| e.into_inner());
    let (published, boxes) = fleet.get_or_insert_with(|| (false, vec![
        json!({ "key": WALK_BOX, "lifecycle": "active", "owner": "david", "problem": null }),
        json!({ "key": WALK_BOX2, "lifecycle": "active", "owner": "ann", "problem": null }),
    ]));
    let key = action["key"].as_str().unwrap_or_default();
    match action["do"].as_str().unwrap_or_default() {
        "joined" => Ok(json!(*joined)),
        "claim" => {
            let code: String = action["code"].as_str().unwrap_or_default().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
            if code.len() != 8 {
                return Err("no box is showing that code".into());
            }
            let b = json!({ "key": WALK_BOX2, "added": now(), "lifecycle": "active", "seen": 0, "release": 0, "placed": 0 });
            joined.push(b.clone());
            Ok(b)
        }
        "change" => {
            let to = match action["change"].as_str().unwrap_or_default() {
                "pause" => "paused",
                "resume" => "active",
                "retire" => "retired",
                _ => return Err("pause, resume or retire".into()),
            };
            let b = joined.iter_mut().find(|b| b["key"] == key).ok_or("not a box this device added")?;
            b["lifecycle"] = json!(to);
            Ok(b.clone())
        }
        "publishKey" => {
            *published = true;
            Ok(json!("9c1f"))
        }
        "adminBoxes" => {
            let v = json!({ "published": *published, "boxes": *boxes });
            *ADMIN_KEPT.lock().unwrap_or_else(|e| e.into_inner()) = Some(v.clone());
            Ok(v)
        }
        "adminBoxesKept" => Ok(ADMIN_KEPT.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or(Value::Null)),
        "removeBox" => {
            boxes.iter_mut().filter(|b| b["key"] == key).for_each(|b| b["lifecycle"] = json!("removed"));
            Ok(Value::Null)
        }
        other => Err(format!("{other:?}: not a control action")),
    }
}

pub(super) fn rename_box(id: &str, name: &str) -> Result<Value, String> {
    let mut b = boxes();
    let found = b.iter_mut().find(|x| x["id"] == id).ok_or("no such box")?;
    found["name"] = json!(name);
    Ok(found.clone())
}

/// What Monty remembers in the walk: two notes, until they are deleted
pub(super) fn memory(action: &Value) -> Value {
    static GONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if action["do"] == "memory_delete_all" { GONE.store(true, Ordering::SeqCst); }
    let notes = if GONE.load(Ordering::SeqCst) { vec![] } else { vec![json!({ "id": "1", "text": "Tea, not coffee" }), json!({ "id": "2", "text": "The box is in the closet" })] };
    json!({ "on": true, "notes": notes })
}
