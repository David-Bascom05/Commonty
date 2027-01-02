//! `--signin-test`: a person signing up on an iPhone, in its simulator alone
//! (compiled for nothing else). The real window, the real device and the real
//! key store, against a users service made up for the run
//! (tests/iphone/simulator.py, COMMONTY_TEST_FLEET): the invite, a username,
//! the recovery key typed back, Home; then the app locks and is opened again.
//! Each way is taken by pressing what the screen shows. The simulator has no
//! Secure Enclave: it says which key was used
use crate::walk::shot;
use commonty_app_device::device::Device;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, WebviewWindow};

const MOST: Duration = Duration::from_secs(60);

/// What the script finds and does in the page as it stands: shadow-free kit
/// parts, by the words on them
const PAGE: &str = r#"
const shown = (e) => e.getClientRects().length > 0;
const button = (words) => [...document.querySelectorAll('button')].find((b) => shown(b) && !b.disabled && b.textContent.trim() === words);
const input = (label) => [...document.querySelectorAll('c-field')].find((f) => shown(f) && f.querySelector('.label')?.textContent === label)?.querySelector('input');
const type = (label, text) => { const i = input(label); if (!i) return false; i.focus(); i.value = text; i.dispatchEvent(new Event('input', { bubbles: true })); return true; };
const says = (words) => document.body.innerText.includes(words);
"#;

pub fn wanted() -> bool {
    std::env::args().any(|a| a == "--signin-test")
}

fn end(why: Result<(), String>) -> ! {
    match why {
        Ok(()) => println!("signin: passed"),
        Err(e) => println!("signin: FAILED: {e}"),
    }
    crate::testexit::end(0)
}

/// What the page answers to `js`, an expression
fn ask(w: &WebviewWindow, js: &str) -> Option<serde_json::Value> {
    let (say, heard) = mpsc::channel();
    w.eval_with_callback(format!("(() => {{ {PAGE}\nreturn {js}; }})()"), move |said| {
        let _ = say.send(said);
    })
    .ok()?;
    serde_json::from_str(&heard.recv_timeout(Duration::from_secs(10)).ok()?).ok()
}

fn until(w: &WebviewWindow, what: &str, js: &str) -> Result<(), String> {
    let start = Instant::now();
    while start.elapsed() < MOST {
        if ask(w, js) == Some(true.into()) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    // a made-up account's screen: its words say what stood in the way
    shot("signin-failed");
    Err(format!("{what}: not within {} s; the screen: {}", MOST.as_secs(), ask(w, "document.body.innerText").unwrap_or_default()))
}

fn press(w: &WebviewWindow, words: &str) -> Result<(), String> {
    until(w, &format!("the button {words}"), &format!("(() => {{ const b = button({words:?}); b?.click(); return Boolean(b); }})()"))
}

fn fill(w: &WebviewWindow, label: &str, text: &str) -> Result<(), String> {
    until(w, &format!("the field {label}"), &format!("type({label:?}, {text:?})"))
}

fn says(w: &WebviewWindow, words: &str) -> Result<(), String> {
    until(w, words, &format!("says({words:?})"))
}

fn sign_up(app: &AppHandle) -> Result<(), String> {
    let w = app.get_webview_window("main").ok_or("no window")?;
    let invite = std::env::var("COMMONTY_TEST_INVITE").map_err(|_| "COMMONTY_TEST_INVITE: no invite")?;
    println!("signin: the device's key: {}", commonty_app_device::ios::key_place());
    says(&w, "Welcome to Commonty")?;
    shot("signin-1-welcome");
    press(&w, "Join with an invite")?;
    fill(&w, "Invite code or link", &invite)?;
    shot("signin-2-invite");
    press(&w, "Continue")?;
    says(&w, "Choose a username")?;
    fill(&w, "Username", "david")?;
    shot("signin-3-username");
    press(&w, "Continue")?;
    says(&w, "Save your recovery key")?;
    shot("signin-4-recovery");
    let shown = ask(&w, "document.querySelector('c-codebox code').textContent").and_then(|v| v.as_str().map(str::to_string)).ok_or("no recovery key shown")?;
    press(&w, "I've saved it")?;
    says(&w, "Check your recovery key")?;
    let groups: Vec<&str> = shown.split('-').collect();
    let asked = ask(&w, "[...document.querySelectorAll('c-field .label')].map((l) => Number(l.textContent.replace('Group ', '')))").ok_or("no groups asked")?;
    for g in asked.as_array().into_iter().flatten().filter_map(|g| g.as_u64()) {
        fill(&w, &format!("Group {g}"), groups.get(g as usize).ok_or("a group the key does not have")?)?;
    }
    shot("signin-5-check");
    press(&w, "Create account")?;
    // the phone asks for the person before the account is made
    std::thread::sleep(Duration::from_secs(4));
    shot("signin-5-asked");
    if app.state::<Device>().is_unlocked() {
        return Err("the account was made, and the person had not answered".into());
    }
    println!("signin: asks for the person");
    until(&w, "Home", "says('Files') && says('Photos') && says('Mail')")?;
    // down to the home bar, the keyboard gone: the phone's two bars are 96 high
    until(&w, "the page over the whole screen", "screen.height - innerHeight < 110")?;
    shot("signin-6-home");
    println!("signin: signed up and on Home");

    let device = app.state::<Device>();
    crate::leaving::lock(app, commonty_app_core::lock::Why::SystemLocked);
    if device.is_unlocked() {
        return Err("locked, and its keys are still here".into());
    }
    // no answer from before opens it
    commonty_app_device::ios::forget();
    until(&w, "Unlock", "Boolean(button('Unlock'))")?;
    shot("signin-7-locked");
    press(&w, "Unlock")?;
    std::thread::sleep(Duration::from_secs(4));
    shot("signin-8-asked");
    if device.is_unlocked() {
        return Err("opened, and the person had not answered".into());
    }
    // whoever drives the simulator answers now, and no more after this
    println!("signin: asks for the person");
    until(&w, "Home, unlocked", "says('Files') && says('Photos') && says('Mail')")?;
    if !device.is_unlocked() {
        return Err("Home is shown and the device is locked".into());
    }
    shot("signin-9-unlocked");
    println!("signin: locked, and opened again");

    photos(&w, &device)?;

    // off the screen: locked before the phone stops it
    println!("signin: to be left");
    let start = Instant::now();
    while commonty_app_device::ios::in_front() {
        if start.elapsed() > MOST {
            return Err("still on the screen".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let left = Instant::now();
    while device.is_unlocked() {
        if left.elapsed() > MOST {
            return Err("off the screen for a minute, and not locked".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    println!("signin: locked itself {} s after it was left", left.elapsed().as_secs());
    until(&w, "Unlock, back on the screen", "Boolean(button('Unlock'))")?;
    shot("signin-10-back");
    while_locked(&w, &device)
}

// Commonty locked, and a photo comes: sent to the box with the key that can
// only add, by what iOS's background task runs (a simulator starts none, so it
// is said here that it has), and in the library after the next unlock
fn while_locked(w: &WebviewWindow, device: &Device) -> Result<(), String> {
    use crate::this_phone::{one, ThisPhone};
    use commonty_app_device::{device::now, ios};
    use commonty_app_photos::{photos_locked::Ran, photos_phone::Phone};
    let phone = ThisPhone::locked(&device.dir);
    let before = phone.list()?.len();
    println!("signin: another photo, while locked");
    let wait = |what: &str, so: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !so() {
            if start.elapsed() > MOST {
                return Err(format!("{what}: not within a minute"));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        Ok(())
    };
    wait("the new photo in the phone's library", &|| phone.list().is_ok_and(|l| l.len() == before + 1))?;
    ios::job_begin()?;
    wait("the run iOS starts", &|| !ios::job_goes())?;
    // a photo of the last hour waits
    let said = one(&device.dir, now() as i64 - 3600, &|| true)?;
    if said != Ran::Later {
        return Err(format!("a photo just taken was to wait, and the run said {said:?}"));
    }
    let said = one(&device.dir, now() as i64 + 60, &|| true)?;
    if said != Ran::All {
        return Err(format!("the photo was to be sent, and the run said {said:?}"));
    }
    if device.is_unlocked() || std::env::temp_dir().join("photo-going-up").exists() {
        return Err("unlocked by it, or a copy of a photo is left".into());
    }
    println!("signin: sent while locked");
    press(w, "Unlock")?;
    std::thread::sleep(Duration::from_secs(4));
    println!("signin: asks for the person");
    until(w, "Home, unlocked again", "says('Files') && says('Photos') && says('Mail')")?;
    // filed in behind Home; then the page, as an open one is not told of it
    wait("the photo sent while locked, in the library", &|| {
        commonty_app_photos::photos::library_of(device).is_ok_and(|l| l.read().library().items.len() == before + 1)
    })?;
    println!("signin: the photo sent while locked is in the library");
    ask(w, "(import('./app.js').then((m) => { m.go('home'); setTimeout(() => m.go('photos'), 500); }), true)");
    until(w, "the photo sent while locked, on the page", &format!("says('{} photos')", before + 1))?;
    shot("signin-11-sent-while-locked");
    println!("signin: the photo sent while locked is in Photos");
    Ok(())
}

// The library the simulator was given: two photos (and, from Apple, its own samples). They go to the
// made-up fleet's one box
fn photos(w: &WebviewWindow, device: &Device) -> Result<(), String> {
    use crate::this_phone::{send, ThisPhone};
    use commonty_app_photos::photos_phone::PhotosPhoneExt;
    let phone = ThisPhone::unlocked(&device.dir);
    until(w, "Photos on Home", "(() => { const p = [...document.querySelectorAll('a, button')].find((e) => shown(e) && e.textContent.trim().startsWith('Photos')); p?.click(); return Boolean(p); })()")?;
    std::thread::sleep(Duration::from_secs(3));
    let view = device.phone_backup_set(&phone, &serde_json::json!({ "on": true, "wifi": false }))?;
    println!("signin: the library: {} of its files chosen, access {}", view["total"], view["allowed"]);
    if view["allowed"] != "all" || view["total"].as_u64().unwrap_or(0) < 2 {
        return Err(format!("the two photos were to be there: {view}"));
    }
    send(device);
    let start = Instant::now();
    loop {
        let view = device.phone_backup_view(&phone)?;
        if view["there"] == view["total"] && view["running"] == false {
            break;
        }
        if start.elapsed() > MOST {
            return Err(format!("not backed up: {view}"));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    if std::env::temp_dir().join("photo-going-up").exists() {
        return Err("a copy of a photo is still in the temporary folder".into());
    }
    // what the person sees of it, the page opened anew (an open one is not
    // told of photos the phone sent): all of them there, and their pictures
    ask(w, "(import('./app.js').then((m) => { m.go('home'); setTimeout(() => m.go('photos'), 500); }), true)");
    let all = format!("says('{} photos') && document.querySelectorAll('.ph-tile:has(canvas, img)').length >= 2", view["total"]);
    until(w, "the phone's photos on the page", &all)?;
    std::thread::sleep(Duration::from_secs(2));
    shot("signin-photos");
    println!("signin: the phone's photos are in Photos");
    Ok(())
}

pub fn run(app: AppHandle) {
    if !wanted() {
        return;
    }
    std::thread::spawn(move || end(sign_up(&app)));
}
