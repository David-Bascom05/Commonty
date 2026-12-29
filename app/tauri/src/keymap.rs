//! What the keyboard's map has for a character (Dictation types by it), as the window's own toolkit knows it.
use commonty_app_dictation::gnome::Sym;
use gtk::gdk;

/// Asked on the window's thread; None where that does not answer, or there is no display.
pub fn read(chars: &[char]) -> Option<Vec<Vec<Sym>>> {
    let chars = chars.to_vec();
    let (tx, rx) = std::sync::mpsc::channel();
    gtk::glib::MainContext::default().invoke(move || {
        let _ = tx.send(here(&chars));
    });
    rx.recv_timeout(std::time::Duration::from_secs(2)).ok().flatten()
}

fn here(chars: &[char]) -> Option<Vec<Vec<Sym>>> {
    let map = gdk::Display::default().and_then(|d| gdk::Keymap::for_display(&d))?;
    let groups = |keycode| map.entries_for_keycode(keycode).iter().map(|(key, _)| key.group() + 1).max().unwrap_or(1);
    Some(chars.iter().map(|c| {
        // a map names a letter by its old keysym (Cyrillic_a) or by its number in Unicode
        let old = *gdk::keys::Key::from_unicode(*c);
        let number = 0x0100_0000 + *c as u32;
        [old, number].into_iter().take(if old == number { 1 } else { 2 }).flat_map(|k| {
            map.entries_for_keyval(k).into_iter().map(|e| Sym { keysym: k as i32, group: e.group(), of: groups(e.keycode()), keycode: e.keycode(), level: e.level() }).collect::<Vec<_>>()
        }).collect()
    }).collect())
}
