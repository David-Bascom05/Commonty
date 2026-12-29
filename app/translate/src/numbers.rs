//! Numbers, times of day, weekdays, "at most" and "at least": what was said must
//! have the same as its translation (`careful`). In digits or in words, by
//! fixed rules, without a model
use crate::careful::{fits_in, plain, Doubt};
use commonty_translate::Tongue;

/// One language's words. Patterns are as in `careful`: `?` is right where the
/// other text has it, but not looked for by itself; `~`: so is the whole number
/// it ends
struct Count {
    code: &'static str,
    /// the first that fits a word counts. From 100 on they multiply what stands
    /// before; `TENS` and `TEEN` are parts of a number too
    numbers: &'static [(i64, &'static str)],
    /// between the parts of one number
    and: &'static str,
    half: &'static str,
    quarter: &'static str,
    /// "ten TO eight"
    to: &'static str,
    /// "four TIMES"
    times: &'static str,
    /// "at most", "at least", and "more than", "less than", which are these
    /// with a "not"
    most: &'static str,
    least: &'static str,
    more: &'static str,
    less: &'static str,
    /// Monday first
    days: [&'static str; 7],
}

/// "two TENS" is twenty, as in Vietnamese, and "two TEEN" twelve, as in Malay
const TENS: i64 = -10;
const TEEN: i64 = -11;

const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

static COUNTS: [Count; 16] = [
    Count {
        code: "en",
        numbers: &[
            (2, "two|twice|~second|~seconds|?couple|?both|?pair"), (3, "three|thrice|~third|~thirds"), (4, "four|~fourth"), (5, "five|~fifth"), (6, "six|~sixth"), (7, "seven|~seventh"),
            (8, "eight|~eighth"), (9, "nine|~ninth"), (10, "ten|~tenth"), (11, "eleven|~eleventh"), (12, "twelve|dozen|~twelfth"), (13, "thirteen|~thirteenth"), (14, "fourteen|?fortnight|~fourteenth"), (15, "fifteen|~fifteenth"), (16, "sixteen|~sixteenth"),
            (17, "seventeen|~seventeenth"), (18, "eighteen|~eighteenth"), (19, "nineteen|~nineteenth"), (20, "twenty|~twentieth"), (30, "thirty|~thirtieth"), (40, "forty|fourty"), (50, "fifty"), (60, "sixty"), (70, "seventy"), (80, "eighty"),
            (90, "ninety"), (100, "hundred|?hundreds"), (1000, "thousand|?thousands"), (1_000_000, "million|?millions"), (1_000_000_000, "billion|?billions"), (1, "one|?once|~first|?a|?an"),
        ],
        and: "and",
        half: "half",
        quarter: "quarter|quarters",
        to: "to",
        times: "times|time",
        most: "at most|up to|maximum|max|at the most|as many as|as much as|?within|?until|?till|?by",
        least: "at least|minimum|?or more|?and up|?or older|?over|?from",
        more: "more than|longer than|heavier than|later than|higher than|exceed*|?over|?above",
        less: "less than|fewer than|shorter than|earlier than|?under|?below",
        days: ["monday*", "tuesday*", "wednesday*", "thursday*", "friday*", "saturday*", "sunday*"],
    },
    Count {
        code: "zh",
        numbers: &[],
        and: "",
        half: "半",
        quarter: "刻|四分之一",
        to: "差",
        times: "次|回|遍",
        most: "最多|至多|不超过|不要超过|不能超过|不得超过|别超过|切勿超过|勿超过|不可超过|绝不超过|不多于|多达|不应超过|不会超过|?以内|?之内|?不到|?最大|?最高|?上限|?到|?不得",
        least: "至少|最少|起码|不少于|不低于|?以上|?最低",
        more: "超过|多于|大于",
        less: "少于|低于|小于",
        days: ["星期一|周一|礼拜一", "星期二|周二|礼拜二", "星期三|周三|礼拜三", "星期四|周四|礼拜四", "星期五|周五|礼拜五", "星期六|周六|礼拜六", "星期日|星期天|周日|周天|礼拜天|礼拜日"],
    },
    Count {
        code: "id",
        numbers: &[
            (2, "dua|?kedua"), (3, "tiga|?ketiga"), (4, "empat|?keempat"), (5, "lima|?kelima"), (6, "enam|?keenam"), (7, "tujuh|?ketujuh"), (8, "delapan|?kedelapan"), (9, "sembilan|?kesembilan"),
            (10, "sepuluh|?kesepuluh"), (11, "sebelas"), (12, "?selusin"), (TENS, "puluh"), (TEEN, "belas"), (100, "seratus|ratus"), (1000, "seribu|ribu"), (1_000_000, "juta|sejuta"), (1_000_000_000, "miliar|semiliar"), (1, "satu|?pertama"),
        ],
        and: "",
        half: "setengah|separuh|separo",
        quarter: "seperempat",
        to: "kurang",
        times: "kali",
        most: "paling banyak|maksimal|maksimum*|paling lama|paling lambat|sebanyak banyaknya|?sebanyak|?sampai|?hingga|?dalam",
        least: "paling tidak|setidaknya|minimal|sekurang kurangnya|sedikitnya|minimum|paling sedikit",
        more: "lebih dari|lebih daripada|melebihi|lebih lama|lebih berat",
        less: "kurang dari|kurang daripada",
        days: ["senin", "selasa", "rabu", "kamis", "jumat|jum at", "sabtu", "hari minggu|?minggu"],
    },
    Count {
        code: "ms",
        numbers: &[
            (2, "dua|?kedua"), (3, "tiga|?ketiga"), (4, "empat|?keempat"), (5, "lima|?kelima"), (6, "enam|?keenam"), (7, "tujuh|?ketujuh"), (8, "lapan|delapan|?kelapan"), (9, "sembilan|?kesembilan"),
            (10, "sepuluh|?kesepuluh"), (11, "sebelas"), (12, "?sedozen"), (TENS, "puluh"), (TEEN, "belas"), (100, "seratus|ratus"), (1000, "seribu|ribu"), (1_000_000, "juta|sejuta"), (1_000_000_000, "bilion|sebilion"), (1, "satu|?pertama"),
        ],
        and: "",
        half: "setengah|separuh",
        quarter: "suku",
        to: "kurang",
        times: "kali",
        most: "paling banyak|maksimum*|maksimal|paling lama|selebih lebihnya|?sehingga|?hingga|?sampai|?dalam",
        least: "sekurang kurangnya|paling tidak|setidaknya|minimum|minimal|paling sedikit|sekurangnya",
        more: "lebih dari|lebih daripada|melebihi|lebih lama|lebih berat",
        less: "kurang dari|kurang daripada",
        days: ["isnin", "selasa", "rabu", "khamis", "jumaat", "sabtu", "ahad|hari minggu|?minggu"],
    },
    Count {
        code: "cs",
        numbers: &[
            (2, "dva|dvě|dvou|dvěma|dvakrát|oba|obě|?druh*"), (3, "tři|tří|třem|třech|třemi|třikrát|?třet*"), (4, "čtyři|čtyř|čtyřem|čtyřech|čtyřmi|čtyřikrát|?čtvrt*"), (5, "pět|pěti|pětkrát|?pát*"), (6, "šest|šesti|šestkrát|?šest*"),
            (7, "sedm|sedmi|?sedm*"), (8, "osm|osmi|?osm*"), (9, "devět|devíti|?devát*"), (10, "deset|deseti|?desát*"), (11, "jedenáct*"), (12, "dvanáct*|tucet*"), (13, "třináct*"), (14, "čtrnáct*"), (15, "patnáct*"),
            (16, "šestnáct*"), (17, "sedmnáct*"), (18, "osmnáct*"), (19, "devatenáct*"), (20, "dvacet*|?dvacát*"), (30, "třicet*|?třicát*"), (40, "čtyřicet*"), (50, "padesát*"), (60, "šedesát*"), (70, "sedmdesát*"),
            (80, "osmdesát*"), (90, "devadesát*"), (100, "sto|sta|stě|set|stům|stoprocent*"), (1000, "tisíc*"), (1_000_000, "milion*"), (1_000_000_000, "miliard*"), (1, "jeden|jedna|jedno|jednu|?jednou|?první*"),
        ],
        and: "a",
        half: "půl|půlhodin*|polovin*|?půl*|?pol*",
        quarter: "čtvrt|čtvrthodin*|čtvrtin*|?tři čtvrtě",
        to: "za",
        times: "krát|?krát",
        most: "nejvýše|nejvíce|maximálně|maximum|nanejvýš|maximální|nejvýš|?až|?do|?během",
        least: "nejméně|alespoň|aspoň|minimálně|minimum|přinejmenším|minimální",
        more: "více než|déle než|těžší*|překroč*|překrač*|delší*|?přes|?nad|?více|?déle|?dýle",
        less: "méně než|kratší*|?pod",
        days: ["ponděl*", "úter*", "střed|středa|středu|středy|středě", "čtvrtek|čtvrtka|čtvrtku|čtvrtky", "pátek|pátku|pátky|páteční*", "sobot*", "neděl*"],
    },
    Count {
        code: "es",
        numbers: &[
            (2, "dos|?ambos|?ambas|?segund*|?par"), (3, "tres|?tercer*"), (4, "cuatro|?cuarto|?cuarta"), (5, "cinco|?quint*"), (6, "seis|?sexto|?sexta"), (7, "siete|?séptim*"), (8, "ocho|?octav*"), (9, "nueve|?noven*"), (10, "diez|?décim*"),
            (11, "once"), (12, "doce|docena"), (13, "trece"), (14, "catorce"), (15, "quince"), (16, "dieciséis|dieciseis"), (17, "diecisiete"), (18, "dieciocho"), (19, "diecinueve"), (20, "veinte"), (21, "veintiuno|veintiún|veintiuna"),
            (22, "veintidós"), (23, "veintitrés"), (24, "veinticuatro"), (25, "veinticinco"), (26, "veintiséis"), (27, "veintisiete"), (28, "veintiocho"), (29, "veintinueve"), (30, "treinta"), (40, "cuarenta"), (50, "cincuenta"), (60, "sesenta"),
            (70, "setenta"), (80, "ochenta"), (90, "noventa"), (100, "cien|ciento|cientos"), (200, "doscient*"), (300, "trescient*"), (400, "cuatrocient*"), (500, "quinient*"), (600, "seiscient*"), (700, "setecient*"),
            (800, "ochocient*"), (900, "novecient*"), (1000, "mil"), (1_000_000, "millón|millones"), (1, "uno|?un|?una|?primer*"),
        ],
        and: "y",
        half: "medio|media|mitad|medias",
        quarter: "cuarto|cuartos",
        to: "menos|para",
        times: "veces|vez",
        most: "como máximo|como mucho|máximo|máxima|a lo sumo|?hasta|?en|?dentro",
        least: "al menos|por lo menos|mínimo|como mínimo|mínima",
        more: "más de|más que|super*|exced*|sobrepas*|?más",
        less: "menos de|inferior*",
        days: ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado*", "domingo*"],
    },
    Count {
        code: "fr",
        numbers: &[
            (2, "deux|?deuxième|?second*"), (3, "trois|?troisième"), (4, "quatre|?quatrième"), (5, "cinq|?cinquième"), (6, "six|?sixième"), (7, "sept|?septième"), (8, "huit|?huitième"), (9, "neuf|?neuvième"), (10, "dix|?dixième|?dizaine"),
            (11, "onze"), (12, "douze|douzaine"), (13, "treize"), (14, "quatorze"), (15, "quinze|?quinzaine"), (16, "seize"), (20, "vingt|vingts|?vingtaine"), (30, "trente|?trentaine"), (40, "quarante"), (50, "cinquante"), (60, "soixante"),
            (100, "cent|cents|?centaine*"), (1000, "mille|?millier*"), (1_000_000, "million*"), (1_000_000_000, "milliard*"), (1, "un|une|?première|?premier"),
        ],
        and: "et",
        half: "demi|demie|moitié",
        quarter: "quart|quarts",
        to: "moins",
        times: "fois",
        most: "au plus|maximum|maximal*|au maximum|tout au plus|?jusqu|?en",
        least: "au moins|minimum|minimal*|au minimum",
        more: "plus de|plus que|dépass*|excéd*|supérieur*|?plus",
        less: "moins de|inférieur*",
        days: ["lundi*", "mardi*", "mercredi*", "jeudi*", "vendredi*", "samedi*", "dimanche*"],
    },
    Count {
        code: "nl",
        numbers: &[
            (2, "twee|tweemaal|?beide|?tweede"), (3, "drie|driemaal|?derde"), (4, "vier|viermaal|?vierde"), (5, "vijf|?vijfde"), (6, "zes|?zesde"), (7, "zeven|?zevende"), (8, "acht|?achtste"), (9, "negen|?negende"), (10, "tien|?tiende"),
            (11, "elf"), (12, "twaalf|dozijn"), (13, "dertien"), (14, "veertien"), (15, "vijftien"), (16, "zestien"), (17, "zeventien"), (18, "achttien"), (19, "negentien"), (20, "twintig"), (30, "dertig"), (40, "veertig"),
            (50, "vijftig"), (60, "zestig"), (70, "zeventig"), (80, "tachtig"), (90, "negentig"), (100, "honderd|?honderden"), (1000, "duizend|?duizenden"), (1_000_000, "miljoen|miljoenen"), (1_000_000_000, "miljard"), (1, "?een|één|?eerste|?eenmaal"),
        ],
        and: "en|ën",
        half: "half|halve|halfuur|helft",
        quarter: "kwart|kwartier",
        to: "voor",
        times: "keer|maal|keren|malen",
        most: "hoogstens|maximaal|maximum|maximale|ten hoogste|op zijn hoogst|?tot|?uiterlijk|?binnen",
        least: "minstens|minimaal|tenminste|ten minste|minimum|minimale|op zijn minst",
        more: "meer dan|langer dan|zwaarder dan|overschrijd*|?over|?boven|?meer|?langer|?zwaarder",
        less: "minder dan|korter dan|?onder",
        days: ["maandag*", "dinsdag*", "woensdag*", "donderdag*", "vrijdag*", "zaterdag*", "zondag*"],
    },
    Count {
        code: "pt",
        numbers: &[
            (2, "dois|duas|?ambos|?ambas|?segundo|?segunda|?segundos"), (3, "três|?terceir*"), (4, "quatro|?quarto|?quarta"), (5, "cinco|?quinto|?quinta"), (6, "seis|?sexto|?sexta"), (7, "sete|?sétim*"), (8, "oito|?oitav*"), (9, "nove|?nono|?nona"), (10, "dez|?décim*"),
            (11, "onze"), (12, "doze|dúzia"), (13, "treze"), (14, "quatorze|catorze"), (15, "quinze"), (16, "dezesseis|dezasseis"), (17, "dezessete|dezassete"), (18, "dezoito"), (19, "dezenove|dezanove"), (20, "vinte"), (30, "trinta"),
            (40, "quarenta"), (50, "cinquenta"), (60, "sessenta"), (70, "setenta"), (80, "oitenta"), (90, "noventa"), (100, "cem|cento"), (200, "duzent*"), (300, "trezent*"), (400, "quatrocent*"), (500, "quinhent*"),
            (600, "seiscent*"), (700, "setecent*"), (800, "oitocent*"), (900, "novecent*"), (1000, "mil"), (1_000_000, "milhão|milhões"), (1_000_000_000, "bilhão|bilhões"), (1, "?um|?uma|?primeir*"),
        ],
        and: "e",
        half: "meio|meia|metade",
        quarter: "quarto|quartos",
        to: "para|menos",
        times: "vezes|vez",
        most: "no máximo|máximo|máxima|?até|?em|?dentro",
        least: "pelo menos|no mínimo|mínimo|ao menos|mínima",
        more: "mais de|mais do que|mais que|exced*|ultrapass*|superior*|?mais",
        less: "menos de|menos do que|inferior*",
        days: ["segunda feira|segundas feiras|?segunda|?segundas", "terça*", "quarta feira|quartas feiras|?quarta", "quinta feira|quintas feiras|?quinta", "sexta feira|sextas feiras|?sexta", "sábado*", "domingo*"],
    },
    Count {
        code: "vi",
        numbers: &[
            (2, "hai|?đôi|?nhì"), (3, "?ba"), (4, "bốn|?tư"), (5, "?năm|?lăm"), (6, "sáu"), (7, "bảy"), (8, "tám"), (9, "?chín"), (10, "mười"), (12, "?tá"), (TENS, "mươi"), (100, "trăm"), (1000, "nghìn|ngàn"),
            (1_000_000, "triệu"), (1_000_000_000, "tỷ|tỉ"), (1, "?một|?mốt|?nhất"),
        ],
        and: "linh|lẻ",
        half: "nửa|rưỡi",
        quarter: "phần tư|một khắc",
        to: "kém",
        times: "lần",
        most: "tối đa|nhiều nhất|không quá|đừng quá|lên đến|lên tới|?tới|?đến|?trong",
        least: "ít nhất|tối thiểu|?trở lên",
        more: "vượt quá|?hơn|?quá|?trên",
        less: "ít hơn|?dưới",
        days: ["thứ hai", "thứ ba", "thứ tư", "thứ năm", "thứ sáu", "thứ bảy", "chủ nhật"],
    },
    Count {
        code: "tr",
        numbers: &[
            (2, "iki|ikisi|ikiye|ikide|ikiden|~ikinci|?çift"), (3, "üç|üçü|üçe|üçte|üçten|~üçüncü"), (4, "dört|dördü|dörde|dörtte|dörtten|~dördüncü"), (5, "beş|beşi|beşe|beşte|beşten|~beşinci"), (6, "altıya|altıda|altıdan|?altı|~altıncı"),
            (7, "yediye|yedide|yediden|?yedi|~yedinci"), (8, "sekiz|sekizi|sekize|sekizde|sekizden|~sekizinci"), (9, "dokuz|dokuzu|dokuza|dokuzda|dokuzdan|~dokuzuncu"), (10, "on|?onu|onda|ondan|?ona|~onuncu"), (12, "düzine"), (20, "yirmi*"),
            (30, "otuz*"), (40, "kırk|kırkı|kırka"), (50, "elli|elliyi|elliye"), (60, "altmış*"), (70, "yetmiş*"), (80, "seksen*"), (90, "doksan*"), (100, "?yüz|?yüze|?yüzü"), (1000, "bin|?bini|?bine"), (1_000_000, "milyon*"),
            (1_000_000_000, "milyar*"), (1, "?bir|?biri|~birinci|?ilk"),
        ],
        and: "",
        half: "yarım|buçuk*|yarı|yarısı*|yarıda|yarımda",
        quarter: "çeyrek|çeyreği|çeyreğe|çeyrekte",
        to: "var|kala",
        times: "kez|kere|defa",
        most: "en fazla|en çok|maksimum|azami|?kadar|?içinde",
        least: "en az|asgari|minimum|en azından|?veya daha fazla",
        more: "fazla*|daha uzun|daha ağır|aşma*|aşan|aşkın|?üzeri*",
        less: "altında|?az",
        days: ["pazartesi*", "salı|salıya|salıdan|salıları|salının", "çarşamba*", "perşembe*", "cuma|cumaya|cumaları|cumadan", "cumartesi*", "pazar|pazara|pazarları|pazardan"],
    },
    Count {
        code: "ru",
        numbers: &[
            (2, "два|две|двух|двум|двумя|двое|двоих|дважды|?оба|?обе|?втор*|?пара|?пару"), (3, "три|трех|трёх|трем|трём|тремя|трое|троих|трижды|?трет*"), (4, "четыре|четырех|четырёх|четырем|четырём|четырьмя|четверо|четверых|?четверт*"), (5, "пять|пяти|пятью|пятеро|пятерых|?пятый|?пятая|?пятой|?пятого|?пятом|?пятую"),
            (6, "шесть|шести|шестью|шестеро|шестерых|?шест*"), (7, "семь|семи|семью|семеро|семерых|?седьм*"), (8, "восемь|восьми|восемью|?восьм*"), (9, "девять|девяти|девятью|?девят*"), (10, "десять|десяти|десятью|?десят*"), (11, "одиннадцат*"),
            (12, "двенадцат*|дюжин*"), (13, "тринадцат*"), (14, "четырнадцат*"), (15, "пятнадцат*"), (16, "шестнадцат*"), (17, "семнадцат*"), (18, "восемнадцат*"), (19, "девятнадцат*"), (20, "двадцат*"), (30, "тридцат*"),
            (40, "сорок|сорока"), (50, "пятьдесят|пятидесяти"), (60, "шестьдесят|шестидесяти"), (70, "семьдесят|семидесяти"), (80, "восемьдесят|восьмидесяти"), (90, "девяносто|девяноста"), (200, "двести|двухсот"), (300, "триста|трехсот|трёхсот"),
            (400, "четыреста|четырехсот"), (500, "пятьсот|пятисот"), (600, "шестьсот|шестисот"), (700, "семьсот|семисот"), (800, "восемьсот|восьмисот"), (900, "девятьсот|девятисот"), (100, "сто|ста|сотни|сотен|стопроцент*"), (1000, "тысяч*"),
            (1_000_000, "миллион*"), (1_000_000_000, "миллиард*"), (1, "?один|?одна|?одно|?одну|?одной|?одного|?перв*"),
        ],
        and: "",
        half: "половин*|полчаса|пол|полтора|полтаблетки|получас*|?полов*",
        quarter: "четверть|четверти|четвертью",
        to: "без",
        times: "раз|раза",
        most: "максимум|самое большее|максимальн*|?до|?предел*|?за",
        least: "минимум|как минимум|по крайней мере|по меньшей мере|хотя бы|минимальн*",
        more: "более|больше|дольше|превыш*|свыше|тяжелее|позднее|позже",
        less: "менее|меньше",
        days: ["понедельник*", "вторник*", "среду|?среда|?средам|?среды|?среде", "четверг*", "пятниц*", "суббот*", "воскресень*"],
    },
    Count {
        code: "uk",
        numbers: &[
            (2, "два|дві|двох|двом|двома|двоє|двоих|двічі|?обидв*|?друг*|?пара|?пару"), (3, "три|трьох|трьом|трьома|троє|трьох|тричі|?трет*"), (4, "чотири|чотирьох|чотирьом|чотирма|четверо|чотирьох|?четверт*"), (5, "пять|пяти|пятьох|пятьма|пятеро|?пятий|?пята|?пятого|?пятої|?пятому|?пяту"),
            (6, "шість|шести|шістьох|?шост*"), (7, "сім|семи|сімох|?сьом*"), (8, "вісім|восьми|вісьмох|?восьм*"), (9, "девять|девяти|девятьох|?девят*"), (10, "десять|десяти|десятьох|?десят*"), (11, "одинадцят*"), (12, "дванадцят*|дюжин*"),
            (13, "тринадцят*"), (14, "чотирнадцят*"), (15, "пятнадцят*"), (16, "шістнадцят*"), (17, "сімнадцят*"), (18, "вісімнадцят*"), (19, "девятнадцят*"), (20, "двадцят*"), (30, "тридцят*"), (40, "сорок|сорока"),
            (50, "пятдесят|пятдесяти"), (60, "шістдесят|шістдесяти"), (70, "сімдесят|сімдесяти"), (80, "вісімдесят|вісімдесяти"), (90, "девяносто|девяноста"), (200, "двісті|двохсот"), (300, "триста|трьохсот"), (400, "чотириста|чотирьохсот"),
            (500, "пятсот|пятисот"), (600, "шістсот|шестисот|шестсот"), (700, "сімсот|семисот"), (800, "вісімсот|восьмисот"), (900, "девятсот|девятисот"), (100, "сто|ста|сотні|сотень|стовідсотк*"), (1000, "тисяч*"), (1_000_000, "мільйон*"),
            (1_000_000_000, "мільярд*"), (1, "?один|?одна|?одне|?одну|?одної|?одного|?перш*"),
        ],
        and: "",
        half: "половин*|півгодини|пів|півтора|півтаблетки|?пів*",
        quarter: "чверть|чверті|чвертю",
        to: "без|за",
        times: "рази|разів|раз",
        most: "максимум|щонайбільше|найбільше|максимальн*|?до|?за",
        least: "щонайменше|мінімум|принаймні|хоча б|мінімальн*",
        more: "більше|більш|довше|понад|перевищ*|важч*|пізніше",
        less: "менше|менш",
        days: ["понеділ*", "вівтор*", "середа|середу|середи|середам", "четвер|четверг*", "пятниц*", "субот*", "неділ*"],
    },
    Count {
        code: "ar",
        numbers: &[
            (2, "اثنان|اثنين|اثنتين|اثنتان|?اثني|اثنا|اثنتي|اثنتا|مرتين|مرتان|?الثاني|?الثانيه"), (3, "ثلاث|ثلاثه|?الثالث|?الثالثه"), (4, "اربع|اربعه|?الرابع|?الرابعه"), (5, "خمس|خمسه|?الخامس|?الخامسه"), (6, "ست|سته|?السادس|?السادسه"), (7, "سبع|سبعه|?السابع|?السابعه"),
            (8, "ثمان|ثماني|ثمانيه|?الثامن|?الثامنه"), (9, "تسع|تسعه|?التاسع|?التاسعه"), (TEEN, "عشر|عشره|?العاشر|?العاشره"), (20, "عشرون|عشرين"), (30, "ثلاثون|ثلاثين"), (40, "اربعون|اربعين"), (50, "خمسون|خمسين"), (60, "ستون|ستين"),
            (70, "سبعون|سبعين"), (80, "ثمانون|ثمانين"), (90, "تسعون|تسعين"), (200, "مئتي|مئتان|مئتين|مائتي|مائتين|مائتان"), (300, "ثلاثمائه|ثلاثمئه"), (400, "اربعمائه|اربعمئه"), (500, "خمسمائه|خمسمئه"), (600, "ستمائه|ستمئه"), (100, "مئه|مائه|مئات"),
            (2000, "الفين|الفان|الفي"), (1000, "الف|الاف"), (1_000_000, "مليون|ملايين"), (1_000_000_000, "مليار|مليارات"), (1, "?واحد|?واحده|?احد|?احدي|?الحادي|?الحاديه|?الاول|?الاولي"), (2, "?*تين|?*تان|?*ين|?*ان"),
        ],
        and: "",
        half: "نصف|النصف",
        quarter: "ربع|الربع",
        to: "الا",
        times: "مرات|مره",
        most: "كحد اقصي|الحد الاقصي|ما يصل|يصل الي|لا يزيد|لا تزيد|علي الاكثر|?حتي|?اقصي|?خلال",
        least: "علي الاقل|كحد ادني|الحد الادني|لا يقل|لا تقل|ادني",
        more: "اكثر|تتجاوز|يتجاوز|اطول|اثقل|تزيد|يزيد",
        less: "اقل|يقل|تقل",
        days: ["الاثنين|الإثنين", "الثلاثاء", "الاربعاء", "الخميس", "الجمعه", "السبت", "الاحد"],
    },
    Count {
        code: "ko",
        numbers: &[],
        and: "",
        half: "*반|반*|절반*",
        quarter: "4분의*|사분의*",
        to: "*전|*전에",
        times: "번|회|차례",
        most: "최대*|많아야|?*까지|?이내*|?*이내*|?*이하*",
        least: "최소*|적어도|?*이상",
        more: "*이상*|넘*|초과*|*초과*|오래|무거*|?더",
        less: "*미만*|적게",
        days: ["월요일*", "화요일*", "수요일*", "목요일*", "금요일*", "토요일*", "일요일*"],
    },
    Count {
        code: "ja",
        numbers: &[],
        and: "",
        half: "半",
        quarter: "四分の一|4分の1",
        to: "前",
        times: "回|度",
        most: "最大|多くても|最長|せいぜい|?まで|?以内|?以下|?最高|?超え",
        least: "少なくとも|最低|?以上|?最小",
        more: "以上|超え|より重|より長|超過|より多",
        less: "未満|より少",
        days: ["月曜", "火曜", "水曜", "木曜", "金曜", "土曜", "日曜"],
    },
];

/// One number of a text
#[derive(Clone, Debug, PartialEq)]
struct Number {
    /// in thousandths
    is: i64,
    /// written "2.50" or "7:50": its two parts
    parts: Option<(i64, i64)>,
    /// a time of day: may be 12 hours off
    hour: bool,
    /// must be on the other side too
    sure: bool,
    /// "four times"
    times: bool,
}

#[derive(Debug, Default)]
struct Found {
    numbers: Vec<Number>,
    half: bool,
    quarter: bool,
    to: bool,
    /// said surely, and said or maybe
    most: (bool, bool),
    least: (bool, bool),
    /// must be there, and may be
    days: Vec<(usize, bool)>,
}

// 30 and 15 minutes, for half an hour and a quarter
fn in_other_words(n: i64, other: &Found) -> bool {
    (n == 30_000 && other.half) || (n == 15_000 && other.quarter)
}

/// Whether `made` has a number or a day that nobody said. A translation is
/// never ahead, so where something is in doubt that is wrong also while somebody
/// is still speaking
pub fn made_up(from: &Tongue, said: &str, to: &Tongue, made: &str) -> bool {
    let (Some(a), Some(b)) = (count(from), count(to)) else { return false };
    let (x, mut y) = (find(a, said, |_| false), find(b, made, |_| false));
    // also what is only maybe a number: something is in doubt already
    y.numbers.iter_mut().for_each(|n| n.sure = true);
    // "both" is two
    let (new, _) = lost(&y, &x);
    new.iter().any(|n| n.is != 2000 && !in_other_words(n.is, &x)) || y.days.iter().any(|(d, sure)| *sure && !x.days.iter().any(|o| o.0 == *d))
}

/// What `said` and its translation do not have in common. `not` and `not_made`:
/// whether a sentence of them says "not"
pub fn doubts(from: &Tongue, said: &str, to: &Tongue, made: &str, not: impl Fn(&str) -> bool, not_made: impl Fn(&str) -> bool) -> Vec<Doubt> {
    let (Some(a), Some(b)) = (count(from), count(to)) else { return Vec::new() };
    let (x, y) = (find(a, said, &not), find(b, made, &not_made));
    let mut out = Vec::new();
    let mut add = |thing: &'static str, said: String, meant: String| {
        if out.len() < 4 && !out.iter().any(|d: &Doubt| d.said == said) {
            out.push(Doubt { thing, said, meant, not: false, phrase: None });
        }
    };
    let (mut missing, used) = lost(&x, &y);
    let half = |a: i64, b: &Found| a == 30_000 && b.half; // 30 minutes
    missing.retain(|n| !half(n.is, &y));
    for n in &missing {
        add("number", shown(n), shown(n));
    }
    if missing.is_empty() {
        let one = x.numbers.iter().any(|n| n.is == 1000);
        for n in lost(&y, &x).0 {
            if !used.contains(&n.is) && (n.is != 2000 || one) && !in_other_words(n.is, &x) {
                add("number", shown(&n), shown(&n));
            }
        }
    }
    // "thứ hai" is Monday and the second
    let order = |c: &Count, d: usize, other: &Found| c.code == "vi" && other.numbers.iter().any(|n| n.is == (d as i64 + 2) * 1000);
    let day = |c: &Count, d: usize| if c.code == "en" { DAYS[d].to_string() } else { word(c.days[d]) };
    let lost_days = x.days.iter().any(|(d, sure)| *sure && !y.days.iter().any(|o| o.0 == *d) && !order(a, *d, &y));
    for (d, _) in x.days.iter().filter(|(d, sure)| *sure && !y.days.iter().any(|o| o.0 == *d) && !order(a, *d, &y)) {
        add("day", day(a, *d), day(b, *d));
    }
    for (d, _) in y.days.iter().filter(|(d, sure)| !lost_days && *sure && !x.days.iter().any(|o| o.0 == *d) && !order(b, *d, &x)) {
        add("day", day(a, *d), day(b, *d));
    }
    if (!x.numbers.is_empty() || x.half) && !y.numbers.is_empty() {
        let apart = |x: (bool, bool), y: (bool, bool)| (x.0 && !y.1) || (y.0 && !x.1);
        if apart(x.most, y.most) {
            add("most", word(a.most), word(b.most));
        }
        if apart(x.least, y.least) {
            add("least", word(a.least), word(b.least));
        }
    }
    out
}

// a pattern's first word, to show
fn word(patterns: &str) -> String {
    patterns.split('|').next().unwrap_or_default().trim_matches(['*', '?']).into()
}

fn shown(n: &Number) -> String {
    match n.parts {
        Some((h, m)) if n.hour => format!("{h}:{m:02}"),
        _ if n.is % 1000 == 0 => (n.is / 1000).to_string(),
        _ => format!("{}.{}", n.is / 1000, format!("{:03}", n.is % 1000).trim_end_matches('0')),
    }
}

// the sure numbers of `a` that `b` has not, and what of `b` stands for one of
// `a` in another way ("half eight" for 7:30)
fn lost(a: &Found, b: &Found) -> (Vec<Number>, Vec<i64>) {
    let mut out = Vec::new();
    let mut used = Vec::new();
    let has = |v: i64, hour: bool| {
        b.numbers.iter().find(|n| {
            // '68 is 1968
            let year = |long: i64, short: i64| (1_900_000..2_100_000).contains(&long) && short < 100_000 && long % 100_000 == short;
            // 十几: a dozen
            let dozen = !n.sure && n.is == 10_000 && v == 12_000;
            let off = |n: i64| dozen || n == v || year(n, v) || year(v, n) || ((hour || b.numbers.iter().any(|n| n.hour)) && v <= 24_000 && n <= 24_000 && (n - v).abs() == 12_000);
            off(n.is) || n.parts.is_some_and(|(x, y)| off(x * 1000) || y * 1000 == v)
        })
    };
    for n in &a.numbers {
        // one is an article too, and none is said in other ways
        if !n.sure || n.is == 1000 || n.is == 0 {
            continue;
        }
        // 12:00 written 1200
        let military = |a: i64, b: i64| (100_000..2_400_000).contains(&a) && a % 100_000 == 0 && b == a / 100;
        let there = b.numbers.iter().any(|o| military(n.is, o.is) || military(o.is, n.is)) || match n.parts {
            Some((h, m)) => {
                let (hour, next, m) = (h * 1000, if h % 12 == 0 && h > 0 { 1000 } else { (h + 1) * 1000 }, m * 1000);
                let half = m == 30_000 && b.half;
                let quarter = b.quarter;
                let by = if has(hour, n.hour).is_some() && (m == 0 || has(m, false).is_some() || half || (m == 15_000 && quarter) || (!n.hour && m == 5_000 && b.half)) {
                    Some((hour, m))
                } else if n.hour && has(next, true).is_some() && (half || (m == 45_000 && quarter) || (b.to && has(60_000 - m, false).is_some())) {
                    Some((next, 60_000 - m))
                } else {
                    None
                };
                if let Some((h, m)) = by {
                    used.extend([has(h, n.hour).map_or(h, |n| n.is), m]);
                }
                by.is_some() || b.numbers.iter().any(|o| !n.hour && o.is == n.is)
            }
            None => has(n.is, n.hour).is_some_and(|o| !n.times || o.times || !b.numbers.iter().any(|o| o.times)),
        };
        if !there {
            out.push(n.clone());
        }
    }
    (out, used)
}

fn count(t: &Tongue) -> Option<&'static Count> {
    COUNTS.iter().find(|c| c.code == t.code)
}

#[derive(Debug, PartialEq)]
enum Part {
    Digits(Number),
    Word(String),
    /// a mark between them: no number goes over it
    Mark,
}

fn joined(c: &Count) -> bool {
    matches!(c.code, "zh" | "ja")
}

fn find(c: &Count, text: &str, not: impl Fn(&str) -> bool) -> Found {
    let mut out = Found::default();
    let told = matches!(c.code, "en" | "zh").then(|| commonty_translate::times_told(text, true));
    let mut text: String = plain(told.as_deref().unwrap_or(text)).chars().map(digit).collect();
    if c.code == "uk" {
        text = text.replace('\'', "");
    }
    if c.code == "en" {
        text = text.replace("p.m.", "pm ").replace("a.m.", "am ");
    }
    if c.code == "en" {
        text = text.replace("every second ", "every 2 ").replace("every other ", "every 2 ");
    }
    if c.code == "fr" {
        for ten in ["dix", "vingt", "trente", "quarante", "cinquante", "soixante", "quinze"] {
            text = text.replace(&format!("{ten} cents"), &format!("{ten} centimes")); // money
        }
    }
    if c.code == "ar" {
        text = text.replace("السنين", "السنه"); // years, and no two
    }
    if joined(c) {
        for sign in ["万", "萬", "亿", "億", "月"] {
            text = text.replace(&format!(" {sign}"), sign); // 40 万
        }
    }
    if c.code == "vi" {
        // December is the twelfth month, a share is no billion, and "năm" after
        // ten is a year: five is "lăm" there
        for (words, stands) in [("tháng mười hai", "tháng"), ("tháng mười một", "tháng"), ("tháng mười", "tháng"), ("tỷ lệ", " "), ("tỉ lệ", " "), ("phần trăm", "%"), ("mười năm", "mười niên"), ("mươi năm", "mươi niên"), ("trăm năm", "trăm niên"), ("nghìn năm", "nghìn niên"), ("ngàn năm", "ngàn niên")] {
            text = text.replace(words, stands);
        }
    }
    // no hundred
    for percent in ["pour cent", "por ciento", "por cento", "per cent", "في المائه", "بالمائه", "بالمئه", "في المئه"] {
        text = text.replace(percent, "%");
    }
    // the days first: some have a number in them
    if joined(c) {
        for (d, patterns) in c.days.iter().enumerate() {
            for p in patterns.split('|') {
                if text.contains(p) {
                    text = text.replace(p, "|");
                    out.days.push((d, true));
                }
            }
        }
    }
    let mut parts = parts(&text);
    for (d, patterns) in c.days.iter().enumerate().filter(|_| !joined(c)) {
        for p in patterns.split('|') {
            let (p, sure) = p.strip_prefix('?').map_or((p, true), |p| (p, false));
            while let Some(at) = at(c, &parts, p) {
                out.days.push((d, sure));
                if !sure {
                    break;
                }
                parts.splice(at..at + p.split(' ').count(), [Part::Mark]);
            }
        }
    }
    let has = |patterns: &str| patterns.split('|').map(|p| p.trim_start_matches('?')).any(|p| if joined(c) { !p.is_empty() && text.contains(p) } else { at(c, &parts, p).is_some() });
    (out.half, out.quarter, out.to) = (has(c.half), has(c.quarter), has(c.to));
    // "not more than two" is one sentence
    let mut from = 0;
    let ends = text.char_indices().filter(|(i, c)| matches!(c, '!' | '?' | '。' | '！' | '？' | '؟' | '\n') || (*c == '.' && !text[i + 1..].starts_with(|c: char| c.is_ascii_digit())));
    for end in ends.map(|(i, c)| i + c.len_utf8()).chain([text.len()]) {
        bounds(c, &text[from..end], &not, &mut out);
        from = end;
    }
    out.numbers = match c.code {
        "zh" | "ja" => signs(c, &text),
        "ko" => korean(c, &parts),
        _ => spelled(c, &parts),
    };
    out
}

// "at most" and "at least" in one sentence
fn bounds(c: &Count, text: &str, not: &impl Fn(&str) -> bool, out: &mut Found) {
    if text.trim().is_empty() {
        return;
    }
    let parts = parts(text);
    let of = |patterns: &str| {
        // "un" is an article too, so a one is only maybe a number
        let near = |p: &str, one: bool| if joined(c) { near_sign(text, p) } else { near_number(c, &parts, p, one) };
        let sure = patterns.split('|').any(|p| !p.starts_with('?') && near(p, false));
        (sure, sure || patterns.split('|').any(|p| near(p.trim_start_matches('?'), true)))
    };
    let not = not(text);
    let add = |to: &mut (bool, bool), itself: (bool, bool), other: (bool, bool)| {
        to.0 |= itself.0 || (not && other.0);
        to.1 |= itself.1 || (not && other.1);
    };
    let (more, less) = (of(c.more), of(c.less));
    add(&mut out.most, of(c.most), more);
    add(&mut out.least, of(c.least), less);
    // "less than fifteen" for "no more than fifteen" hurts nobody
    out.most.1 |= less.1;
    out.least.1 |= !not && more.1;
}

// whether `pattern` stands by a number: "at most" of something counted
fn near_number(c: &Count, parts: &[Part], pattern: &str, one: bool) -> bool {
    const NEAR: usize = 4;
    let len = pattern.split(' ').count();
    let number = |i: usize| match &parts[i] {
        Part::Digits(_) => true,
        Part::Mark => false,
        Part::Word(w) if c.code == "ko" => hangul(w, if let Some(Part::Word(n)) = parts.get(i + 1) { n } else { "" }).is_some(),
        Part::Word(w) => known(c, w).is_some_and(|k| k.0 != 1 || k.1 || one) || c.half.split('|').any(|p| fits_in(c.code, w, p)) || split_dutch(c, w).is_some(),
    };
    (0..parts.len()).any(|i| at(c, &parts[i..parts.len().min(i + len)], pattern).is_some() && (i.saturating_sub(NEAR)..parts.len().min(i + len + NEAR)).any(|k| !(i..i + len).contains(&k) && number(k)))
}

fn near_sign(text: &str, pattern: &str) -> bool {
    const NEAR: usize = 8;
    let sign = |c: char| c.is_ascii_digit() || "一二三四五六七八九十百千两半".contains(c);
    text.match_indices(pattern).any(|(at, _)| text[..at].chars().rev().take(NEAR).any(sign) || text[at + pattern.len()..].chars().take(NEAR).any(sign))
}

// where the words of `pattern` stand
fn at(c: &Count, parts: &[Part], pattern: &str) -> Option<usize> {
    let wanted: Vec<&str> = pattern.split(' ').collect();
    parts.windows(wanted.len()).position(|w| w.iter().zip(&wanted).all(|(part, p)| matches!(part, Part::Word(word) if fits_in(c.code, word, p))))
}

fn digit(c: char) -> char {
    let of = |zero: char| char::from_digit(c as u32 - zero as u32, 10).unwrap_or(c);
    match c {
        '٠'..='٩' => of('٠'),
        '۰'..='۹' => of('۰'),
        '０'..='９' => of('０'),
        '：' => ':',
        '٫' | '，' => ',',
        '٬' => ',',
        '\u{a0}' | '\u{202f}' | '\u{2009}' => ' ',
        c => c,
    }
}

fn whole(n: i64) -> Number {
    Number { is: n.saturating_mul(1000), parts: None, hour: false, sure: true, times: false }
}

fn parts(text: &str) -> Vec<Part> {
    let cs: Vec<char> = text.chars().collect();
    let run = |mut i: usize| {
        let from = i;
        while cs.get(i).is_some_and(char::is_ascii_digit) {
            i += 1;
        }
        (cs[from.min(cs.len())..i].iter().collect::<String>(), i)
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c.is_ascii_digit() {
            let (mut first, mut end) = run(i);
            // 1,250 and 1.250 and 1 250
            while first.len() <= 12 && cs.get(end).is_some_and(|c| [',', '.', ' '].contains(c)) && (first.len() < 4 || out.is_empty() || end > i + first.len()) && first.trim_start_matches('0').len() == first.len() {
                let (next, to) = run(end + 1);
                if next.len() != 3 || end - i > 15 || (end == i + first.len() && first.len() > 3) {
                    break;
                }
                first += &next;
                end = to;
            }
            let value = first.parse::<i64>().unwrap_or(i64::MAX / 1_000_000);
            let mut n = whole(value);
            let mark = cs.get(end).copied();
            let (second, to) = if mark.is_some() { run(end + 1) } else { (String::new(), end) };
            let minute = second.parse::<i64>().ok().filter(|m| second.len() == 2 && *m < 60 && value < 25);
            match (mark, minute) {
                (Some(':' | 'h' | 'ч'), Some(m)) => {
                    n = Number { is: value * 1000, parts: Some((value, m)), hour: true, sure: true, times: false };
                    end = to;
                }
                (Some(',' | '.'), _) if !second.is_empty() && second.len() < 4 && !cs.get(to).is_some_and(|c| matches!(c, '.' | ',') && cs.get(to + 1).is_some_and(char::is_ascii_digit)) => {
                    let part: String = second.chars().chain("000".chars()).take(3).collect();
                    n.is += part.parse::<i64>().unwrap_or(0);
                    n.parts = Some((value, second.parse().unwrap_or(0)));
                    end = to;
                    if n.is % 1000 == 0 {
                        n.parts = None;
                    }
                }
                (Some('h'), None) if !cs.get(end + 1).is_some_and(|c| c.is_alphanumeric()) => {
                    n.hour = value < 25;
                    end += 1;
                }
                _ => {}
            }
            // "8:00" is 8
            if n.parts.is_some_and(|(_, m)| m == 0) {
                n.parts = None;
            }
            out.push(Part::Digits(n));
            i = end;
        } else if c.is_alphabetic() {
            let from = i;
            while cs.get(i).is_some_and(|c| c.is_alphabetic()) {
                i += 1;
            }
            out.push(Part::Word(cs[from..i].iter().collect()));
        } else {
            if !matches!(c, ' ' | '-' | '\'') {
                out.push(Part::Mark);
            }
            i += 1;
        }
    }
    out
}

// a number word's value, whether it is sure, and whether it ends a "~" one
fn known(c: &Count, word: &str) -> Option<(i64, bool, bool)> {
    if word == "لست" {
        return None; // I am not, and no six
    }
    let find = |sure: bool| {
        c.numbers.iter().find_map(|(n, patterns)| {
            patterns.split('|').find_map(|p| {
                let left = p.trim_start_matches(['?', '~']);
                (sure == (left.len() == p.len()) && fits_in(c.code, word, left)).then_some((*n, sure, p.starts_with('~')))
            })
        })
    };
    find(true).or_else(|| find(false))
}

/// A number as its words are read, one after another
#[derive(Default)]
struct Reading {
    /// the thousands and more that are done, and what is being read
    done: i64,
    now: i64,
    /// the last of it, to know what may follow
    last: i64,
    on: bool,
    sure: bool,
    and: bool,
}

impl Reading {
    fn end(&mut self, out: &mut Vec<Number>) {
        if self.on {
            out.push(Number { sure: self.sure, ..whole(self.done + self.now) });
        }
        *self = Reading::default();
    }

    // the next word of a number; one that cannot follow begins another
    fn take(&mut self, code: &str, n: i64, sure: bool, out: &mut Vec<Number>) {
        let and = std::mem::take(&mut self.and);
        let low = self.now % 100;
        let first = matches!(code, "nl" | "ar"); // "five and twenty"
        let goes = self.on
            && match n {
                TENS => (2..10).contains(&low),
                TEEN => (1..10).contains(&low),
                100 => (2..10).contains(&self.now),
                101..=999 | 2000 => self.now == 0 && self.done > 0,
                1000.. => self.now > 0,
                20 if code == "fr" && low == 4 => true,
                20..=90 => (low == 0 && self.last >= 100) || (first && and && low > 0 && low < 10),
                10..=19 => (low == 0 && self.last >= 100) || (code == "fr" && matches!(low, 60 | 80)),
                _ => (low == 0 && self.last >= 100) || (low >= 20 && low % 10 == 0) || (low == 10 && matches!(code, "vi" | "tr" | "fr") && !and),
            };
        if !goes {
            self.end(out);
            // these stand for nothing alone
            if n == TENS || (n == TEEN && code != "ar") {
                return;
            }
        }
        self.sure = if goes { self.sure || sure || n >= 20 } else { sure };
        self.on = true;
        self.last = n;
        match n {
            TENS => {
                self.now = self.now - low + low * 10;
                self.sure = true;
            }
            TEEN => {
                self.now += 10;
                self.sure = true;
            }
            100 => self.now = self.now.max(1) * 100,
            2000 => self.done += n, // Arabic has a word for it
            1000.. => {
                self.done += self.now.max(1) * n;
                self.now = 0;
            }
            20 if code == "fr" && goes && low == 4 => self.now += 76,
            n => self.now += n,
        }
    }
}

fn spelled(c: &Count, parts: &[Part]) -> Vec<Number> {
    let mut out: Vec<Number> = Vec::new();
    let mut r = Reading::default();
    // a number in digits just before, that "million" multiplies
    let mut digits = false;
    let times = |out: &mut Vec<Number>, word: &str| {
        if c.times.split('|').any(|p| fits_in(c.code, word, p)) {
            if let Some(n) = out.last_mut() {
                n.times = n.is > 1000;
            }
        }
    };
    let mut before = false; // a number stands right before
    for (i, part) in parts.iter().enumerate() {
        match part {
            Part::Digits(n) => {
                r.end(&mut out);
                let is = |k: Option<usize>, what: &[&str]| matches!(k.and_then(|k| parts.get(k)), Some(Part::Word(w)) if what.contains(&w.as_str()));
                // a month has a name elsewhere, and "the 1800s" may be a century
                let hour = n.is < 25_000 && (is(Some(i + 1), &["pm", "am"]) || (is(Some(i + 1), &["o"]) && is(Some(i + 2), &["clock"])));
                let sure = !is(i.checked_sub(1), &["tháng"]) && !is(Some(i + 1), &["s", "th", "st"]) || (is(Some(i + 1), &["th", "st"]) && !is(Some(i + 2), &["century", "centuries"]));
                out.push(Number { sure: n.sure && sure, hour: n.hour || hour, ..n.clone() });
                (digits, before) = (true, true);
            }
            Part::Mark => {
                r.end(&mut out);
                (digits, before) = (false, false);
            }
            Part::Word(word) => {
                let of = known(c, word);
                if let (true, Some((n @ 100.., ..)), Some(last)) = (digits, of, out.last_mut()) {
                    last.is = last.is.saturating_mul(n);
                    last.parts = None;
                    continue;
                }
                digits = false;
                let pieces = if c.code == "nl" && of.is_none() { split_dutch(c, word) } else { None };
                if let Some(pieces) = pieces {
                    for n in pieces {
                        match n {
                            Some(n) => r.take(c.code, n, true, &mut out),
                            None => r.and = true,
                        }
                    }
                    before = true;
                } else if let Some((n, sure, order)) = of {
                    r.and |= c.code == "ar" && word.starts_with('و') && !matches!(word.as_str(), "واحد" | "واحده");
                    r.take(c.code, n, sure, &mut out);
                    if order {
                        r.sure = false;
                        r.end(&mut out);
                    }
                    if matches!(word.as_str(), "twice" | "thrice" | "dvakrát" | "třikrát" | "čtyřikrát" | "pětkrát" | "tweemaal" | "driemaal" | "viermaal" | "дважды" | "трижды" | "двічі" | "тричі" | "مرتين" | "مرتان") {
                        r.end(&mut out);
                        times(&mut out, c.times.split('|').next().unwrap_or_default());
                    }
                    before = true;
                } else if r.on && c.and.split('|').any(|p| p == word) {
                    r.and = true;
                } else {
                    r.end(&mut out);
                    if before {
                        times(&mut out, word);
                    }
                    before = false;
                }
            }
        }
    }
    r.end(&mut out);
    out
}

// "vijfentwintig": its parts, `None` for "and"
fn split_dutch(c: &Count, word: &str) -> Option<Vec<Option<i64>>> {
    if c.code != "nl" {
        return None;
    }
    let mut out = Vec::new();
    let mut rest = word;
    while !rest.is_empty() {
        let ends = rest.char_indices().map(|(i, c)| i + c.len_utf8()).rev();
        let (end, n) = ends.filter_map(|e| known(c, &rest[..e]).filter(|n| n.1 && n.0 > 1 || e == rest.len()).map(|n| (e, Some(n.0)))).next().or_else(|| {
            let and = ["en", "ën"].into_iter().find(|a| !out.is_empty() && rest.starts_with(a))?;
            Some((and.len(), None))
        })?;
        out.push(n);
        rest = &rest[end..];
    }
    (out.len() > 1).then_some(out)
}

// Chinese and Japanese: digits and number signs, anywhere in the text
fn signs(c: &Count, text: &str) -> Vec<Number> {
    let mut text = text.to_string();
    // no numbers, though they have one's sign
    for (word, stands) in [("三明治", "|"), ("四川", "|"), ("四周", "|"), ("千万别", "别"), ("千万不", "不"), ("十分", "|"), ("万一", "|"), ("四季", "|"), ("三文鱼", "|"), ("三角", "|"), ("两边", "|"), ("四处", "|"), ("十字", "|"), ("百货", "|"), ("七夕", "|"), ("九州", "|"), ("四国", "|"), ("万能", "|"), ("二氧化", "|"), ("二酸化", "|"), ("九龙", "|"), ("九龍", "|"), ("万物", "|"), ("四散", "|"), ("三国", "|"), ("百分之", "|")] {
        // "三十分钟" has minutes
        if word != "十分" || !text.contains("十分钟") {
            text = text.replace(word, stands);
        }
    }
    let cs: Vec<char> = text.chars().collect();
    let sign = |ch: char| "〇零一二三四五六七八九".chars().position(|s| s == ch).map(|n| if n == 0 { 0 } else { n as i64 - 1 }).or(if ch == '两' || ch == '両' { Some(2) } else { None });
    let scale = |ch: char| match ch {
        '十' => 10,
        '百' => 100,
        '千' => 1000,
        '万' | '萬' => 10_000,
        '亿' | '億' => 100_000_000,
        _ => 0,
    };
    let mut out: Vec<Number> = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let from = i;
        let mut n;
        if cs[i].is_ascii_digit() {
            let mut end = i;
            while cs.get(end).is_some_and(|c| c.is_ascii_digit() || (matches!(c, '.' | ',' | ':') && cs.get(end + 1).is_some_and(char::is_ascii_digit))) {
                end += 1;
            }
            let all = parts(&cs[i..end].iter().collect::<String>());
            let mut found: Vec<Number> = all.into_iter().filter_map(|p| if let Part::Digits(n) = p { Some(n) } else { None }).collect();
            i = end;
            let Some(last) = found.pop() else { continue };
            out.extend(found);
            n = last;
            while let Some(by) = cs.get(i).map(|c| scale(*c)).filter(|s| *s >= 100) {
                n.is = n.is.saturating_mul(by);
                n.parts = None;
                i += 1;
            }
        } else if sign(cs[i]).is_some() || scale(cs[i]) > 0 {
            while cs.get(i).is_some_and(|c| sign(*c).is_some() || scale(*c) > 0) {
                i += 1;
            }
            let run = &cs[from..i];
            // 三四天: three or four
            if let [a, b] = run {
                if let (Some(a), Some(b)) = (sign(*a), sign(*b)) {
                    if a > 0 && b == a + 1 && !matches!(cs.get(i), Some('年' | '号' | '號')) {
                        out.extend([a, b].map(|n| Number { sure: false, ..whole(n) }));
                        continue;
                    }
                }
            }
            let scaled = run.iter().any(|c| scale(*c) > 0);
            let value = if scaled { read(run, sign, scale) } else { run.iter().fold(0i64, |v, c| v.saturating_mul(10).saturating_add(sign(*c).unwrap_or(0))) };
            n = whole(value);
            // "一百五" and the like are read as they stand
            n.sure = scaled && run.len() > 1 || value > 1;
            // 十六点七六
            let after = if matches!(cs.get(i), Some('点' | '點')) { cs[i + 1..].iter().take_while(|c| sign(**c).is_some()).count() } else { 0 };
            if after > 0 && !matches!(cs.get(i + 1 + after), Some('分' | '半' | '刻' | '钟' | '鐘' | '十')) {
                let part: String = cs[i + 1..i + 1 + after].iter().filter_map(|c| sign(*c)).map(|d| d.to_string()).collect();
                let padded: String = part.chars().chain("000".chars()).take(3).collect();
                n.is += padded.parse::<i64>().unwrap_or(0);
                n.parts = Some((value, part.parse().unwrap_or(0)));
                n.sure = true;
                i += 1 + after;
            }
        } else {
            i += 1;
            continue;
        }
        let next = cs.get(i).copied().unwrap_or(' ');
        // a month has a name elsewhere, and the first, the second a word
        if matches!(next, '世' | '年') && matches!(cs.get(i + 1), Some('纪' | '紀' | '代')) || matches!(next, '几' | '幾') || (next == '月' && cs.get(i.wrapping_sub(1)).is_some()) || (from > 0 && cs[from - 1] == '第') || cs[from..i].iter().collect::<String>() == "十" && next == '分' && cs.get(i + 1) != Some(&'钟') && c.code == "zh" {
            n.sure = false;
        }
        n.hour |= matches!(next, '点' | '點' | '时' | '時') && n.is < 25_000 && cs.get(i + 1) != Some(&'間') && cs.get(i + 1) != Some(&'间');
        n.times = c.times.split('|').any(|t| next.to_string() == t) && n.is > 1000;
        out.push(n);
    }
    out
}

// 三百二十五, 两千四百, 一万二
fn read(run: &[char], sign: impl Fn(char) -> Option<i64>, scale: impl Fn(char) -> i64) -> i64 {
    let (mut done, mut part, mut now, mut last) = (0i64, 0i64, 0i64, 1);
    for (i, c) in run.iter().enumerate() {
        if let Some(n) = sign(*c) {
            now = n;
            // 两千四 is 2,400
            if i + 1 == run.len() && last >= 100 && run[i - 1] != '零' && run[i - 1] != '〇' {
                now *= last / 10;
            }
        } else {
            let by = scale(*c);
            if by >= 10_000 {
                done = (done + part + now).max(1).saturating_mul(by);
                part = 0;
            } else {
                part += now.max(1) * by;
            }
            now = 0;
            last = by;
        }
    }
    done + part + now
}

const KOREAN: [(&str, i64); 32] = [
    ("하나", 1), ("한", 1), ("둘", 2), ("두", 2), ("셋", 3), ("세", 3), ("네", 4), ("넷", 4), ("다섯", 5), ("여섯", 6), ("일곱", 7), ("여덟", 8), ("아홉", 9), ("열", 10), ("스물", 20), ("스무", 20), ("서른", 30), ("마흔", 40), ("쉰", 50),
    ("예순", 60), ("일흔", 70), ("여든", 80), ("아흔", 90), ("일", 1), ("이", 2), ("삼", 3), ("사", 4), ("오", 5), ("육", 6), ("칠", 7), ("팔", 8), ("구", 9),
];

/// What is counted after a number written in one syllable
const COUNTED: [&str; 34] = [
    "시", "개", "번", "명", "잔", "알", "병", "살", "달", "사람", "배", "정", "대", "층", "분", "주", "일", "년", "월", "킬로", "퍼센트", "도", "리터", "유로", "미터", "인", "호", "회", "차례", "스푼", "숟", "가지", "번째", "밤",
];

fn korean(c: &Count, parts: &[Part]) -> Vec<Number> {
    let mut out: Vec<Number> = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        let next = match parts.get(i + 1) {
            Some(Part::Word(w)) => w.as_str(),
            _ => "",
        };
        let mut n = match part {
            Part::Digits(n) => n.clone(),
            Part::Word(word) => match hangul(word, next) {
                Some(n) => n,
                None => continue,
            },
            Part::Mark => continue,
        };
        let counted = match part {
            Part::Digits(_) => next,
            Part::Word(w) => COUNTED.iter().find_map(|c| w.find(c).filter(|at| *at > 0).map(|at| &w[at..])).unwrap_or(next),
            Part::Mark => "",
        };
        if matches!(part, Part::Digits(_)) {
            for (sign, by) in [("백만", 1_000_000), ("천만", 10_000_000), ("만", 10_000), ("억", 100_000_000), ("천", 1000), ("백", 100)] {
                if next.starts_with(sign) {
                    n.is = n.is.saturating_mul(by);
                    n.parts = None;
                    break;
                }
            }
        }
        n.sure &= !counted.starts_with('월');
        n.hour |= counted.starts_with('시') && !counted.starts_with("시간") && n.is < 25_000;
        n.times = c.times.split('|').any(|t| counted.starts_with(t)) && !counted.starts_with("번째") && n.is > 1000;
        out.push(n);
    }
    out
}

fn hangul(word: &str, next: &str) -> Option<Number> {
    let counts = |rest: &str| (if rest.is_empty() { COUNTED.iter().any(|c| next.starts_with(c)) } else { COUNTED.iter().any(|c| rest.starts_with(c)) }) || (rest.is_empty() && next.is_empty());
    // of the language's own: tens, then ones
    let mut rest = word;
    let mut value = 0;
    for own in [&KOREAN[13..23], &KOREAN[..13]] {
        if let Some((w, n)) = own.iter().find(|(w, _)| rest.starts_with(w)) {
            value += n;
            rest = &rest[w.len()..];
        }
    }
    if value > 0 && (counts(rest) || value > 10 || rest.is_empty()) {
        // too short, and too often another word
        return Some(Number { sure: value > 4, ..whole(value) });
    }
    // the Chinese ones
    let small = |c: char| KOREAN[23..].iter().find(|(w, _)| w.starts_with(c)).map(|(_, n)| *n);
    let scale = |c: char| match c {
        '십' => 10,
        '백' => 100,
        '천' => 1000,
        '만' => 10_000,
        _ => 0,
    };
    let run: Vec<char> = word.chars().take_while(|c| small(*c).is_some() || scale(*c) > 0).collect();
    let rest = &word[run.iter().map(|c| c.len_utf8()).sum::<usize>()..];
    // "please", and "slowly"
    if run.is_empty() || rest.starts_with("시오") || word.starts_with("천천") {
        return None;
    }
    let long = run.len() > 1 && run.iter().any(|c| (10..=1000).contains(&scale(*c)));
    (long || (run.len() == 1 && run[0] != '만' && counts(rest) && !rest.is_empty())).then(|| Number { sure: long, ..whole(read(&run, small, scale)) })
}

/// The fixed words of a language, as shown
pub fn words(t: &Tongue) -> Vec<String> {
    count(t).map(|c| [c.most, c.least].into_iter().chain(c.days).map(word).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::careful;

    // what is shown for a translation of `said`
    fn about(from: &str, said: &str, to: &str, made: &str) -> Vec<String> {
        careful::doubts(Tongue::of(from).unwrap(), said, Tongue::of(to).unwrap(), made).into_iter().map(|d| d.said).collect()
    }

    fn read(code: &str, text: &str) -> Vec<String> {
        find(count(Tongue::of(code).unwrap()).unwrap(), text, |_| false).numbers.iter().map(shown).collect()
    }

    #[test]
    fn a_wrong_number_time_or_day_is_doubted() {
        for (said, to, made, shown) in [
            ("The injection is every second Sunday.", "ja", "注射は毎週日曜日です。", "2"),
            ("Wait at least one minute.", "es", "Espere un minuto.", "at least"),
            ("The flight was moved from Saturday to Sunday.", "vi", "Chuyến bay được chuyển từ thứ Bảy sang thứ Bảy.", "Sunday"),
            ("The taxi on Thursday morning?", "es", "¿El taxi el lunes por la mañana?", "Thursday"),
            ("It costs forty-five euros.", "ar", "السعر هو أربعة وأربعون يورو.", "45"),
            ("He came ten minutes ago.", "id", "Dia datang dua puluh menit yang lalu.", "10"),
            ("Breakfast is at ten to eight.", "zh", "早餐在8:10。", "7:50"),
            ("One tablet a day.", "zh", "每天两片。", "2"),
            ("Never more than four tablets, three times a day.", "ru", "Не более четырех раз, три раза в день, таблетки.", "4"),
            ("At most three tablets.", "zh", "三片药片。", "at most"),
            ("At least two tablets.", "fr", "Au plus deux comprimés.", "at most"),
        ] {
            let found = about("en", said, to, made);
            assert!(found.iter().any(|d| d == shown), "{made}: {found:?}");
        }
        assert_eq!(about("zh", "请在九点差五分以前到。", "en", "Please arrive before 9:05."), ["8:55"]);
    }

    #[test]
    fn the_same_in_other_words_is_not() {
        for (said, to, made) in [
            ("Two tablets every eight hours.", "vi", "Uống hai viên thuốc mỗi 8 giờ."),
            ("At half past seven.", "nl", "Om half acht."),
            ("At a quarter past eight.", "es", "A las ocho y cuarto."),
            ("At ten to nine.", "fr", "À neuf heures moins dix."),
            ("Tuesday at 2 p.m.", "fr", "Mardi à 14 heures."),
            ("I paid 1,250 euros.", "ru", "Я заплатил 1 250 евро."),
            ("It was 39.5 yesterday.", "cs", "Včera to bylo 39,5."),
            ("Every second Sunday.", "ru", "Каждое второе воскресенье."),
            ("Every second Sunday.", "nl", "Elke tweede zondag."),
            ("It is eighty dollars and fifty cents.", "fr", "C'est quatre-vingts dollars et cinquante cents."),
            ("My blood pressure is 160 over 95.", "es", "Mi presión arterial es 160 sobre 95."),
            ("In December, 400,000 people.", "zh", "12 月有 40 万人。"),
            ("Ten years later.", "vi", "Mười năm sau."),
            ("Ninety-seven people.", "fr", "Quatre-vingt-dix-sept personnes."),
            ("Thirty percent.", "zh", "百分之三十。"),
            ("Twenty-five kilos.", "nl", "Vijfentwintig kilo."),
            ("Twelve people.", "ms", "Dua belas orang."),
            ("Thirty-five days.", "vi", "Ba mươi lăm ngày."),
            ("Twenty-three days.", "ar", "ثلاثة وعشرون يومًا."),
            ("No more than four kilos.", "ja", "4キロ以下です。"),
            ("Do not take more than six pills.", "ko", "알약을 6개 이상 복용하지 마세요."),
            ("On the 13th of March 1968.", "zh", "1968年3月13日。"),
            ("The second street, on the third floor.", "es", "La segunda calle, en el tercer piso."),
            ("On Monday, room 12.", "vi", "Vào thứ Hai, phòng 12."),
            ("Two thousand four hundred.", "zh", "两千四。"),
            ("Three million people.", "ko", "300만 명."),
            ("A dozen houses.", "zh", "十几套房产。"),
            ("One moment, please.", "zh", "请等一下。"),
            ("Is it fifteen or fifty?", "tr", "On beş mi elli mi?"),
        ] {
            assert!(about("en", said, to, made).is_empty(), "{made}: {:?}", about("en", said, to, made));
        }
    }

    #[test]
    fn numbers_are_read_in_words_and_digits() {
        for (code, text, is) in [
            ("en", "two hundred and five, twenty-one, 3 million", vec!["205", "21", "3000000"]),
            ("es", "doscientos treinta y cuatro mil", vec!["234000"]),
            ("fr", "quatre-vingts, soixante-quinze, cent dix", vec!["80", "75", "110"]),
            ("nl", "tweehonderdvijfentwintig", vec!["225"]),
            ("ru", "сто двадцать три", vec!["123"]),
            ("uk", "п’ять, дев’яносто дві", vec!["5", "92"]),
            ("cs", "tři tisíce pět set", vec!["3500"]),
            ("tr", "yüz kırk iki bin", vec!["142000"]),
            ("vi", "hai trăm linh năm", vec!["205"]),
            ("id", "seribu sembilan ratus", vec!["1900"]),
            ("ar", "خمسة عشر، ٤٥", vec!["15", "45"]),
            ("zh", "三百零五，一万二千，一二零八号", vec!["305", "12000", "1208"]),
            ("zh", "十六点七六，两三天", vec!["16.76", "2", "3"]),
            ("ko", "스물다섯 명, 이십삼 분", vec!["25", "23"]),
        ] {
            assert_eq!(read(code, text), is, "{text}");
        }
    }

    // any text at all, cut anywhere
    #[test]
    fn no_text_breaks_it() {
        let text = "12:3 1,250.5 999999999999999999999 ,5. 10h 7: 百百万亿 9十 vijfen quatre-vingt 이십 ٣٫٥ million million thousand hundred";
        for c in &COUNTS {
            for (i, _) in text.char_indices() {
                find(c, &text[i..], |_| true);
                find(c, &text[..i], |_| true);
            }
            assert_eq!(words(Tongue::of(c.code).unwrap()).len(), 9);
        }
    }
}
