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
    pub use commonty_app_org::prelude::*;
    pub use commonty_app_photos::prelude::*;
}

/// Each service told what the device does, in the order the device calls
/// them: Photos and its map, Movies, Music, remote computers, Git, Games' covers,
/// the updater
pub fn register() {
    commonty_app_photos::register();
    commonty_app_mail::register();
    commonty_app_movies::register();
    commonty_app_music::register();
    commonty_app_computers::register();
    commonty_app_git::register();
    commonty_app_games::register();
    commonty_app_updater::register();
}
