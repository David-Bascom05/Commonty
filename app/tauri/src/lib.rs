//! The Commonty app (docs/design/app.md): a window that runs only the app's
//! own pages and asks the app for a few narrow things
mod agent;
mod monty;
mod agent_kept;
mod agenttest;
mod background;
#[cfg(desktop)]
pub mod clipboard;
mod commands;
mod files_pictures;
mod opened;
#[cfg(desktop)]
mod copying;
mod page_export;
mod page_own;
mod doortest;
// the test device and its boxes are Unix's alone
#[cfg(all(test, target_os = "linux"))]
mod e2e_backups_again;
#[cfg(all(test, unix))]
mod e2e_every_device_lost;
mod explain;
mod frametest;
mod headless;
mod leaving;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
mod keymap;
mod notes;
mod livecheck;
mod oslock;
mod pdf;
mod services;
mod webprocess;
#[cfg(target_os = "linux")]
mod pinch;
#[cfg(not(target_os = "android"))]
mod places;
#[cfg(desktop)]
mod print;
#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod signintest;
mod smoke;
mod tell;
// the phone's own library, for the backup
#[cfg(target_os = "android")]
use commonty_app_photos::photos_phone as this_phone;
#[cfg(target_os = "ios")]
use commonty_app_photos::photos_iphone as this_phone;
mod testexit;
mod titlebar;
mod walk;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
mod webdata;
mod walk_org;
mod walk_files;
mod walk_here;
mod walk_games;
mod walk_people;
mod walk_projects;
mod walk_computers;
#[cfg(target_os = "linux")]
mod walk_ssh;
mod walk_passwords;
mod walk_emoji;
mod walk_translate;
mod walk_pages;
mod walk_pdf;
mod walk_save;
#[cfg(target_os = "linux")]
mod walk_dialog;
mod walk_crash;
mod walk_backups;
mod backups;
#[cfg(desktop)]
mod backupstest;
mod projects;
mod walk_ai;
mod save;
mod tv;
mod tvtest;
mod walk_monty;
mod walk_movies;
mod walk_music;
mod walk_dictation;
#[cfg(all(test, target_os = "linux"))]
mod nsstest;

// the device and the services, each a crate of its own (services.rs), by
// the names the shell has always used for them
#[cfg(target_os = "android")]
pub(crate) use commonty_app_device::android;
pub(crate) use commonty_app_device::{crash, device, net};
#[cfg(target_os = "android")]
pub(crate) use commonty_app_device::{feed, notify, signin};
#[cfg(target_os = "linux")]
pub(crate) use commonty_app_device::privnet;
pub(crate) use commonty_app_photos::{map, photos, photos_backup};
#[cfg(desktop)]
pub(crate) use commonty_app_movies::movies;
pub(crate) use commonty_app_movies::movies_convert;
pub(crate) use commonty_app_games::{games, games_covers};
#[cfg(any(desktop, target_os = "android"))]
pub(crate) use commonty_app_updater::updater;
#[allow(unused_imports)]
use services::prelude::*;

use commonty_app_core::lock::Why;
use device::Device;
use std::sync::Arc;
use std::time::Duration;
use tauri::{Manager, WindowEvent};

type Handler = Box<dyn Fn(tauri::ipc::Invoke) -> bool + Send + Sync>;

/// The window's commands; with `--walk` or `--frame-test`, the same names
/// answered from the walk's made-up account (walk.rs, frametest.rs)
fn handler() -> Handler {
    if frametest::on() {
        return Box::new(frametest::handle);
    }
    if walk::on() {
        return Box::new(walk::handle);
    }
    let real: Handler = Box::new(tauri::generate_handler![
        commands::status,
        commands::list_things,
        commands::open_thing,
        commands::open_pdf,
        commands::open_mail_pdf,
        commands::open_git_pdf,
        commands::file_token,
        commands::unlock,
        commands::lock,
        commands::leave,
        commands::activity,
        commands::notices,
        commands::sign_in,
        commands::manage,
        commands::mail,
        commands::monty,
        commands::set_setting,
        commands::my_boxes,
        commands::rename_box,
        commands::remove_box,
        commands::storage_usage,
        commands::admin,
        commands::try_now,
        commands::change_pin,
        commands::add_box,
        commands::control,
        commands::git,
        commands::scan_code,
        commands::opened_code,
        commands::opened_note,
        commands::org,
        commands::games,
        commands::guests,
        commands::photos,
        commands::movies,
        commands::music,
        commands::dictation,
        commands::pages,
        commands::pdf,
        commands::apps,
        commands::emoji,
        commands::agent,
        commands::network,
        commands::computers,
        commands::ai,
        commands::crash,
        commands::backups,
        commands::buckets,
        commands::api_keys,
        commands::git_save,
        commands::git_add,
        commands::projects,
        commands::passwords,
        commands::people,
        commands::explain,
        commands::files,
        commands::tv,
        commands::translate,
        commands::here,
    ]);
    let real = gated(real);
    let real: Handler = Box::new(move |invoke| {
        if tv::on(invoke.message.webview_ref().app_handle()) { tv::handle(invoke) } else { real(invoke) }
    });
    // the phone's walk begins once the app's context is there (setup)
    #[cfg(target_os = "android")]
    return Box::new(move |invoke| if walk::on() { walk::handle(invoke) } else { real(invoke) });
    #[cfg(not(target_os = "android"))]
    real
}

/// How often the idle lock is looked at
const IDLE_ROUND: Duration = Duration::from_secs(15);

/// Locked, only `WHILE_LOCKED` runs: every call of the window passes here
/// first, so no command has to remember to ask
fn gated(real: Handler) -> Handler {
    Box::new(move |invoke| {
        let message = &invoke.message;
        if !commonty_app_core::commands::WHILE_LOCKED.contains(&message.command())
            && !doortest::report(message.command(), message.payload())
            && message.webview_ref().state::<Device>().unlocked_here().is_err()
        {
            invoke.resolver.reject("locked");
            return true;
        }
        real(invoke)
    })
}

/// Archive in mails' notices, behind the screen: each stays until it is done,
/// also over a lock. One that does not work is said again as new
#[cfg(target_os = "android")]
fn archive_noted(device: &Device) {
    let presses = &commonty_app_device::presses::ARCHIVED;
    while let Some(note) = device.is_unlocked().then(|| presses.first()).flatten() {
        let mark = commonty_app_core::commands::Mail::MarkAll { ids: vec![note.id.clone()], read: None, spam: None, archived: Some(true), trashed: None };
        if let Err(e) = device.in_one_sitting(|| device.mail(&mark)) {
            if !device.is_unlocked() {
                return;
            }
            eprintln!("mail: not archived from its notice: {e}");
            android::notify_mail(serde_json::json!({ "count": 1 }));
        }
        presses.done(&note);
    }
}

/// Phones: mail the boxes hold is taken in after each sync, and a
/// notification says how many arrived while the app is not in front. The
/// app stays unlocked off the screen for the idle window (the same setting
/// as on computers), with the phone's "Commonty is unlocked" notification
/// while it is, so these syncs run
#[cfg(target_os = "android")]
fn new_mail(_: &tauri::AppHandle, device: &Device) {
    // Mail turned off in Settings, Apps: taken in still, nothing said, and
    // the push address taken back (docs/design/app.md, Apps)
    let on = device.app_on("mail");
    if on {
        // its words only where the person lets notices say them; one a filter
        // put away at once leaves an older one the newest, which is not said
        let newest = || device.settings().preview_on("mail").then(|| device.to_say()).flatten();
        let before = newest().map_or(0, |n| n.0);
        android::new_mail(|| device.take_in_mail(), || newest().filter(|n| n.0 > before).map(|n| n.1));
    } else if let Err(e) = device.take_in_mail() {
        eprintln!("mail not taken in: {e}");
    }
    // while the phone is locked the app is too: the mail service wakes the
    // phone through its push distributor instead, and the phone says "New mail"
    let vapid = signin::fleet_str("mailPushVapid");
    let address = if on { android::push_address(vapid.as_deref()) } else { None };
    // with Mail's previews on, the notify key: the service then seals who
    // wrote and the subject to it (docs/design/feed.md, Notify-only key)
    let settings = device.settings();
    let notify = notify::public_for("mail", &|s| settings.preview_on(s));
    if let Err(e) = device.leave_push_address(address, notify) {
        eprintln!("push: address not left with the mail service: {e}");
    }
}

#[cfg(not(target_os = "android"))]
fn new_mail(_: &tauri::AppHandle, _: &Device) {}

// one arm on a phone
#[allow(clippy::single_match)]
fn window_event(window: &tauri::Window, event: &WindowEvent) {
    // a second start that only says the first does not answer has no device
    if window.try_state::<Device>().is_none() {
        return;
    }
    // one for printing goes when it is closed, and nothing else with it
    #[cfg(desktop)]
    if print::is_one(window.label()) {
        return;
    }
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            let device = window.state::<Device>();
            let app = window.app_handle().clone();
            // with background on, closing hides to the tray, locked
            let background = cfg!(desktop) && device.settings().background;
            // on computers the window goes at once and is let go of when
            // what waits to be sent has gone, or BEFORE_CLOSE has passed
            #[cfg(desktop)]
            {
                api.prevent_close();
                // (not while a question is about to be asked in it)
                if !leaving::LEAVING.holds() {
                    let _ = window.hide();
                }
            }
            #[cfg(not(desktop))]
            let _ = api;
            #[cfg(desktop)]
            print::close(&app);
            // the page saves what it has not (Mail's draft)
            if let Some(page) = app.get_webview_window("main") {
                let _ = page.eval("window.dispatchEvent(new Event('commonty-closing'))");
            }
            let window = window.clone();
            // off the main thread: a program's request under way may
            // hold the state
            std::thread::spawn(move || {
                #[cfg(desktop)]
                {
                    if leaving::asks(&app, "close") {
                        return;
                    }
                    let _ = window.hide();
                }
                // the save is on disk before anything is let go (on computers `asks` waits for it)
                #[cfg(not(desktop))]
                std::thread::sleep(std::time::Duration::from_millis(200));
                let d = app.state::<Device>();
                d.send_before_close(commonty_app_device::send::BEFORE_CLOSE);
                d.locking.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                d.lock(Why::WindowClosed);
                d.locking.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                #[cfg(desktop)]
                if !background {
                    let _ = window.destroy();
                }
                #[cfg(not(desktop))]
                let _ = (window, background);
            });
        }
        // behind other windows, nothing reads storage on a timer
        #[cfg(desktop)]
        WindowEvent::Focused(front) => window.state::<Device>().in_front.store(*front, std::sync::atomic::Ordering::SeqCst),
        // files dropped on the window: kept here, the page told only that
        // something came (Movies' Add to Movies takes them, movies.rs, an open page, attach.rs, a game server's mods, games_mods.rs, and Files, uploads.rs)
        #[cfg(desktop)]
        WindowEvent::DragDrop(e) => {
            let said = match e {
                tauri::DragDropEvent::Enter { .. } | tauri::DragDropEvent::Over { .. } => "true",
                tauri::DragDropEvent::Leave => "false",
                tauri::DragDropEvent::Drop { paths, .. } => {
                    let device = window.state::<Device>();
                    movies::dropped(&device, paths.clone());
                    commonty_app_games::games_mods::dropped(&device, paths.clone());
                    commonty_app_pages::attach::PageFilesExt::page_files_dropped(&*device, paths.clone());
                    device.upload_dropped(paths.clone());
                    "'dropped'"
                }
                _ => return,
            };
            if let Some(w) = window.app_handle().get_webview_window("main") {
                let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('commonty-drop', {{ detail: {said} }}))"));
            }
        }
        _ => {}
    }
}

// one expansion per build, for run and for the audit's test (smoke.rs)
fn context<R: tauri::Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

/// The app's runs that test it. (--live-check is not one: it is the live
/// services' own check, with the test account)
const TEST_MODES: [&str; 6] = ["--walk", "--frame-test", "--agent-test", "--door-test", "--tv-test", "--smoke"];

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    smoke::began();
    // iOS takes the word of a background task only before the app has started
    #[cfg(target_os = "ios")]
    commonty_app_device::ios::job_ready();
    // before a thread or a process of the window's begins
    commonty_app_device::openfiles::raise();
    // a device's caps on the Cloudflare relay, before any request
    // (docs/internal/cloudflare-budget.md, Per path caps)
    commonty_storage_net::relay_budget::init(commonty_storage_net::relay_budget::DEVICE_FOR_NOW);
    // the private networks' helper, run as root by pkexec once the person
    // approves an interface (privnet.rs): nothing else of the app starts
    #[cfg(target_os = "linux")]
    {
        let args: Vec<String> = std::env::args().collect();
        if args.get(1).map(String::as_str) == Some("network-helper") {
            match privnet::helper(&args[2..]) {
                Ok(()) => std::process::exit(0),
                Err(e) => {
                    eprintln!("network-helper: {e}");
                    std::process::exit(1)
                }
            }
        }
    }
    // --walk and --frame-test: an Xvfb and folders of their own, or no start
    // the services told what the device does, before anything opens it
    services::register();
    let own = headless::isolate();
    // where the environment cannot move the app's folder (Windows, the Macs),
    // a test's app is given its own
    let own = own.filter(|_| !cfg!(target_os = "linux")).map(|root| root.join("data"));
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    photos::decoders_first();
    let mut context = context();
    // WebKit's own caches kept small, before the window starts (webdata.rs);
    // never for the walk's or a test's isolated folders' sake alone
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    webdata::tidy(&context.config().identifier);
    if std::env::args().any(|a| a == "--audit") {
        let mut problems = smoke::audit(context.config());
        problems.extend(smoke::shipped());
        for p in &problems {
            eprintln!("audit: {p}");
        }
        std::process::exit(if problems.is_empty() { 0 } else { 1 });
    }
    // every test mode, said once: no address fleet.json pins (signin.rs).
    // A build for the iPhone's simulator is a test, however it is opened
    if cfg!(all(target_os = "ios", target_abi = "sim")) || std::env::args().any(|a| TEST_MODES.contains(&a.as_str())) {
        commonty_app_device::signin::refuse_pinned();
    }
    smoke::start();
    agenttest::start();
    doortest::start();
    tvtest::start();
    livecheck::start();
    frametest::start();
    walk::start();
    // the dialogs and the browser are asked for from Rust only: no
    // capability grants the window their commands
    let builder = background::plugins(tauri::Builder::default());
    // a message's page on its way to paper, to its own window alone (print.rs)
    #[cfg(desktop)]
    let builder = builder.register_uri_scheme_protocol("print", |ctx, request| print::scheme(ctx.app_handle(), ctx.webview_label(), request.uri().path()));
    let builder = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        // pictures for Photos' <img>, from memory or this device's sealed
        // copy, off the window's thread (photos.rs)
        // a page of an open PDF as a PNG: "/<session>/<page>/<scale>" (and "/whole", with its marks)
        // (pdf.rs: a thread of the sitting, stoppable, bounded in time)
        .register_asynchronous_uri_scheme_protocol("pdf", |ctx, request, responder| {
            if walk::on() {
                return walk_pdf::scheme(request.uri().path().to_string(), responder);
            }
            pdf::scheme(ctx.app_handle().state::<Device>().inner().clone(), request.uri().path().to_string(), responder);
        })
        .register_asynchronous_uri_scheme_protocol("photo", |ctx, request, responder| {
            let handle = ctx.app_handle().clone();
            let path = request.uri().path().to_string();
            let asked = request.headers().get("range").and_then(|v| v.to_str().ok()).map(str::to_string);
            // the window's own page reads a video's bytes with fetch: answered
            // to that page alone (photos::app_origin), nothing else
            let origin = request.headers().get("origin").and_then(|v| v.to_str().ok()).filter(|o| photos::app_origin(o)).map(str::to_string);
            let preflight = request.method() == tauri::http::Method::OPTIONS;
            std::thread::spawn(move || {
                if tv::on(&handle) {
                    return responder.respond(tv::scheme(&handle, &request));
                }
                let device = handle.state::<Device>();
                // a video: the part the player asked for, from its opening
                // seconds on this device or a range of storage (photos.rs)
                let kind = path.split('/').nth(2).unwrap_or_default().to_string();
                // a shared album's video: "/<token>/a/<album>/m/<id>"
                let shared = kind == "a" && path.split('/').nth(4) == Some("m");
                if kind == "m" || kind == "mv" || kind == "mc" || matches!(kind.as_str(), "fv" | "fs" | "ev" | "es" | "rv" | "rs") || shared {
                    let cors = |b: tauri::http::response::Builder| match &origin {
                        Some(o) => b.header("access-control-allow-origin", o.as_str()).header("access-control-allow-headers", "range")
                            .header("access-control-expose-headers", "content-range").header("vary", "origin"),
                        None => b,
                    };
                    if preflight {
                        if let Ok(a) = cors(tauri::http::Response::builder().status(204)).body(Vec::new()) { responder.respond(a); }
                        return;
                    }
                    // a converted piece (movies_convert.rs), whole, never kept
                    if kind == "mc" {
                        let got = if walk::on() { crate::walk_movies::piece(&path) } else { device.movie_piece(&path) };
                        let answer = match got {
                            Ok(b) => cors(tauri::http::Response::builder()).header("content-type", "video/mp4").header("cache-control", "no-store").body(b),
                            // not made yet (a slow read): the window asks again; else the stream ended
                            Err(e) if e == movies_convert::NOT_YET => cors(tauri::http::Response::builder()).status(503).body(Vec::new()),
                            // why it ended, in the window's own words (movies_convert.rs)
                            Err(e) => cors(tauri::http::Response::builder()).status(404).body(e.into_bytes()),
                        };
                        if let Ok(a) = answer { responder.respond(a); }
                        return;
                    }
                    let (start, len) = photos::range(asked.as_deref());
                    let found = if walk::on() { walk::video(&path, start, len) }
                        else if kind == "mv" { device.movie_bytes(&path, start, len) }
                        else if matches!(kind.as_str(), "fv" | "ev" | "rv" | "rs") { opened::part(&device, &path, start, len) }
                        else if kind == "fs" || kind == "es" { opened::shapes(&device, &path) } else { device.video_bytes(&path, start, len) };
                    let answer = match found {
                        Ok(p) => cors(tauri::http::Response::builder())
                            .status(206)
                            .header("content-type", "video/mp4")
                            .header("accept-ranges", "bytes")
                            .header("content-range", format!("bytes {}-{}/{}", p.start, p.start + p.bytes.len() as u64 - 1, p.total))
                            // the app's own capped caches hold these: WebKit keeps none
                            .header("cache-control", "no-store")
                            .body(p.bytes),
                        // why a file is not shown, for the file viewer to say
                        Err(e) => cors(tauri::http::Response::builder()).status(416).body(if matches!(kind.as_str(), "fv" | "fs" | "ev" | "es" | "rv" | "rs") { e.into_bytes() } else { Vec::new() }),
                    };
                    if let Ok(a) = answer { responder.respond(a); }
                    return;
                }
                // Movies' pictures (movies.rs): posters, backdrops, stills;
                // Games' covers, fetched from Steam here (games_covers.rs)
                let found = if kind == "gc" { if walk::on() { crate::walk_games::cover(&path) } else { crate::games_covers::cover(&device, &path) } }
                    else if walk::on() { walk::photo(&path) }
                    else if kind == "ft" || kind == "fp" { files_pictures::picture(&device, &path).map(|b| (b, "image/jpeg", true)) }
                    else if kind == "ma" { device.movie_art(&path).map(|b| (b, "image/jpeg", true)) }
                    // Music's covers, the library's and the catalogues' (commonty-app-music)
                    // fetched here when it is not kept: not handed over once locked meanwhile
                    else if kind == "mu" || kind == "mr" { device.in_one_sitting(|| device.music_art(&path)).map(|b| (b, "image/jpeg", true)) }
                    else { device.photo_bytes(&path) };
                // the map's tiles and glyphs are read with fetch, by the page
                // alone (photos::app_origin): without these headers WebKit
                // refused every one and the Map drew nothing (0.13)
                // The grid's tiles too: the page reads them with fetch (photos.js, byBitmap);
                // and a photo that stands in a page, drawn into its export (pages/export.js)
                let map = matches!(kind.as_str(), "t" | "f" | "w" | "g" | "g2" | "gs" | "gl" | "s");
                let start = || match (&origin, map) {
                    (Some(o), true) => tauri::http::Response::builder().header("access-control-allow-origin", o.as_str()).header("vary", "origin"),
                    _ => tauri::http::Response::builder(),
                };
                let answer = match found {
                    Ok((bytes, kind, _)) => start()
                        .header("content-type", kind)
                        // the app's own capped caches hold every picture (the
                        // recent cache, memory, the map's): WebKit keeps none
                        // on its disk too (webdata.rs)
                        .header("cache-control", "no-store")
                        .body(bytes),
                    Err(_) => start().status(404).body(Vec::new()),
                };
                if let Ok(a) = answer { responder.respond(a); }
            });
        });
    #[cfg(desktop)]
    let builder = builder.plugin(updater::plugin());
    #[cfg(target_os = "ios")]
    let builder = builder.on_web_content_process_terminate(webprocess::ended);
    // A simulator on a virtual Mac, GitHub's: its graphics driver ends at a
    // WebGL drawing (the map Photos makes ready), and nothing of the page is
    // drawn after. Asked for by what drives it (tests/iphone/simulator.py)
    #[cfg(all(target_os = "ios", target_abi = "sim"))]
    let builder = if std::env::var_os("COMMONTY_TEST_NO_WEBGL").is_some() {
        eprintln!("test: the page is given no WebGL, so no map and no model is drawn");
        let none = "const get = HTMLCanvasElement.prototype.getContext; HTMLCanvasElement.prototype.getContext = function (kind, ...more) { return /webgl/.test(kind) ? null : get.call(this, kind, ...more); };";
        builder.plugin(tauri::plugin::Builder::<tauri::Wry, ()>::new("no-webgl").js_init_script(none).build())
    } else {
        builder
    };
    builder
        .setup(move |app| {
            titlebar::buttons();
            #[cfg(target_os = "ios")]
            commonty_app_device::ios::place_page();
            let dir = match own {
                Some(d) => d,
                None => app.path().app_data_dir()?,
            };
            // one copy of the app at a time: a second start brings the first
            // one's window up and ends, before it opens anything
            #[cfg(desktop)]
            {
                use commonty_app_device::instance::{first, Start};
                let handle = app.handle().clone();
                let quiet = std::env::args().any(|a| a == background::BACKGROUND_ARG);
                match first(&dir, quiet, move || background::came_up(&handle)) {
                    Start::First => {}
                    Start::Shown => std::process::exit(0),
                    // nothing is opened: the dialog, then this process ends
                    Start::Silent(running) => {
                        background::unanswered(app.handle(), running);
                        return Ok(());
                    }
                }
            }
            // the emulator test's phone, likewise, before a device is opened
            #[cfg(target_os = "android")]
            if android::test_run() {
                commonty_app_device::signin::refuse_pinned();
            }
            // what is kept on an iPhone goes into no backup, before any of it
            // is there; the walk's made-up device has a folder of its own
            #[cfg(target_os = "ios")]
            if !walk::on() {
                commonty_app_device::ios::no_backup(&dir)?;
            }
            // a TV is not one of the person's devices: its own page, and
            // nothing below, which is all for a device (tv.rs)
            if tv::is_one() {
                return tv::start(app, &dir);
            }
            if tv::may_be_one() {
                tv::window(app, None)?;
            }
            let device = if doortest::on() { doortest::device(&dir) } else if agenttest::on() { agenttest::device(&dir) } else if livecheck::on() { livecheck::device(&dir) } else { Device::open(&dir) };
            let settings = device.settings();
            background::apply(app.handle(), &settings);
            // the page's process ending: reported, and the page loaded again
            webprocess::watch(app.handle());
            // a touchpad's pinch is the page's, never the whole window's
            #[cfg(target_os = "linux")]
            pinch::watch(app.handle());
            // the commit reports name (app/tauri/build.rs)
            crash::set_commit(env!("COMMONTY_COMMIT"));
            // crash reports: caught only while the setting is on, never in
            // the walk or the tests' made-up devices
            if !walk::on() && !agenttest::on() && !frametest::on() && !doortest::on() {
                crash::start(&dir, &settings);
            }
            app.manage(device);
            services::tell_ai(app.handle().clone());
            // Passwords' server, where it was set up and turned on (passwords.md)
            commonty_app_passwords::passwords::start(&app.state::<Device>(), Arc::new(services::PasswordsShell(app.handle().clone())));
            app.manage(agent::Agent::default());
            app.manage(monty::Monty::default());
            agent::start(app.handle());
            // the walk and the tests turn the switch, and mount nothing
            if walk::on() || agenttest::on() || livecheck::on() || doortest::on() || frametest::on() {
                commonty_app_files::start_nowhere(&app.state::<Device>());
            } else {
                commonty_app_files::start(&app.state::<Device>());
            }
            // Photos' and Music's watched folders, looked through every few minutes while
            // unlocked (photos_backup.rs, music_folders.rs), and an import that did not finish
            // gone on with (photos_import.rs); not during the walk or tests
            if !walk::on() && !agenttest::on() && !livecheck::on() && !doortest::on() {
                let handle = app.handle().clone();
                std::thread::spawn(move || loop {
                    std::thread::sleep(photos_backup::EVERY);
                    let device = handle.state::<Device>();
                    device.music_folders_look();
                    #[cfg(desktop)]
                    device.photos_backup_pass(device::now() as i64);
                    #[cfg(mobile)]
                    this_phone::send(&device);
                    device.photos_resume();
                    // device backups' schedule, and one a lock stopped (backups.rs)
                    backups::BackupsExt::backups_tick(&*device, &handle);
                    device.photos_add_resume();
                    device.photos_file_in();
                });
            }

            #[cfg(desktop)]
            {
                background::tray(app)?;
                let started_hidden = std::env::args().any(|a| a == background::BACKGROUND_ARG);
                if started_hidden && settings.background {
                    if let Some(w) = app.get_webview_window("main") {
                        w.hide()?;
                    }
                }
            }

            let handle = app.handle().clone();
            let watched = handle.clone();
            oslock::watch(
                Arc::new(move || leaving::lock(&handle, Why::SystemLocked)),
                Box::new(move || watched.state::<Device>().locks_with_computer.store(true, std::sync::atomic::Ordering::SeqCst)),
            );
            frametest::run(app.handle().clone());
            #[cfg(target_os = "android")]
            {
                walk::start_android();
                android::keystore_test();
                android::background_test();
                if let Ok(dir) = app.path().app_data_dir() {
                    commonty_app_translate::phone_test(dir.join("translate"));
                }
            }
            walk::run(app.handle().clone());
            agenttest::run(app.handle().clone());
            doortest::run(app.handle().clone());
            livecheck::run(app.handle().clone());
            #[cfg(all(target_os = "ios", target_abi = "sim"))]
            signintest::run(app.handle().clone());
            // the walk asks no real release service (walk.rs, local_only)
            #[cfg(any(desktop, target_os = "android"))]
            if !walk::on() && !doortest::on() {
                updater::start(app.handle().clone());
            }
            // a push through this app: the window's pages of it read again
            {
                let handle = app.handle().clone();
                commonty_git::app::on_moved(Box::new(move |repo: &str| {
                    if let (Some(w), Ok(name)) = (handle.get_webview_window("main"), serde_json::to_string(repo)) {
                        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('commonty-git-moved', {{ detail: {name} }}));"));
                    }
                }));
            }
            // an iPhone stops the app soon after it leaves the screen, its
            // memory as it was: it is locked before that, and at once when
            // the phone locks (lock.rs, app/ios/Sources/Phone.swift)
            #[cfg(target_os = "ios")]
            if !walk::on() {
                use commonty_app_core::lock::{OffScreen, OFF_SCREEN_MOST_IPHONE};
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    commonty_app_device::ios::watch();
                    // new photos while the app is locked, when iOS has time for them
                    this_phone::jobs(&handle.state::<Device>().dir);
                    let mut off = OffScreen::default();
                    loop {
                        std::thread::sleep(Duration::from_secs(1));
                        let device = handle.state::<Device>();
                        let front = commonty_app_device::ios::in_front();
                        device.in_front.store(front, std::sync::atomic::Ordering::SeqCst);
                        if device.is_unlocked() {
                            if let Some(why) = off.check_within(OFF_SCREEN_MOST_IPHONE, front, commonty_app_device::ios::phone_locked(), device::now()) {
                                let began = std::time::Instant::now();
                                leaving::lock(&handle, why);
                                eprintln!("lock: {why:?}, done in {} ms", began.elapsed().as_millis());
                            }
                        }
                        // at once, not a second later: iOS runs an app off the
                        // screen so slowly that the second can be its last
                        if !device.is_unlocked() {
                            off = Default::default();
                            if !commonty_app_device::ios::in_front() {
                                commonty_app_device::ios::rest();
                            }
                        }
                    }
                });
            }
            // the phone keeps the app running while it is unlocked, and no longer
            #[cfg(target_os = "android")]
            {
                // the phone locking locks the app at once; off the screen it
                // stays unlocked at most OFF_SCREEN_MOST, whatever the idle setting
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    let mut off = commonty_app_core::lock::OffScreen::default();
                    loop {
                        if !android::testing() {
                            let device = handle.state::<Device>();
                            if device.is_unlocked() {
                                if let Some(why) = off.check(android::in_front(), android::phone_locked(), device::now()) {
                                    leaving::lock(&handle, why);
                                }
                            } else {
                                off = Default::default();
                            }
                            android::unlocked(device.is_unlocked());
                            // Archive in mails' notices
                            android::gather_presses();
                            archive_noted(&device);
                            // an FCM ping while unlocked: follow and look again now
                            if device.is_unlocked() && android::push_woken() {
                                device.feed.signal(feed::Pending { gap: true, ..Default::default() });
                            }
                        }
                        std::thread::sleep(Duration::from_secs(1));
                    }
                });
            }
            testexit::set(app.handle());
            // the live change feed: a signal syncs what changed at once and
            // tells the window (feed.rs); nothing runs while nothing changes
            let handle = app.handle().clone();
            let page = handle.clone();
            let _ = handle.state::<Device>().page.set(Box::new(move |apps| tell::changed(&page, apps)));
            // no made-up account says anything on the computer it is walked on
            if !walk::on() && !doortest::on() {
                notes::begin(&handle);
            }
            std::thread::spawn(move || loop {
                let device = handle.state::<Device>();
                let p = device.feed.wait(Duration::from_secs(3600));
                if testexit::stopping() {
                    return;
                }
                // files and the rest drawn as soon as they are taken in, before
                // the disk; mail and shared spaces once they are read in too
                let early = !p.has(commonty_feed::Topic::Mail) && p.shared.is_empty();
                let told = std::cell::Cell::new(false);
                let taken = || if early && !told.replace(true) { tell::feed(&handle, &p) };
                if device.sync_on_signal(&p, &taken) {
                    if p.has(commonty_feed::Topic::Mail) {
                        new_mail(&handle, &device);
                        #[cfg(not(target_os = "android"))]
                        if let Err(e) = device.take_in_mail() {
                            eprintln!("mail not taken in: {e}");
                        }
                    }
                    if !told.get() {
                        tell::feed(&handle, &p);
                    }
                    // and programs that wait (git.md, Programs), now that the
                    // change is taken in
                    if p.services().contains(&"git") {
                        commonty_git::changes::tell();
                    }
                    // what the signal's topics did not name (mail's files), and
                    // Photos again now its library is read
                    let named = p.services();
                    let changed: Vec<&str> = std::mem::take(&mut *device.changed.lock().unwrap_or_else(|e| e.into_inner()))
                        .into_iter()
                        .filter(|s| *s == "photos" || !named.contains(s))
                        .collect();
                    if !changed.is_empty() {
                        tell::changed(&handle, &changed);
                    }
                }
            });
            #[cfg(desktop)]
            let serves_s3 = !walk::on() && !agenttest::on() && !livecheck::on() && !frametest::on();
            let handle = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(IDLE_ROUND);
                // an ending app takes no new work here (testexit.rs)
                if testexit::stopping() {
                    return;
                }
                let device = handle.state::<Device>();
                // idle by the next round: what the window holds is saved
                // while it still can be
                if device.idle_within(IDLE_ROUND) {
                    leaving::hand_over(&handle, leaving::HAND_OVER);
                }
                device.tick();
                // buckets' S3 address (buckets.rs): up while unlocked, so a
                // program's key works with no screen open
                #[cfg(desktop)]
                if serves_s3 {
                    // locked, offline or the port taken: the screen says which
                    use commonty_app_device::buckets;
                    let _ = buckets::serve(&commands::Window(handle.clone()), buckets::PORT);
                    let _ = commonty_app_git::keys::serve(&commands::Window(handle.clone()), commonty_app_git::keys::PORT);
                }
                // the uploader, after a sign-in too (one runs at a time)
                if device.with_client(|_| Ok(())).is_ok() && !device.uploading() {
                    let h = handle.clone();
                    std::thread::spawn(move || h.state::<Device>().upload_loop());
                }
                // a sync every ten minutes or so while in front, and at
                // once on a new network (core::sync)
                let synced = device.sync_if_due(net::network_now());
                // the map's weekly check, on computers, while unlocked
                if device.with_client(|_| Ok(())).is_ok() {
                    map::weekly(&device, device::now());
                }
                // game servers' new backups into the owner's storage (games_worlds.rs)
                if device.with_client(|_| Ok(())).is_ok() && !walk::on() {
                    let g = games::live();
                    let src: std::sync::Arc<dyn games::Source> = std::sync::Arc::new(games::Live::new(&device));
                    if g.load_for(&src).is_ok() && g.worlds_due(&*src) {
                        device.behind("games", move |_| g.worlds_pass(&src, None));
                    }
                }
                if synced {
                    new_mail(&handle, &device);
                }
                // what a sync (this one, or the one after an unlock) changed:
                // each screen showing it reads it again, from the device
                let changed: Vec<&str> = std::mem::take(&mut *device.changed.lock().unwrap_or_else(|e| e.into_inner())).into_iter().collect();
                if !changed.is_empty() {
                    tell::changed(&handle, &changed);
                }
                if changed.contains(&"git") {
                    commonty_git::changes::tell();
                }
                // public CI: pull requests looked at with that sync; jobs
                // already queued or sent moved on, off this loop
                if device.with_client(|_| Ok(())).is_ok() && (commonty_app_git::ci::ci_due(device::now()) || synced) {
                    let h = handle.clone();
                    std::thread::spawn(move || {
                        if let Err(e) = h.state::<Device>().ci_tick(synced) {
                            eprintln!("public CI: {e}");
                        }
                        commonty_app_git::ci::ci_done();
                    });
                }
                // the page told when a service stops or starts answering,
                // asked only while the window is in front
                if device.in_front.load(std::sync::atomic::Ordering::SeqCst) && device.online.due(device::now()) {
                    if let Some(offline) = device.check_online() {
                        tell::online(&handle, offline);
                    }
                }
            });
            Ok(())
        })
        .on_window_event(window_event)
        .invoke_handler(handler())
        .build({
            if tv::may_be_one() {
                context.config_mut().app.windows.iter_mut().for_each(|w| w.create = false);
            }
            context
        })
        .expect("the app could not start")
        .run(|_app, event| {
            // a photo from another app's share sheet, while this one is open;
            // one that comes locked is taken after the unlock
            #[cfg(target_os = "ios")]
            if let tauri::RunEvent::Opened { .. } = event {
                this_phone::send(&_app.state::<Device>());
            }
            if let tauri::RunEvent::Exit = event {
                commonty_app_files::stop();
                // a password copied goes with the app
                #[cfg(desktop)]
                clipboard::take();
            }
        });
}
