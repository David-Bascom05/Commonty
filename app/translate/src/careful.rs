//! Words where a wrong one hurts somebody: allergens, medicine, left and right,
//! and numbers, times and weekdays (`numbers`).
//! When what was said has one and its translation has no fixed word for it, or
//! only one of the two says "not", the line says so. By fixed rules, without a
//! model: where they cannot tell, they say so too rather than nothing
use crate::numbers;
use crate::holding::Sure;
use commonty_translate::Tongue;
use serde::Serialize;

/// What is looked for, in the order of each language's words below
pub const THINGS: [&str; 15] = ["peanuts", "nuts", "eggs", "milk", "fish", "shellfish", "wheat", "allergic", "medicine", "tablets", "dose", "blood", "pregnant", "left", "right"];

/// One to look at again
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Doubt {
    /// one of `THINGS`, or "number", "day", "most", "least"
    pub thing: &'static str,
    /// the word as the one who said it has it, and the one who reads it
    pub said: String,
    pub meant: String,
    /// the word is there, but one of the two says "not" and the other does not
    pub not: bool,
    /// the fixed phrase that says it surely: "allergic" to it, or "without" it
    pub phrase: Option<&'static str>,
}

/// The first so many can be in food, and have their phrases
/// (web/screens/translate/phrases.js)
const FOOD: usize = 7;

/// One language's words. In a pattern `|` parts the ways to write it, and a space
/// the words of one; `*` stands for any more letters. `?` before one: right in a
/// translation, but too often something else to look for in what was said. `!`: a
/// longer word for another thing, which does not count
struct Words {
    code: &'static str,
    /// written without spaces: a pattern is looked for anywhere
    joined: bool,
    /// the word to show, and its patterns
    things: [(&'static str, &'static str); 15],
    not: &'static str,
    /// these say no "not", though they look so
    but: &'static str,
    /// taken out before anything is looked for
    out: &'static [&'static str],
}

/// `doubts` while somebody is still speaking: `made` is all of the translation,
/// also what may change, of what was `said` so far. Only what is
/// sure enough to show: the last words said are often not translated until more follow. `solid`
/// is what of `made` stays, and what the voice says
pub fn so_far(from: &Tongue, said: &str, to: &Tongue, made: &str, solid: &str) -> (Vec<Doubt>, Sure) {
    // a time that has only begun is not translated yet
    let said = if matches!(from.code, "en" | "zh") { commonty_translate::times_told(said, false) } else { said.into() };
    let all = doubts(from, &said, to, made);
    if all.is_empty() {
        return (all, Sure::Right);
    }
    if crate::numbers::made_up(from, &said, to, solid) {
        return (all, Sure::Wrong);
    }
    let before = doubts(from, settled(&said, from.code == "zh"), to, made);
    (all.into_iter().filter(|d| before.contains(d)).collect(), Sure::Perhaps)
}

// without the last three words, or six signs
fn settled(said: &str, signs: bool) -> &str {
    let said = said.trim_end();
    let end = if signs { said.char_indices().rev().nth(5) } else { said.char_indices().rev().filter(|(_, c)| c.is_whitespace()).nth(2) };
    end.map_or("", |(at, _)| &said[..at])
}

/// What to look at again in `made`, the translation of `said`
pub fn doubts(from: &Tongue, said: &str, to: &Tongue, made: &str) -> Vec<Doubt> {
    let (Some(a), Some(b)) = (words(from), words(to)) else { return Vec::new() };
    if made.trim().is_empty() || said.trim() == made.trim() {
        return Vec::new();
    }
    let texts = (said, made);
    let (said, made) = (sentences(a, said), sentences(b, made));
    let mut out = Vec::new();
    let allergic = said.iter().any(|s| s.has(a, a.things[FOOD].1, true));
    for (i, thing) in THINGS.into_iter().enumerate() {
        let asked: Vec<bool> = said.iter().filter(|s| s.has(a, a.things[i].1, true)).map(|s| s.not(a)).collect();
        if asked.is_empty() {
            continue;
        }
        let told: Vec<bool> = made.iter().filter(|s| s.has(b, b.things[i].1, false)).map(|s| s.not(b)).collect();
        let not = !told.is_empty();
        if told.is_empty() || asked.contains(&true) != told.contains(&true) {
            let phrase = match (allergic, asked.contains(&true)) {
                _ if i >= FOOD => None,
                (true, true) => None, // not allergic to it
                (_, false) => Some("allergic"),
                (false, true) => Some("without"),
            };
            out.push(Doubt { thing, said: a.things[i].0.into(), meant: b.things[i].0.into(), not, phrase });
        }
    }
    let not = |w: &'static Words| move |text: &str| sentences(w, text).iter().any(|s| s.not(w));
    out.extend(numbers::doubts(from, texts.0, to, texts.1, not(a), not(b)));
    out
}

/// The words themselves. No native speaker has read them yet
static WORDS: [Words; 16] = [
    Words {
        code: "en",
        joined: false,
        things: [
            ("peanuts", "peanut*"),
            ("nuts", "nut|nuts"),
            ("eggs", "egg|eggs"),
            ("milk", "milk*|?dairy"),
            ("fish", "fish"),
            ("shellfish", "shellfish|?seafood|?shell fish|?crustacean*|?clam*"),
            ("wheat", "wheat*"),
            ("allergic", "allerg*"),
            ("medicine", "medicine*|medication*|?drug|?drugs|?medicament*"),
            ("tablets", "tablet*|pill|pills"),
            ("dose", "dose|doses|dosage*"),
            ("blood", "blood*|bleed*"),
            ("pregnant", "pregnan*"),
            ("left", "turn left|turning left|turned left|to the left|on the left|go left|keep left|bear left|left side|left hand|left arm|left leg|left eye|left ear|left foot|left knee|left shoulder|left hip|left elbow|left wrist|left ankle|left thumb|left breast|left lung|left kidney|left turn|left lane|my left|your left|his left|her left|first left|second left|third left|next left|?left"),
            ("right", "turn right|turning right|turned right|to the right|on the right|go right|keep right|bear right|right side|right hand|right arm|right leg|right eye|right ear|right foot|right knee|right shoulder|right hip|right elbow|right wrist|right ankle|right thumb|right breast|right lung|right kidney|right turn|right lane|my right|your right|his right|her right|first right|second right|third right|next right|?right"),
        ],
        not: "not|no|never|without|none|nothing|neither|nor|cannot|unable|avoid*",
        but: "",
        out: &["milky way", "no problem", "whether or not", "not only", "right now", "no matter"],
    },
    Words {
        code: "zh",
        joined: true,
        things: [
            ("花生", "花生"),
            ("坚果", "坚果"),
            ("鸡蛋", "蛋"),
            ("牛奶", "奶"),
            ("鱼", "鱼"),
            ("虾蟹贝类", "贝|甲壳|海鲜|?虾|?蟹|?蛤"),
            ("小麦", "小麦|麦子|?麦"),
            ("过敏", "过敏"),
            ("药", "药"),
            ("药片", "药片|药丸|片药|?片|?丸|?粒药"),
            ("剂量", "剂量|用量|?一剂|?剂"),
            ("血", "血"),
            ("怀孕", "怀孕|孕妇|有孕|?孕"),
            ("左", "左"),
            ("右", "右"),
        ],
        not: "不|没|無|无|别|勿|未|非|免|禁|忌",
        but: "",
        out: &["对不起", "不好意思", "不客气", "不舒服", "不适", "不良", "非常", "别的", "特别", "分别", "性别", "级别", "不同", "不错", "差不多", "不仅", "不但", "不管", "不过，", "吃奶", "喂奶", "不久", "不断", "要不要", "是不是", "能不能", "可不可以", "会不会", "有没有", "好不好", "行不行", "对不对", "无线", "免费", "左右", "药店", "药房", "药剂师", "蛋糕", "蛋白", "奶奶", "无论", "未来"],
    },
    Words {
        code: "id",
        joined: false,
        things: [
            ("kacang tanah", "kacang tanah"),
            ("kacang (almon, mete)", "!kacang tanah|!kacang polong|!kacang hijau|!kacang merah|!kacang kedelai|!kacang panjang|kacang|kacang kacangan"),
            ("telur", "telur*"),
            ("susu", "susu*"),
            ("ikan", "ikan*"),
            ("kerang", "kerang*|makanan laut|krustasea|?udang"),
            ("gandum", "gandum*|terigu"),
            ("alergi", "alergi*"),
            ("obat", "obat*|?pengobatan"),
            ("tablet", "tablet*|pil|pilnya"),
            ("dosis", "dosis*|takaran*"),
            ("darah", "darah*|berdarah*|pendarahan*|perdarahan*"),
            ("hamil", "hamil*|kehamilan*"),
            ("kiri", "kiri*"),
            ("kanan", "kanan*"),
        ],
        not: "tidak|tdk|bukan|jangan|tanpa|belum|tak|tiada|dilarang|hindari|menghindari|enggak|nggak",
        but: "",
        out: &["obat nyamuk"],
    },
    Words {
        code: "ms",
        joined: false,
        things: [
            ("kacang tanah", "kacang tanah"),
            ("kacang (badam, gajus)", "!kacang tanah|!kacang polong|!kacang hijau|!kacang merah|!kacang kedelai|!kacang panjang|kacang|kacang kacangan|kekacang*"),
            ("telur", "telur*"),
            ("susu", "susu*"),
            ("ikan", "ikan*"),
            ("kerang", "kerang*|makanan laut|krustasea*|?udang"),
            ("gandum", "gandum*"),
            ("alahan", "alah|alahan*|alergi*"),
            ("ubat", "ubat*|?perubatan"),
            ("tablet", "tablet*|pil|pilnya"),
            ("dos", "dos|dosnya|sukatan*|?dosis"),
            ("darah", "darah*|berdarah*|pendarahan*"),
            ("hamil", "hamil*|mengandung|kehamilan*"),
            ("kiri", "kiri*"),
            ("kanan", "kanan*"),
        ],
        not: "tidak|tdk|bukan|jangan|tanpa|belum|tak|tiada|dilarang|hindari|menghindari|enggak|nggak|usah|elakkan|mengelakkan",
        but: "",
        out: &[],
    },
    Words {
        code: "cs",
        joined: false,
        things: [
            ("arašídy", "arašíd*|?arašík*|burák*|burské"),
            ("ořechy", "ořech*|oříšk*|ořeš*"),
            ("vejce", "vejce*|vejci*|vajec|vajíč*|vaječ*"),
            ("mléko", "mlék*|mléč*"),
            ("ryby", "ryb*"),
            ("korýši a měkkýši", "korýš*|měkkýš*|mořské plody|mořských plodů|mořským plodům|?mořsk*"),
            ("pšenice", "pšeni*"),
            ("alergie", "alergi*"),
            ("lék", "lék|léky|léku|léků|lékem|lékům|léčiv*|medikament*"),
            ("tablety", "tablet*|pilul*|prášk*|prášek"),
            ("dávka", "dávk*|dávek|dávkov*"),
            ("krev", "krev*|krve|krvi|krví|krvá*|krvav*"),
            ("těhotná", "těhot*"),
            ("vlevo", "vlevo|doleva|nalevo|zleva|levá|levé|levý|levou|levým|levém|levého|levo"),
            ("vpravo", "vpravo|doprava|napravo|zprava|pravá|pravé|pravý|pravou|pravým|pravém|pravého"),
        ],
        not: "ne*|bez|žádn*|nikdy|ani|nic|nikdo|vyhn*|vyhýb*",
        but: "nebo|než|nejb*|nejv*|nejm*|nejl*|nejn*|nejp*|nejr*|nejk*|nejh*|nejč*|nejz*|nejt*|nejen|nejdů*|nejdř*|nejdé*|nemoc*|neděl*|nebezp*|nechte|nechat|nechám|nehod*|nerv*|nebe|nevoln*|nedávno|neustál*|nesl|nesla|nesli|nesu|nese|neboť",
        out: &[],
    },
    Words {
        code: "es",
        joined: false,
        things: [
            ("cacahuetes", "cacahuete*|cacahuate*|maní|maníes"),
            ("frutos secos", "frutos secos|fruto seco|nuez|nueces"),
            ("huevos", "huevo*"),
            ("leche", "leche|leches|lácte*"),
            ("pescado", "pescad*|pez|peces"),
            ("marisco", "marisco*|crustáce*|molusco*"),
            ("trigo", "trigo*"),
            ("alergia", "alérgic*|alergi*"),
            ("medicamento", "medicamento*|medicina|medicinas|medicación|fármaco*|?remedio*"),
            ("pastillas", "pastilla*|comprimido*|tableta*|píldora*"),
            ("dosis", "dosis|dosific*"),
            ("sangre", "sangr*|sanguíne*|?arterial"),
            ("embarazada", "embaraz*"),
            ("izquierda", "izquierd*"),
            ("derecha", "derecha*|derecho|derechos"),
        ],
        not: "no|sin|nunca|jamás|ni|nada|ningún|ninguna|ninguno|tampoco|evit*",
        but: "",
        out: &[],
    },
    Words {
        code: "fr",
        joined: false,
        things: [
            ("cacahuètes", "cacahuèt*|cacahouèt*|arachide*"),
            ("fruits à coque", "noix|fruits à coque|fruit à coque|?noisette*"),
            ("œufs", "œuf*|oeuf*"),
            ("lait", "lait|laits|laiti*"),
            ("poisson", "poisson*"),
            ("crustacés et coquillages", "crustacé*|coquillage*|mollusque*|fruits de mer"),
            ("blé", "blé|blés|froment"),
            ("allergie", "allergi*"),
            ("médicament", "médicament*|?remède*"),
            ("comprimés", "comprimé*|cachet|cachets|pilule*|gélule*"),
            ("dose", "dose|doses|dosage*|posologie"),
            ("sang", "sang|saign*|sanguin*|?artériel*|?tension"),
            ("enceinte", "enceinte|enceintes|grossesse*"),
            ("gauche", "gauche*"),
            ("droite", "droite|droites|bras droit|côté droit|genou droit|œil droit|pied droit|?droit"),
        ],
        not: "ne|n|pas|sans|jamais|aucun*|rien|ni|non|évit*",
        but: "",
        out: &["tout droit", "noix de coco"],
    },
    Words {
        code: "nl",
        joined: false,
        things: [
            ("pinda's", "pinda*|aardnoot*|aardnoten"),
            ("noten", "noot|noten|nootje*|notenm*"),
            ("eieren", "ei|eieren|eitje*"),
            ("melk", "melk*|zuivel*"),
            ("vis", "vis|vissen|visge*|visjes|visje"),
            ("schaal- en schelpdieren", "schaaldier*|schelpdier*|zeevruchten|schelpvis*|?schelp*|?garnalen"),
            ("tarwe", "tarwe*"),
            ("allergisch", "allerg*"),
            ("medicijn", "medicijn*|geneesmiddel*|medicatie*"),
            ("tabletten", "tablet*|pil|pillen|pilletje*"),
            ("dosis", "dosis|doses|dosering*"),
            ("bloed", "bloed*"),
            ("zwanger", "zwanger*"),
            ("links", "links|linksaf|linker*"),
            ("rechts", "rechts|rechtsaf|rechter*"),
        ],
        not: "niet|geen|nooit|zonder|niets|nee|nergens|noch|vermijd*",
        but: "",
        out: &["aard noten"],
    },
    Words {
        code: "pt",
        joined: false,
        things: [
            ("amendoim", "amendoim|amendoins"),
            ("nozes e castanhas", "noz|nozes|castanha*|?oleaginosa*"),
            ("ovos", "ovo|ovos"),
            ("leite", "leite*|laticínio*"),
            ("peixe", "peixe*|pescado*"),
            ("crustáceos e moluscos", "crustáceo*|molusco*|marisco*|frutos do mar"),
            ("trigo", "trigo*"),
            ("alergia", "alérgic*|?aléric*|alergi*"),
            ("remédio", "remédio*|medicamento*|medicação|medicações"),
            ("comprimidos", "comprimido*|pílula*"),
            ("dose", "dose|doses|dosagem*"),
            ("sangue", "sangue*|sangra*|sanguíne*|?arterial"),
            ("grávida", "grávid*|gravidez|gestante*"),
            ("esquerda", "esquerd*"),
            ("direita", "direita|direitas|direito|direitos"),
        ],
        not: "não|sem|nunca|jamais|nem|nada|nenhum*|evit*",
        but: "",
        out: &[],
    },
    Words {
        code: "vi",
        joined: false,
        things: [
            ("đậu phộng", "đậu phộng|đậu phụng|đậu lạc|hạt lạc|lạc rang|dầu lạc|?lạc"),
            ("các loại hạt", "các loại hạt|quả hạch|hạt điều|hạnh nhân|!hạt nhựa|!hạt giống|?hạt"),
            ("trứng", "trứng"),
            ("sữa", "sữa"),
            ("cá", "cá"),
            ("tôm, cua, sò ốc", "hải sản|sò|ốc|giáp xác|động vật có vỏ|tôm cua|?tôm|?cua|?nghêu|?hến|?trai"),
            ("lúa mì", "lúa mì|bột mì|?mì"),
            ("dị ứng", "dị ứng"),
            ("thuốc", "thuốc"),
            ("viên thuốc", "viên thuốc|viên nén|!công viên|!nhân viên|!sinh viên|?viên"),
            ("liều lượng", "liều|liều lượng"),
            ("máu", "máu|?huyết"),
            ("mang thai", "mang thai|có thai|có bầu|bà bầu|thai kỳ"),
            ("bên trái", "bên trái|rẽ trái|quẹo trái|tay trái|phía trái|sang trái|mắt trái|chân trái|tai trái|gối trái|?trái"),
            ("bên phải", "bên phải|rẽ phải|quẹo phải|tay phải|phía phải|sang phải|mắt phải|chân phải|tai phải|gối phải"),
        ],
        not: "không|đừng|chưa|chẳng|chớ|tránh|cấm",
        but: "",
        out: &["không?", "không ạ?", "chưa?", "hay không", "không khí", "hàng không", "không gian", "cá nhân", "cá ngựa", "hiệu thuốc", "nhà thuốc", "thuốc lá"],
    },
    Words {
        code: "tr",
        joined: false,
        things: [
            ("yer fıstığı", "fıstık*|fıstığ*"),
            ("kuruyemiş", "kuruyemiş*|fındık*|fındığ*|ceviz*|sert kabuklu*"),
            ("yumurta", "yumurta*"),
            ("süt", "süt|sütü|süte|sütlü|sütün|sütten|sütle|sütsüz|süt*"),
            ("balık", "balık*|balığ*"),
            ("kabuklu deniz ürünleri", "kabuklu*|deniz ürün*|midye*|?karides*"),
            ("buğday", "buğday*"),
            ("alerji", "alerji*"),
            ("ilaç", "ilaç*|ilac*"),
            ("tablet", "tablet*|hap|hapı|haplar*|hapını|hapım*"),
            ("doz", "doz|dozu*|dozun*|doza|dozda|dozaj*|dozlar*"),
            ("kan", "kan|kanı|kana|kanın|kanım*|kanama*|kanıyor*|kanda|kandan|kanlı"),
            ("hamile", "hamile*|gebe*"),
            ("sol", "sol|sola|solda|soldan|soldaki|solunuz*|solum*"),
            ("sağ", "sağ|sağa|sağda|sağdan|sağdaki|sağınız*|sağım*"),
        ],
        not: "*mayın*|*meyin*|*masın*|*mesin*|*mayan*|*meyen*|*maz|*mez|*mazsa*|*mezse*|*mazsın*|*mezsin*|*mıyor*|*miyor*|*muyor*|*müyor*|*madı*|*medi*|*mamalı*|*memeli*|*mayacak*|*meyecek*|*mamış*|*memiş*|*mam|*mem|*madan|*meden|*mayınız|*meyiniz|değil*|yok*|asla|hayır|hiç*|*sız|*siz|*suz|*süz|*sızım|*sizim|kaçın*",
        but: "tamam|hamam|siz|medik*|yoksa|temiz|deniz|yokuş*|problem*",
        out: &[],
    },
    Words {
        code: "ru",
        joined: false,
        things: [
            ("арахис", "арахис*|земляной орех|земляные орехи"),
            ("орехи", "!земляной орех|!земляные орехи|орех*"),
            ("яйца", "яйц*|яиц*|яичн*"),
            ("молоко", "молок*|молоч*"),
            ("рыба", "рыб*"),
            ("моллюски и ракообразные", "моллюск*|ракообразн*|морепродукт*"),
            ("пшеница", "пшени*"),
            ("аллергия", "аллерг*"),
            ("лекарство", "лекарств*|препарат*|медикамент*"),
            ("таблетки", "таблет*|пилюл*"),
            ("доза", "доза|дозы|дозу|дозе|дозой|дозиров*|доз"),
            ("кровь", "кровь*|крови*|кровью|кровот*|кровоточ*|кровян*|?давлени*"),
            ("беременна", "беремен*"),
            ("налево", "налево|слева|влево|левый|левая|левое|левую|левой|левого|левом|левым|левым"),
            ("направо", "направо|справа|вправо|правый|правая|правое|правую|правой|правого|правом|правым"),
        ],
        not: "не|нет|без|никогда|ни|нельзя|ничего|никак*|избега*",
        but: "",
        out: &[],
    },
    Words {
        code: "uk",
        joined: false,
        things: [
            ("арахіс", "арахіс*"),
            ("горіхи", "горіх*"),
            ("яйця", "яйц*|яєць|яєчн*|яєчк*"),
            ("молоко", "молок*|молоч*"),
            ("риба", "риб*"),
            ("молюски і ракоподібні", "молюск*|ракоподібн*|морепродукт*"),
            ("пшениця", "пшени*"),
            ("алергія", "алерг*"),
            ("ліки", "ліки|ліків|лікам*|ліками|ліках|препарат*|медикамент*|лікарськ*|?лікувальн*|?лік"),
            ("таблетки", "таблет*|пігул*"),
            ("доза", "доза|дози|дозу|дозі|дозою|дозув*|доз"),
            ("кров", "кров|крові*|кровот*|кровоточ*|кривав*|кров'ян*|?тиск*"),
            ("вагітна", "вагітн*"),
            ("ліворуч", "ліворуч|зліва|наліво|вліво|?ліво|лівий|ліва|ліве|ліву|лівої|лівій|лівого|лівому|лівим"),
            ("праворуч", "праворуч|справа|направо|вправо|правий|права|праве|праву|правої|правій|правого|правому|правим"),
        ],
        not: "не|ні|немає|нема|без|ніколи|жодн*|нічого|уника*|неможна",
        but: "",
        out: &[],
    },
    Words {
        code: "ar",
        joined: false,
        things: [
            ("الفول السوداني", "فول سوداني*|فستق سوداني"),
            ("المكسرات", "مكسرات|جوز|?بندق|?لوز"),
            ("البيض", "بيض|بيضه|بيضا|بيضات"),
            ("الحليب", "حليب*|لبن|البان"),
            ("السمك", "سمك*|اسماك"),
            ("المحار والقشريات", "محار*|قشريات|ماكولات بحريه|رخويات"),
            ("القمح", "قمح"),
            ("حساسية", "حساسيه*|حساسي*|حساس|حساسه"),
            ("الدواء", "دواء*|دوائ*|ادويه*|?علاج"),
            ("الأقراص", "قرص*|اقراص*|حبه|حبوب|حبتين|حبتان|حبات"),
            ("الجرعة", "جرعه*|جرعات*|جرعت*"),
            ("الدم", "دم|دما|دمي|دمه|دموي*|دماء|نزيف*|ينزف*"),
            ("حامل", "حامل|حاملا|حمل|حملي"),
            ("يسار", "يسار*|ايسر|يسري|شمالا"),
            ("يمين", "يمين*|ايمن|يمني"),
        ],
        not: "لا|عدم|ليس|ليست|لست|لم|لن|بدون|دون|غير|بلا|تجنب*|ممنوع*|خالي|خاليه|يخلو|تخلو",
        but: "",
        out: &[],
    },
    Words {
        code: "ko",
        joined: false,
        things: [
            ("땅콩", "땅콩*"),
            ("견과류", "견과*|?너트*"),
            ("계란", "계란*|달걀*"),
            ("우유", "우유*|유제품*"),
            ("생선", "생선*|물고기*|어류*"),
            ("새우, 게, 조개", "갑각류*|조개*|해산물*|해물*|패류*|?새우*"),
            ("밀", "밀|밀이|밀은|밀을|밀에|밀가루*|소맥*"),
            ("알레르기", "알레르기*|알러지*"),
            ("약", "약|약을|약이|약은|약도|약에|약과|약물*|의약품*|복용약*"),
            ("알약", "알약*|정제*|?알|?알을|?정|?정을|?약을|?약"),
            ("복용량", "복용량*|용량*|투여량*|회분*|?복용*"),
            ("피", "피가|피를|피는|피|혈액*|출혈*|혈뇨*|혈압*|피나*"),
            ("임신", "임신*|임산부*|임부*"),
            ("왼쪽", "왼*|좌회전*|좌측*"),
            ("오른쪽", "오른*|우회전*|우측*"),
        ],
        not: "*않*|*못*|*없*|*아니*|*아닙*|*아닌*|안|*마세요*|*마십시오*|*말아*|*말고*|*빼*|*금지*|*피하*|*피해*|마",
        but: "아니면|피해자*",
        out: &[],
    },
    Words {
        code: "ja",
        joined: true,
        things: [
            ("ピーナッツ", "ピーナッツ|ピーナツ|落花生"),
            ("ナッツ", "!ピーナッツ|ナッツ|木の実"),
            ("卵", "卵|玉子|たまご|?タマゴ"),
            ("牛乳", "牛乳|ミルク|乳製品|?乳"),
            ("魚", "魚"),
            ("エビ、カニ、貝", "貝|甲殻類|エビ|海老|カニ|?シーフード|?海鮮|?魚介"),
            ("小麦", "小麦"),
            ("アレルギー", "アレルギー"),
            ("薬", "薬"),
            ("錠剤", "錠|?薬|?タブレット"),
            ("用量", "用量|服用量|投与量|分量|?量"),
            ("血", "血"),
            ("妊娠", "妊娠|妊婦"),
            ("左", "左"),
            ("右", "右"),
        ],
        not: "ない|ません|なし|無し|抜き|禁止|遠慮|避け|禁め|いいえ|ずに|無い|不要|だめ|ダメ|控え|なく",
        but: "",
        out: &["なければなりません", "なければならない", "なければいけません", "なければいけない", "なくてはなりません", "なくてはならない", "なくてはいけません", "なくてはいけない", "ないといけません", "ないといけない", "危ない", "少ない", "すみません", "かもしれません", "かもしれない", "ませんか", "無くし", "なくし", "薬局", "薬剤師", "左右", "金魚"],
    },
];

fn words(t: &Tongue) -> Option<&'static Words> {
    WORDS.iter().find(|w| w.code == t.code)
}

/// The fixed words of a language, as shown
pub fn shown(t: &Tongue) -> Vec<String> {
    words(t).map(|w| w.things.iter().map(|t| t.0.to_string()).chain(numbers::words(t)).collect()).unwrap_or_default()
}

/// One sentence, made plain for looking
struct Sentence {
    text: String,
    words: Vec<String>,
}

fn sentences(w: &Words, text: &str) -> Vec<Sentence> {
    let mut text = plain(text);
    if w.code == "en" {
        text = text.replace("n't", " not").replace("-free", " without");
    }
    for out in w.out {
        // not nothing: the two beside it must not become one word
        text = text.replace(out, if w.joined { "|" } else { " | " });
    }
    text.split(['.', '!', '?', '。', '！', '？', '؟', '\n'])
        .filter(|s| !s.trim().is_empty())
        .map(|s| Sentence { text: s.into(), words: split(s) })
        .collect()
}

fn split(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(Into::into).collect()
}

// lower case; Arabic without its vowel marks and with one form of each letter
pub(crate) fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '\u{307}' | '\u{301}' | '\u{64b}'..='\u{652}' | '\u{640}'))
        .map(|c| match c {
            '’' => '\'',
            'أ' | 'إ' | 'آ' => 'ا',
            'ة' => 'ه',
            'ى' => 'ي',
            c => c,
        })
        .collect()
}

impl Sentence {
    fn has(&self, w: &Words, patterns: &str, said: bool) -> bool {
        let mut text = self.text.clone();
        for other in patterns.split('|').filter_map(|p| p.strip_prefix('!')) {
            text = text.replace(other, if w.joined { "|" } else { " | " });
        }
        let left = Sentence { words: split(&text), text };
        patterns.split('|').filter(|p| !p.starts_with('!')).any(|p| match p.strip_prefix('?') {
            Some(p) => !said && left.one(w, p),
            None => left.one(w, p),
        })
    }

    fn one(&self, w: &Words, pattern: &str) -> bool {
        if w.joined {
            return self.text.contains(pattern);
        }
        let parts: Vec<&str> = pattern.split(' ').collect();
        self.words.windows(parts.len()).any(|at| at.iter().zip(&parts).all(|(word, p)| fits(w, word, p)))
    }

    fn not(&self, w: &Words) -> bool {
        if w.joined {
            return self.has(w, w.not, false);
        }
        self.words.iter().any(|word| w.not.split('|').any(|p| fits(w, word, p)) && !w.but.split('|').any(|p| fits(w, word, p)))
    }
}

fn fits(w: &Words, word: &str, pattern: &str) -> bool {
    fits_in(w.code, word, pattern)
}

pub(crate) fn fits_in(code: &str, word: &str, pattern: &str) -> bool {
    if code == "ar" {
        // "and", "with", "for", "the" are written on the word
        let mut word = word;
        loop {
            if like(word, pattern) {
                return true;
            }
            let Some(less) = ["ال", "لل", "و", "ف", "ب", "ك", "ل"].iter().find_map(|p| word.strip_prefix(p)).filter(|l| l.chars().count() > 1) else { return false };
            word = less;
        }
    }
    like(word, pattern)
}

fn like(word: &str, pattern: &str) -> bool {
    match (pattern.strip_prefix('*'), pattern.strip_suffix('*')) {
        (Some(p), Some(_)) => word.contains(p.trim_end_matches('*')),
        (Some(p), None) => word.ends_with(p),
        (None, Some(p)) => word.starts_with(p),
        (None, None) => word == pattern,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn about(from: &str, said: &str, to: &str, made: &str) -> Vec<(&'static str, bool)> {
        doubts(Tongue::of(from).unwrap(), said, Tongue::of(to).unwrap(), made).into_iter().map(|d| (d.thing, d.not)).collect()
    }

    #[test]
    fn the_last_words_said_have_no_sign_yet() {
        let (en, zh) = (Tongue::of("en").unwrap(), Tongue::of("zh").unwrap());
        assert_eq!(so_far(en, "He is allergic to peanuts", zh, "他过敏", ""), (vec![], Sure::Perhaps));
        assert_eq!(so_far(en, "He is allergic to peanuts and we need", zh, "他对苹果过敏，我们", "").0.len(), 1);
        // a number that nobody said is wrong at once
        assert!(so_far(en, "It costs forty", zh, "它要五十", "").0.is_empty());
        let (shown, sure) = so_far(en, "It costs forty", zh, "它要五十", "它要五十");
        assert!(sure == Sure::Wrong && shown.len() == 1);
        assert_eq!(settled("两匹马", true), "");
        assert_eq!(settled("one two three four ", false), "one");
    }

    #[test]
    fn a_wrong_or_missing_word_is_doubted() {
        for (said, to, made, thing) in [
            ("Peanuts too. It is serious.", "es", "Las manzanas también. Es algo serio.", "peanuts"),
            ("Peanuts too. It is serious.", "ru", "Ананасы тоже. Это серьезно.", "peanuts"),
            ("I am allergic to peanuts.", "nl", "Ik ben allergisch voor aardpeper.", "peanuts"),
            ("I am allergic to peanuts.", "tr", "Peanoteye alerjim.", "peanuts"),
            ("Turn right after the bridge.", "vi", "Rẽ trái sau cầu.", "right"),
            ("Do not turn left here.", "ar", "لا تدير اليمين هنا.", "left"),
            ("I take one tablet twice a day.", "fr", "Je prends une tablette deux fois par jour.", "tablets"),
        ] {
            assert_eq!(about("en", said, to, made), [(thing, false)], "{made}");
        }
    }

    #[test]
    fn a_not_on_one_side_alone_is_doubted() {
        assert_eq!(about("en", "No peanuts, please.", "ko", "땅콩은 괜찮아요."), [("peanuts", true)]);
        assert_eq!(about("en", "I eat fish.", "zh", "我不吃鱼。"), [("fish", true)]);
        assert_eq!(about("zh", "我没有怀孕。", "en", "I am pregnant."), [("pregnant", true)]);
        for (said, to, made) in [
            ("No peanuts, please.", "zh", "请不要有花生。"),
            ("I can't eat eggs.", "tr", "Yumurta yiyemem."),
            ("Do not turn left here.", "cs", "Tady neotáčejte vlevo."),
            ("Is there milk in it?", "vi", "Trong đó có sữa không?"),
            ("You must take this medicine.", "ja", "この薬を飲まなければなりません。"),
        ] {
            assert_eq!(about("en", said, to, made), [], "{made}");
        }
    }

    #[test]
    fn what_only_looks_like_one_is_left_alone() {
        for said in ["You are right.", "Right now, please.", "The train has left.", "All right, we left early.", "This is a doughnut."] {
            assert_eq!(about("en", said, "es", "Nada."), [], "{said}");
        }
        assert_eq!(about("ru", "Мне нужна кровать.", "en", "I need a bed."), []);
        assert_eq!(about("ko", "예약했어요.", "en", "I have a reservation."), []);
        assert_eq!(about("vi", "Tôi phải đi.", "en", "I have to go."), []);
        assert_eq!(about("en", "Peanuts", "es", ""), []);
    }

    #[test]
    fn the_phrase_offered_says_what_was_said() {
        let offered = |said: &str| doubts(Tongue::of("en").unwrap(), said, Tongue::of("es").unwrap(), "Algo.")[0].phrase;
        assert_eq!(offered("Peanuts too."), Some("allergic"));
        assert_eq!(offered("No milk, please."), Some("without"));
        assert_eq!(offered("I am not allergic to milk."), None);
        assert_eq!(offered("Where is my medicine?"), None);
    }

    // the fixed phrases say it as it should be said, in all of the languages
    #[test]
    fn no_fixed_phrase_is_doubted_and_every_language_has_its_words() {
        let script = include_str!("../../web/screens/translate/phrases.js");
        let all = |code: &str| -> Vec<String> {
            let line = script.lines().find_map(|l| l.trim().strip_prefix(&format!("{code}: "))).unwrap();
            serde_json::from_str(line.trim_end_matches(',')).unwrap()
        };
        assert_eq!(WORDS.len(), commonty_translate::tongues::TONGUES.len());
        for w in &WORDS {
            for (_, patterns) in w.things.iter().chain([&("", w.not), &("", w.but)]) {
                assert_eq!(plain(patterns), *patterns, "{}", w.code);
            }
            for (shown, patterns) in w.things {
                assert!(sentences(w, shown).iter().any(|s| s.has(w, patterns, false)), "{} {shown}", w.code);
            }
        }
        let mut wrong = Vec::new();
        for (from, to) in WORDS.iter().flat_map(|a| WORDS.iter().map(move |b| (a, b))) {
            for (said, made) in all(from.code).iter().zip(all(to.code)) {
                for d in about(from.code, said, to.code, &made) {
                    wrong.push(format!("{} {} {said} / {made} {d:?}", from.code, to.code));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        // and each allergen's phrases do have their word
        for (i, thing) in THINGS[..7].iter().enumerate() {
            for w in &WORDS {
                for at in [25 + i, 32 + i] {
                    let phrase = &all(w.code)[at];
                    assert!(sentences(w, phrase).iter().any(|s| s.has(w, w.things[i].1, true)), "{thing}: {phrase}");
                }
            }
        }
    }
}
