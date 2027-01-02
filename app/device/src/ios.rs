//! The iPhone's side of the device (app/ios, Swift), as `android.rs` has it
//! from Kotlin
use commonty_app_ios::call;

/// The page between the phone's bars and above the keyboard, from now on.
/// Once, at the start
pub fn place_page() {
    if let Err(e) = call("page.place", &[]) {
        eprintln!("phone: {e}");
    }
}
