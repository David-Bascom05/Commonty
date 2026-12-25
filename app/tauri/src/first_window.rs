//! The window from its start to its first picture, and where it was left
//! (computers only). It is made hidden and shown once the page says its
//! first screen is drawn (`drawn`), so no empty page is ever seen; it opens
//! maximised, or at the size, place and state it was left in.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

/// The page's word that its first screen is drawn
pub const DRAWN: &str = "drawn";
/// A page that never says so is shown after this long all the same
pub const AT_LATEST: Duration = Duration::from_secs(4);
/// The page's ground colour (app/web/kit), behind it before it paints
const GROUND: tauri::window::Color = tauri::window::Color(0xee, 0xf1, 0xf5, 0xff);

static SHOWN: AtomicBool = AtomicBool::new(false);
/// What the page asked for before it was drawn (the app's state)
#[derive(Default)]
pub struct Before(Mutex<Vec<String>>);

/// Kept in the app's folder as window.json
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// The window's size while not maximised, in logical pixels
    pub width: f64,
    pub height: f64,
    /// Its corner, in the screens' own pixels; none where the system does
    /// not say (Wayland)
    pub at: Option<(i32, i32)>,
    pub maximized: bool,
}

impl Default for Place {
    fn default() -> Self {
        Place { width: 960.0, height: 680.0, at: None, maximized: true }
    }
}

/// What a resize or a move says of the window now
#[derive(Clone, Copy)]
pub struct Seen {
    pub size: (f64, f64),
    pub at: Option<(i32, i32)>,
    pub maximized: bool,
    /// Minimised or full screen: neither is a place to come back to
    pub away: bool,
}

impl Place {
    /// A maximised window keeps the size it goes back to
    pub fn after(self, seen: Seen) -> Place {
        if seen.away || seen.size.0 < 1.0 || seen.size.1 < 1.0 {
            self
        } else if seen.maximized {
            Place { maximized: true, ..self }
        } else {
            Place { width: seen.size.0, height: seen.size.1, at: seen.at.or(self.at), maximized: false }
        }
    }
}

/// Whether a saved corner is on a screen still there, by (x, y, width, height)
pub fn on_a_screen(at: (i32, i32), screens: &[(i32, i32, u32, u32)]) -> bool {
    screens.iter().any(|&(x, y, w, h)| at.0 >= x && at.1 >= y && (at.0 as i64) < x as i64 + w as i64 && (at.1 as i64) < y as i64 + h as i64)
}

#[derive(Default)]
struct Kept {
    now: Place,
    written: Option<Place>,
    /// None where it cannot be read: what is there is left as it is
    file: Option<std::path::PathBuf>,
}

/// Before the window is made: hidden, on its page's own colour
#[cfg(desktop)]
pub fn hide_until_drawn<R: tauri::Runtime>(context: &mut tauri::Context<R>) {
    for w in &mut context.config_mut().app.windows {
        w.visible = false;
        w.background_color = Some(GROUND);
    }
}

/// In setup, the window still hidden: put where it was left. `plain` leaves
/// its size alone (the walk and tests measure the window they asked for)
#[cfg(desktop)]
pub fn restore(app: &AppHandle, dir: &std::path::Path, plain: bool) {
    let file = dir.join("window.json");
    let (saved, file) = match commonty_storage::kept::read(&file) {
        Ok(bytes) => (bytes.and_then(|b| serde_json::from_slice::<Place>(&b).ok()), Some(file)),
        Err(e) => {
            eprintln!("where the window was left cannot be read: {e}");
            (None, None)
        }
    };
    let place = saved.unwrap_or_default();
    app.manage(Mutex::new(Kept { now: place, written: saved, file }));
    let Some(w) = app.get_webview_window("main") else { return };
    if plain {
        return;
    }
    if saved.is_some() {
        let _ = w.set_size(tauri::LogicalSize::new(place.width, place.height));
        let screens: Vec<_> = w.available_monitors().unwrap_or_default().iter()
            .map(|m| (m.position().x, m.position().y, m.size().width, m.size().height))
            .collect();
        if let Some(at) = place.at.filter(|&at| on_a_screen(at, &screens)) {
            let _ = w.set_position(tauri::PhysicalPosition::new(at.0, at.1));
        }
    }
    if place.maximized {
        let _ = w.maximize();
    }
}

#[cfg(desktop)]
pub fn moved(window: &tauri::Window) {
    let Some(kept) = window.try_state::<Mutex<Kept>>() else { return };
    // a hidden window's sizes are the toolkit's, not a person's
    if !window.is_visible().unwrap_or(false) {
        return;
    }
    let scale = window.scale_factor().unwrap_or(1.0);
    let Ok(size) = window.inner_size() else { return };
    let size = size.to_logical::<f64>(scale);
    let seen = Seen {
        size: (size.width, size.height),
        at: window.outer_position().ok().map(|p| (p.x, p.y)),
        maximized: window.is_maximized().unwrap_or(false),
        away: window.is_minimized().unwrap_or(false) || window.is_fullscreen().unwrap_or(false),
    };
    let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
    kept.now = kept.now.after(seen);
}

/// Written when the window is left or closed and as the app ends, where it
/// changed
#[cfg(desktop)]
pub fn keep(app: &AppHandle) {
    let Some(kept) = app.try_state::<Mutex<Kept>>() else { return };
    let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
    if kept.written == Some(kept.now) {
        return;
    }
    let (Some(file), Ok(bytes)) = (&kept.file, serde_json::to_vec(&kept.now)) else { return };
    if commonty_storage::kept::write(file, &bytes).is_ok() {
        kept.written = Some(kept.now);
    }
}

/// The window's first showing, once: with the keys going to it
pub fn show(app: &AppHandle) {
    if SHOWN.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// A start that shows no window (at login, to the tray): `drawn` does not
pub fn stay_hidden() {
    SHOWN.store(true, Ordering::SeqCst);
}

/// Every command passes here before its handler. `drawn` is answered here:
/// true. Otherwise noted while the page is not yet drawn
pub fn asked(before: Option<&Before>, command: &str) -> bool {
    if command == DRAWN {
        return true;
    }
    if let Some(before) = before.filter(|_| !SHOWN.load(Ordering::SeqCst)) {
        before.0.lock().unwrap_or_else(|e| e.into_inner()).push(command.to_string());
    }
    false
}

/// The commands asked for before the first picture
pub fn before_the_first_picture(before: &Before) -> Vec<String> {
    before.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(w: f64, h: f64, at: (i32, i32), maximized: bool, away: bool) -> Seen {
        Seen { size: (w, h), at: Some(at), maximized, away }
    }

    #[test]
    fn it_opens_maximised_and_comes_back_as_it_was_left() {
        let first = Place::default();
        assert!(first.maximized);
        let moved = first.after(seen(800.0, 600.0, (40, 50), false, false));
        assert_eq!(moved, Place { width: 800.0, height: 600.0, at: Some((40, 50)), maximized: false });
        // maximised over it: the size to go back to stays
        let big = moved.after(seen(1920.0, 1040.0, (0, 0), true, false));
        assert_eq!(big, Place { maximized: true, ..moved });
        // minimised or full screen changes nothing
        assert_eq!(big.after(seen(1.0, 1.0, (-32000, -32000), false, true)), big);
        assert_eq!(serde_json::from_slice::<Place>(&serde_json::to_vec(&big).unwrap()).unwrap(), big);
    }

    #[test]
    fn the_window_is_made_hidden_on_the_pages_colour() {
        let mut context = crate::context::<tauri::Wry>();
        hide_until_drawn(&mut context);
        let windows = &context.config().app.windows;
        assert!(!windows.is_empty() && windows.iter().all(|w| !w.visible && w.background_color == Some(GROUND)));
    }

    #[test]
    fn a_corner_on_a_screen_since_taken_away_is_not_used() {
        let screens = [(0, 0, 1920, 1080)];
        assert!(on_a_screen((40, 50), &screens));
        assert!(!on_a_screen((2500, 50), &screens));
        assert!(!on_a_screen((-10, 50), &screens));
    }
}
