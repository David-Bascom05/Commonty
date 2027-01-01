//! "Sign in to this Wi-Fi" (docs/design/network-way-out.md): one window for a
//! hotel's or a train's own page, begun by the app as a program of its own. It
//! is a web view and nothing of the app: no device, no key, no command, none of
//! the person's files, and it keeps nothing. All it asks for goes to the one
//! program beside it that passes it on (commonty_network::out::signin). What
//! the app says on its input ends it, and so does the end of that.
use crate::privnet;
use gtk::glib::{self, ControlFlow};
use gtk::prelude::*;
use std::cell::Cell;
use std::io::BufRead;
use std::rc::Rc;
use std::time::Duration;
use webkit2gtk::{
    AuthenticationRequestExt, Credential, CredentialPersistence, DownloadExt, NavigationPolicyDecision, NavigationPolicyDecisionExt, NetworkProxyMode, NetworkProxySettings, PermissionRequestExt,
    PolicyDecisionExt, PolicyDecisionType, ResponsePolicyDecision, ResponsePolicyDecisionExt, SettingsExt, TLSErrorsPolicy, URIRequestExt, WebContext, WebContextExt, WebView, WebViewExt,
    WebsiteDataManagerExt,
};

const WHOSE: &str = "This page is the Wi-Fi's, not Commonty's. Commonty never asks for your password here.";

fn web(uri: &str) -> bool {
    // about:blank is what a page's own empty frame has
    ["http://", "https://"].iter().any(|s| uri.get(..s.len()).is_some_and(|u| u.eq_ignore_ascii_case(s))) || uri == "about:blank"
}

fn left(t: Duration) -> String {
    format!("Only this window is on the Wi-Fi. It closes in {}:{:02}.", t.as_secs() / 60, t.as_secs() % 60)
}

fn view(port: u16, password: String) -> WebView {
    let context = WebContext::new_ephemeral();
    if let Some(data) = context.website_data_manager() {
        data.set_persistent_credential_storage_enabled(false);
        data.set_tls_errors_policy(TLSErrorsPolicy::Fail);
        let mut only = NetworkProxySettings::new(Some(&format!("http://127.0.0.1:{port}")), &[]);
        data.set_network_proxy_settings(NetworkProxyMode::Custom, Some(&mut only));
    }
    context.connect_download_started(|_, d| d.cancel());
    let view = WebView::builder().web_context(&context).build();
    if let Some(s) = WebViewExt::settings(&view) {
        s.set_enable_media_stream(false);
        s.set_enable_webrtc(false);
        s.set_enable_developer_extras(false);
        s.set_javascript_can_access_clipboard(false);
        s.set_javascript_can_open_windows_automatically(false);
    }
    view.connect_authenticate(move |_, r| {
        if r.is_for_proxy() && !r.is_retry() {
            use gtk::glib::translate::{ToGlibPtr, ToGlibPtrMut};
            let mut word = Credential::new(privnet::SIGN_IN_USER, &password, CredentialPersistence::ForSession);
            let r: &webkit2gtk::AuthenticationRequest = r;
            // SAFETY: the request WebKit just handed over, and a credential of
            // ours that it copies; the crate has no call for it
            unsafe { webkit2gtk::ffi::webkit_authentication_request_authenticate(r.to_glib_none().0, word.to_glib_none_mut().0) };
            return true;
        }
        // the page's own question, asked by the web view; nothing is kept
        false
    });
    view.connect_decide_policy(|v, d, kind| {
        match kind {
            PolicyDecisionType::Response => {
                // what it cannot show it would save as a file
                if d.downcast_ref::<ResponsePolicyDecision>().is_some_and(|r| r.is_mime_type_supported()) {
                    return false;
                }
                d.ignore();
            }
            _ => {
                let to = d.downcast_ref::<NavigationPolicyDecision>().and_then(|n| n.navigation_action()).and_then(|a| a.request()).and_then(|r| r.uri());
                match to {
                    Some(to) if web(&to) && kind == PolicyDecisionType::NavigationAction => return false,
                    // one window: a new one's page comes here
                    Some(to) if web(&to) && to != "about:blank" => {
                        d.ignore();
                        v.load_uri(&to);
                    }
                    _ => d.ignore(),
                }
            }
        }
        true
    });
    view.connect_permission_request(|_, r| {
        r.deny();
        true
    });
    view.connect_context_menu(|_, _, _, _| true);
    view.connect_print(|_, _| true);
    view.connect_run_file_chooser(|_, r| {
        webkit2gtk::FileChooserRequestExt::cancel(r);
        true
    });
    view.connect_load_failed_with_tls_errors(|v, uri, _, _| {
        v.load_alternate_html("<p style=\"font:16px sans-serif;margin:3em\">This page cannot show whose it is (its certificate is not valid), so it was not opened.</p>", uri, None);
        true
    });
    view
}

/// Until it is closed; never returns to the app's own start
pub fn run(args: &[String]) -> ! {
    let mut input = std::io::BufReader::new(std::io::stdin());
    let mut password = String::new();
    let said = input.read_line(&mut password).is_ok();
    let Some(port) = args.first().and_then(|p| p.parse::<u16>().ok()).filter(|_| said) else { std::process::exit(2) };
    // before the web view's own programs begin, which are held by it too
    let own = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf()));
    let screen = std::env::var_os("XAUTHORITY").map(std::path::PathBuf::from);
    let needs: Vec<_> = own.iter().chain(&screen).map(|p| p.as_path()).collect();
    if let Err(e) = privnet::not_the_persons(&needs) {
        eprintln!("network-signin-window: {e}");
        std::process::exit(1)
    }
    if let Err(e) = gtk::init() {
        eprintln!("network-signin-window: {e}");
        std::process::exit(1)
    }
    let began = privnet::clock();
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_title("Sign in to this Wi-Fi");
    window.set_default_size(560, 720);
    window.connect_destroy(|_| std::process::exit(0));
    let line = |text: &str| {
        let l = gtk::Label::new(Some(text));
        l.set_xalign(0.0);
        l.set_line_wrap(true);
        l
    };
    let top = gtk::Box::new(gtk::Orientation::Vertical, 4);
    top.set_border_width(12);
    let (whose, time, at) = (line(WHOSE), line(&left(privnet::SIGN_IN_LASTS)), line(""));
    at.set_line_wrap(false);
    at.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let close = gtk::Button::with_label("Close");
    close.connect_clicked(|_| std::process::exit(0));
    row.pack_start(&time, true, true, 0);
    row.pack_end(&close, false, false, 0);
    top.pack_start(&whose, false, false, 0);
    top.pack_start(&row, false, false, 0);
    top.pack_start(&at, false, false, 0);
    let page = view(port, password.trim().into());
    let shown = at.clone();
    page.connect_uri_notify(move |v| shown.set_text(&v.uri().unwrap_or_default()));
    let all = gtk::Box::new(gtk::Orientation::Vertical, 0);
    all.pack_start(&top, false, false, 0);
    all.pack_start(&page, true, true, 0);
    window.add(&all);
    // every Wi-Fi with a page of its own answers this one with that
    page.load_uri(&format!("http://{}/", privnet::SIGN_IN_FIRST));
    window.show_all();

    let done: Rc<Cell<Option<Duration>>> = Rc::default();
    glib::timeout_add_local(Duration::from_millis(250), move || {
        let now = privnet::clock();
        if let Some(d) = done.get() {
            if now.saturating_sub(d) >= Duration::from_secs(4) {
                std::process::exit(0);
            }
            return ControlFlow::Continue;
        }
        if privnet::sign_in_told() {
            let mut l = String::new();
            if input.read_line(&mut l).is_err() || l.trim() != privnet::SIGNED_IN {
                // the app is gone, was locked, or it was turned off
                std::process::exit(0);
            }
            time.set_text("Signed in. Internet goes through home again.");
            done.set(Some(now));
            return ControlFlow::Continue;
        }
        let open = now.saturating_sub(began);
        if open >= privnet::SIGN_IN_LASTS {
            std::process::exit(0);
        }
        time.set_text(&left(privnet::SIGN_IN_LASTS - open));
        ControlFlow::Continue
    });
    gtk::main();
    std::process::exit(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_pages_are_opened() {
        for u in ["http://a/", "HTTPS://a", "about:blank"] {
            assert!(web(u), "{u}");
        }
        for u in ["file:///etc/passwd", "commonty://x", "mailto:a@b", "javascript:1", "data:text/html,x", "tauri://localhost", "blob:http://a", "about:config", "http", "h\u{e9}ttp://"] {
            assert!(!web(u), "{u}");
        }
        assert_eq!(left(Duration::from_secs(599)), "Only this window is on the Wi-Fi. It closes in 9:59.");
    }
}
