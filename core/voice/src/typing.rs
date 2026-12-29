//! What is typed where the person was writing (docs/design/dictation.md,
//! Typing into other apps, Threats): the platform layers (SendInput, the
//! accessibility API, XTest, the RemoteDesktop portal, the virtual keyboard)
//! only act on what `plan` returns, so every rule about what may be typed
//! lives here and is tested once. Text becomes characters and line breaks and
//! nothing else: no key combination, no escape sequence, no invisible
//! direction mark, never a line break in a terminal.
use crate::pipeline::Mode;

/// What a platform layer does, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// type these characters as text
    Text(String),
    /// the Return key, for a line break the speaker asked for
    Return,
}

/// The most characters typed in one go, so a slow app is not flooded and a
/// focus change between chunks can stop the rest.
pub const CHUNK: usize = 200;
/// The most a dictation types at all (a ten-minute dictation is far less).
pub const MOST: usize = 20_000;

/// Characters that never reach an app: controls (except the line break; a
/// tab is a space, for the Tab key completes in a terminal and leaves the
/// field in a form), the escape and delete characters, and invisible marks that
/// change how text reads (bidirectional overrides and isolates, zero-width
/// joiners, the byte order mark, the object replacement character).
fn typeable(c: char) -> bool {
    match c {
        '\n' => true,
        c if c.is_control() => false,
        '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}' | '\u{FFFC}' | '\u{FFF9}'..='\u{FFFB}' => false,
        _ => true,
    }
}

/// Whether a space belongs between two texts typed one after the other: not where the first ends with one or with a line break, and not
/// beside a script that writes none between words or sentences (Chinese, Japanese, Thai, Lao, Khmer, Burmese).
pub fn spaced(before: &str, after: &str) -> bool {
    let none = |c: char| c.is_whitespace() || matches!(c, '\u{e00}'..='\u{eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}' | '\u{2e80}'..='\u{312f}' | '\u{31a0}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{fe30}'..='\u{fe4f}' | '\u{ff00}'..='\u{ffef}' | '\u{20000}'..='\u{3ffff}');
    before.chars().next_back().is_some_and(|c| !none(c)) && after.chars().next().is_some_and(|c| !none(c))
}

/// Whether each character of the text is one that a single press of the backspace key takes away, and no more: no line break, no
/// accent or skin colour that joins the one before, no emoji.
pub fn one_key_each(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c == ' ' || c.is_ascii_graphic() || matches!(c, '\u{a1}'..='\u{2ff}' | '\u{370}'..='\u{482}' | '\u{48a}'..='\u{52f}' | '\u{2010}'..='\u{2027}' | '\u{20a0}'..='\u{20bf}' | '\u{3001}'..='\u{3029}' | '\u{3041}'..='\u{3096}' | '\u{30a0}'..='\u{30ff}' | '\u{4e00}'..='\u{9fff}' | '\u{ac00}'..='\u{d7a3}') && c != '\u{ad}')
}

/// The text on one line: a space for every line break, of whatever kind, and for every tab, and none at its end. What goes anywhere a line break may
/// run what was typed or send it, typed or pasted.
pub fn on_one_line(text: &str) -> String {
    let breaks = |c: char| matches!(c, '\n' | '\r' | '\t' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}');
    text.split(breaks).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Text to type, as actions. In `Code` mode and for terminals no line break
/// is ever typed (a line break there runs what was typed); elsewhere a line
/// break the text carries is a Return.
pub fn plan(text: &str, mode: Mode) -> Vec<Action> {
    let clean: String = text.chars().map(|c| if c == '\t' { ' ' } else { c }).filter(|c| typeable(*c)).take(MOST).collect();
    let clean = clean.replace("\r\n", "\n");
    let mut out = Vec::new();
    let mut line = String::new();
    let flush = |line: &mut String, out: &mut Vec<Action>| {
        let cs: Vec<char> = line.chars().collect();
        for part in cs.chunks(CHUNK) {
            out.push(Action::Text(part.iter().collect()));
        }
        line.clear();
    };
    for c in clean.chars() {
        if c == '\n' {
            flush(&mut line, &mut out);
            if mode == Mode::Code {
                // as heard, on one line: a space where the break was
                out.push(Action::Text(" ".into()));
            } else {
                out.push(Action::Return);
            }
        } else {
            line.push(c);
        }
    }
    flush(&mut line, &mut out);
    // a Code line is typed whole: no stray space at its end
    if mode == Mode::Code {
        if let Some(Action::Text(t)) = out.last_mut() {
            *t = t.trim_end().to_string();
        }
        out.retain(|a| !matches!(a, Action::Text(t) if t.is_empty()));
    }
    out
}

/// Presses the keys one after the other. `still` is asked before each (a long text takes a while): the first no ends it there, with
/// `stopped`.
pub fn while_still<K, E>(keys: impl IntoIterator<Item = K>, still: &dyn Fn() -> bool, stopped: E, mut press: impl FnMut(K) -> Result<(), E>) -> Result<(), E> {
    for k in keys {
        if !still() {
            return Err(stopped);
        }
        press(k)?;
    }
    Ok(())
}

/// How a layer gets the text in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strategy {
    /// key events or the input method's own text entry
    Direct,
    /// the clipboard, marked concealed, pasted, then restored
    Clipboard,
}

/// What a layer can do: `ascii_keys` is a layer that can only press keys of
/// the keyboard's own layout (XTest), `text_entry` one that can enter any
/// text (SendInput's Unicode events, the accessibility API's insert, the
/// virtual keyboard).
pub struct Layer {
    pub ascii_keys: bool,
    pub text_entry: bool,
    pub clipboard: bool,
}

pub fn strategy(layer: &Layer, text: &str) -> Option<Strategy> {
    if layer.text_entry || (layer.ascii_keys && text.is_ascii()) {
        return Some(Strategy::Direct);
    }
    layer.clipboard.then_some(Strategy::Clipboard)
}

/// A clipboard held while a paste happens: what was there is put back after
/// (never left holding the dictated text), and the text is marked so a
/// clipboard manager does not keep it.
pub trait Clipboard {
    fn get(&mut self) -> Option<String>;
    /// Puts `text` there, marked so that no history, cloud or monitor keeps it: the only way anything is put there
    fn set_concealed(&mut self, text: &str);
    fn clear(&mut self);
}

/// Pastes through the clipboard and puts back what was there, whatever `paste` does. What is put back is marked too: whether it
/// was marked before (a password) is not known any more.
pub fn paste_through(clip: &mut dyn Clipboard, text: &str, paste: impl FnOnce() -> bool) -> bool {
    let was = clip.get();
    clip.set_concealed(text);
    let done = paste();
    match was {
        Some(was) => clip.set_concealed(&was),
        None => clip.clear(),
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_space_stands_between_two_texts_where_their_script_has_one() {
        for (a, b, yes) in [("matter.", "Near the fire", true), ("one", "two", true), ("Ja.", "\u{201e}Gut\u{201c}", true), ("\u{c88b}\u{c544}\u{c694}.", "\u{b124}", true), ("matter. ", "Near", false), ("matter.\n", "Near", false),
            ("one", " two", false), ("", "two", false), ("one", "", false), ("\u{4f60}\u{597d}\u{3002}", "\u{518d}\u{89c1}", false), ("OK", "\u{597d}", false), ("\u{597d}\u{ff01}", "OK", false), ("\u{e14}\u{e35}", "\u{e04}\u{e23}", false)] {
            assert_eq!(super::spaced(a, b), yes, "{a:?} {b:?}");
        }
    }

    #[test]
    fn a_lock_in_the_middle_ends_the_typing_at_that_key() {
        let typed = std::cell::Cell::new(0);
        let press = |_| {
            typed.set(typed.get() + 1);
            Ok(())
        };
        assert_eq!(while_still(0..MOST, &|| typed.get() < 7, "locked", press), Err("locked"));
        assert_eq!(typed.get(), 7, "not one key more");
        assert_eq!(while_still(0..3, &|| false, "locked", |_| Ok(())), Err("locked"));
        // a key the system refuses ends it with its own reason
        assert_eq!(while_still(0..9, &|| true, "locked", |k| if k == 2 { Err("refused") } else { Ok(()) }), Err("refused"));
        assert_eq!(while_still(0..9, &|| true, "locked", |_| Ok(())), Ok(()));
    }

    fn texts(a: &[Action]) -> String {
        a.iter().map(|x| match x { Action::Text(t) => t.clone(), Action::Return => "<RET>".into() }).collect()
    }

    #[test]
    fn controls_escapes_and_invisible_marks_never_reach_an_app() {
        let evil = "hello\u{1b}[31m \u{7}world\u{202E}evil\u{200B}\u{FEFF}\u{2066}x\u{7f}";
        assert_eq!(texts(&plan(evil, Mode::Clean)), "hello[31m worldevilx");
        assert_eq!(texts(&plan("tab\there", Mode::Raw)), "tab here", "never the Tab key");
        assert_eq!(texts(&plan("你好, wörld ñ", Mode::Clean)), "你好, wörld ñ");
    }

    #[test]
    fn a_line_break_is_a_return_except_in_code_and_terminals() {
        assert_eq!(plan("a\nb", Mode::Clean), [Action::Text("a".into()), Action::Return, Action::Text("b".into())]);
        assert_eq!(plan("a\r\nb", Mode::Clean), [Action::Text("a".into()), Action::Return, Action::Text("b".into())]);
        let code = plan("ls -la\nrm -rf /\n", Mode::Code);
        assert!(!code.contains(&Action::Return), "{code:?}");
        assert_eq!(texts(&code), "ls -la rm -rf /");
    }

    #[test]
    fn on_one_line_there_is_no_line_break_of_any_kind() {
        assert_eq!(on_one_line("ls -la\nrm x\r\n\n a\u{2028}b\u{85}c\r"), "ls -la rm x a b c");
        assert_eq!(on_one_line("\n"), "");
        assert_eq!(on_one_line("你好"), "你好");
    }

    #[test]
    fn long_text_goes_in_chunks_cut_at_whole_characters_and_is_bounded() {
        let long = "语".repeat(CHUNK * 2 + 5);
        let p = plan(&long, Mode::Clean);
        assert_eq!(p.len(), 3);
        assert!(p.iter().all(|a| matches!(a, Action::Text(t) if t.chars().count() <= CHUNK)));
        assert_eq!(texts(&p), long);
        let huge = "a".repeat(MOST * 2);
        assert_eq!(texts(&plan(&huge, Mode::Raw)).len(), MOST);
        assert!(plan("", Mode::Clean).is_empty());
        assert!(plan("\u{202E}\u{7}", Mode::Clean).is_empty());
    }

    #[test]
    fn the_layer_decides_direct_or_clipboard() {
        let x11 = Layer { ascii_keys: true, text_entry: false, clipboard: true };
        let win = Layer { ascii_keys: false, text_entry: true, clipboard: true };
        let bare = Layer { ascii_keys: true, text_entry: false, clipboard: false };
        assert_eq!(strategy(&x11, "plain"), Some(Strategy::Direct));
        assert_eq!(strategy(&x11, "你好"), Some(Strategy::Clipboard));
        assert_eq!(strategy(&win, "你好"), Some(Strategy::Direct));
        assert_eq!(strategy(&bare, "你好"), None, "nothing is typed that cannot be, rather than the wrong keys");
    }

    #[test]
    fn the_clipboard_is_always_given_back_and_the_text_is_concealed() {
        #[derive(Default)]
        struct Fake { now: Option<String>, concealed: bool, sets: Vec<String> }
        impl Clipboard for Fake {
            fn get(&mut self) -> Option<String> { self.now.clone() }
            fn set_concealed(&mut self, t: &str) { self.now = Some(t.into()); self.concealed = true; self.sets.push(t.into()); }
            fn clear(&mut self) { self.now = None; self.concealed = false; }
        }
        let mut c = Fake { now: Some("my copied link".into()), ..Default::default() };
        let mut seen = None;
        assert!(paste_through(&mut c, "dictated words", || { seen = Some(("dictated words".to_string(), true)); true }));
        assert_eq!(c.now.as_deref(), Some("my copied link"));
        assert!(c.concealed && c.sets == ["dictated words", "my copied link"], "what is put back is kept out of histories too");
        // a paste that fails still gives the clipboard back
        assert!(!paste_through(&mut c, "again", || false));
        assert_eq!(c.now.as_deref(), Some("my copied link"));
        // an empty clipboard is empty again
        let mut e = Fake::default();
        paste_through(&mut e, "x", || true);
        assert_eq!(e.now, None);
    }
}
