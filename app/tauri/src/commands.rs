//! The window's commands: core::commands::COMMANDS, each a thin call into
//! the device. Whatever the window sends is checked here
#[allow(unused_imports)]
use crate::services::prelude::*;
use commonty_app_device::buckets;
use commonty_app_git::keys;
use commonty_app_device::device::Device;
use commonty_shared_take::picked::Picked;
use commonty_app_core::commands::{Admin, BoxView, Mail, Manage, Noted, SignIn, Status, Step, Thing, Usage, View};
use commonty_app_core::lock::Why;
use commonty_app_core::settings::Settings;
use tauri::{Manager, State};
use zeroize::Zeroizing;

// Every command but those a locked window may call answers only in the
// sitting it was asked in (`Device::in_one_sitting`): `gated` (lib.rs) has
// refused it while locked, and this refuses it when a lock came while it ran.
// A test below holds every command to it

#[tauri::command(async)]
pub fn status(device: State<'_, Device>) -> Status {
    crate::smoke::seen_status();
    crate::frametest::seen_status();
    crate::agenttest::seen_status();
    crate::livecheck::seen_status();
    crate::doortest::seen_status();
    let mut s = device.status();
    if s.unlocked { s.files_folder = commonty_app_files::status(); }
    s
}

#[tauri::command(async)]
pub fn list_things(device: State<'_, Device>, space: Option<String>) -> Result<Vec<Thing>, String> { device.in_one_sitting(|| {
    match space {
        None => device.things(),
        Some(space) if space.is_empty() => device.personal_things(),
        Some(space) => device.space_things(&space),
    }
})}

/// One app's answer to the one search (docs/design/search.md), and the apps
/// that can be asked. Each is asked by itself: a slow one holds up no other
#[tauri::command(async)]
pub fn find(device: State<'_, Device>, asked: commonty_app_device::find::Asked) -> Result<commonty_app_device::find::Found, String> {
    device.in_one_sitting(|| commonty_app_device::find::find(&device, asked))
}

#[tauri::command(async)]
pub fn findable(device: State<'_, Device>) -> Result<Vec<&'static str>, String> {
    device.in_one_sitting(|| {
        // (asked as the field is chosen: what reads the words starts)
        commonty_app_device::find::ready(&device);
        Ok(commonty_app_device::find::apps(&device))
    })
}

/// A file of this device shown as a PDF: the session for `mountPdf`, or why not
/// (the window then shows the file card). The person's own files and the files of a page; a shared
/// space's file is shown as its card until it is read here the same way
#[tauri::command(async)]
pub fn open_pdf(device: State<'_, Device>, name: String, room: Option<(f64, f64)>) -> Result<u64, String> { device.in_one_sitting(|| {
    // a page's own file, also one still on its way to storage
    if commonty_app_pages::attach::is_page_file(&name) { return crate::pdf::begun(&device, crate::pdf::open(&device, device.page_file(&name)?)?, room); }
    if device.settings().space.is_some() { return Err("not shown here".into()); }
    crate::pdf::begun(&device, crate::pdf::open_file(&device, name)?, room)
})}

/// A mail attachment shown as a PDF: the session for `mountPdf`, or why not
/// (the window then offers only Save)
#[tauri::command(async)]
pub fn open_mail_pdf(device: State<'_, Device>, id: String, index: usize, room: Option<(f64, f64)>) -> Result<u64, String> { device.in_one_sitting(|| {
    let (name, bytes) = device.attachment(&id, index)?;
    crate::pdf::begun(&device, crate::pdf::open_attached(&device, name, bytes)?, room)
})}

/// A PDF of one of the member's repositories, as it is at `at` (a commit, or a
/// branch): the session for `mountPdf`. It is only read
#[tauri::command(async)]
pub fn open_git_pdf(device: State<'_, Device>, repo: String, at: String, path: String, room: Option<(f64, f64)>) -> Result<u64, String> { device.in_one_sitting(|| {
    use commonty_app_git::git::GitExt;
    let mut bytes = Vec::new();
    crate::opened::git_whole(&|a| device.git(commonty_app_git::git::action(a)?), &repo, &at, &path, &mut bytes)?;
    let name = path.rsplit('/').next().unwrap_or(&path).to_string();
    crate::pdf::begun(&device, crate::pdf::open_attached(&device, name, bytes)?, room)
})}

/// What the addresses of files' bytes begin with, for this sitting (opened.rs)
#[tauri::command(async)]
pub fn file_token(device: State<'_, Device>) -> Result<String, String> { device.in_one_sitting(|| {
    device.unlocked_here()?;
    device.files_token()
})}

#[tauri::command(async)]
pub fn open_thing(device: State<'_, Device>, name: String, namespace: Option<String>) -> Result<View, String> { device.in_one_sitting(|| {
    // a page's own file, also one still on its way to storage
    if commonty_app_pages::attach::is_page_file(&name) { return Ok(commonty_app_core::commands::view(&name, &device.page_file(&name)?)); }
    if device.settings().space.is_some() { return device.space_view(&name, namespace.as_deref()); }
    if namespace.is_some() { return Err("choose the shared space before opening its file".into()); }
    device.view(&name)
})}

/// The PIN is taken into memory that is wiped when the call ends
/// (app/NOTES.md, The device PIN)
#[tauri::command(async)]
pub fn unlock(app: tauri::AppHandle, device: State<'_, Device>, pin: Option<Zeroizing<String>>) -> Result<(), String> {
    use tauri::Manager;
    // whether this device is still the account's: answered in time, a
    // removed device never shows Home; a slow answer does not hold Home up,
    // and locks the app when it comes, if it says removed
    let asker = app.clone();
    let standing = move |key: std::sync::Arc<dyn commonty_storage::keys::DeviceKey>| -> Result<(), String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let app = asker.clone();
        std::thread::spawn(move || {
            let device = app.state::<Device>();
            let r = device.check_standing(key.as_ref());
            if tx.send(r.clone()).is_err() {
                if let Err(e) = r {
                    eprintln!("{e}");
                    device.lock(commonty_app_core::lock::Why::Asked);
                }
            }
        });
        rx.recv_timeout(STANDING_WAIT).unwrap_or(Ok(()))
    };
    let before = device.users_answered();
    device.unlock_now(pin.as_ref().map(|p| p.as_str()), &standing)?;
    // not answered yet: asked again, and the window told once it is
    let asker = app.clone();
    std::thread::spawn(move || {
        let offline = |down| crate::tell::online(&asker, down);
        if asker.state::<Device>().confirm_standing(before, &std::thread::sleep, &offline) {
            crate::tell::account(&asker);
        }
    });
    // the boxes, behind Home
    let uploader = app.clone();
    std::thread::spawn(move || app.state::<Device>().after_unlock());
    // uploads on their own, never in the way of reads (Device::upload_loop)
    std::thread::spawn(move || uploader.state::<Device>().upload_loop());
    Ok(())
}

/// The longest an unlock waits for the users service to say this device is
/// still the account's (it answers in well under 100 ms when it is there)
const STANDING_WAIT: std::time::Duration = std::time::Duration::from_millis(1500);

/// The device PIN changed: the current one, then the new; both arrive in
/// memory that is wiped when the call ends
#[tauri::command(async)]
pub fn change_pin(device: State<'_, Device>, pin: Zeroizing<String>, new_pin: Zeroizing<String>) -> Result<(), String> { device.in_one_sitting(|| {
    device.change_pin(&pin, &new_pin)
})}

/// Off the window's thread: a program's request under way may hold the
/// state a while, and the window never waits on it
#[tauri::command(async)]
pub fn lock(device: State<'_, Device>) {
    device.lock(Why::Asked)
}

/// Whether the window holds something typed that could not be saved
/// (leaving.rs), that the rest is "sent", and the person's yes to "close" or
/// "quit" without it
#[tauri::command(async)]
pub fn leave(app: tauri::AppHandle, holds: bool, go: Option<String>) {
    if go.as_deref() == Some("sent") {
        crate::leaving::LEAVING.sent(holds);
        return;
    }
    crate::leaving::LEAVING.said(holds);
    #[cfg(desktop)]
    match go.as_deref() {
        Some("quit") => crate::background::quit(&app),
        Some("close") => {
            use tauri::Manager;
            crate::leaving::LEAVING.yes();
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.close();
            }
        }
        _ => {}
    }
    #[cfg(not(desktop))]
    let _ = (app, go);
}

/// The person did something in the window (app.js: a key, a press, the wheel).
/// This, a film playing (`movies`) and a recording being spoken (`dictation`) are what counts as use
#[tauri::command(async)]
pub fn activity(device: State<'_, Device>) {
    device.activity()
}

/// Notifications (docs/design/notifications.md): the app the window shows,
/// which says nothing while it is looked at, and what a press of one opens
#[tauri::command(async)]
pub fn notices(device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> {
    device.in_one_sitting(|| device.notices(&action))
}

/// Signing in or up; what is typed (PINs, a password, the recovery key)
/// arrives in memory that is wiped when the call ends
#[tauri::command(async)]
pub fn sign_in(device: State<'_, Device>, way: SignIn) -> Result<Step, String> {
    device.sign_in(&way)
}

#[tauri::command(async)]
pub fn manage(app: tauri::AppHandle, device: State<'_, Device>, action: Manage) -> Result<Step, String> { device.in_one_sitting(|| {
    // everything in the account, downloaded into a folder the person picks
    // in the system's dialog (accounts.md, Closing an account): the window
    // never names where
    if let Manage::ExportAll { pin } = &action {
        // everything at once asks again, as revoking does, and only a
        // closed account downloads everything; both before the dialog
        device.may_export_all(pin)?;
        #[cfg(not(target_os = "android"))]
        {
            use tauri_plugin_dialog::DialogExt;
            let Some(dir) = app.dialog().file().set_title("Where to save everything").blocking_pick_folder() else {
                return Ok(Step::default());
            };
            let (to, files) = device.export_to(&dir.into_path().map_err(|e| e.to_string())?)?;
            return Ok(Step {
                done: true,
                pending: Some(format!("{files} file{} saved in {}", if files == 1 { "" } else { "s" }, to.display())),
                ..Step::default()
            });
        }
        #[cfg(target_os = "android")]
        {
            let _ = &app;
            return Err("downloading everything is done from a computer".into());
        }
    }
    let mut step = device.manage(&action)?;
    if matches!(action, Manage::CloseAccount { .. }) {
        step.pending = commonty_app_ai::chatgpt::end_all(&device);
    }
    Ok(step)
})}

#[tauri::command(async)]
pub fn set_setting(
    app: tauri::AppHandle,
    device: State<'_, Device>,
    name: String,
    value: serde_json::Value,
) -> Result<Settings, String> {
    // `--frame-test` only: the page's report (frametest.rs), which exits
    crate::frametest::verdict(&name, &value);
    // `--door-test` only: the page's answers (doortest.rs)
    if crate::doortest::said(&name, &value) {
        return Ok(device.settings());
    }
    // `--live-check` only: the page's answers (livecheck.rs)
    if crate::livecheck::said(&name, &value) {
        return Ok(device.settings());
    }
    device.in_one_sitting(|| {
    let settings = device.set_setting(&name, &value)?;
    crate::background::apply(&app, &settings);
    if name.starts_with("crash") {
        crate::crash::set(&settings);
    }
    if name == "drive" { commonty_app_files::switched(&device); }
    // one budget for Photos' and Movies' recent pictures, the map's tiles, Git's copies and Games' covers
    if name == "cacheMb" { commonty_app_photos::photos::recap(&device); commonty_app_movies::movies::recap(&device); commonty_app_photos::map::recap(&device); commonty_app_git::git::trim(&device); commonty_app_games::games_covers::recap(&device); }
    Ok(settings)
    })
}

/// What an error's text is without anything a person wrote (explain.rs)
#[tauri::command(async)]
pub fn explain(device: State<'_, Device>, text: String) -> Result<serde_json::Value, String> { device.in_one_sitting(|| Ok(crate::explain::answer(&text))) }

/// Crash reports (docs/design/app.md, Crash reports): the next waiting, to
/// show as it would go, and Send, Don't send or Always send
#[tauri::command(async)]
pub fn crash(device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    crate::crash::command(&device, &action)
})}

/// Monty, the assistant in the corner: words and button ids in, typed
/// records out (docs/design/monty.md). Nothing while locked.
#[tauri::command(async)]
pub fn monty(app: tauri::AppHandle, device: State<'_, Device>, monty: State<'_, crate::monty::Monty>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    device.account_key()?;
    let sitting = device.this_sitting().ok_or("locked")?;
    let talk = crate::monty::talk(&sitting)?;
    // the page's own number for this message goes back with its words
    let turn = action["turn"].as_u64().unwrap_or(0);
    crate::monty::command(&monty, &talk, Some(&sitting), &crate::monty::DeviceStore(&device), &crate::monty::Mine::new(&sitting), &action, &mut |words| {
        if let Some(w) = app.get_webview_window("main") {
            let detail = serde_json::json!({ "turn": turn, "text": words });
            let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('commonty-monty', {{ detail: {detail} }}));"));
        }
    })
})}

/// The inbox: listing (after taking in what the boxes hold), opening,
/// marking, labels, member mail, aliases
/// Attaching, saving and opening a link go through the system's own
/// dialogs and browser, from here: the window never names a file or a URL
#[tauri::command(async)]
pub fn mail(app: tauri::AppHandle, device: State<'_, Device>, action: Mail) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    #[cfg(not(target_os = "android"))]
    use tauri_plugin_dialog::DialogExt;
    use tauri_plugin_opener::OpenerExt;
    match &action {
        #[cfg(not(target_os = "android"))]
        Mail::Attach { files } => {
            let picked = app.dialog().file().set_title("Attach files").blocking_pick_files();
            let paths: Vec<_> = picked.unwrap_or_default().into_iter().filter_map(|p| p.into_path().ok()).map(Picked::at).collect();
            device.attach_picked(files, &paths)
        }
        #[cfg(not(target_os = "android"))]
        Mail::BringOld => {
            let picked = app.dialog().file().set_title("Choose old email").add_filter("Mail files", &["mbox", "zip"]).add_filter("All files", &["*"]).blocking_pick_files();
            device.bring_old(picked.unwrap_or_default().into_iter().filter_map(|p| p.into_path().ok()).collect())
        }
        // (lib.rs keeps their paths)
        #[cfg(not(target_os = "android"))]
        Mail::AttachDropped { files } => {
            use commonty_app_pages::attach::PageFilesExt;
            let paths = device.page_files_take_dropped();
            if paths.iter().any(|p| p.is_dir()) {
                return Err("a folder cannot be attached".into());
            }
            device.attach_picked(files, &paths.into_iter().map(Picked::at).collect::<Vec<_>>())
        }
        // Android's dialogs give the app places to read and write, not paths
        #[cfg(target_os = "android")]
        Mail::Attach { files } => {
            device.account_key()?;
            device.attach_picked(files, &commonty_app_device::android::pick_files()?)
        }
        #[cfg(target_os = "android")]
        Mail::Save { id, index } => {
            let (name, bytes) = device.attachment(id, *index)?;
            let name = commonty_app_core::message::safe_file_name(&name);
            match commonty_app_device::android::save(&name, commonty_app_core::message::mime_for(&name), &bytes) {
                Ok(()) => Ok(serde_json::json!({ "ok": true })),
                Err(e) if e == "not saved" => Ok(serde_json::json!({ "ok": false })),
                Err(e) => Err(e),
            }
        }
        #[cfg(not(target_os = "android"))]
        Mail::Save { id, index } => {
            let name = device.attachment_name(id, *index)?;
            let Some(place) = app.dialog().file().set_title("Save the attachment").set_file_name(&name).blocking_save_file() else {
                return Ok(serde_json::json!({ "ok": false }));
            };
            let path = place.into_path().map_err(|e| format!("saving here is not built on this system: {e}"))?;
            device.save_attachment(id, *index, &path)?;
            Ok(serde_json::json!({ "ok": true }))
        }
        #[cfg(target_os = "android")]
        Mail::SaveAll { id } => {
            let (name, bytes, files) = device.zipped_attachments(id)?;
            match commonty_app_device::android::save(&name, "application/zip", &bytes) {
                Ok(()) => Ok(serde_json::json!({ "files": files })),
                Err(e) if e == "not saved" => Ok(serde_json::json!({ "files": 0 })),
                Err(e) => Err(e),
            }
        }
        #[cfg(not(target_os = "android"))]
        Mail::SaveAll { id } => {
            let Some(place) = app.dialog().file().set_title("Where to save the attachments").blocking_pick_folder() else {
                return Ok(serde_json::json!({ "files": 0 }));
            };
            let into = place.into_path().map_err(|e| format!("saving here is not built on this system: {e}"))?;
            Ok(serde_json::json!({ "files": device.save_attachments(id, &into)? }))
        }
        #[cfg(desktop)]
        Mail::Print { id, when, pictures } => {
            let s = device.this_sitting().ok_or("the app is locked")?;
            crate::print::start(&app, device.mail_page(id, when, *pictures)?, Some(&s))?;
            Ok(serde_json::json!({ "ok": true }))
        }
        Mail::OpenLink { id, index } => {
            let url = device.mail_link(id, *index)?;
            app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())?;
            Ok(serde_json::json!({ "ok": true }))
        }
        _ => device.mail(&action),
    }
})}

/// Settings, Hardware: the member's own boxes ("this box is mine"), each
/// up or down as this device last reached it, then those taken off the
/// account that still keep files
#[tauri::command(async)]
pub fn my_boxes(device: State<'_, Device>) -> Result<Vec<BoxView>, String> { device.in_one_sitting(|| {
    let mut boxes = device.my_boxes()?;
    boxes.extend(device.leaving_boxes()?);
    Ok(boxes)
})}

/// The control Worker (control.rs): adding a box by the code its screen
/// shows and its owner's view of it; an admin's key and the fleet's boxes
#[tauri::command(async)]
pub fn control(device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    let text = |k: &str| action[k].as_str().map(str::to_string).ok_or(format!("{k} is missing"));
    fn json<T: serde::Serialize>(v: Result<T, String>) -> Result<serde_json::Value, String> {
        v.and_then(|x| serde_json::to_value(x).map_err(|e| e.to_string()))
    }
    match action["do"].as_str().unwrap_or("") {
        "claim" => json(device.claim_box(&text("code")?)),
        "joined" => json(device.joined_boxes()),
        "change" => json(device.change_box(&text("key")?, &text("change")?)),
        "publishKey" => json(device.publish_admin_key()),
        "adminBoxes" => {
            let began = std::time::Instant::now();
            let r = device.admin_boxes();
            let took = began.elapsed().as_millis();
            if took >= 150 {
                eprintln!("control: adminBoxes took {took} ms");
            }
            r
        }
        "adminBoxesKept" => device.admin_boxes_kept(),
        "removeBox" => device.admin_remove_box(&text("key")?).map(|_| serde_json::Value::Null),
        "runJob" => json(device.run_private_job(&text("repo")?, &text("branch")?, &text("workflow")?, &text("job")?, &text("key")?)),
        "stopJob" => json(device.stop_private_job(&text("job")?)),
        "collectJobs" => device.collect_private_jobs(),
        "claimTicket" => json(device.make_claim_ticket()),
        "completeClaims" => json(device.complete_claims()),
        other => Err(format!("{other:?}: not a control action")),
    }
})}

/// A box onto this account, by the name on its screen
#[tauri::command(async)]
pub fn add_box(device: State<'_, Device>, id: String) -> Result<BoxView, String> { device.in_one_sitting(|| {
    device.add_box(&id)
})}

/// The member's own name for one of its boxes
#[tauri::command(async)]
pub fn rename_box(device: State<'_, Device>, id: String, name: String) -> Result<BoxView, String> { device.in_one_sitting(|| {
    device.rename_box(&id, &name)
})}

/// A box taken off the account: nothing new of the member's goes there, and
/// its pieces on it move to other boxes over the next syncs
#[tauri::command(async)]
pub fn remove_box(device: State<'_, Device>, id: String) -> Result<(), String> { device.in_one_sitting(|| {
    device.remove_box(&id)
})}

/// What the account stores, spares included, against its limit
#[tauri::command(async)]
pub fn storage_usage(device: State<'_, Device>) -> Result<Usage, String> { device.in_one_sitting(|| {
    device.storage_usage()
})}

/// "Try now" on the offline banner: the services asked again, and a sync
/// once they answer
#[tauri::command(async)]
pub fn try_now(app: tauri::AppHandle, device: State<'_, Device>) -> serde_json::Value {
    let (offline, changed) = device.try_now();
    if changed {
        crate::tell::online(&app, offline);
    }
    serde_json::json!({ "offline": offline })
}

/// What an admin does for the fleet: members, invites, new admins
#[tauri::command(async)]
pub fn admin(device: State<'_, Device>, action: Admin) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    device.admin(&action)
})}

/// Git (docs/design/git.md, API): the member's own repositories, private
/// ones included, mirrored from storage onto this device; other members'
/// public ones read from the site for the window. The action is checked at
/// the window's edge before the library takes it (git.rs)
#[tauri::command(async)]
pub fn git(device: State<'_, Device>, action: serde_json::Value, space: Option<String>) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    let what = action["do"].as_str().unwrap_or("?").to_string();
    let action = commonty_app_git::git::action(action)?;
    let began = std::time::Instant::now();
    let writes = commonty_app_git::git::writes(&action);
    let r = match space {
        None => device.git(action),
        Some(space) => device.git_in((!space.is_empty()).then_some(space.as_str()), action),
    };
    if writes && r.is_ok() {
        // a pull request opened or merged here moves the issues it names
        commonty_app_projects::git_changed(&device);
    }
    // the library's images with how they stand on boxes (images.rs)
    let r = if what == "library" { r.map(|v| device.with_builds(v)) } else { r };
    // a page waits on every call it shows: the slow ones are said, to be fixed
    let took = began.elapsed().as_millis();
    // the copies within the recently viewed budget, behind the answer
    device.behind("git", |s| commonty_app_git::git::trim(s.device()));
    if took >= 150 {
        eprintln!("git: {what} took {took} ms");
    }
    r
})}

/// The add-a-device code read with this phone's camera, given to the
/// window as if typed (Settings, Add a device). Not on computers
#[tauri::command(async)]
pub fn scan_code() -> Result<String, String> {
    #[cfg(target_os = "android")]
    {
        let text = commonty_app_device::android::scan("Point the camera at the code")?;
        commonty_app_core::commands::scanned_code(&text).ok_or_else(|| "That is not a Commonty code.".to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        Err("no camera to read the code with here".into())
    }
}

/// The code of a `commonty.org/add` link the app was opened with, once
#[tauri::command(async)]
pub fn opened_code() -> Option<String> {
    #[cfg(target_os = "android")]
    {
        commonty_app_device::android::opened_link().and_then(|l| commonty_app_core::commands::scanned_code(&l))
    }
    #[cfg(not(target_os = "android"))]
    {
        None
    }
}

/// What a mail's notice was pressed for: the page opens the message, and
/// archives or answers it. It stays until the page says it is `done`, so
/// neither a lock nor another press takes it away; several come one by one
#[tauri::command(async)]
pub fn opened_note(device: State<'_, Device>, done: Option<Noted>) -> Result<Option<Noted>, String> {
    #[cfg(target_os = "android")]
    commonty_app_device::android::gather_presses();
    device.in_one_sitting(|| Ok(next_press(&device, &commonty_app_device::presses::OPENED, done)))
}

// what the page says is done once the app is locked may have failed for that:
// it comes again after the unlock
fn next_press(device: &Device, presses: &commonty_app_device::presses::Presses, done: Option<Noted>) -> Option<Noted> {
    if let Some(done) = done.filter(|_| device.unlocked_here().is_ok()) {
        presses.done(&done);
    }
    presses.first()
}

/// Settings, an organisation (docs/design/accounts.md, Organisations): the
/// action is checked at the window's edge (core's org.rs), and who may do
/// what is worked out from the checked record (org.rs)
#[tauri::command(async)]
pub fn org(device: State<'_, Device>, action: commonty_app_core::org::Org) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    if !commonty_app_org::org::ORGANISATIONS {
        return Err("organisations are not open yet".into());
    }
    use commonty_app_core::org::Org;
    let mut out = device.org(&action)?;
    // one somebody added this person to waits for their own yes (accounts.md,
    // Organisations), which Friends' file keeps
    match &action {
        Org::List | Org::Spaces => match device.orgs_agreed() {
            Ok(yes) => commonty_app_org::org::ask_first(&mut out, &|id| commonty_accounts::users::hex32(id).is_ok_and(|k| yes.contains(&k))),
            Err(e) => eprintln!("organisations: which this person said yes to: {e}"),
        },
        Org::Leave { id } => device.org_agreed(id, false).unwrap_or_else(|e| eprintln!("organisations: left, and the yes to it stays: {e}")),
        _ => {}
    }
    Ok(out)
})}

/// Game servers (docs/design/games.md): the library is part of the page
/// (screens/games), its covers fetched by games_covers.rs; the servers,
/// their state and their running are games.rs
#[tauri::command(async)]
pub fn games(app: tauri::AppHandle, device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    // the page a player installs a mod from
    if action["do"] == "modPage" {
        device.unlocked_here()?;
        return if action["url"].as_str().is_some_and(|u| ["https://ficsit.app/mod/", "https://steamcommunity.com/sharedfiles/filedetails/?id=", "https://reforger.armaplatform.com/workshop/"].iter().any(|p| u.starts_with(p))) { open_site(&app, &action) } else { Err("not a mod's page".into()) };
    }
    // a kept world saved where the person picks
    #[cfg(not(target_os = "android"))]
    if action["do"] == "download" {
        use tauri_plugin_dialog::DialogExt;
        let name = format!("{}-world.zip", action["name"].as_str().unwrap_or("server").replace(['/', '\\'], "-"));
        let Some(place) = app.dialog().file().set_title("Save the world").set_file_name(&name).blocking_save_file() else {
            return Ok(serde_json::json!({ "saved": false }));
        };
        let path = place.into_path().map_err(|e| format!("saving here is not built on this system: {e}"))?;
        let id = action["id"].as_str().unwrap_or_default();
        return crate::games::live().download(&crate::games::Live::new(&device), id, &action, &path);
    }
    // mods the person picks for a server
    #[cfg(not(target_os = "android"))]
    if action["do"] == "modPick" {
        device.unlocked_here()?;
        use tauri_plugin_dialog::DialogExt;
        let d = app.dialog().file();
        let picked = if action["folder"] == true { d.set_title("Add mod folders").blocking_pick_folders() } else { d.set_title("Add mods").blocking_pick_files() };
        let paths = picked.unwrap_or_default().into_iter().map(|p| p.into_path()).collect::<Result<Vec<_>, _>>().map_err(|e| format!("picking a file is not built on this system: {e}"))?;
        return crate::games::live().mods_put(&crate::games::Live::new(&device), action["id"].as_str().unwrap_or_default(), &paths);
    }
    // a world from another host, the zip the person picks
    #[cfg(not(target_os = "android"))]
    if action["do"] == "upload" {
        use tauri_plugin_dialog::DialogExt;
        let Some(picked) = app.dialog().file().set_title("Upload a world").add_filter("Zip", &["zip", "mcworld"]).blocking_pick_file() else {
            return Ok(serde_json::json!({ "rolling": false }));
        };
        let path = picked.into_path().map_err(|e| format!("picking a file is not built on this system: {e}"))?;
        let id = action["id"].as_str().unwrap_or_default();
        let src: std::sync::Arc<dyn commonty_app_games::games::Source> = std::sync::Arc::new(crate::games::Live::new(&device));
        return crate::games::live().upload(&src, id, &path);
    }
    #[cfg(target_os = "android")]
    let _ = app;
    // the list goes without what blocked people invite this person to; and
    // reading whom they blocked tells the networks whose servers are joined
    let blocked = if matches!(action["do"].as_str(), Some("servers" | "agree")) || !device.privnet.lets_known() { device.people_blocked().unwrap_or_else(|e| { eprintln!("games: whom this person blocked: {e}"); vec![] }) } else { vec![] };
    let at = app.clone();
    let agrees = Box::new(move |thing: &str| at.state::<Device>().server_agreed(thing));
    let src: std::sync::Arc<dyn crate::games::Source> = std::sync::Arc::new(crate::games::Live::new(&device).without(blocked).agreeing(agrees));
    // shown to friends (games.md, Friends' servers): whom the owner takes off
    // is not let in as a friend again, which is noted first; a deleted server
    // is shown to nobody, nor is a new one of its name
    let own = matches!(action["do"].as_str(), Some("revoke" | "delete" | "purge"))
        .then(|| crate::games::live().own_name(&*src, action["id"].as_str().unwrap_or_default())).flatten();
    let list = matches!(action["do"].as_str(), Some("invite" | "revoke" | "manager")).then(|| device.privnet.one_list());
    if let (Some(name), Some("revoke")) = (&own, action["do"].as_str()) {
        // they are taken off whatever becomes of the note: without it they
        // still see the server, and are not let in, for they were let in once
        if let Err(e) = device.server_kept_from(name, action["who"].as_str().unwrap_or_default()) {
            eprintln!("games: a person taken off is still shown the server: {e}");
        }
    }
    let out = crate::games::live().handle(src, &action)?;
    drop(list);
    if let Some(name) = own.filter(|_| action["do"] != "revoke" && out["unsaved"] != true) {
        device.server_deleted(&name).map_err(|e| format!("The server is deleted, but friends are still shown it: {e}"))?;
    }
    Ok(out)
})}

/// Guests at game servers (docs/design/games.md, Guests): a link made,
/// taken back, opened by a guest already here, a server left
#[tauri::command(async)]
pub fn guests(device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    device.guests(&action)
})}

/// The window's device, for what outlives one command (buckets.rs)
#[derive(Clone)]
pub struct Window(pub tauri::AppHandle);

impl buckets::Holds for Window {
    fn device(&self) -> &Device {
        self.0.state::<Device>().inner()
    }
}

/// Buckets (docs/design/buckets.md)
#[tauri::command(async)]
pub fn buckets(app: tauri::AppHandle, action: buckets::Action) -> Result<serde_json::Value, String> {
    let device = app.state::<Device>();
    device.in_one_sitting(|| {
    // whose buckets and keys: the account's
    device.unlocked_here()?;
    buckets::act(&Window(app.clone()), buckets::PORT, action)
})}

/// A file of anyone's public repository, from the site (`publicSave`), or of
/// one of the member's own (`bytes`), saved where the person says (save.rs). The
/// action is Git's own, checked as Git's are
#[tauri::command(async)]
pub fn git_save(app: tauri::AppHandle, device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    device.unlocked_here()?;
    let (owner, repo, oid, name) = match commonty_app_git::git::action(action)? {
        commonty_git::app::Action::PublicSave { owner, repo, oid, name } => (owner, repo, oid, name),
        commonty_git::app::Action::Bytes { repo, reference: Some(at), path, .. } => {
            use commonty_app_git::git::GitExt;
            let name = path.rsplit('/').next().unwrap_or(&path);
            return crate::save::save(&app, name, |f| crate::opened::git_whole(&|a| device.git(commonty_app_git::git::action(a)?), &repo, &at, &path, f));
        }
        _ => return Err("nothing to save".into()),
    };
    let local = commonty_app_git::git::local(&device, &device.dir.join("git"), "");
    crate::save::save(&app, &name, |f| local.public_file(&owner, &repo, &oid, f))
})}

/// Files for a release, which the person picks in the system's dialog: the
/// window never names one. The action is Git's own `releaseAdd`, checked as
/// Git's are. Nothing is added when the dialog is closed
#[tauri::command(async)]
pub fn git_add(app: tauri::AppHandle, device: State<'_, Device>, action: serde_json::Value, space: Option<String>) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    use commonty_app_git::git::GitExt;
    device.unlocked_here()?;
    let commonty_git::app::Action::ReleaseAdd { repo, tag, .. } = commonty_app_git::git::action(action)? else {
        return Err("nothing to add".into());
    };
    let files = crate::save::pick(&app, "Add files to the release")?;
    if files.is_empty() { return Ok(serde_json::Value::Null); }
    let add = commonty_git::app::Action::ReleaseAdd { repo, tag, files, stored: vec![] };
    match space {
        None => device.git(add),
        Some(space) => device.git_in((!space.is_empty()).then_some(space.as_str()), add),
    }
})}

/// Every key of the account, whichever services it reaches
/// (docs/design/limited-keys.md); a secret is in the answer only when its key
/// was just made
#[tauri::command(async)]
pub fn api_keys(app: tauri::AppHandle, action: keys::Action) -> Result<serde_json::Value, String> {
    let device = app.state::<Device>();
    device.in_one_sitting(|| {
    device.unlocked_here()?;
    keys::act(&Window(app.clone()), buckets::PORT, keys::PORT, action)
})}

/// Remote computers (docs/design/compute.md): made, listed, started,
/// stopped, to Trash and back, purged
#[tauri::command(async)]
pub fn computers(device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    device.computers(&action)
})}

/// Commonty AI (docs/design/ai.md): chats, answers streamed as events,
/// its settings. No key ever comes back to the window
#[tauri::command(async)]
pub fn ai(app: tauri::AppHandle, device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> {
    // words typed are saved even as it locks (`draft`): what was done stays done
    device.in_one_sitting(|| {
        let out = commonty_app_ai::handle(&device, &action)?;
        // ChatGPT's sign-in, pressed for: in the system's browser, and the window never has the address
        if let Some(url) = out["open"].as_str().filter(|_| action["do"] == "chatgptSignIn") {
            use tauri_plugin_opener::OpenerExt;
            if let Err(e) = app.opener().open_url(url, None::<&str>) {
                let _ = commonty_app_ai::handle(&device, &serde_json::json!({ "do": "chatgptCancel" }));
                return Err(e.to_string());
            }
            return Ok(serde_json::json!({ "ok": true }));
        }
        if let Some(url) = out["open"].as_str().filter(|_| action["do"] == "openSource") {
            use tauri_plugin_opener::OpenerExt;
            app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())?;
            return Ok(serde_json::json!({ "ok": true }));
        }
        Ok(out)
    })
}

/// Developer settings (docs/design/agent.md): on or off, the programs that
/// used Commonty, the question showing and its answer, Stop. Turning it on
/// asks the PIN again, which arrives in memory that is wiped
#[tauri::command(async)]
pub fn agent(
    app: tauri::AppHandle,
    device: State<'_, Device>,
    agent: State<'_, crate::agent::Agent>,
    action: serde_json::Value,
    pin: Option<Zeroizing<String>>,
) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    use commonty_app_core::agent::Agent as Do;
    let action = Do::parse(action)?;
    match action {
        Do::State => Ok(agent.state(&app)),
        Do::TurnOn => {
            crate::agent::turn_on(&app, pin.as_ref().map(|p| p.as_str())).inspect_err(|e| eprintln!("developer settings: not turned on: {e}"))
        }
        Do::TurnOff => {
            crate::agent::turn_off(&app)
        }
        Do::Answer { id, allow, write, edit, albums, people, level } => {
            // for Photos, how much the person chose: read unless they said add or edit
            let grant = write.map(|write| commonty_agent::proto::Grant { write, edit: edit == Some(true), albums: albums.clone(), people });
            // a login that asks for the PIN (extension.md): the Allow is the PIN
            let proved = allow && agent.proof(id);
            if proved {
                let me = device.with_client(|c| Ok(c.device_key().public()))?;
                commonty_app_device::devkey::confirm(device.store.as_ref(), pin.as_ref().map(|p| p.as_str()).filter(|p| !p.is_empty()), &me, "fill this login")?;
            }
            agent.answer(id, allow, proved, grant, level.as_deref().and_then(commonty_agent::proto::Level::parse));
            Ok(agent.state(&app))
        }
        Do::Service { name, on } => {
            agent.set_service(&app, &name, on)?;
            Ok(agent.state_now(&app))
        }
        Do::Level { key, service, level } => {
            agent.set_level(&app, &key, &service, &level)?;
            Ok(agent.state_now(&app))
        }
        Do::Stop { key } => {
            agent.stop(&app, &key)?;
            Ok(agent.state_now(&app))
        }
    }
})}

// The time this thread has spent on a CPU (CLOCK_THREAD_CPUTIME_ID), which
// a busy machine does not stretch: the wall clock counted every moment the
// thread waited for a CPU, and the walk's 0.3 ms drawing read 2.45 and
// 7.22 ms with builds running beside it (2026-12-17). Not
// /proc/thread-self/schedstat: it moves only at the scheduler's tick, a
// millisecond or more apart
#[cfg(any(target_os = "linux", target_os = "android"))]
fn drawing_time() -> std::time::Duration {
    use std::ffi::{c_int, c_long};
    // time_t and long are one size on Linux and Android, 32-bit or 64
    #[repr(C)]
    struct Timespec {
        sec: c_long,
        nsec: c_long,
    }
    unsafe extern "C" {
        fn clock_gettime(clock: c_int, at: *mut Timespec) -> c_int;
    }
    const CLOCK_THREAD_CPUTIME_ID: c_int = 3;
    let mut at = Timespec { sec: 0, nsec: 0 };
    // fills `at` and nothing else; a clock every Linux has since 2.6.12
    if unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &mut at) } != 0 {
        return std::time::Duration::ZERO;
    }
    std::time::Duration::new(at.sec as u64, at.nsec as u32)
}

// elsewhere the wall clock, since the app started (the walk times only
// Linux's and Android's)
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn drawing_time() -> std::time::Duration {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed()
}

// the editor's words drawn by this device's renderer, as an export draws
// them (photos-render layer): the same on every window engine. Only the
// words the window gives; nothing of the library is read
pub(crate) fn text_layer(action: &serde_json::Value) -> Result<serde_json::Value, String> {
    use base64::Engine;
    let n = |k: &str| action[k].as_f64().filter(|v| v.is_finite()).map(|v| v as f32).ok_or(format!("say {k}"));
    let text = action["text"].as_str().ok_or("say the words")?;
    if text.chars().count() > 500 {
        return Err("too many words".into());
    }
    let px = n("px")?;
    if !(1.0..=2000.0).contains(&px) {
        return Err("no such size".into());
    }
    let began = drawing_time();
    let l = commonty_photos_render::layer(text, n("x")?, n("y")?, px)?;
    // the device's own drawing time, apart from the trip to the window and
    // back, and apart from time it waited for a CPU other programs had
    let render_us = drawing_time().saturating_sub(began).as_micros() as u64;
    Ok(serde_json::json!({ "left": l.left, "top": l.top, "width": l.width, "height": l.height,
        "cover": base64::engine::general_purpose::STANDARD.encode(&l.cover), "renderUs": render_us }))
}

/// Photos (docs/design/photos.md): the library, its views and changes;
/// pictures come by the `photo:` scheme, not through here
#[tauri::command(async)]
pub fn photos(app: tauri::AppHandle, device: State<'_, Device>, action: serde_json::Value, pin: Option<Zeroizing<String>>) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    match action["do"].as_str() {
        // answered from this device's records; the month's tiles fetched behind
        Some("open" | "month") => {
            let r = device.photos(&action);
            if r.is_ok() {
                device.behind("photos", move |s| {
                    s.device().photos_prefetch(&action);
                });
            }
            r
        }
        Some("ahead") => {
            let r = device.photos(&action);
            device.behind("photos", move |s| {
                s.device().photos_warm_videos(&action);
            });
            r
        }
        // the editor's words drawn by this device's renderer, as an export
        // draws them (photos-render layer): the same on every window engine.
        // Only the words the window gives; nothing of the library is read
        Some("textLayer") => text_layer(&action),
        // the map's own state: the weekly check, and a version for the admin to sign
        Some("mapStatus") => { device.photos_unlocked()?; commonty_app_photos::map::status(&device) }
        // the map's "© OpenStreetMap": its one link, fixed here, never one the window names
        Some("mapCopyright") => {
            use tauri_plugin_opener::OpenerExt;
            device.photos_unlocked()?;
            app.opener().open_url(commonty_app_photos::map::COPYRIGHT, None::<&str>).map_err(|e| e.to_string())?;
            Ok(serde_json::json!({ "ok": true }))
        }
        // the person picks files in the system's dialog, here: the window
        // never names a file to read
        // People's model of one's own (photos_people_model.rs)
        #[cfg(not(target_os = "android"))]
        Some("peopleModelGive") => {
            use tauri_plugin_dialog::DialogExt;
            device.photos_unlocked()?;
            let Some(file) = app.dialog().file().set_title("A model for faces").add_filter("ONNX", &["onnx"]).blocking_pick_file().and_then(|p| p.into_path().ok()) else { return Ok(serde_json::Value::Null) };
            commonty_app_photos::photos_people_model::give(&device, &Picked::at(file))
        }
        #[cfg(not(target_os = "android"))]
        Some("add") => {
            use tauri_plugin_dialog::DialogExt;
            device.photos_unlocked()?;
            let picked = app.dialog().file().set_title("Add photos").blocking_pick_files();
            device.photos_add_paths(picked.unwrap_or_default().into_iter().filter_map(|p| p.into_path().ok()).collect())
        }
        #[cfg(target_os = "android")]
        Some("add") => {
            let _ = &app;
            device.photos_unlocked()?;
            device.photos_add_picked(commonty_app_device::android::pick_files()?)
        }
        // a memory's video with music: a file the person picks
        #[cfg(not(target_os = "android"))]
        Some("memoryVideo") if action["music"] == true => {
            use tauri_plugin_dialog::DialogExt;
            device.photos_unlocked()?;
            let picked = app.dialog().file().set_title("Music for the video").add_filter("Music", &["mp3", "m4a", "flac", "ogg", "opus", "wav", "aac", "aiff"]).blocking_pick_file();
            let Some(music) = picked.and_then(|p| p.into_path().ok()) else { return Ok(serde_json::json!({ "started": false })) };
            commonty_app_photos::photos_film::start(&device, &action, Some(music))
        }
        // several at once: into a folder the person picks
        #[cfg(not(target_os = "android"))]
        Some("download") if action["ids"].is_array() => {
            use tauri_plugin_dialog::DialogExt;
            device.photos_unlocked()?;
            let Some(to) = app.dialog().file().set_title("Save the photos").blocking_pick_folder() else { return Ok(serde_json::json!({ "saved": false })) };
            let count = device.photos_download_start(&action, to.into_path().map_err(|e| e.to_string())?)?;
            Ok(serde_json::json!({ "saved": true, "count": count }))
        }
        // every page of a collage as a picture of its own (photos_collage.rs)
        #[cfg(not(target_os = "android"))]
        Some("download") if action["collage"].is_string() && action["pages"] == true => {
            use tauri_plugin_dialog::DialogExt;
            device.photos_unlocked()?;
            let Some(to) = app.dialog().file().set_title("Save the pages").blocking_pick_folder() else { return Ok(serde_json::json!({ "saved": false })) };
            let count = commonty_app_photos::photos_collage::pages_to(&device, &action, &to.into_path().map_err(|e| e.to_string())?)?;
            Ok(serde_json::json!({ "saved": true, "count": count }))
        }
        // a collage's video, with music the person picks here
        #[cfg(not(target_os = "android"))]
        Some("download") if action["collage"].is_string() && action["music"] == true => {
            use tauri_plugin_dialog::DialogExt;
            device.photos_unlocked()?;
            let picked = app.dialog().file().set_title("Music for the video").add_filter("Music", &["mp3", "m4a", "flac", "ogg", "opus", "wav", "aac", "aiff"]).blocking_pick_file();
            let Some(music) = picked.and_then(|p| p.into_path().ok()) else { return Ok(serde_json::json!({ "saved": false })) };
            crate::save::save(&app, &device.photos_download_name(&action)?, |f| crate::save::all(f, &commonty_app_photos::photos_collage::film_with(&device, &action, &music)?))
        }
        #[cfg(not(target_os = "android"))]
        Some("downloadState") => device.photos_download_state(),
        #[cfg(not(target_os = "android"))]
        Some("downloadStop") => device.photos_download_stop(),
        // a photo as edited, or its original where that was picked, or a video
        // this window cannot play: saved where the person picks
        Some("download") => match action["album"].as_str() {
            // a shared album's (photos_albums.rs) or the library's own
            Some(album) => {
                let (name, bytes) = device.shared_original(album, action["id"].as_str().unwrap_or_default())?;
                if cfg!(target_os = "android") && bytes.len() as u64 > commonty_app_photos::photos::MOST_ON_A_PHONE { return Err(commonty_app_photos::photos::TOO_LARGE_ON_A_PHONE.into()); }
                crate::save::save(&app, &name, |f| crate::save::all(f, &bytes))
            }
            None => crate::save::save(&app, &device.photos_download_name(&action)?, |f| crate::save::all(f, &device.photos_download(&action)?.1)),
        },
        // the hidden folder opens with the device's own check (photos.md)
        Some("openHidden") => device.photos_open_hidden(&pin),
        // and locked again as the person leaves it
        Some("closeHidden") => device.photos_close_hidden(),
        // importing (photos_import.rs): what to import is picked here, in
        // the system's dialog; the Ente key, when given, comes as `pin` and
        // is used once in memory
        // backup from this computer (photos_backup.rs) or this phone (photos_phone.rs)
        #[cfg(target_os = "android")]
        Some("backupView") => {
            use commonty_app_photos::photos_phone::{send, ThisPhone};
            let view = device.phone_backup_view(&ThisPhone)?;
            // the person just answered Android's question, or took a photo
            if view["anew"] == true { send(&device); }
            Ok(view)
        }
        #[cfg(target_os = "android")]
        Some("backupSet") => {
            use commonty_app_photos::photos_phone::{send, ThisPhone};
            device.photos_unlocked()?;
            // the phone asks the person itself; what they answered is in the view
            if action["on"] == true { commonty_app_device::android::gallery_ask(action["settings"] == true)?; }
            let view = device.phone_backup_set(&ThisPhone, &action);
            send(&device);
            view
        }
        #[cfg(not(target_os = "android"))]
        Some("backupView") => device.photos_backup_view(),
        Some("backupRemove") => device.photos_backup_remove(action["at"].as_u64().unwrap_or(u64::MAX) as usize),
        #[cfg(not(target_os = "android"))]
        Some("backupAdd") => {
            use tauri_plugin_dialog::DialogExt;
            device.photos_unlocked()?;
            let picked = app.dialog().file().set_title("Folders to back up").blocking_pick_folders().unwrap_or_default();
            device.photos_backup_add(picked.into_iter().filter_map(|p| p.into_path().ok()).collect())
        }
        Some("backupNow") => {
            device.photos_unlocked()?;
            device.behind("photos", |s| {
                s.device().photos_backup_pass(commonty_app_device::device::now() as i64);
            });
            Ok(serde_json::json!({ "ok": true }))
        }
        Some("importState") => { device.photos_unlocked()?; Ok(device.photos_import_state()) }
        Some("addedLater") => { device.photos_unlocked()?; Ok(device.photos_added_later()) }
        Some("importClear") => { device.photos_unlocked()?; Ok(device.photos_import_clear()) }
        #[cfg(not(target_os = "android"))]
        Some("importPick") => {
            use tauri_plugin_dialog::DialogExt;
            device.photos_unlocked()?;
            let what = action["what"].as_str().unwrap_or_default().to_string();
            let d = app.dialog().file();
            let picked: Vec<std::path::PathBuf> = match what.as_str() {
                "folders" => d.set_title("Folders with the Ente originals").blocking_pick_folders().unwrap_or_default(),
                "takeout" => d.set_title("The parts of the Takeout export").add_filter("Takeout", &["zip", "tgz", "gz"]).blocking_pick_files().unwrap_or_default(),
                "takeoutFolder" => d.set_title("The folder the Takeout export is in").blocking_pick_folder().into_iter().collect(),
                "own" => d.set_title("The zips Commonty exported").add_filter("Zip", &["zip"]).blocking_pick_files().unwrap_or_default(),
                "ownFolder" => d.set_title("The folder they were unpacked in").blocking_pick_folder().into_iter().collect(),
                "records" => d.set_title("Ente's records (results.jsonl)").blocking_pick_file().into_iter().collect(),
                "dump" => d.set_title("Ente's database dump").blocking_pick_file().into_iter().collect(),
                _ => return Err("pick folders, takeout, records, dump or an export".into()),
            }.into_iter().filter_map(|p| p.into_path().ok()).collect();
            Ok(device.photos_import_picked(what.strip_suffix("Folder").unwrap_or(&what), picked))
        }
        Some("importStop") => device.photos_import_stop(),
        #[cfg(not(target_os = "android"))]
        Some("exportPick") => {
            use tauri_plugin_dialog::DialogExt;
            device.photos_unlocked()?;
            let picked = match crate::agenttest::picked(true) {
                Some(there) => there.into_iter().next(),
                None => app.dialog().file().set_title("The folder the zips go to").blocking_pick_folder().and_then(|p| p.into_path().ok()),
            };
            commonty_app_photos::photos_export::picked(&device, picked)
        }
        #[cfg(not(target_os = "android"))]
        Some(what) if what.starts_with("export") => commonty_app_photos::photos_export::asked(&device, what, &action, &pin),
        Some("importAgain") => {
            device.photos_unlocked()?;
            device.behind("photos", |s| match s.device().photos_import_again() {
                Ok(found) => s.device().photos_import_run(found),
                Err(e) => s.device().photos_import_failed(&e),
            });
            Ok(serde_json::json!({ "ok": true }))
        }
        Some("importStart") => {
            device.photos_unlocked()?;
            let source = action["source"].as_str().unwrap_or_default().to_string();
            device.photos_import_choose(action["trash"] == true, action["partner"] != false);
            device.behind("photos", move |s| {
                let device = s.device();
                if source == "own" { return commonty_app_photos::photos_import_own::start(device); }
                match device.photos_import_plan(&source, pin) {
                    Ok(found) => device.photos_import_run(found),
                    Err(e) => device.photos_import_failed(&e),
                }
            });
            Ok(serde_json::json!({ "ok": true }))
        }
        _ => device.photos(&action),
    }
})}

/// Music (docs/design/music.md): the library, Import and the player; covers
/// come by the `photo:` scheme
#[tauri::command(async)]
pub fn music(app: tauri::AppHandle, device: State<'_, Device>, action: serde_json::Value, pin: Option<Zeroizing<String>>) -> Result<serde_json::Value, String> {
    device.in_one_sitting(|| match action["do"].as_str() {
        // the person picks files or folders in the system's dialog, here
        #[cfg(not(target_os = "android"))]
        Some("importPick") => {
            use tauri_plugin_dialog::DialogExt;
            device.music_unlocked()?;
            let began = device.sitting();
            let d = app.dialog().file().set_title(if action["folders"].as_bool().unwrap_or(false) { "A music folder" } else { "Songs" });
            let picked: Vec<std::path::PathBuf> = if action["folders"].as_bool().unwrap_or(false) { d.blocking_pick_folders().unwrap_or_default() } else { d.blocking_pick_files().unwrap_or_default() }
                .into_iter().filter_map(|p| p.into_path().ok()).collect();
            if picked.is_empty() { return Ok(serde_json::json!({ "running": false, "done": 0, "total": 0, "added": 0, "failed": [] })); }
            // a lock while the dialog was open: nothing picked in it is imported, even after an unlock
            if device.sitting() != began { return Err("locked".into()); }
            device.music_import_picked(picked, &action)
        }
        #[cfg(target_os = "android")]
        Some("importPick") => {
            device.music_unlocked()?;
            let began = device.sitting();
            let picked = if action["folders"].as_bool().unwrap_or(false) { commonty_app_device::android::pick_folder()? } else { commonty_app_device::android::pick_files()? };
            if picked.is_empty() { return Ok(serde_json::json!({ "running": false, "done": 0, "total": 0, "added": 0, "failed": [] })); }
            if device.sitting() != began { return Err("locked".into()); }
            device.music_import_files(picked, &action)
        }
        // folders whose new songs come in by themselves (music_folders.rs)
        #[cfg(not(target_os = "android"))]
        Some("foldersAdd") => {
            use tauri_plugin_dialog::DialogExt;
            device.music_unlocked()?;
            let began = device.sitting();
            let picked = app.dialog().file().set_title("A music folder").blocking_pick_folders().unwrap_or_default();
            if device.sitting() != began { return Err("locked".into()); }
            device.music_folders_add(picked.into_iter().filter_map(|p| p.into_path().ok()).collect())
        }
        #[cfg(target_os = "android")]
        Some("playlistPick") => {
            use std::io::Read as _;
            device.music_unlocked()?;
            let Some(file) = commonty_app_device::android::pick_files()?.into_iter().next() else { return Ok(serde_json::json!({ "text": null })) };
            let most = commonty_music_core::import::MOST_TEXT as u64;
            let mut text = Vec::new();
            file.open().map_err(|e| e.to_string())?.take(most + 1).read_to_end(&mut text).map_err(|e| e.to_string())?;
            if text.len() as u64 > most { return Err("that file is too big for a playlist".into()); }
            Ok(serde_json::json!({ "text": String::from_utf8_lossy(&text), "name": std::path::Path::new(&file.name).file_stem().map(|s| s.to_string_lossy().into_owned()) }))
        }
        // a playlist file the person picks: its text goes to the window to be read (at most what a playlist may be)
        #[cfg(not(target_os = "android"))]
        Some("playlistPick") => {
            use tauri_plugin_dialog::DialogExt;
            device.music_unlocked()?;
            let Some(file) = app.dialog().file().set_title("A playlist").blocking_pick_file().and_then(|p| p.into_path().ok()) else { return Ok(serde_json::json!({ "text": null })) };
            let len = std::fs::metadata(&file).map_err(|e| e.to_string())?.len();
            if len > commonty_music_core::import::MOST_TEXT as u64 { return Err("that file is too big for a playlist".into()); }
            let text = String::from_utf8_lossy(&std::fs::read(&file).map_err(|e| e.to_string())?).into_owned();
            Ok(serde_json::json!({ "text": text, "name": file.file_stem().map(|s| s.to_string_lossy().into_owned()) }))
        }
        _ => device.music(&app, &action, &pin),
    })
}

/// What fits a part of a text read in a picture, pressed by the person (docs/design/photos-text.md)
#[tauri::command(async)]
pub fn open_fit(app: tauri::AppHandle, device: State<'_, Device>, asked: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| crate::fits_open::open(&app, &asked)) }

/// Pages (docs/design/pages.md): the page tree, a page's blocks and edits.
/// A change is kept on this device before this returns and leaves it, with a
/// sync, within seconds (not only at the next timer, and not only while Pages is open)
#[tauri::command(async)]
pub fn pages(app: tauri::AppHandle, device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    // a link in a page, pressed: in the system's browser, web addresses only
    if action["do"].as_str() == Some("open_link") {
        use tauri_plugin_opener::OpenerExt;
        let url = action["url"].as_str().filter(|u| commonty_app_pages::web_address(u)).ok_or("not a web address")?;
        app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())?;
        return Ok(serde_json::json!({ "ok": true }));
    }
    if action["do"] == "share" {
        // (a photo in a page that is not read yet could not be copied in)
        let ready = device.pages(&serde_json::json!({ "do": "share_ready", "page": action["page"] }))?;
        if !ready["waits"].is_null() { return Ok(ready); }
    }
    if action["do"] == "share" { crate::page_own::before_share(&device, action["page"].as_str().unwrap_or_default())?; }
    let out = match page_dialog(&app, &device, &action) { Some(done) => done?, None => device.pages(&action)? };
    if commonty_app_pages::writes(&action) {
        sync_soon(&app);
    }
    Ok(out)
})}

/// The PDF viewer's door (docs/design/pdf.md): what the window asks of a PDF
/// an app opened with `pdf::open`. It holds nothing of any app; the pictures
/// come by the `pdf:` scheme (lib.rs), not through here
#[tauri::command(async)]
pub fn pdf(app: tauri::AppHandle, device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    // a password is wiped once it was used
    if action["do"] == "unlock" || action["do"] == "lock" {
        let mut action = action;
        let out = crate::pdf::handle(&device, &action);
        if let serde_json::Value::String(p) = &mut action["password"] { zeroize::Zeroize::zeroize(p); }
        return out;
    }
    if action["do"] == "openLink" {
        use tauri_plugin_opener::OpenerExt;
        app.opener().open_url(crate::pdf::link(&device, &action)?, None::<&str>).map_err(|e| e.to_string())?;
        return Ok(serde_json::json!({ "ok": true }));
    }
    if action["do"] == "copy" {
        let (name, bytes) = crate::pdf::copy(&device, &action)?;
        return save_copy(&app, &name, &bytes);
    }
    if action["do"] == "pickPicture" {
        crate::pdf::takes_pictures(&device, &action)?;
        return Ok(match pick_picture(&app)? {
            Some(bytes) => crate::pdf::picture(&device, &action, &bytes)?,
            None => serde_json::Value::Null,
        });
    }
    let out = crate::pdf::handle(&device, &action)?;
    if crate::pdf::WRITES.iter().any(|a| action["do"] == *a) {
        sync_soon(&app);
    }
    Ok(out)
})}

/// A picture the person picks in the system's dialog: its bytes. None: they picked none
#[cfg(not(target_os = "android"))]
fn pick_picture(app: &tauri::AppHandle) -> Result<Option<Vec<u8>>, String> {
    use tauri_plugin_dialog::DialogExt;
    // (a camera writes its endings in capitals, and some systems tell the two apart)
    let both: Vec<String> = crate::pdf::PICTURES.iter().flat_map(|e| [e.to_string(), e.to_uppercase()]).collect();
    let picked = app.dialog().file().set_title("Add a picture").add_filter("Pictures", &both.iter().map(String::as_str).collect::<Vec<_>>()).blocking_pick_file();
    let Some(path) = picked else { return Ok(None) };
    let file = std::fs::File::open(path.into_path().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    // no more than is taken: one byte over, and it is refused for its size
    let mut bytes = vec![];
    std::io::Read::read_to_end(&mut std::io::Read::take(file, commonty_shared_pdf::MOST_PICTURE as u64 + 1), &mut bytes).map_err(|e| e.to_string())?;
    Ok(Some(bytes))
}

#[cfg(target_os = "android")]
fn pick_picture(_: &tauri::AppHandle) -> Result<Option<Vec<u8>>, String> {
    // the first of them: a page takes one picture at a time
    let picked = commonty_app_device::android::pick_files()?;
    let one = &picked[..picked.len().min(1)];
    const MOST: u64 = commonty_shared_pdf::MOST_PICTURE as u64;
    let read = commonty_shared_take::picked::read_whole(one, MOST, "This picture is larger than 50 MB.")?;
    Ok(read.into_iter().next().map(|(_, bytes)| bytes))
}

/// Saved where the person picks, in the system's dialog
#[cfg(not(target_os = "android"))]
fn save_copy(app: &tauri::AppHandle, name: &str, bytes: &[u8]) -> Result<serde_json::Value, String> {
    use tauri_plugin_dialog::DialogExt;
    let Some(to) = app.dialog().file().set_title("Save a copy").set_file_name(name).blocking_save_file() else {
        return Ok(serde_json::json!({ "saved": false }));
    };
    let to = to.into_path().map_err(|e| e.to_string())?;
    commonty_app_core::files::replace_file(&to, |f| std::io::Write::write_all(f, bytes).map_err(|e| e.to_string()))?;
    Ok(serde_json::json!({ "saved": true }))
}

#[cfg(target_os = "android")]
fn save_copy(_: &tauri::AppHandle, name: &str, bytes: &[u8]) -> Result<serde_json::Value, String> {
    match commonty_app_device::android::save(name, "application/pdf", bytes) {
        Ok(()) => Ok(serde_json::json!({ "saved": true })),
        Err(e) if e == "not saved" => Ok(serde_json::json!({ "saved": false })),
        Err(e) => Err(e),
    }
}

/// What a page asks of the system's dialogs. The window never names a file to
/// read, nor a place to write
fn page_dialog(app: &tauri::AppHandle, device: &Device, action: &serde_json::Value) -> Option<Result<serde_json::Value, String>> {
    let page = action["page"].as_str().unwrap_or_default();
    match action["do"].as_str() {
        Some("export_place" | "export" | "export_open" | "export_show") => Some(page_export(app, device, action)),
        Some("file_add") => Some(page_files_add(app, device, page, action["only"].as_str().unwrap_or_default())),
        #[cfg(not(target_os = "android"))]
        Some("file_dropped") => Some(page_files_from(device, page, device.page_files_take_dropped().into_iter().map(Picked::at).collect())),
        Some("take_own") => Some(crate::page_own::take(device, action)),
        Some("file_save") => Some(page_file_save(app, device, action["name"].as_str().unwrap_or_default())),
        _ => None,
    }
}

// a page saved as a file (page_export.rs): `export_place` asks where, `export`
// writes it there, and the other two open what was written
#[cfg(not(target_os = "android"))]
fn page_export(app: &tauri::AppHandle, device: &Device, action: &serde_json::Value) -> Result<serde_json::Value, String> {
    use crate::page_export::{self as x, Export};
    device.unlocked_here()?;
    let s = device.this_sitting().ok_or("locked")?;
    match action["do"].as_str() {
        Some("export_place") => {
            let name = device.pages(action)?["name"].as_str().ok_or("no name")?.to_string();
            let place = x::ask(app, &name, s.memory(|e: &mut Export| e.folder()).flatten())?;
            s.memory(|e: &mut Export| e.choose(place)).ok_or("locked".into())
        }
        Some("export") => {
            let place = s.memory(|e: &mut Export| e.take(&action["at"])).ok_or("locked")??;
            x::write(&place, &commonty_app_pages::exported(&device.pages(action)?)?.1)?;
            s.memory(|e: &mut Export| e.wrote(place)).ok_or("locked".into())
        }
        way => x::open(app, &s.memory(|e: &mut Export| e.saved()).ok_or("locked")??, way == Some("export_show")),
    }
}
// the phone's dialog gives a place to write to once: the file is made first
#[cfg(target_os = "android")]
fn page_export(_: &tauri::AppHandle, device: &Device, action: &serde_json::Value) -> Result<serde_json::Value, String> {
    use commonty_app_device::android as phone;
    device.unlocked_here()?;
    match action["do"].as_str() {
        Some("export_place") => Ok(serde_json::json!({ "ok": true, "name": device.pages(action)?["name"] })),
        Some("export") => {
            let (name, bytes) = commonty_app_pages::exported(&device.pages(action)?)?;
            match phone::save(&name, commonty_app_core::message::mime_for(&name), &bytes) {
                Ok(()) => Ok(serde_json::json!({ "ok": true, "name": name })),
                Err(e) if e == "not saved" => Ok(serde_json::json!({ "ok": false })),
                Err(e) => Err(format!("{name} was not saved: {e}")),
            }
        }
        _ => phone::open_saved().map(|()| serde_json::json!({ "ok": true })),
    }
}

// each file as it is on this device: those before one that cannot be read are in the page
fn page_files_from(device: &Device, page: &str, picked: Vec<Picked>) -> Result<serde_json::Value, String> {
    Ok(page_files_read(picked, |name, f| device.page_file_add(page, name, f)))
}

/// Each of `picked` read, and given to `add` by its name
pub(crate) fn page_files_read(picked: Vec<Picked>, mut add: impl FnMut(&str, &mut std::fs::File) -> Result<serde_json::Value, String>) -> serde_json::Value {
    let mut files = vec![];
    for p in picked {
        match p.open().map_err(|e| e.to_string()).and_then(|mut f| add(&p.name, &mut f)) {
            Ok(f) => files.push(f),
            Err(e) => return serde_json::json!({ "files": files, "failed": format!("{}: {e}", p.name) }),
        }
    }
    serde_json::json!({ "files": files })
}

// `only`: the kind asked for, shown first in the dialog
#[cfg(not(target_os = "android"))]
fn page_files_add(app: &tauri::AppHandle, device: &Device, page: &str, only: &str) -> Result<serde_json::Value, String> {
    device.pages(&serde_json::json!({ "do": "behind" }))?;
    page_files_from(device, page, page_files_ask(app, only))
}

/// The system's own dialog, and the files the person chose in it
#[cfg(not(target_os = "android"))]
pub(crate) fn page_files_ask(app: &tauri::AppHandle, only: &str) -> Vec<Picked> {
    use tauri_plugin_dialog::DialogExt;
    let mut dialog = app.dialog().file().set_title("Add files to the page");
    if let Some((name, endings)) = commonty_app_pages::attach::endings(only) {
        // (a camera writes its endings in capitals, and some systems tell the two apart)
        let both: Vec<String> = endings.iter().flat_map(|e| [e.to_string(), e.to_uppercase()]).collect();
        dialog = dialog.add_filter(name, &both.iter().map(String::as_str).collect::<Vec<_>>()).add_filter("Every file", &["*"]);
    }
    dialog.blocking_pick_files().unwrap_or_default().into_iter().filter_map(|p| p.into_path().ok()).map(Picked::at).collect()
}

#[cfg(target_os = "android")]
fn page_files_add(_: &tauri::AppHandle, device: &Device, page: &str, _: &str) -> Result<serde_json::Value, String> {
    device.pages(&serde_json::json!({ "do": "behind" }))?;
    page_files_from(device, page, commonty_app_device::android::pick_files()?)
}

#[cfg(not(target_os = "android"))]
fn page_file_save(app: &tauri::AppHandle, device: &Device, name: &str) -> Result<serde_json::Value, String> {
    use tauri_plugin_dialog::DialogExt;
    if !commonty_app_pages::attach::is_page_file(name) { return Err("not a page's file".into()); }
    let Some(to) = app.dialog().file().set_title("Save the file").set_file_name(commonty_app_pages::attach::save_name(name)).blocking_save_file() else {
        return Ok(serde_json::json!({ "saved": false }));
    };
    let to = to.into_path().map_err(|e| e.to_string())?;
    commonty_app_core::files::replace_file(&to, |f| device.page_file_to(name, f))?;
    Ok(serde_json::json!({ "saved": true }))
}

#[cfg(target_os = "android")]
fn page_file_save(_: &tauri::AppHandle, device: &Device, name: &str) -> Result<serde_json::Value, String> {
    let bytes = device.page_file(name)?;
    let name = commonty_app_pages::attach::save_name(name);
    match commonty_app_device::android::save(&name, commonty_app_core::message::mime_for(&name), &bytes) {
        Ok(()) => Ok(serde_json::json!({ "saved": true })),
        Err(e) if e == "not saved" => Ok(serde_json::json!({ "saved": false })),
        Err(e) => Err(e),
    }
}

/// A sync in a couple of seconds, one at a time however many saves come
/// before it: what was just saved leaves the device behind the window's call
fn sync_soon(app: &tauri::AppHandle) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static PENDING: AtomicBool = AtomicBool::new(false);
    if PENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(2500));
        PENDING.store(false, Ordering::SeqCst);
        // a sync already under way has the client: asked again shortly, a few times
        for _ in 0..6 {
            match tauri::Manager::state::<Device>(&app).sync_now() {
                Some(Err(e)) => { eprintln!("sync after a save: {e}"); return; }
                Some(Ok(())) => return,
                None => std::thread::sleep(std::time::Duration::from_secs(2)),
            }
        }
    });
}

/// Dictation (docs/design/dictation.md): settings, vocabulary, history, the
/// library of meetings and notes, recording. Movies' decoder is handed over
/// here: one app never uses another, the window puts them together
#[tauri::command(async)]
pub fn dictation(device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    let answer = commonty_app_dictation::DictationExt::dictation(&*device, &action, commonty_app_movies::movies::decode_audio);
    if action["do"] == "level" && answer.as_ref().is_ok_and(speaking) {
        device.activity();
    }
    answer
})}

// a meeting is spoken with no key pressed, for as long as one is recorded at most; the bar asks every second whether one is
fn speaking(level: &serde_json::Value) -> bool {
    level["recording"].as_f64().is_some_and(|s| s < commonty_app_dictation::MEETING_SECONDS as f64)
}

// a film is watched with no key pressed: its place kept as it plays here, or
// what the TV says while it plays there
fn watching(what: &str, answer: &serde_json::Value) -> bool {
    what == "place" || (what == "castState" && answer["playing"] == true && answer["ended"] != true)
}

/// Movies (docs/design/movies.md): the library, a title, progress and
/// Import; pictures and video bytes come by the `photo:` scheme
#[tauri::command(async)]
pub fn movies(app: tauri::AppHandle, device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    let later = |f: fn(&Device, &serde_json::Value), action: serde_json::Value| {
        device.behind("movies", move |s| f(s.device(), &action));
    };
    let what = action["do"].as_str().unwrap_or_default().to_string();
    let answer = match action["do"].as_str() {
        // the opening bytes of what Play would start, off the window's call
        Some("warm") => { device.unlocked_here()?; later(|d, a| d.movies_warm(a), action); Ok(serde_json::json!({ "ok": true })) }
        // posters and details from TMDB, behind the screen
        Some("lookup") => { device.unlocked_here()?; later(|d, a| d.movies_lookup(a), action); Ok(serde_json::json!({ "ok": true })) }
        // keeping videos on this device for watching offline
        Some("download") => { device.unlocked_here()?; later(|d, a| d.movies_download(a), action); Ok(serde_json::json!({ "ok": true })) }
        // the person picks files or folders in the system's dialog, here
        #[cfg(not(target_os = "android"))]
        Some("importPick") => {
            use tauri_plugin_dialog::DialogExt;
            device.movies_unlocked()?;
            let show = action["show"].as_bool().unwrap_or(false);
            let d = app.dialog().file().set_title(if show { "A show's folder" } else { "Films" });
            let picked: Vec<std::path::PathBuf> = if action["folders"].as_bool().unwrap_or(show) { d.blocking_pick_folders().unwrap_or_default() } else { d.blocking_pick_files().unwrap_or_default() }
                .into_iter().filter_map(|p| p.into_path().ok()).collect();
            device.movies_import_picked(picked, show)
        }
        // files dropped on the window (lib.rs keeps their paths)
        #[cfg(not(target_os = "android"))]
        Some("importDropped") => device.movies_import_dropped(),
        // `--live-check` only: the window's picture against the recipe's film
        Some("liveFrame") if crate::livecheck::on() => crate::livecheck::frame(&action),
        // converting on this computer (movies_convert.rs)
        Some("convert") => device.movie_convert(&app, &action),
        // a TV on the home network (movies_cast.rs)
        Some("castFind" | "castStart" | "castAbort" | "castForget" | "castControl" | "castStop" | "castState") => device.movies_cast(&app, &action),
        Some("convertStop") => { device.movie_convert_stop(&action); Ok(serde_json::json!({ "ok": true })) }
        Some("importRun") => {
            device.movies_unlocked()?;
            later(|d, a| { if let Err(e) = d.movies_import_run(a) { eprintln!("movies: import not run: {e}"); } }, action);
            Ok(serde_json::json!({ "ok": true }))
        }
        // the library's answers, then whether a box converts asked behind them
        Some("open" | "refresh") => {
            let home = device.movies(&action)?;
            later(|d, _| d.movies_converts_behind(), serde_json::Value::Null);
            Ok(home)
        }
        _ => device.movies(&action),
    };
    if answer.as_ref().is_ok_and(|a| watching(&what, a)) {
        device.activity();
    }
    answer
})}

/// The person's own emoji, for every app (docs/design/app.md, Emoji)
#[tauri::command(async)]
pub fn emoji(device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    device.emoji(&action)
})}

/// The fonts every app shares and the person's own (docs/design/app.md, Fonts)
#[tauri::command(async)]
pub fn fonts(device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    device.fonts(&action)
})}

/// Settings, Apps (docs/design/app.md, Apps): which apps are on, for the
/// person and for an organisation's space
#[tauri::command(async)]
pub fn apps(device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    device.apps(&action)
})}

// a website a person pressed, in the system's browser: web addresses only
fn open_site(app: &tauri::AppHandle, action: &serde_json::Value) -> Result<serde_json::Value, String> {
    use tauri_plugin_opener::OpenerExt;
    let url = action["url"].as_str().ok_or("which site")?;
    if !(url.starts_with("https://") || url.starts_with("http://")) || url.len() > 2048 {
        return Err("not a web address".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "ok": true }))
}

/// Settings, Passwords (docs/design/passwords.md): the loopback server
/// for this device's Bitwarden apps
#[tauri::command(async)]
pub fn passwords(app: tauri::AppHandle, device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    // an item's website, opened in the system's browser: web addresses only
    if action["do"].as_str() == Some("openSite") {
        return open_site(&app, &action);
    }
    // a secret copied, gone from the clipboard after a while; on a phone the page copies
    #[cfg(desktop)]
    if action["do"].as_str() == Some("copy") {
        let text = zeroize::Zeroizing::new(action["text"].as_str().ok_or("copy what")?.to_string());
        return crate::copying::copy(&app, text, crate::copying::STAYS).map(|()| serde_json::json!({ "copied": true }));
    }
    // an export or an attachment goes where the person says, not to the window
    if let Some(name) = crate::save::of_passwords(&action) {
        return crate::save::save(&app, name, |f| crate::save::all(f, &crate::save::bytes_of(&device.passwords(&action)?)?));
    }
    device.passwords(&action)
})}

/// Friends (docs/design/people.md): asking, answering, links and who may ask
#[tauri::command(async)]
pub fn people(device: State<'_, Device>, action: commonty_app_people::Ask) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    device.people(&action)
})}

/// The private networks (docs/design/compute.md, Networking): what this
/// device is on, forwards from this computer, and joining through the
/// system once the person approves it
#[tauri::command(async)]
pub fn network(device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    let router = device.net.router().map(|r| r.0);
    let p = &device.privnet;
    match action["do"].as_str() {
        Some("status") => Ok(p.status(router.as_ref())),
        Some("forward") => {
            let name = action["name"].as_str().ok_or("a forward names a name")?;
            let port = action["port"].as_u64().and_then(|n| u16::try_from(n).ok()).ok_or("a forward names a port")?;
            let f = p.forward(name, port)?;
            Ok(serde_json::json!({ "local": f.local }))
        }
        Some("unforward") => {
            let local = action["local"].as_u64().and_then(|n| u16::try_from(n).ok()).ok_or("which forward")?;
            p.unforward(local)?;
            Ok(serde_json::json!({ "ok": true }))
        }
        // asked in the window first; the system asks again in its own words
        Some("system") => {
            if !commonty_app_device::privnet::system_offered() {
                return Err("this device joins the networks in the app only".into());
            }
            p.set_system(action["on"].as_bool().unwrap_or(false))?;
            Ok(serde_json::json!({ "ok": true }))
        }
        // a game server's invite list: the members it lets join, signed here
        Some("invites") => {
            let keys = |v: &serde_json::Value| -> Result<Vec<[u8; 32]>, String> {
                v.as_array().map(|a| a.as_slice()).unwrap_or(&[]).iter().map(|k| {
                    let mut out = [0u8; 32];
                    hex::decode_to_slice(k.as_str().unwrap_or(""), &mut out).map_err(|_| "an account key".to_string())?;
                    Ok(out)
                }).collect()
            };
            let name = action["server"].as_str().ok_or("which server")?;
            let (invited, managers) = (keys(&action["invited"])?, keys(&action["managers"])?);
            let account = device.account_key()?;
            let me = device.with_client(|c| Ok(c.device_key()))?;
            let _one = p.one_list();
            p.sign_invites(&account, name, &invited, &managers, me.as_ref())?;
            Ok(serde_json::json!({ "ok": true }))
        }
        _ => Err("no such network action".into()),
    }
})}

/// Projects (docs/design/projects.md): lists, boards, issues, triage,
/// cycles, projects and the roadmap, from the device's copy, kept by core's
/// saves (app/projects)
#[tauri::command(async)]
pub fn projects(app: tauri::AppHandle, device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    match action["do"].as_str() {
        Some("save") => crate::projects::save(&app, &device, &action["action"]),
        Some("importApi") => commonty_app_projects::import_api(&device, &action),
        // a link in an issue's text
        Some("openSite") => {
            device.unlocked_here()?;
            open_site(&app, &action)
        }
        _ => commonty_app_projects::handle(&device, &action),
    }
})}

/// Device backups (docs/design/device-backups.md): the devices and their
/// backups, the size first, start, pause, browse, restore, delete, settings
#[tauri::command(async)]
pub fn backups(app: tauri::AppHandle, device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    use crate::backups::BackupsExt;
    device.backups(&app, &action)
})}

/// Reading the text in an open picture, for every app (app/reading)
#[tauri::command(async)]
pub fn reading(device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    device.unlocked_here()?;
    let reader = commonty_app_reading::of(&device)?;
    // a page of an open PDF that has no words of its own: a scan
    if action["do"] == "page" {
        return reader.shown(&action, || crate::pdf::page(&device, &action));
    }
    reader.handle(&action)
})}

/// Translating a text, for every app (app/translation)
#[tauri::command(async)]
pub fn translation(device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    device.unlocked_here()?;
    commonty_app_translation::of(&device)?.handle(&action)
})}

/// The live translator (app/translate), on a phone so far
#[tauri::command(async)]
pub fn translate(app: tauri::AppHandle, device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    // unlocked only
    device.unlocked_here()?;
    #[cfg(target_os = "android")]
    {
        use tauri::Manager;
        let dir = app.path().app_data_dir().map_err(|e| e.to_string())?.join("translate");
        let translator = commonty_app_translate::phone(dir, &device)?;
        if action["do"] == "save" {
            return translator.save(action["when"].as_str().unwrap_or_default(), |name, bytes| device.save_file(name, bytes));
        }
        translator.handle(&action)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, action);
        Err("Translation is on phones for now.".into())
    }
})}

#[cfg(test)]
mod registered {
    // a command in COMMANDS the handler list in lib.rs lacks fails in the window only
    // ("Command pages not found"); and a window script that invokes a name no command
    // has fails the same way. Both are held here, for every app
    #[test]
    fn every_command_is_registered_and_every_name_the_screens_invoke_is_a_command() {
        let lib = include_str!("lib.rs");
        let commands = commonty_app_core::commands::COMMANDS;
        for c in commands {
            assert!(lib.contains(&format!("commands::{c},")), "{c} is a command but lib.rs's handler list lacks commands::{c}");
        }
        fn scripts(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    if p.file_name().is_some_and(|n| n == "vendor") { continue; }
                    scripts(&p, out);
                } else if p.extension().is_some_and(|x| x == "js") {
                    out.push(p);
                }
            }
        }
        let mut files = vec![];
        scripts(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web"), &mut files);
        assert!(files.len() > 10, "the window's scripts were not found");
        let mut seen = 0;
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap();
            // a name put together at run time is one this scan cannot hold to
            // the list: only these pass a name on, and the names the two
            // screens' helpers are given are held to it here
            let (passes_on, given): (&[&str], Vec<&str>) = if f.ends_with("web/app.js") {
                (&["invoke(name, args) {", "invoke(name, args).catch("], vec![])
            } else if f.ends_with("web/monty/does.js") {
                (&["invoke(command, { action }); };"], text.split("ask(").skip(1).collect())
            } else if f.ends_with("files/store.js") {
                let named = text.split("const NAMED = [").nth(1).and_then(|l| l.split("];").next()).expect("the apps whose names Files reads");
                (&["invoke(app, { action: { do: d } })"], named.split(", ").collect())
            } else {
                (&[], vec![])
            };
            for part in text.split("invoke(").skip(1).filter(|p| !p.starts_with('"')) {
                assert!(
                    passes_on.iter().any(|w| format!("invoke({part}").starts_with(w)),
                    "{} invokes a command it does not name: invoke({}",
                    f.display(),
                    part.lines().next().unwrap_or_default()
                );
            }
            for part in given {
                let name = part.strip_prefix('"').and_then(|p| p.split('"').next());
                assert!(name.is_some_and(|n| commands.contains(&n)), "{} asks for no command: {}", f.display(), part.lines().next().unwrap_or_default());
            }
            for part in text.split("invoke(\"").skip(1) {
                let name = part.split('"').next().unwrap();
                seen += 1;
                assert!(commands.contains(&name), "{} invokes {name:?}, which is not a command", f.display());
            }
        }
        assert!(seen > 20, "only {seen} invokes found: the scan reads nothing");
    }
}

#[cfg(test)]
mod isolation {
    // the isolation frame lets through exactly the app's commands: one
    // missing there fails in the window only, as Games' did in the walk
    #[test]
    fn the_frame_allows_every_command_and_no_other() {
        let js = include_str!("../../isolation/index.js");
        let list = &js[js.find("new Set([").unwrap()..js.find("]);").unwrap()];
        let named: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
        let mut want: Vec<&str> = commonty_app_core::commands::COMMANDS.to_vec();
        let mut got = named.clone();
        want.sort();
        got.sort();
        assert_eq!(got, want);
    }

    // one list for every system: a command that only some have would be
    // refused, or not found, on the others alone
    #[test]
    fn every_system_answers_the_same_commands() {
        let lib = include_str!("lib.rs");
        let list = &lib[lib.find("generate_handler![").unwrap()..];
        let list = &list[..list.find("]);").unwrap()];
        assert!(!list.contains("cfg"), "a command only some systems answer: {list}");
    }

    // Android's page fetches a large answer by a command of Tauri's own. The
    // frame must let that one through: without it the phone's Photos stayed
    // empty. Tauri names it, so this asks Tauri itself, on any system
    #[test]
    fn the_frame_allows_the_fetch_of_a_large_answer() {
        use std::str::FromStr;
        use tauri::ipc::{Channel, InvokeResponseBody, JavaScriptChannelId};
        let js = include_str!("../../isolation/index.js");
        let name = js.split("const largeAnswer = \"").nth(1).and_then(|r| r.split('"').next()).expect("the frame names the fetch");
        let app = tauri::test::mock_builder().build(tauri::test::mock_context(tauri::test::noop_assets())).unwrap();
        let page = tauri::WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();
        let answer = format!("[\"{}\"]", "a".repeat(8192));
        let channel: Channel<InvokeResponseBody> = JavaScriptChannelId::from_str("__CHANNEL__:1").unwrap().channel_on(page.as_ref().clone());
        channel.send(InvokeResponseBody::Json(answer.clone())).unwrap();
        let mut headers = tauri::http::HeaderMap::new();
        headers.insert("Tauri-Channel-Id", "0".parse().unwrap());
        let got = tauri::test::get_ipc_response(
            &page,
            tauri::webview::InvokeRequest {
                cmd: name.into(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: if cfg!(windows) { "http://tauri.localhost" } else { "tauri://localhost" }.parse().unwrap(),
                body: Default::default(),
                headers,
                invoke_key: tauri::test::INVOKE_KEY.to_string(),
            },
        );
        match got {
            Ok(InvokeResponseBody::Json(v)) => assert_eq!(v, answer),
            other => panic!("Tauri does not answer {name} with what waited: {other:?}"),
        }
    }
}

#[cfg(test)]
mod sitting_tests {
    use commonty_app_core::commands::{COMMANDS, WHILE_LOCKED};

    // `activity` answers nothing, and `try_now` whether the services answer
    const NOTHING_TO_HOLD_BACK: &[&str] = &["activity", "try_now"];

    #[test]
    fn every_command_answers_only_in_the_sitting_it_was_asked_in() {
        let source = include_str!("commands.rs");
        for name in COMMANDS.iter().filter(|c| !WHILE_LOCKED.contains(c) && !NOTHING_TO_HOLD_BACK.contains(c)) {
            let at = source.find(&format!("\npub fn {name}(")).unwrap_or_else(|| panic!("no command {name} in commands.rs"));
            let body = &source[at + 1..];
            // (the last command ends where the tests begin, whose text names the guard)
            let end = ["\n#[tauri::command", "\n#[cfg(test)]"].iter().filter_map(|m| body.find(m)).min();
            let body = &body[..end.unwrap_or(body.len())];
            assert!(body.contains("device.in_one_sitting("), "the command {name} answers whatever locked while it ran: put its work in `device.in_one_sitting(|| ...)`");
        }
    }

    // mails' notices pressed on the phone, and the app locked around the page's asking
    #[cfg(unix)]
    #[test]
    fn a_mails_notice_waits_until_the_page_has_done_it() {
        use super::{next_press, Noted};
        use commonty_app_core::lock::Why;
        use commonty_app_device::presses::Presses;
        use commonty_app_device::testing::{alone, PIN};
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        let note = |id: &str| Noted { id: id.repeat(16), act: "archive".into() };
        let (first, second, phone) = (note("ab"), note("cd"), Presses::new());
        for n in [&first, &second] {
            phone.add(n.clone(), std::time::Duration::ZERO);
        }
        let ask = |done: Option<&Noted>, meanwhile: &dyn Fn()| {
            d.in_one_sitting(|| {
                meanwhile();
                Ok(next_press(&d, &phone, done.cloned()))
            })
        };
        let unlock = || d.unlock(Some(PIN)).map(|_| ()).unwrap();
        assert_eq!(ask(None, &|| ()), Err("locked".into()));
        unlock();
        assert_eq!(ask(None, &|| d.lock(Why::Asked)), Err("locked".into()));
        unlock();
        assert_eq!(ask(None, &|| ()), Ok(Some(first.clone())));
        // handed over, and locked before the page did it
        d.lock(Why::Asked);
        assert_eq!(ask(Some(&first), &|| ()), Err("locked".into()));
        unlock();
        assert_eq!(ask(None, &|| ()), Ok(Some(first.clone())), "a press handed over before the lock is lost");
        assert_eq!(ask(Some(&first), &|| ()), Ok(Some(second.clone())), "the second press is lost");
        assert_eq!(ask(Some(&second), &|| ()), Ok(None));
        d.lock(Why::Asked);
    }
}

// a phone's picker gives a file's bytes, all in memory
#[cfg(any(target_os = "android", test))]
const PHONE_MOST: u64 = 500 << 20;
#[cfg(target_os = "android")]
fn phone_files() -> Result<Vec<(String, Vec<u8>)>, String> {
    commonty_shared_take::picked::read_whole(&commonty_app_device::android::pick_files()?, PHONE_MOST, "Too large for a phone: 500 MB at once")
}

#[cfg(test)]
mod phone_limits {
    // `read_whole` takes bytes. A bare number there reads like megabytes, and
    // every photo was refused for being over 500 bytes: each limit has a name
    #[test]
    fn a_phone_s_limit_is_a_named_number_of_bytes() {
        let source = include_str!("commands.rs");
        let call = concat!("picked::read", "_whole(");
        let limits: Vec<&str> = source.split(call).skip(1).filter_map(|rest| rest.split(", ").nth(1)).collect();
        assert!(!limits.is_empty());
        for limit in limits {
            assert!(limit.chars().all(|c| c.is_ascii_uppercase() || c == '_'), "a phone may pick at most {limit} bytes: give the limit a name");
        }
        assert_eq!(super::PHONE_MOST, 500 * 1024 * 1024);
    }
}

/// What a TV's page asks. A TV answers it before it comes here (tv.rs): any
/// other device has nothing for it
#[tauri::command(async)]
pub fn tv(device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    Err(format!("this is not a TV: {}", action["do"].as_str().unwrap_or_default()))
})}
/// "Keep on this device", for every app (docs/design/storage.md, Kept on this
/// device): what is kept, one thing more, and one let go of
#[tauri::command(async)]
pub fn here(device: State<'_, Device>, action: serde_json::Value) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    if action["do"] != "list" { device.activity(); }
    device.here(&action)
}) }

/// Files' screen (docs/design/files.md): its lists, and a change to the
/// person's own files. A change that waited for a sync past a lock is refused
/// by the lock itself
#[tauri::command(async)]
pub fn files(app: tauri::AppHandle, device: State<'_, Device>, action: commonty_app_device::files::Action) -> Result<serde_json::Value, String> { device.in_one_sitting(|| {
    if action.by_the_person() { device.activity(); }
    // the person picks in the system's dialog, here: the page names no file to read
    if let commonty_app_device::files::Action::Pick { to, folders, space } = &action {
        device.unlocked_here()?;
        #[cfg(not(target_os = "android"))]
        {
            use tauri_plugin_dialog::DialogExt;
            if let Some(picked) = crate::agenttest::picked(*folders) { return device.upload(picked, to, space.as_deref()); }
            let d = app.dialog().file().set_title("Upload");
            let picked = if *folders { d.blocking_pick_folders() } else { d.blocking_pick_files() };
            return device.upload(picked.unwrap_or_default().into_iter().filter_map(|p| p.into_path().ok()).collect(), to, space.as_deref());
        }
        #[cfg(target_os = "android")]
        {
            let _ = (&app, folders);
            return device.upload_bytes(phone_files()?, to, space.as_deref());
        }
    }
    if let commonty_app_device::files::Action::Search { query } = &action { return commonty_app_files::search(&device, query); }
    if let commonty_app_device::files::Action::Sheet { ask } = &action { return commonty_app_files::sheet(&device, ask); }
    if let commonty_app_device::files::Action::Download { names } = &action {
        device.unlocked_here()?;
        let one = names.first().filter(|n| names.len() == 1 && !n.ends_with('/'));
        let name = one.map(|n| commonty_app_device::downloads::file_name(n));
        #[cfg(not(target_os = "android"))]
        {
            use tauri_plugin_dialog::DialogExt;
            let path = |p: tauri_plugin_dialog::FilePath| p.into_path().map_err(|e| format!("saving here is not built on this system: {e}"));
            return match (one, name) {
                (Some(n), Some(name)) => match app.dialog().file().set_title("Download").set_file_name(&name).blocking_save_file() {
                    Some(p) => device.download_as(n, path(p)?),
                    None => device.uploads(),
                },
                _ => match app.dialog().file().set_title("Download to").blocking_pick_folder() {
                    Some(p) => device.download_into(names, &path(p)?),
                    None => device.uploads(),
                },
            };
        }
        #[cfg(target_os = "android")]
        {
            let (Some(n), Some(name)) = (one, name) else { return Err("One file at a time on a phone".into()) };
            let bytes = device.file_whole(n, PHONE_MOST)?;
            return match commonty_app_device::android::save(&name, commonty_app_core::message::mime_for(&name), &bytes) {
                Err(e) if e != "not saved" => Err(e),
                _ => device.uploads(),
            };
        }
    }
    let _ = &app;
    device.files(&action)
})}

// the device's stand-in is Unix's alone
#[cfg(all(test, unix))]
mod use_tests {
    use super::*;
    use commonty_app_device::device::now;
    use commonty_app_device::testing::{alone, PIN};
    use serde_json::json;

    // unlocked, the person's last press `ago` seconds back, locking after `minutes`
    fn used(d: &Device, ago: u64, minutes: u64) {
        let mut inner = d.inner();
        inner.lock.set_idle_minutes(minutes);
        let ticket = inner.lock.begin_unlock();
        assert!(inner.lock.finish_unlock(ticket, now() - ago));
    }

    fn shorter(d: &Device) {
        d.inner().lock.set_idle_minutes(4);
    }

    #[test]
    fn what_counts_as_use() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tauri::test::mock_app();
        assert!(app.manage(alone(tmp.path())));
        let device = || app.state::<Device>();
        device().unlock(Some(PIN)).unwrap();
        used(&device(), 290, 30);
        for _ in 0..3 {
            for what in ["known", "now", "list", "terminalTake"] {
                let _ = computers(device(), json!({ "do": what, "id": "0123456789abcdef", "terminal": 1 }));
            }
            let _ = git(device(), json!({ "do": "none" }), None);
            let _ = network(device(), json!({ "do": "status" }));
            let _ = apps(device(), json!({ "do": "none" }));
        }
        // the same press, with the shorter time chosen since: over in ten seconds
        shorter(&device());
        assert!(device().tick());
        assert!(device().sitting().is_none());
        assert_eq!(computers(device(), json!({ "do": "known" })), Err("locked".into()));
        // what the person does counts
        device().unlock(Some(PIN)).unwrap();
        used(&device(), 290, 30);
        activity(device());
        shorter(&device());
        assert!(!device().tick());
    }

    #[test]
    fn a_film_playing_counts_as_use() {
        assert!(watching("place", &json!({ "ok": true })));
        assert!(watching("castState", &json!({ "on": "TV", "playing": true, "ended": false })));
        for still in [json!({ "on": "TV", "playing": false, "ended": false }), json!({ "on": "TV", "playing": true, "ended": true }), json!({ "on": null })] {
            assert!(!watching("castState", &still), "{still}");
        }
        for what in ["open", "refresh", "downloads", "importState", ""] {
            assert!(!watching(what, &json!({ "playing": true })), "{what}");
        }
    }

    // the recorder bar asks every second on every screen: with nothing recorded, or past the longest recording, the app
    // locks as it would without Dictation
    #[test]
    fn only_a_running_recording_counts_as_use() {
        assert!(super::speaking(&serde_json::json!({ "recording": 3.5 })));
        for idle in [serde_json::json!({ "recording": null, "level": 0.2 }), serde_json::json!({}), serde_json::json!({ "recording": 7200.0 })] {
            assert!(!super::speaking(&idle), "{idle}");
        }
    }

    // a new command counts as use only where it is named here
    #[test]
    fn only_the_person_a_film_playing_and_a_recording_count_as_use() {
        let source = include_str!("commands.rs");
        let code = &source[..source.find("\n#[cfg(test)]").unwrap()];
        let of: Vec<&str> = code.match_indices(".activity()")
            .map(|(at, _)| code[..at].rsplit("\npub fn ").next().unwrap().split('(').next().unwrap())
            .collect();
        assert_eq!(of, ["activity", "dictation", "movies"]);
    }
}
