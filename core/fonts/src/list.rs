//! The list: each font is there for a reason, its kind and its letters.

/// What a font is for, the picker's headings
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Sans, Serif, Rounded, Condensed, Typewriter, Handwriting, Brush, Poster, Comic }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script { Latin, Cyrillic, Greek, Hebrew, Arabic, Chinese, Japanese, Korean }

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Sans => "sans", Kind::Serif => "serif", Kind::Rounded => "rounded", Kind::Condensed => "condensed", Kind::Typewriter => "typewriter",
            Kind::Handwriting => "handwriting", Kind::Brush => "brush", Kind::Poster => "poster", Kind::Comic => "comic",
        }
    }
}

impl Script {
    pub fn name(self) -> &'static str {
        match self {
            Script::Latin => "latin", Script::Cyrillic => "cyrillic", Script::Greek => "greek", Script::Hebrew => "hebrew",
            Script::Arabic => "arabic", Script::Chinese => "chinese", Script::Japanese => "japanese", Script::Korean => "korean",
        }
    }
}

/// Where a font's bytes are: in the app, or among Commonty's release files
#[derive(Clone, Copy, Debug)]
pub enum Where {
    Here(&'static [u8]),
    Fetched { size: u64, sha256: &'static str },
}

/// One file and the weights it draws; two numbers that differ: any between
#[derive(Clone, Copy, Debug)]
pub struct File {
    pub name: &'static str,
    pub weights: (u16, u16),
    pub at: Where,
}

#[derive(Clone, Copy, Debug)]
pub struct Family {
    /// what a picture, a page or a program names it by; never changed
    pub id: &'static str,
    pub name: &'static str,
    pub kind: Kind,
    pub scripts: &'static [Script],
    pub files: &'static [File],
}

impl Family {
    /// The file nearest to `weight`
    pub fn file(&self, weight: u16) -> &'static File {
        let far = |f: &File| f.weights.0.saturating_sub(weight) + weight.saturating_sub(f.weights.1);
        self.files.iter().min_by_key(|f| far(f)).unwrap_or(&FAMILIES[0].files[0])
    }
    /// The weight it is drawn at when `weight` is asked for
    pub fn weight(&self, weight: u16) -> u16 {
        let f = self.file(weight);
        weight.clamp(f.weights.0, f.weights.1)
    }
    /// Lightest to heaviest
    pub fn weights(&self) -> (u16, u16) {
        (self.files.iter().map(|f| f.weights.0).min().unwrap_or(400), self.files.iter().map(|f| f.weights.1).max().unwrap_or(400))
    }
}

/// Where the large ones are put up, each as `<file's name>.ttf`: a release of
/// our own, as the translator's models have (app/core apps.rs). Other files
/// get another tag
pub const RELEASE: &str = "https://github.com/David-Bascom05/Commonty/releases/download/fonts-1/";

/// The app's own font, its weight from 100 to 900
pub const PUBLIC_SANS: &[u8] = include_bytes!("../files/PublicSans.ttf");

pub fn families() -> &'static [Family] { FAMILIES }
pub fn family(id: &str) -> Option<&'static Family> { FAMILIES.iter().find(|f| f.id == id) }

const FAMILIES: &[Family] = &[
    Family { id: "public-sans", name: "Public Sans", kind: Kind::Sans, scripts: &[Script::Latin], files: &[File { name: "PublicSans", weights: (100, 900), at: Where::Here(PUBLIC_SANS) }] },
    Family { id: "inter", name: "Inter", kind: Kind::Sans, scripts: &[Script::Latin, Script::Cyrillic, Script::Greek], files: &[File { name: "Inter", weights: (100, 900), at: Where::Here(include_bytes!("../files/Inter.ttf")) }] },
    Family { id: "montserrat", name: "Montserrat", kind: Kind::Sans, scripts: &[Script::Latin, Script::Cyrillic], files: &[File { name: "Montserrat", weights: (100, 900), at: Where::Here(include_bytes!("../files/Montserrat.ttf")) }] },
    Family { id: "josefin-sans", name: "Josefin Sans", kind: Kind::Sans, scripts: &[Script::Latin], files: &[File { name: "JosefinSans", weights: (100, 700), at: Where::Here(include_bytes!("../files/JosefinSans.ttf")) }] },
    Family { id: "nunito", name: "Nunito", kind: Kind::Rounded, scripts: &[Script::Latin, Script::Cyrillic], files: &[File { name: "Nunito", weights: (200, 1000), at: Where::Here(include_bytes!("../files/Nunito.ttf")) }] },
    Family { id: "fredoka", name: "Fredoka", kind: Kind::Rounded, scripts: &[Script::Latin, Script::Hebrew], files: &[File { name: "Fredoka", weights: (300, 700), at: Where::Here(include_bytes!("../files/Fredoka.ttf")) }] },
    Family { id: "oswald", name: "Oswald", kind: Kind::Condensed, scripts: &[Script::Latin, Script::Cyrillic], files: &[File { name: "Oswald", weights: (200, 700), at: Where::Here(include_bytes!("../files/Oswald.ttf")) }] },
    Family { id: "bebas-neue", name: "Bebas Neue", kind: Kind::Condensed, scripts: &[Script::Latin], files: &[File { name: "BebasNeue", weights: (400, 400), at: Where::Here(include_bytes!("../files/BebasNeue.ttf")) }] },
    Family { id: "lora", name: "Lora", kind: Kind::Serif, scripts: &[Script::Latin, Script::Cyrillic], files: &[File { name: "Lora", weights: (400, 700), at: Where::Here(include_bytes!("../files/Lora.ttf")) }] },
    Family { id: "playfair-display", name: "Playfair Display", kind: Kind::Serif, scripts: &[Script::Latin, Script::Cyrillic], files: &[File { name: "PlayfairDisplay", weights: (400, 900), at: Where::Here(include_bytes!("../files/PlayfairDisplay.ttf")) }] },
    Family { id: "eb-garamond", name: "EB Garamond", kind: Kind::Serif, scripts: &[Script::Latin, Script::Cyrillic, Script::Greek], files: &[File { name: "EBGaramond", weights: (400, 800), at: Where::Here(include_bytes!("../files/EBGaramond.ttf")) }] },
    Family { id: "cinzel", name: "Cinzel", kind: Kind::Serif, scripts: &[Script::Latin], files: &[File { name: "Cinzel", weights: (400, 900), at: Where::Here(include_bytes!("../files/Cinzel.ttf")) }] },
    Family { id: "roboto-slab", name: "Roboto Slab", kind: Kind::Serif, scripts: &[Script::Latin, Script::Cyrillic, Script::Greek], files: &[File { name: "RobotoSlab", weights: (100, 900), at: Where::Here(include_bytes!("../files/RobotoSlab.ttf")) }] },
    Family { id: "courier-prime", name: "Courier Prime", kind: Kind::Typewriter, scripts: &[Script::Latin], files: &[File { name: "CourierPrime", weights: (400, 400), at: Where::Here(include_bytes!("../files/CourierPrime.ttf")) }, File { name: "CourierPrime-Bold", weights: (700, 700), at: Where::Here(include_bytes!("../files/CourierPrime-Bold.ttf")) }] },
    Family { id: "caveat", name: "Caveat", kind: Kind::Handwriting, scripts: &[Script::Latin, Script::Cyrillic], files: &[File { name: "Caveat", weights: (400, 700), at: Where::Here(include_bytes!("../files/Caveat.ttf")) }] },
    Family { id: "patrick-hand", name: "Patrick Hand", kind: Kind::Handwriting, scripts: &[Script::Latin], files: &[File { name: "PatrickHand", weights: (400, 400), at: Where::Here(include_bytes!("../files/PatrickHand.ttf")) }] },
    Family { id: "amatic-sc", name: "Amatic SC", kind: Kind::Handwriting, scripts: &[Script::Latin, Script::Cyrillic, Script::Hebrew], files: &[File { name: "AmaticSC", weights: (400, 400), at: Where::Here(include_bytes!("../files/AmaticSC.ttf")) }, File { name: "AmaticSC-Bold", weights: (700, 700), at: Where::Here(include_bytes!("../files/AmaticSC-Bold.ttf")) }] },
    Family { id: "dancing-script", name: "Dancing Script", kind: Kind::Handwriting, scripts: &[Script::Latin], files: &[File { name: "DancingScript", weights: (400, 700), at: Where::Here(include_bytes!("../files/DancingScript.ttf")) }] },
    Family { id: "great-vibes", name: "Great Vibes", kind: Kind::Handwriting, scripts: &[Script::Latin, Script::Cyrillic], files: &[File { name: "GreatVibes", weights: (400, 400), at: Where::Here(include_bytes!("../files/GreatVibes.ttf")) }] },
    Family { id: "pacifico", name: "Pacifico", kind: Kind::Brush, scripts: &[Script::Latin, Script::Cyrillic], files: &[File { name: "Pacifico", weights: (400, 400), at: Where::Here(include_bytes!("../files/Pacifico.ttf")) }] },
    Family { id: "kaushan-script", name: "Kaushan Script", kind: Kind::Brush, scripts: &[Script::Latin], files: &[File { name: "KaushanScript", weights: (400, 400), at: Where::Here(include_bytes!("../files/KaushanScript.ttf")) }] },
    Family { id: "caveat-brush", name: "Caveat Brush", kind: Kind::Brush, scripts: &[Script::Latin], files: &[File { name: "CaveatBrush", weights: (400, 400), at: Where::Here(include_bytes!("../files/CaveatBrush.ttf")) }] },
    Family { id: "lobster", name: "Lobster", kind: Kind::Brush, scripts: &[Script::Latin, Script::Cyrillic], files: &[File { name: "Lobster", weights: (400, 400), at: Where::Here(include_bytes!("../files/Lobster.ttf")) }] },
    Family { id: "anton", name: "Anton", kind: Kind::Poster, scripts: &[Script::Latin], files: &[File { name: "Anton", weights: (400, 400), at: Where::Here(include_bytes!("../files/Anton.ttf")) }] },
    Family { id: "abril-fatface", name: "Abril Fatface", kind: Kind::Poster, scripts: &[Script::Latin], files: &[File { name: "AbrilFatface", weights: (400, 400), at: Where::Here(include_bytes!("../files/AbrilFatface.ttf")) }] },
    Family { id: "righteous", name: "Righteous", kind: Kind::Poster, scripts: &[Script::Latin], files: &[File { name: "Righteous", weights: (400, 400), at: Where::Here(include_bytes!("../files/Righteous.ttf")) }] },
    Family { id: "bangers", name: "Bangers", kind: Kind::Comic, scripts: &[Script::Latin], files: &[File { name: "Bangers", weights: (400, 400), at: Where::Here(include_bytes!("../files/Bangers.ttf")) }] },
    Family { id: "comic-neue", name: "Comic Neue", kind: Kind::Comic, scripts: &[Script::Latin], files: &[File { name: "ComicNeue", weights: (400, 400), at: Where::Here(include_bytes!("../files/ComicNeue.ttf")) }, File { name: "ComicNeue-Bold", weights: (700, 700), at: Where::Here(include_bytes!("../files/ComicNeue-Bold.ttf")) }] },
    Family { id: "cairo", name: "Cairo", kind: Kind::Sans, scripts: &[Script::Latin, Script::Arabic], files: &[File { name: "Cairo", weights: (200, 1000), at: Where::Here(include_bytes!("../files/Cairo.ttf")) }] },
    Family { id: "heebo", name: "Heebo", kind: Kind::Sans, scripts: &[Script::Latin, Script::Hebrew], files: &[File { name: "Heebo", weights: (100, 900), at: Where::Here(include_bytes!("../files/Heebo.ttf")) }] },
    Family { id: "noto-sans-sc", name: "Noto Sans SC 思源黑体", kind: Kind::Sans, scripts: &[Script::Latin, Script::Chinese], files: &[File { name: "NotoSansSC", weights: (100, 900), at: Where::Fetched { size: 17772300, sha256: "a3041811a78c361b1de50f953c805e0244951c21c5bd412f7232ef0d899af0da" } }] },
    Family { id: "noto-serif-sc", name: "Noto Serif SC 思源宋体", kind: Kind::Serif, scripts: &[Script::Latin, Script::Chinese], files: &[File { name: "NotoSerifSC", weights: (200, 900), at: Where::Fetched { size: 25125512, sha256: "050080d9255a86808f2945bffac582b31ef32bc36411ce29563b4961670c66f9" } }] },
    Family { id: "ma-shan-zheng", name: "Ma Shan Zheng 马善政毛笔", kind: Kind::Handwriting, scripts: &[Script::Latin, Script::Chinese], files: &[File { name: "MaShanZheng", weights: (400, 400), at: Where::Fetched { size: 5857936, sha256: "6d2546bb189c732a8ca29af9e22457b152387d158aa459e4ac2ce1e51788b7fb" } }] },
    Family { id: "zcool-kuaile", name: "ZCOOL KuaiLe 站酷快乐体", kind: Kind::Comic, scripts: &[Script::Latin, Script::Chinese], files: &[File { name: "ZCOOLKuaiLe", weights: (400, 400), at: Where::Fetched { size: 1514968, sha256: "812a6fc1fe54b6d73a419245c32dfeba8aa33104d5be90d1cf6af082007cb71d" } }] },
    Family { id: "zcool-qingke", name: "ZCOOL QingKe 站酷庆科黄油体", kind: Kind::Poster, scripts: &[Script::Latin, Script::Chinese], files: &[File { name: "ZCOOLQingKeHuangYou", weights: (400, 400), at: Where::Fetched { size: 8328684, sha256: "54f0c0df4308cd74cd0f2fd3494ae054dbc4a1fd6fa7d71f4807eb4cdd8b4136" } }] },
    Family { id: "noto-sans-jp", name: "Noto Sans JP 日本語", kind: Kind::Sans, scripts: &[Script::Latin, Script::Japanese], files: &[File { name: "NotoSansJP", weights: (100, 900), at: Where::Fetched { size: 9589900, sha256: "c2f3b4d463500a2ddcd3849cded1fceeb9fd6d1c32e6cbecd568453ba50fc68f" } }] },
    Family { id: "noto-sans-kr", name: "Noto Sans KR 한국어", kind: Kind::Sans, scripts: &[Script::Latin, Script::Korean], files: &[File { name: "NotoSansKR", weights: (100, 900), at: Where::Fetched { size: 10414588, sha256: "194018e6b2b293a7964f037b25c0249ce1418bc9ab3c971060a03aa57861e252" } }] },
];
