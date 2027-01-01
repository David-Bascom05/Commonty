//! The app's services, each a crate of its own on the device
//! (commonty-app-device): registered with it before the window starts, so
//! the device tells them what it does (commonty_app_device::hooks)

/// Every extension the services add to the device
pub mod prelude {
    pub use commonty_app_computers::prelude::*;
    pub use commonty_app_games::prelude::*;
    pub use commonty_app_git::prelude::*;
    pub use commonty_app_mail::prelude::*;
    pub use commonty_app_movies::prelude::*;
    pub use commonty_app_music::prelude::*;
    pub use commonty_app_nas::prelude::*;
    pub use commonty_app_org::prelude::*;
    pub use commonty_app_pages::prelude::*;
    pub use commonty_app_passwords::prelude::*;
    pub use commonty_app_people::prelude::*;
    pub use commonty_app_photos::prelude::*;
}

/// Each service told what the device does, in the order the device calls
/// them: Photos and its map, Movies, Music, remote computers, Git, Games' covers,
/// Dictation, the updater, Projects, the Files folder, Friends, AI
pub fn register() {
    commonty_app_photos::register();
    commonty_app_mail::register();
    commonty_app_movies::register();
    commonty_app_music::register();
    commonty_app_pages::register();
    commonty_app_computers::register();
    commonty_app_nas::register();
    commonty_app_passwords::register();
    commonty_app_git::register();
    commonty_app_games::register();
    commonty_app_dictation::decode_with(commonty_app_movies::movies::decode_audio);
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    commonty_app_dictation::layout_with(crate::keymap::read);
    commonty_app_dictation::register();
    commonty_app_translate::register();
    commonty_app_updater::register();
    commonty_app_projects::register();
    commonty_app_projects::beside(Box::new(crate::projects::Beside));
    commonty_app_people::register();
    commonty_app_files::register();
    commonty_app_ai::register();
}

/// An answer's words, told to the page as they are written
pub fn tell_ai(app: tauri::AppHandle) {
    commonty_app_ai::tell_through(Box::new(move |detail| {
        use tauri::Manager;
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('commonty-ai', {{ detail: {detail} }}));"));
        }
    }));
}

/// The window brought forward for Dictation's command shortcut
pub fn front_dictation(app: tauri::AppHandle) {
    commonty_app_dictation::front_with(Box::new(move |new| {
        use commonty_app_passwords::passwords::Shell;
        let shell = PasswordsShell(app.clone());
        if new {
            shell.tell("window.dispatchEvent(new Event('commonty-selected'));");
        }
        shell.show();
    }));
}

/// The window, as Passwords' server sees it: the device, events to the page,
/// and the window brought forward with a PIN step
pub struct PasswordsShell(pub tauri::AppHandle);

impl commonty_app_passwords::passwords::Shell for PasswordsShell {
    fn device(&self, f: &mut dyn FnMut(&commonty_app_device::device::Device)) {
        use tauri::Manager;
        let d = self.0.state::<commonty_app_device::device::Device>();
        f(&d);
    }

    fn tell(&self, js: &str) {
        use tauri::Manager;
        if let Some(w) = self.0.get_webview_window("main") {
            let _ = w.eval(js);
        }
    }

    fn show(&self) {
        use tauri::Manager;
        if let Some(w) = self.0.get_webview_window("main") {
            let _ = w.show();
            #[cfg(desktop)]
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
    }
}
