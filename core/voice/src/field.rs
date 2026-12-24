//! What a text field lets Dictation do (docs/design/dictation.md, Android voice input). The
//! input method hands over the field's `inputType` and `imeOptions` (Android's `EditorInfo`),
//! once per field, and this says whether the microphone may be used and whether anything of
//! what is said may be kept in history. The numbers are Android's own constants
//! (`android.text.InputType`, `android.view.inputmethod.EditorInfo`), so the rule is one place
//! and tested here rather than read off a phone.

const MASK_CLASS: u32 = 0x0000_000f;
const MASK_VARIATION: u32 = 0x0000_0ff0;
const CLASS_TEXT: u32 = 0x1;
const CLASS_NUMBER: u32 = 0x2;
const TEXT_PASSWORD: u32 = 0x80;
const TEXT_VISIBLE_PASSWORD: u32 = 0x90;
const TEXT_WEB_PASSWORD: u32 = 0xe0;
const NUMBER_PASSWORD: u32 = 0x10;
/// `EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING`: the app asks that nothing be learned from this field
const NO_PERSONALIZED_LEARNING: u32 = 0x0100_0000;

/// What the field allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    /// the microphone button works
    pub microphone: bool,
    /// a dictation into this field may be kept in history (when the account keeps any)
    pub keep_history: bool,
}

/// Whether the field holds a password, in any of Android's ways of saying so.
pub fn is_password(input_type: u32) -> bool {
    let variation = input_type & MASK_VARIATION;
    match input_type & MASK_CLASS {
        CLASS_TEXT => matches!(variation, TEXT_PASSWORD | TEXT_VISIBLE_PASSWORD | TEXT_WEB_PASSWORD),
        CLASS_NUMBER => variation == NUMBER_PASSWORD,
        _ => false,
    }
}

/// The rules for one field. A field that takes no input at all (`TYPE_NULL`) gets no microphone either.
pub fn of(input_type: u32, ime_options: u32) -> Field {
    if input_type & MASK_CLASS == 0 || is_password(input_type) {
        return Field { microphone: false, keep_history: false };
    }
    Field { microphone: true, keep_history: ime_options & NO_PERSONALIZED_LEARNING == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: u32 = 0x1;
    const TEXT_EMAIL: u32 = 0x1 | 0x20;
    const NUMBER: u32 = 0x2;

    #[test]
    fn every_kind_of_password_field_has_no_microphone_and_keeps_nothing() {
        for t in [TEXT | 0x80, TEXT | 0x90, TEXT | 0xe0, NUMBER | 0x10] {
            assert!(is_password(t), "{t:#x}");
            assert_eq!(of(t, 0), Field { microphone: false, keep_history: false }, "{t:#x}");
        }
        // other flag bits beside the variation do not hide it (capitalisation, multi-line, no-suggestions)
        assert!(is_password(TEXT | 0x80 | 0x1000 | 0x2000 | 0x80000));
    }

    #[test]
    fn an_ordinary_field_may_be_dictated_into_and_kept() {
        assert_eq!(of(TEXT, 0), Field { microphone: true, keep_history: true });
        assert_eq!(of(TEXT_EMAIL, 0), Field { microphone: true, keep_history: true });
        assert_eq!(of(NUMBER, 0), Field { microphone: true, keep_history: true });
        assert!(!is_password(TEXT_EMAIL), "an email address field is not a password field");
        assert!(!is_password(NUMBER | 0x2000), "a decimal number is not a password");
    }

    #[test]
    fn a_field_that_asks_for_no_personalised_learning_is_dictated_into_but_nothing_is_kept() {
        assert_eq!(of(TEXT, 0x0100_0000), Field { microphone: true, keep_history: false });
        assert_eq!(of(TEXT, 0x0100_0006), Field { microphone: true, keep_history: false }, "beside the action flags");
    }

    #[test]
    fn a_field_that_takes_no_input_gets_no_microphone() {
        assert_eq!(of(0, 0), Field { microphone: false, keep_history: false });
    }
}
