//! The languages Qwen3-ASR speaks (the model Dictation recognises with); Whisper has the rest. Here, in the shared runtime,
//! so that the engine and the app's settings agree without one depending on the other.

/// The 30 languages Qwen3-ASR names (and takes by those names), with their codes. Cantonese and the Chinese
/// dialects are written as Chinese and Cantonese by the model.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("zh", "Chinese"), ("en", "English"), ("yue", "Cantonese"), ("ar", "Arabic"), ("de", "German"), ("fr", "French"),
    ("es", "Spanish"), ("pt", "Portuguese"), ("id", "Indonesian"), ("it", "Italian"), ("ko", "Korean"), ("ru", "Russian"),
    ("th", "Thai"), ("vi", "Vietnamese"), ("ja", "Japanese"), ("tr", "Turkish"), ("hi", "Hindi"), ("ms", "Malay"),
    ("nl", "Dutch"), ("sv", "Swedish"), ("da", "Danish"), ("fi", "Finnish"), ("pl", "Polish"), ("cs", "Czech"),
    ("fil", "Filipino"), ("fa", "Persian"), ("el", "Greek"), ("hu", "Hungarian"), ("mk", "Macedonian"), ("ro", "Romanian"),
];

/// The model's name for a language code ("en" gives "English"), if it has the language.
pub fn name_of(code: &str) -> Option<&'static str> {
    let code = code.split(['-', '_']).next().unwrap_or(code).to_ascii_lowercase();
    // tl is the other code for Filipino
    let code = if code == "tl" { "fil".to_string() } else { code };
    LANGUAGES.iter().find(|(c, _)| *c == code).map(|(_, n)| *n)
}

pub fn code_of(name: &str) -> Option<&'static str> {
    LANGUAGES.iter().find(|(_, n)| n.eq_ignore_ascii_case(name.trim())).map(|(c, _)| *c)
}

/// Whether Qwen3-ASR has this language (the code of a pinned language).
pub fn supports(code: &str) -> bool {
    name_of(code).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_code_is_the_models_name_and_back_and_a_language_it_lacks_is_none() {
        assert_eq!(name_of("en"), Some("English"));
        assert_eq!(name_of("en-GB"), Some("English"));
        assert_eq!(name_of("zh_CN"), Some("Chinese"));
        assert_eq!(name_of("tl"), Some("Filipino"));
        assert_eq!(name_of("sw"), None, "Swahili: Whisper's");
        assert_eq!(code_of("English"), Some("en"));
        assert_eq!(code_of(" cantonese "), Some("yue"));
        assert!(!supports("is"));
        assert_eq!(LANGUAGES.len(), 30);
    }
}
