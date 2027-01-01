//! Which language a written text is in, as well as its letters and its
//! commonest words tell: to be shown and corrected, never to decide alone
use crate::tongues::{Tongue, TONGUES};

/// The commonest short words of each, those its neighbours share left out
/// where others tell it. The last ones are not translated from: a text in them
/// is told apart from those that are, and then is none of these
const WORDS: &[(&str, &str)] = &[
    ("en", "the and is you are with have this what that not for was my your where please hello thanks from they would of to it we will be at"),
    ("id", "yang dan di untuk dengan tidak ini itu adalah dari akan saya anda bisa kami sudah karena pada apa juga ada tidak oleh bahwa"),
    ("ms", "yang dan di untuk dengan tidak ini itu ialah dari akan saya awak boleh kami sudah kerana pada apa juga ada anda oleh bahawa ke"),
    ("cs", "je se na že jsem jste není to jak ale jsou když nebo pro bylo také si už tak v k s z do za by ve kde prosím děkuji"),
    ("es", "el la los las que de y en es un una por con no para está dónde qué cómo del se lo muy gracias pero más su al este hoy si"),
    ("fr", "le la les des est et un une je vous nous dans pour que qui ne pas sur avec où ce cette merci du au il elle sont être"),
    ("nl", "de het een en van is dat niet ik je wij zijn op te met voor waar naar hij maar ook aan er deze dit bedankt om bij uit"),
    ("pt", "o a os as que de e em é um uma por com não para está onde do da no na se você muito obrigado mais mas são ao seu"),
    ("vi", "và là của có không được cho này tôi bạn với một các những đã người trong khi ở đâu cảm ơn xin chúng"),
    ("tr", "ve bir bu için ile de da ne mi çok var değil ben sen nerede gibi daha olarak lütfen teşekkürler ama o bana kadar sonra"),
    ("de", "der die das und ist nicht ich sie wir mit für ein eine zu den von auf im wo bitte danke dem es auch dass"),
    ("it", "il lo la gli di che e è un una per con non sono dove questo come del della grazie ma più i si ci"),
    ("pl", "i w nie na się jest to z że do jak ale czy dla są gdzie proszę dziękuję od po przez"),
    ("sv", "och att det är en ett i på som för inte jag du vi med av den till var tack har om"),
    ("ro", "și este nu în la un o de cu pe că sunt pentru unde mulțumesc din care mai"),
];

/// Letters that tell one of them by themselves
const LETTERS: &[(&str, &str)] = &[("cs", "ěřů"), ("es", "ñ¿¡"), ("pt", "ãõ"), ("vi", "ăđơưạảấầẩẫậắằẳẵặẹẻẽếềểễệỉịọỏốồổỗộớờởỡợụủứừửữựỳỵỷỹ"), ("tr", "ğışİ"), ("fr", "œêûù"), ("de", "ßäü"), ("pl", "łżźćńśąę"), ("sv", "åä"), ("ro", "țăș"), ("it", "ìò")];

/// None: it is none of `TONGUES`, or too short to tell
pub fn guess(s: &str) -> Option<&'static Tongue> {
    let (mut kana, mut hangul, mut han, mut arabic, mut cyrillic, mut latin) = (0, 0, 0, 0, 0, 0);
    for c in s.chars() {
        match c as u32 {
            0x3041..=0x30FF => kana += 1,
            0xAC00..=0xD7A3 | 0x1100..=0x11FF => hangul += 1,
            _ if crate::text::is_han(c) => han += 1,
            0x0600..=0x06FF => arabic += 1,
            0x0400..=0x04FF => cyrillic += 1,
            _ if c.is_alphabetic() && (c as u32) < 0x1F00 => latin += 1,
            _ => {}
        }
    }
    let has = |letters: &str| s.chars().any(|c| letters.contains(c));
    // a character says as much as a few letters do
    let all = [(kana + hangul + han) * 3, arabic, cyrillic, latin];
    let most = all.iter().enumerate().max_by_key(|(_, n)| **n).filter(|(_, n)| **n > 0)?.0;
    let code = match most {
        0 if hangul >= kana.max(han) => "ko",
        // Japanese has them among its Chinese characters
        0 if kana * 10 > han => "ja",
        0 => "zh",
        // Persian's and Urdu's own
        1 if has("پچژگکیٹڈےں") => return None,
        1 => "ar",
        2 if has("іїєґІЇЄҐ") => "uk",
        // Bulgarian and Serbian have neither
        2 if has("ыэёЫЭЁ") || words(s).any(|w| ["что", "это", "как", "где", "спасибо", "привет", "пожалуйста", "и", "не"].contains(&w.as_str())) => "ru",
        2 => return None,
        _ => return by_words(s),
    };
    Tongue::of(code)
}

fn words(s: &str) -> impl Iterator<Item = String> + '_ {
    s.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).map(str::to_lowercase)
}

fn by_words(s: &str) -> Option<&'static Tongue> {
    let said: Vec<String> = words(s).collect();
    let score = |code: &str, list: &str| {
        let known = said.iter().filter(|w| list.split(' ').any(|l| l == w.as_str())).count() * 2;
        let letters = LETTERS.iter().find(|(c, _)| *c == code).map_or(0, |(_, l)| s.chars().filter(|c| l.contains(*c)).count());
        known + letters * 3
    };
    let mut all: Vec<(usize, &str)> = WORDS.iter().map(|(code, list)| (score(code, list), *code)).collect();
    all.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    let [(best, code), (second, near), ..] = all[..] else { return None };
    // Indonesian and Malay are told apart by a few words alone: the commoner one
    let sure = best > second || [code, near].iter().all(|c| ["id", "ms"].contains(c));
    (best > 0 && sure && best * 6 >= said.len()).then(|| TONGUES.iter().find(|t| t.code == code)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_of_a_sentence_is_found() {
        for (code, s) in [
            ("en", "Your order is on its way and will be there tomorrow."),
            ("zh", "您的订单正在路上，明天送到。"),
            ("id", "Pesanan Anda sedang dalam perjalanan dan akan tiba besok karena cuaca."),
            ("ms", "Pesanan anda dalam perjalanan dan akan tiba esok kerana cuaca."),
            ("cs", "Vaše objednávka je na cestě a dorazí zítra, když bude hezky."),
            ("es", "Su pedido está en camino y llega mañana por la tarde."),
            ("fr", "Votre commande est en route et vous arrivera demain."),
            ("nl", "Je bestelling is onderweg en komt morgen aan bij het huis."),
            ("pt", "O seu pedido está a caminho e chega amanhã, não se preocupe."),
            ("vi", "Đơn hàng của bạn đang trên đường và sẽ đến vào ngày mai."),
            ("tr", "Siparişiniz yolda ve yarın size ulaşacak, lütfen bekleyin."),
            ("ru", "Ваш заказ уже в пути и прибудет завтра, это точно."),
            ("uk", "Ваше замовлення вже в дорозі і прибуде завтра."),
            ("ar", "طلبك في الطريق وسيصل غدا."),
            ("ko", "주문하신 상품이 배송 중이며 내일 도착합니다."),
            ("ja", "ご注文の品は配送中で、明日届きます。"),
        ] {
            assert_eq!(guess(s).map(|t| t.code), Some(code), "{s}");
        }
    }

    #[test]
    fn what_cannot_be_told_is_not() {
        for s in ["", "42 %", "Commonty", "Ihre Bestellung ist unterwegs und kommt morgen mit der Post.", "Il vostro ordine è in viaggio e arriva domani con il corriere.", "سفارش شما در راه است و فردا می‌رسد گل"] {
            assert_eq!(guess(s), None, "{s}");
        }
    }
}
