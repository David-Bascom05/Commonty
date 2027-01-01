//! The languages a written text can be translated into. The translator's model
//! lists more: here are those whose translations were measured and are good
//! enough (docs/design/translator-app.md, Languages for typed text)

use crate::{text, Lang};

#[derive(Debug, PartialEq, Eq)]
pub struct Tongue {
    /// as a page's `lang` has it
    pub code: &'static str,
    /// in itself
    pub name: &'static str,
    /// in English, as the model is asked for it
    pub english: &'static str,
    /// written with spaces between sentences
    pub spaced: bool,
}

const fn tongue(code: &'static str, name: &'static str, english: &'static str, spaced: bool) -> Tongue {
    Tongue { code, name, english, spaced }
}

const EN: Tongue = tongue("en", "English", "English", true);
const ZH: Tongue = tongue("zh", "中文", "Chinese", false);

/// By their names, English and Mandarin first: a talk has those too
pub static TONGUES: &[Tongue] = &[
    EN,
    ZH,
    tongue("id", "Bahasa Indonesia", "Indonesian", true),
    tongue("ms", "Bahasa Melayu", "Malay", true),
    tongue("cs", "Čeština", "Czech", true),
    tongue("es", "Español", "Spanish", true),
    tongue("fr", "Français", "French", true),
    tongue("nl", "Nederlands", "Dutch", true),
    tongue("pt", "Português", "Portuguese", true),
    tongue("vi", "Tiếng Việt", "Vietnamese", true),
    tongue("tr", "Türkçe", "Turkish", true),
    tongue("ru", "Русский", "Russian", true),
    tongue("uk", "Українська", "Ukrainian", true),
    tongue("ar", "العربية", "Arabic", true),
    tongue("ko", "한국어", "Korean", true),
    tongue("ja", "日本語", "Japanese", false),
];

/// Words that English has and its neighbours do not write so
const ENGLISH: [&str; 24] = [
    "the", "and", "you", "are", "with", "have", "this", "what", "that", "my", "your", "where", "please", "hello", "thanks", "from", "they", "would", "could", "how", "when", "it's", "don't", "there",
];

impl Tongue {
    pub fn of(code: &str) -> Option<&'static Tongue> {
        TONGUES.iter().find(|t| t.code == code)
    }

    /// Whether `s` is surely written in it already. Only told for the two
    /// languages of a talk
    pub fn has(&self, s: &str) -> bool {
        match self.code {
            // (kana and hangul: Japanese and Korean have Chinese characters too)
            "zh" => text::detect(s) == Lang::Zh && !s.chars().any(|c| matches!(c, '\u{3041}'..='\u{30FF}' | '\u{AC00}'..='\u{D7A3}')),
            "en" => {
                let words: Vec<String> = s.split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’').filter(|w| !w.is_empty()).map(|w| w.to_lowercase().replace('’', "'")).collect();
                let known = words.iter().filter(|w| ENGLISH.contains(&w.as_str())).count();
                text::detect(s) == Lang::En && known > 0 && known * 12 >= words.len()
            }
            _ => false,
        }
    }

    /// What the model is asked, in its model card's words: before the text
    pub fn request(&self) -> String {
        match self.code {
            // as in a talk, whose translations were measured so
            "en" => ask(Lang::En).into(),
            "zh" => ask(Lang::Zh).into(),
            _ => format!("Translate the following text into {}. Note that you should only output the translated result without any additional explanation:\n\n", self.english),
        }
    }
}

impl Tongue {
    /// `request`, where the person said that the text is in `from`
    pub fn request_from(&self, from: &Tongue) -> String {
        format!("Translate the following text from {} into {}. Note that you should only output the translated result without any additional explanation:\n\n", from.english, self.english)
    }
}

/// The request of a talk's lines
pub(crate) fn ask(to: Lang) -> &'static str {
    match to {
        Lang::En => "将以下文本翻译为英语，注意只需要输出翻译后的结果，不要额外解释：\n\n",
        Lang::Zh => "将以下文本翻译为中文，注意只需要输出翻译后的结果，不要额外解释：\n\n",
    }
}

impl From<Lang> for &'static Tongue {
    fn from(lang: Lang) -> Self {
        match lang {
            Lang::En => &EN,
            Lang::Zh => &ZH,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_already_in_the_language_is_told() {
        let (en, zh): (&Tongue, &Tongue) = (Lang::En.into(), Lang::Zh.into());
        for s in ["Where is the station?", "Thank you", "It’s my first day here, and I like it."] {
            assert!(en.has(s) && !zh.has(s), "{s}");
        }
        for s in ["¿Dónde está la estación?", "Wo ist der Bahnhof?", "Dove si trova la stazione?", "Waar is het station van de stad?", "Où est la gare ?", "Где вокзал?", "駅はどこですか"] {
            assert!(!en.has(s) && !zh.has(s), "{s}");
        }
        assert!(zh.has("车站在哪儿？") && !en.has("车站在哪儿？"));
    }

    #[test]
    fn every_language_is_there_once_and_is_asked_for_by_name() {
        for (i, t) in TONGUES.iter().enumerate() {
            assert!(TONGUES[..i].iter().all(|o| o.code != t.code && o.name != t.name));
            assert_eq!(Tongue::of(t.code), Some(t));
            assert!(t.request().ends_with(":\n\n") || t.request().ends_with("：\n\n"));
        }
        assert_eq!(Tongue::of("xx"), None);
    }
}
