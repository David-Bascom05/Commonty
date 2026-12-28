//! The walk's steps of shell, and what its made-up account answers them.
use super::*;

pub(super) const PART: Part = Part {
    desktop: &[(0, desktop), (800, desktop_state_offline), (1700, desktop_locked)],
    phone: &[(0, phone), (1000, phone_locked)],
    answers,
    on_device,
    set,
    ..Part::NONE
};

fn desktop() -> Vec<Step> {
    vec![
        s("Login", "", "c-field#name"),
        s("SecurityKey", "__w.click('.gate .out .link', 'Use a security key')", "c-field#key-pin"),
        s("Recovery", "__w.click('.gate .out .link', 'Back to sign in'); setTimeout(() => __w.click('.gate .out .link', 'Use your recovery key'), 300)", "c-field#recovery"),
        // a new computer shows its code, no username typed
        s("Approve", "__w.click('.gate .out .link', 'Back to sign in'); setTimeout(() => { __w.type('#signin-pin input', '123456'); __w.click('.gate .out .link', 'Show a code for a signed-in device'); }, 300)", ".approve-card canvas"),
        // the other device has an older app: the username typed
        s("ApproveOlder", "__w.click('.gate .approve-card .link', 'no device is waiting')", ".older:not([hidden]) c-field#older-name"),
        s("ApproveCompare", "__w.world({ compared: true })", "=document.querySelector('.approve-card .check-number:not([hidden])')?.textContent === '482 913' && getComputedStyle(document.querySelector('.approve-card .mine')).display === 'none'"),
        // or a signed-in device's code is typed here
        s("TypeCode", "__w.click('.gate .out .link', 'Cancel'); setTimeout(() => __w.click('.gate .out .link', 'Type a code from a signed-in device'), 300)", "c-field#device-code"),
        s("TypedCode", "__w.type('#device-code input', 'K7D2-P4X9-M2C8-QRTV'); __w.type('#signin-pin input', '123456'); __w.click('.gate c-button button', 'Continue')", "=document.querySelector('.approve-card h1')?.textContent === 'Almost there' && getComputedStyle(document.querySelector('.approve-card .mine')).display === 'none'"),
        // a phone starts at scanning, and the camera opens at once
        s("Welcome", "__w.click('.gate .out .link', 'Cancel'); __w.world({ camera: true }).then(() => import('./app.js')).then((a) => a.refresh().then(() => a.go('welcome')))", "=document.querySelector('.gate .card-in c-button button')?.textContent === 'Scan a code from your computer' && !document.querySelector('c-field#name')"),
        s("Scanned", "__w.type('#signin-pin input', '123456'); __w.click('.gate c-button button', 'Scan a code from your computer')", "=document.querySelector('.approve-card h1')?.textContent === 'Almost there'"),
        s("ScannedCompare", "__w.world({ compared: true })", "=document.querySelector('.approve-card .check-number:not([hidden])')?.textContent === '482 913'"),
        s("Join", "__w.click('.gate .out .link', 'Cancel'); __w.world({ camera: false }).then(() => import('./app.js')).then((a) => a.refresh().then(() => { a.go('login'); setTimeout(() => __w.click('.gate .out .link', 'Join with an invite'), 300); }))", "c-field#invite"),
        s("PickName", "__w.type('#invite input', 'K7D2P-4X9M2-C8QRT'); __w.click('.gate c-button button')", "c-field#new-name"),
        s("RecoveryShow", "__w.type('#new-name input', 'david'); __w.click('.gate c-button button')", "c-codebox code"),
        s("RecoveryCheck", "__w.click('.gate c-button button', \"I've saved it\")", "c-field#group-5"),
        s("RecoveryCheckWrong", "__w.type('#group-2 input', 'FGHJK'); __w.type('#group-5 input', 'AAAAA'); __w.type('#create-pin input', '123456'); __w.click('.gate c-button button', 'Create account')", "=[...document.querySelectorAll('.gate form c-notice')].some((n) => !n.hidden) && document.querySelector('c-field#group-2')"),
        s("PinSix", "__w.type('#create-pin input', '12a34567')", "=document.querySelector('#create-pin input').value === '123456' && document.querySelectorAll('#create-pin .cell').length === 6 && document.querySelectorAll('#create-pin .cell.on').length === 6"),
        s("PinShort", "__w.type('#group-2 input', 'fghjk'); __w.type('#group-5 input', 'yz012'); __w.type('#create-pin input', '12345'); __w.click('.gate c-button button', 'Create account')", "=document.querySelector('c-pin#create-pin') && !document.querySelector('.home-page') && document.querySelectorAll('#create-pin .cell').length === 6 && document.activeElement === document.querySelector('#create-pin input')"),
        s("Home", "__w.type('#group-2 input', 'FGHJK'); __w.type('#group-5 input', 'YZ012'); __w.type('#create-pin input', '123456'); __w.click('.gate c-button button', 'Create account')", ".home-page .apps"),
        // every app's tile a colour of its own: no two within a clear distance
        s("HomeEvenRows", "", "=(() => { const rows = {}; for (const t of document.querySelectorAll('.home-page .app')) rows[t.offsetTop] = (rows[t.offsetTop] ?? 0) + 1; const n = Object.values(rows); window.__note = `rows of ${n.join(', ')}`; return n.length === 1 || (n[n.length - 1] > 1 && n[0] - n[n.length - 1] < n.length); })()"),
        s("HomeTileColours", "", "=(() => { const c = [...document.querySelectorAll('.home-page .tile')].map((t) => getComputedStyle(t).backgroundColor.match(/\\d+/g).slice(0, 3).map(Number)); window.__note = `${c.length} tiles`; return c.length >= 4 && c.every((a, i) => c.every((b, j) => i === j || Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]) > 40)); })()"),
        // the guides, from the menu: there at once, searched, a link followed, and back
        s("Docs", "window.__docs = -1; window.__at = document.querySelector('c-header').opt('service', ''); const t = performance.now(); new MutationObserver((_, o) => { if (document.querySelector('.doc-page h1')) { window.__docs = performance.now() - t; o.disconnect(); } }).observe(document.getElementById('view'), { childList: true, subtree: true }); __w.menu('Docs')", "=(window.__note = `the first page in ${Math.round(window.__docs)} ms`) && window.__docs >= 0 && document.querySelectorAll('.doc-list .leaf').length >= 3 && document.querySelector('.doc-list .leaf.on')"),
        // the page has the window's whole width: the sidebar, the text and its headings
        s("DocsWidth", "", "=(() => { const r = (q) => document.querySelector(q).getBoundingClientRect(); const side = r('.doc-side'), text = r('.doc-page'), heads = r('.doc-heads'); window.__note = `sidebar ${Math.round(side.width)}, text ${Math.round(text.width)}, headings ${Math.round(heads.width)}`; return side.left === 0 && text.left - side.right < 48 && text.width >= 640 && heads.left - text.right < 48 && innerWidth - heads.right < 48 && document.querySelectorAll('.doc-heads a').length === document.querySelectorAll('.doc-page .md :is(h2, h3)').length; })()"),
        // folders open and close by a press and by the arrow keys
        s("DocsFolders", "__w.click('.doc-list .leaf .name', 'Apps'); { const key = (k) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true })); document.querySelector('.leaf[data-path=\"Apps/Files\"]').focus(); key('ArrowRight'); key('ArrowRight'); window.__in = document.activeElement.dataset.path; key('ArrowLeft'); window.__out = document.activeElement.dataset.path; } __w.click('.doc-list .leaf .name', 'Start here')", "=window.__in === 'apps/files/index' && window.__out === 'Apps/Files' && document.querySelector('.leaf[data-path=\"Apps/Files\"]').ariaExpanded === 'true' && document.querySelector('.leaf[data-path=\"Start here\"]').ariaExpanded === 'false'"),
        s("DocsSearch", "__w.type('.doc-side input', 'recovery key')", "=(() => { const all = [...document.querySelectorAll('.doc-found')]; return all.length > 2 && new Set(all.map((r) => r.dataset.page)).size === all.length && all.every((r) => { const t = r.querySelector('.title'), x = r.querySelector('.text'); return t.scrollWidth <= t.clientWidth && x.getBoundingClientRect().height <= 2 * parseFloat(getComputedStyle(x).lineHeight) + 1 && r.querySelector('mark'); }) && all[0].querySelector('.place').textContent === 'Start here'; })()"),
        // a guide found, a link on it, and back to it
        s("DocsSearchOpen", "__w.click('.doc-found')", "=document.querySelector('.doc-page h1')?.textContent === document.querySelector('.doc-found.on .title')?.textContent && document.querySelector('.doc-page h1').textContent === 'Your recovery key'"),
        s("DocsSearchLink", "__w.click('.doc-link', 'Sign in on another device')", "=document.querySelector('.doc-page h1')?.textContent === 'Sign in on another device'"),
        s("DocsSearchBack", "__w.click('.doc-side c-button button')", "=document.querySelector('.doc-page h1')?.textContent === 'Your recovery key' && document.querySelector('.doc-found.on')"),
        // Down, Up and Enter from the box
        s("DocsSearchKeys", "{ const i = document.querySelector('.doc-side input'); i.focus(); const key = (k) => i.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true })); __w.type('.doc-side input', 'recovery key'); key('ArrowDown'); key('ArrowDown'); key('ArrowDown'); key('ArrowUp'); window.__second = document.querySelectorAll('.doc-found')[1].dataset.page; key('Enter'); }", "=document.querySelector('.doc-found.at')?.dataset.page === window.__second && document.querySelector('.doc-found.on')?.dataset.page === window.__second && document.activeElement === document.querySelector('.doc-side input')"),
        s("DocsLink", "__w.type('.doc-side input', ''); __w.click('.doc-list .leaf .name', 'Install the app'); __w.click('.doc-link', 'Sign in on another device')", "=document.querySelector('.doc-page h1')?.textContent === 'Sign in on another device' && document.querySelector('.doc-list .leaf.on')?.dataset.path === 'start-here/add-a-device'"),
        s("DocsBack", "__w.click('.doc-side c-button button'); setTimeout(() => __w.click('.doc-side c-button button'), 100); setTimeout(() => __w.click('.doc-side c-button button'), 200); setTimeout(() => __w.click('.doc-side c-button button'), 300); setTimeout(() => __w.click('.doc-side c-button button'), 400)", "=!document.querySelector('.docs-page') && document.querySelector('c-header')"),
        // opened again, the folders are as they were left
        s("DocsRemembers", "__w.menu('Docs')", "=document.querySelector('.leaf[data-path=\"Apps/Files\"]')?.ariaExpanded === 'true' && document.querySelector('.leaf[data-path=\"Apps/Photos\"]')?.ariaExpanded === 'false'"),
        s("DocsLeft", "__w.click('.doc-side c-button button')", "=!document.querySelector('.docs-page') && document.querySelector('.home-page .apps')"),
    ]
}

fn desktop_state_offline() -> Vec<Step> {
    vec![
        s("StateOffline", "__w.world({ offline: true })", "#offline:not([hidden]) c-button"),
        s("OfflineTryNow", "__w.click('#offline c-button button', 'Try now')", "#offline[hidden]"),
    ]
}

fn desktop_locked() -> Vec<Step> {
    vec![
        s("Locked", "__w.menu('Lock')", ".locked c-pin#pin"),
        // unlocked on a slow network: Home within 300 ms of pressing Unlock,
        // nothing on the network waited for (device.rs, an_unlock_waits_on_no_box)
        still("UnlockSlowNetwork", "__w.world({ netSlow: 800 })", ".locked c-pin#pin", "only the walk's network changes: the page stays as it is"),
        s("UnlockToHome", "(() => { window.__homeMs = -1; const t = performance.now(); __w.type('#pin input', '123456'); __w.click('.locked c-button button'); const look = () => { if (document.querySelector('.home-page .apps')) window.__homeMs = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(look); }; requestAnimationFrame(look); })()", "=window.__homeMs >= 0 && window.__homeMs < 300"),
        still("UnlockFastNetwork", "__w.world({ netSlow: 0 })", ".home-page .apps", "only the walk's network changes: the page stays as it is"),
        // storage.md, Reading on the device: with every box and service slow,
        // each screen that reads storage draws its content within 300 ms from
        // what the device holds (`from_device`), never waiting on the network
        still("DrawsFromDeviceSlow", "__w.world({ netSlow: 3000 })", ".home-page .apps", "only the walk's network changes: the page stays as it is"),
        s("DrawsFromDeviceFiles", "(async () => { window.__fp = -1; const m = await import('./app.js'); const t = performance.now(); m.go('files'); const look = () => { if (document.querySelector('.fs-body [data-id], .fs-body c-empty')) window.__fp = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(look); }; look(); })()", "=window.__fp >= 0 && window.__fp < 300"),
        s("DrawsFromDeviceMail", "(async () => { window.__fp = -1; const m = await import('./app.js'); const t = performance.now(); m.go('mail'); const look = () => { if (document.querySelector('.mail .items .msg, .mail .items .nothing')) window.__fp = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(look); }; look(); })()", "=window.__fp >= 0 && window.__fp < 300"),
        // and with the mail service dead: the same list, within the same time
        s("DrawsFromDeviceMailDead", "(async () => { window.__fp = -1; const m = await import('./app.js'); await __w.world({ offline: true }); m.go('home'); const t = performance.now(); m.go('mail'); const look = () => { if (document.querySelector('.mail .items .msg, .mail .items .nothing')) window.__fp = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(look); }; look(); })()", "=window.__fp >= 0 && window.__fp < 300"),
        still("DrawsFromDeviceMailBack", "__w.world({ offline: false })", ".mail .items", "only the walk's network changes: the page stays as it is"),
        s("DrawsFromDevicePhotos", "(async () => { window.__fp = -1; const m = await import('./app.js'); const t = performance.now(); m.go('photos'); const look = () => { if (document.querySelector('.ph-sizer .ph-row .ph-tile, .ph-sizer .empty')) window.__fp = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(look); }; look(); })()", "=window.__fp >= 0 && window.__fp < 300"),
        s("DrawsFromDeviceMovies", "(async () => { window.__fp = -1; const m = await import('./app.js'); const t = performance.now(); m.go('movies'); const look = () => { if (document.querySelector('.mv-main .mv-hero, .mv-main .mv-shelf, .mv-main c-empty')) window.__fp = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(look); }; look(); })()", "=window.__fp >= 0 && window.__fp < 300"),
        s("DrawsFromDeviceGit", "(async () => { window.__fp = -1; const m = await import('./app.js'); const t = performance.now(); m.go('git'); const look = () => { if (document.querySelector('.git-home .main-col') && !document.querySelector('.git-home .main-col').textContent.includes('Loading')) window.__fp = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(look); }; look(); })()", "=window.__fp >= 0 && window.__fp < 300"),
        still("DrawsFromDeviceFast", "__w.world({ netSlow: 0 })", ".git-home", "only the walk's network changes: the page stays as it is"),
        // an account learnt behind an unlock is drawn with no lock and unlock
        s("AccountUnknown", "__w.world({ noAccount: true }).then(() => import('./app.js')).then((m) => m.refresh()).then(() => __w.click('c-header .home'))",
          "=document.querySelector('.home-page .apps') && ![...document.querySelectorAll('.home-page .app > span:last-child')].some((a) => a.textContent === 'Mail')"),
        s("AccountLearnt", "__w.world({ noAccount: false }).then(() => window.dispatchEvent(new CustomEvent('commonty-account')))",
          "=[...document.querySelectorAll('.home-page .app > span:last-child')].some((a) => a.textContent === 'Mail')"),
        s("LockedAgain", "__w.menu('Lock')", ".locked c-pin#pin"),
        s("StateUpdate", "__w.type('#pin input', '123456'); __w.click('.locked c-button button')", "#banner:not([hidden])"),
        s("MailSearchOlder", "import('./app.js').then((m) => m.go('mail', { query: 'older' }))", ".mail .msg"),
        s("MailEmpty", "__w.world({ empty: true }).then(() => { __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Mail'), 300); })", ".list .nothing"),
        s("FilesEmpty", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Files'), 300)", ".fs-none"),
    ]
}

fn phone() -> Vec<Step> {
    vec![
        s("PhoneHome", "__w.world({ empty: false, needsPin: false }).then(() => __w.click('c-header .home'))", ".home-page .apps"),
    ]
}

fn phone_locked() -> Vec<Step> {
    vec![
        s("PhoneLocked", "__w.menu('Lock')", ".locked c-button"),
        s("PhoneUnlocked", "__w.click('.locked c-button button')", ".home-page .apps"),
    ]
}

fn answers(command: &str, args: &Value) -> Result<Value, String> {
    let text = |k: &str| args[k].as_str().unwrap_or_default().to_string();
    match command {
        "status" => Ok(status()),
        "unlock" => unlock(args["pin"].as_str().map(String::from)).map(|_| Value::Null),
        "lock" => {
            lock();
            Ok(Value::Null)
        }
        "activity" | "leave" => Ok(Value::Null),
        "sign_in" => sign_in(args["way"].clone()),
        "set_setting" => set_setting(text("name"), args["value"].clone()),
        "emoji" => crate::walk_emoji::emoji(&args["action"]),
        "crash" => crate::walk_crash::crash(&args["action"]),
        "explain" => Ok(crate::explain::answer(args["text"].as_str().unwrap_or_default())),
        // a new phone reads a computer's code; a signed-in one, a new device's
        "scan_code" => Ok(json!(if world().set_up { CODE } else { SHORT })),
        "opened_code" => Ok(Value::Null),
        "apps" => apps(&args["action"]),
        "try_now" => {
            world().offline = false;
            if let Some(app) = APP.get() {
                crate::tell::online(app, false);
            }
            Ok(json!({ "offline": false }))
        }
        _ => Err(NOT_MINE.into()),
    }
}

// what the real app answers from the device alone (from_device in walk.rs)
fn on_device(command: &str, what: &str) -> bool {
    match command {
        "status" | "unlock" | "lock" | "leave" | "activity" | "set_setting" => true,
        "apps" => what == "read",
        "emoji" => true,
        _ => false,
    }
}

// what a step sets of the made-up world
fn set(value: &Value) -> Result<Option<Value>, String> {
    crate::walk_crash::world(value);
    Ok(None)
}

pub(super) fn apps(action: &Value) -> Result<Value, String> {
    if action["do"] == "order" {
        let keys: Vec<String> = serde_json::from_value(action["keys"].clone()).map_err(|_| "keys are the apps in order")?;
        let o = serde_json::to_value(commonty_app_core::apps::order_of(&keys, now())).map_err(|e| e.to_string())?;
        *ORDER.lock().unwrap_or_else(|e| e.into_inner()) = Some(o.clone());
        return Ok(json!({ "homeOrder": o }));
    }
    let app = action["app"].as_str().unwrap_or_default().to_string();
    if action["do"] != "read" && !commonty_app_core::apps::known(&app) {
        return Err(format!("no app {app:?}"));
    }
    let choice = || json!({ "on": action["on"].as_bool() == Some(true), "at": now() });
    with_apps(|a| match action["do"].as_str() {
        Some("read") => Ok(json!({ "apps": a.0, "running": { "games": a.1 } })),
        Some("set") => {
            a.0[app.as_str()] = choice();
            Ok(json!({ "apps": a.0 }))
        }
        Some("stop") if app == "games" => {
            a.1.clear();
            Ok(json!({}))
        }
        _ => Err("not an apps action".into()),
    })
}

pub(super) fn unlock(pin: Option<String>) -> Result<(), String> {
    let mut w = world();
    if w.needs_pin && pin.as_deref().unwrap_or("").is_empty() {
        return Err("type the device PIN".into());
    }
    w.unlocked = true;
    Ok(())
}

pub(super) fn lock() {
    let mut w = world();
    w.unlocked = false;
    // an update came while it was open
    w.update_ready = true;
}

pub(super) fn sign_in(way: Value) -> Result<Value, String> {
    let mut w = world();
    match way["way"].as_str().unwrap_or_default() {
        "join" | "add" => {
            w.joining = true;
            w.took = way["code"].is_string();
            w.compared = false;
            Ok(json!({ "joining": joining(&w), "done": false }))
        }
        "poll" => Ok(json!({ "joining": w.joining.then(|| joining(&w)), "done": false })),
        "stop" => {
            (w.joining, w.compared) = (false, false);
            Ok(json!({ "done": false }))
        }
        "hold" => {
            w.holding = Some(way["name"].as_str().unwrap_or_default().to_string());
            Ok(json!({ "done": false }))
        }
        "prepare" => Ok(json!({ "recovery": "CRK1-ABCDE-FGHJK-MNPQR-STVWX-YZ012-34567-89ABC-DEFGH-JKMNP-QRSTV-W", "check": [2, 5], "done": false })),
        "create" => {
            if way["check"].as_str() != Some("FGHJK YZ012") {
                return Err("those groups are not the recovery key's: check the key you saved".into());
            }
            let pin = way["pin"].as_str().unwrap_or_default();
            if w.needs_pin {
                commonty_app_device::devkey::check_new_pin(pin)?;
            }
            w.set_up = true;
            w.unlocked = true;
            w.holding = None;
            Ok(json!({ "done": true }))
        }
        _ => {
            w.set_up = true;
            w.unlocked = true;
            Ok(json!({ "done": true }))
        }
    }
}

// The last saved recipe, exported by the device onto `original` (a white
// picture the editor's size), as PhotoEditText compares it with the editor's
// own canvas. With WALK_TEXT_REFERENCE set to a folder, the editor's canvas
// and the recipe are kept there: photos-render's fixture (tests/text.rs).
pub(super) fn text_export(action: &Value) -> Result<Value, String> {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let recipe = LAST_EDIT.lock().unwrap_or_else(|e| e.into_inner()).clone().ok_or("nothing saved")?;
    let recipe: commonty_photos_core::recipe::Recipe = serde_json::from_value(recipe).map_err(|e| e.to_string())?;
    let original = b64.decode(action["original"].as_str().unwrap_or_default()).map_err(|e| e.to_string())?;
    if let Some(dir) = std::env::var_os("WALK_TEXT_REFERENCE") {
        let dir = std::path::PathBuf::from(dir);
        let reference = b64.decode(action["reference"].as_str().unwrap_or_default()).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("text-reference.png"), reference).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("text-reference.json"), serde_json::to_vec_pretty(&recipe).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    }
    Ok(json!({ "export": b64.encode(commonty_photos_render::edited(&original, &recipe)?) }))
}
