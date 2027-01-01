//! What has the keyboard on a Wayland desktop, as far as the app in front says it on the accessibility bus (docs/design/dictation.md,
//! The app and its field, on GNOME). Wayland itself tells no app of another. GTK's programs, LibreOffice and GNOME's browser say which of
//! their windows is active, which thing in it has the keyboard, and whether that is a terminal or a password field; others say nothing,
//! and then nothing is known here. No window's title is read, and of a text only what stands right before the cursor.
use std::time::{Duration, Instant};
use zbus::blocking::connection::Builder;
use zbus::blocking::Connection;
use zbus::zvariant::{DynamicType, OwnedObjectPath, OwnedValue, Type};

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const TEXT: &str = "org.a11y.atspi.Text";
/// An app that hangs is not waited for
const ANSWER: Duration = Duration::from_millis(150);
/// The most things looked at to find the one with the keyboard
const MOST: usize = 4000;

// atspi-constants.h
const ACTIVE: u32 = 1;
const EDITABLE: u32 = 7;
const FOCUSED: u32 = 12;
const SHOWING: u32 = 25;
const PASSWORD: u32 = 40;
const TERMINAL: u32 = 60;
/// Where a letter presses something, or does nothing: a button, a check box, a combo box's list, an icon, a link, a menu and its items, a
/// page tab, a list or a tree, and a text or a page of the web that is only read
const NO_TEXT: &[u32] = &[7, 8, 26, 31, 32, 33, 34, 35, 37, 38, 43, 44, 45, 61, 62, 65, 79, 82, 88, 91, 95];

/// Words for a password, small letters, in the languages the browser extension knows them in (app/extension/find.js)
const SECRET: &[&str] = &["password", "pass word", "passwort", "passphrase", "pass phrase", "passcode", "kennwort", "mot de passe", "contraseña", "senha", "wachtwoord", "lösenord", "heslo", "hasło",
    "пароль", "パスワード", "密码", "密碼", "비밀번호", "كلمة المرور", "كلمة السر", "كلمه السر", "رمز عبور", "पासवर्ड", "parola", "şifre", "סיסמה", "סיסמא", "κωδικός", "รหัสผ่าน", "mật khẩu", "kata sandi", "salasana", "adgangskode",
    "passord", "jelszó"];
/// How many of the things around a field are asked for their name: a row names itself, and the text in it has the keyboard
const AROUND: usize = 3;
/// atspi-constants.h, of a relation: what it points to is this one's label
const LABELLED_BY: u32 = 2;

/// Whether a field called so is for a password
fn says_secret(name: &str) -> bool {
    let name = name.to_lowercase();
    SECRET.iter().any(|w| name.contains(w)) || name.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "pass" | "pwd"))
}

/// It draws the frames of X apps' windows: the app is another
const FRAMES: &str = "mutter-x11-frames";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Password,
    Terminal,
    /// something that takes no text
    Other,
}

type Thing = (String, OwnedObjectPath);

pub struct Front {
    conn: Connection,
    window: Thing,
    /// The app's name, as its program is called ("soffice", "gnome-terminal-server")
    pub app: String,
}

/// A window and the thing in it that had the keyboard, to know them again
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    window: Thing,
    field: Thing,
}

/// The thing in the front window that has the keyboard
pub struct Field<'a> {
    front: &'a Front,
    at: Thing,
    pub kind: Kind,
}

fn call<T: for<'d> serde::Deserialize<'d> + Type>(conn: &Connection, of: &Thing, interface: &str, method: &str, body: &(impl serde::Serialize + DynamicType)) -> Option<T> {
    conn.call_method(Some(of.0.as_str()), &of.1, Some(interface), method, body).ok()?.body().deserialize().ok()
}

struct State(Vec<u32>);

impl State {
    fn has(&self, n: u32) -> bool {
        self.0.get((n / 32) as usize).is_some_and(|b| b & (1 << (n % 32)) != 0)
    }
}

fn state(conn: &Connection, of: &Thing) -> State {
    State(call(conn, of, ACCESSIBLE, "GetState", &()).unwrap_or_default())
}

fn children(conn: &Connection, of: &Thing) -> Vec<Thing> {
    call(conn, of, ACCESSIBLE, "GetChildren", &()).unwrap_or_default()
}

fn property<T: TryFrom<OwnedValue>>(conn: &Connection, of: &Thing, interface: &str, name: &str) -> Option<T> {
    call::<OwnedValue>(conn, of, "org.freedesktop.DBus.Properties", "Get", &(interface, name))?.try_into().ok()
}

/// The app whose window is active. None: none says so by `most`. `address`: the session's bus, if not the usual one.
pub fn front(address: Option<&str>, most: Duration) -> Option<Front> {
    let end = Instant::now() + most;
    let bus = super::session_bus(address).ok()?;
    let at: String = bus.call_method(Some("org.a11y.Bus"), "/org/a11y/bus", Some("org.a11y.Bus"), "GetAddress", &()).ok()?.body().deserialize().ok()?;
    let conn = Builder::address(at.as_str()).ok()?.method_timeout(ANSWER).build().ok()?;
    let root = ("org.a11y.atspi.Registry".to_string(), OwnedObjectPath::try_from("/org/a11y/atspi/accessible/root").ok()?);
    let mut found = vec![];
    for app in children(&conn, &root) {
        if Instant::now() >= end {
            return None;
        }
        for window in children(&conn, &app) {
            if state(&conn, &window).has(ACTIVE) {
                found.push((property::<String>(&conn, &app, ACCESSIBLE, "Name")?, window));
            }
        }
    }
    // two that say so: one of them is wrong
    let (app, window) = (found.len() == 1).then(|| found.pop())??;
    (app != FRAMES && !app.trim().is_empty()).then_some(Front { conn, window, app })
}

impl Front {
    pub fn field(&self, most: Duration) -> Option<Field<'_>> {
        let (end, mut left) = (Instant::now() + most, MOST);
        let (at, around) = self.focused(&self.window, end, &mut left)?;
        let state = state(&self.conn, &at);
        let kind = match call::<u32>(&self.conn, &at, ACCESSIBLE, "GetRole", &())? {
            PASSWORD => Kind::Password,
            TERMINAL => Kind::Terminal,
            // not every password field says what it is: GNOME's newer rows (libadwaita) only by their name
            _ if state.has(EDITABLE) => if self.named_secret(&at, &around) { Kind::Password } else { Kind::Text },
            r if NO_TEXT.contains(&r) => Kind::Other,
            _ if self.named_secret(&at, &around) => Kind::Password,
            // not said clearly
            _ => return None,
        };
        Some(Field { front: self, at, kind })
    }

    /// Whether the keyboard is still in that place: asked before each key that takes something away, so of two things only
    pub fn still(&self, at: &Place) -> bool {
        state(&self.conn, &at.window).has(ACTIVE) && state(&self.conn, &at.field).has(FOCUSED)
    }

    fn named_secret(&self, at: &Thing, around: &[Thing]) -> bool {
        let labels: Vec<(u32, Vec<Thing>)> = call(&self.conn, at, ACCESSIBLE, "GetRelationSet", &()).unwrap_or_default();
        let labels = labels.into_iter().filter(|r| r.0 == LABELLED_BY).flat_map(|r| r.1).collect::<Vec<_>>();
        std::iter::once(at).chain(around.iter().take(AROUND)).chain(&labels).any(|t| property::<String>(&self.conn, t, ACCESSIBLE, "Name").is_some_and(|n| says_secret(&n)))
    }

    /// The deepest that says it, and what is around it in the window, the nearest first: a frame around it may say so too
    fn focused(&self, of: &Thing, end: Instant, left: &mut usize) -> Option<(Thing, Vec<Thing>)> {
        for c in children(&self.conn, of) {
            *left = left.checked_sub(1)?;
            if Instant::now() >= end {
                return None;
            }
            let state = state(&self.conn, &c);
            // (a browser's page hangs on one that says nothing of itself)
            if !state.has(SHOWING) && !state.has(FOCUSED) && state.0.iter().any(|b| *b != 0) {
                continue;
            }
            if let Some((deeper, mut around)) = self.focused(&c, end, left) {
                around.push(c);
                return Some((deeper, around));
            }
            if state.has(FOCUSED) {
                return Some((c, vec![]));
            }
        }
        None
    }
}

impl Field<'_> {
    pub fn place(&self) -> Place {
        Place { window: self.front.window.clone(), field: self.at.clone() }
    }

    /// The last `n` characters before the cursor, fewer where the text begins. None: there is no cursor, or a text is selected, which
    /// goes when something is typed. Never of a password.
    pub fn before(&self, n: usize) -> Option<String> {
        if self.kind != Kind::Text {
            return None;
        }
        let conn = &self.front.conn;
        let caret: i32 = property(conn, &self.at, TEXT, "CaretOffset")?;
        if caret < 0 || call::<i32>(conn, &self.at, TEXT, "GetNSelections", &())? > 0 && self.selected()? {
            return None;
        }
        let n = i32::try_from(n).ok()?;
        call(conn, &self.at, TEXT, "GetText", &((caret - n).max(0), caret))
    }

    /// One that begins where it ends is none (LibreOffice)
    fn selected(&self) -> Option<bool> {
        let (from, to): (i32, i32) = call(&self.front.conn, &self.at, TEXT, "GetSelection", &0i32)?;
        Some(from != to)
    }
}

/// Asks at once whether a password field has the keyboard, on a thread of its own: the microphone does not wait. False where the app
/// does not say.
pub fn secret(address: Option<&str>) -> impl FnOnce() -> bool + Send + 'static {
    let address = address.map(String::from);
    let asked = std::thread::spawn(move || front(address.as_deref(), Duration::from_secs(1)).is_some_and(|f| f.field(Duration::from_secs(1)).is_some_and(|f| f.kind == Kind::Password)));
    move || asked.join().unwrap_or(false)
}
