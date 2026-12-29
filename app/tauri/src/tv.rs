//! The app on a TV (docs/design/tv.md): its own page, one command and one
//! address for pictures and films. No device is opened to the window, so
//! nothing else of the app is there to be asked for.
use crate::{device::Device, photos};
use commonty_app_device::on_tv::OnTv;
use commonty_app_device::tv_page::TvPage;
use commonty_app_movies::movies_on_tv::TvMovies;
use commonty_app_photos::photos_on_tv::TvPhotos;
use std::path::Path;
use tauri::http::header::{HeaderMap, HeaderValue, CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use tauri::http::{Request, Response};
use tauri::Manager;

/// Whether this is a TV: the system says so, and no setting does
pub fn is_one() -> bool {
    #[cfg(target_os = "android")]
    return commonty_app_device::android::is_tv();
    // off a TV only the test of all this says so
    #[cfg(not(target_os = "android"))]
    crate::tvtest::on()
}

/// Where this can be a TV, which it is is known only once the app runs: the
/// window waits for that, as its page is another
pub fn may_be_one() -> bool {
    cfg!(target_os = "android") || crate::tvtest::on()
}

/// The app's window, on `page` or the app's own. An Android window's page
/// cannot be changed as the app starts: its address does not read yet, and
/// the first page, still on its way, would come after the second
pub fn window(app: &tauri::App, page: Option<&str>) -> tauri::Result<()> {
    let mut config = app.config().app.windows.first().cloned().ok_or(tauri::Error::WindowNotFound)?;
    if let Some(page) = page {
        config.url = tauri::WebviewUrl::App(page.into());
    }
    let policy = app.config().app.security.csp.as_ref().map(ToString::to_string).and_then(|p| HeaderValue::from_str(&p).ok());
    let window = tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?;
    window.on_web_resource_request(move |_, answer| with_policy(answer.headers_mut(), policy.as_ref())).build()?;
    Ok(())
}

/// Scripts carry the window's policy too: Tauri sends it with the pages alone,
/// and a worker goes by what came with its own script. Not with a picture, whose
/// own styles it would stop
fn with_policy(headers: &mut HeaderMap, policy: Option<&HeaderValue>) {
    let script = headers.get(CONTENT_TYPE).and_then(|t| t.to_str().ok()).is_some_and(|t| t.contains("javascript"));
    if let (true, Some(p)) = (script, policy) {
        headers.entry(CONTENT_SECURITY_POLICY).or_insert_with(|| p.clone());
    }
}

/// Whether the app was started as a TV's
pub fn on(app: &tauri::AppHandle) -> bool {
    app.try_state::<TvPage>().is_some()
}

#[cfg(target_os = "android")]
fn store(dir: &Path) -> Box<dyn commonty_app_keystore::KeyStore> {
    Box::new(commonty_app_keystore::AndroidStore::for_tv(dir.into()))
}
#[cfg(not(target_os = "android"))]
fn store(dir: &Path) -> Box<dyn commonty_app_keystore::KeyStore> {
    commonty_app_keystore::open(dir)
}

/// What the TV's page stands on. The page asks for each
/// step (`TvPage`), so nothing goes on behind it
pub fn start(app: &tauri::App, dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let own = dir.join("tv");
    // where the users service is; never signed in, and no command reaches it
    let device = Device::open(dir);
    app.manage(TvPage::new(OnTv::new(own.clone(), store(&own), Box::new(move || device.users())), vec![Box::new(TvMovies::default()), Box::new(TvPhotos::default())]));
    window(app, Some("tv.html"))?;
    // as on a phone, but never over a film (updater.rs)
    #[cfg(target_os = "android")]
    {
        let handle = app.handle().clone();
        crate::updater::start_when(app.handle().clone(), move || !handle.state::<TvPage>().playing());
    }
    crate::testexit::set(app.handle());
    crate::tvtest::run(app.handle().clone());
    Ok(())
}

/// What the page asks (`TvPage::answer`), off the window's thread, as it may
/// wait for the network
#[tauri::command(async)]
fn tv(page: tauri::State<'_, TvPage>, action: serde_json::Value) -> Result<serde_json::Value, String> {
    page.answer(&action)
}

/// The window's calls on a TV: `tv` alone
pub fn handle(invoke: tauri::ipc::Invoke) -> bool {
    if invoke.message.command() != "tv" {
        invoke.resolver.reject("not on a TV");
        return true;
    }
    let answer: fn(tauri::ipc::Invoke) -> bool = tauri::generate_handler![tv];
    answer(invoke)
}

/// `/p/<item>`, a picture; `/s/<photo>`, a photo; `/v/<file>`, a part of a
/// film or video
pub fn scheme(app: &tauri::AppHandle, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok());
    let answer = || {
        let r = Response::builder().header("cache-control", "no-store");
        // the page alone reads a film's bytes with fetch
        match header("origin").filter(|o| photos::app_origin(o)) {
            Some(o) => r.header("access-control-allow-origin", o).header("access-control-allow-headers", "range").header("access-control-expose-headers", "content-range").header("vary", "origin"),
            None => r,
        }
    };
    let refused = |code: u16| answer().status(code).body(Vec::new()).unwrap_or_default();
    if request.method() == tauri::http::Method::OPTIONS {
        return refused(204);
    }
    let Some(m) = app.try_state::<TvPage>() else { return refused(404) };
    match request.uri().path().trim_start_matches('/').split_once('/') {
        Some((kind @ ("p" | "s"), id)) => match m.picture(kind, id) {
            Ok(b) => answer().header("content-type", "image/jpeg").body(b).unwrap_or_default(),
            Err(_) => refused(404),
        },
        Some(("v", file)) => {
            let (start, len) = photos::range(header("range"));
            match m.bytes(file, start, len) {
                Ok(p) => answer()
                    .status(206)
                    .header("content-type", "video/mp4")
                    .header("accept-ranges", "bytes")
                    .header("content-range", format!("bytes {}-{}/{}", p.start, p.start + p.bytes.len() as u64 - 1, p.total))
                    .body(p.bytes)
                    .unwrap_or_default(),
                Err(e) => {
                    eprintln!("tv: a part of a film: {e}");
                    refused(416)
                }
            }
        }
        _ => refused(404),
    }
}
