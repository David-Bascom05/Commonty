//! Monty in the editor (photos.md): a second way to the same tools, by the
//! requests agents and the CLI use (`photos.select`, `photos.edit`). Nothing
//! is saved by any of them, and each is one step that Undo takes back; what
//! would be taken out is shown first and waits for the person's own press.
//!
//! Plain requests are understood here, with no model at all: `heard`. What
//! it does not understand goes to whoever answers as Monty.
use commonty_monty_api::manifest::{Action, Effect, Param, ParamType};
use commonty_monty_api::phrasings::{p, Phrasing};
use commonty_monty_api::rows::action;

pub const SELECT: &str = "photos.select-in";
pub const TAKE_OUT: &str = "photos.take-out";
pub const BACKGROUND: &str = "photos.background";
pub const SHARPER: &str = "photos.sharper";
pub const LIGHT: &str = "photos.light";
/// They are there only while a photo is open in the editor.
pub const ALL: [&str; 5] = [SELECT, TAKE_OUT, BACKGROUND, SHARPER, LIGHT];

/// A name of things in a photo is no longer.
const LONG: usize = 120;

pub(crate) fn actions() -> Vec<Action> {
    let what = || vec![Param::new("what", ParamType::Text { max: LONG as u32 })];
    let how = |v: &[&str]| vec![Param::new("how", ParamType::Enum { values: v.iter().map(|v| v.to_string()).collect() })];
    let edit = |id: &str, title: &str, about: &str, params| action(id, title, about, params, Effect::Change, "photos.edit", None, "photos");
    vec![
        action(SELECT, "Select in the photo", "Select things in the open photo by what they are, and show them", what(), Effect::Read, "photos.select", None, "photos"),
        edit(TAKE_OUT, "Take out of the photo", "Select things in the open photo to take them out; they are shown first, and go at the person's own press", what()),
        edit(BACKGROUND, "Change the background", "Blur what is behind the subject of the open photo, make it white or black, or put its own back", how(&["blur", "white", "black", "own"])),
        edit(SHARPER, "Make the photo clearer", "Make the open photo clearer where it is blurred", vec![]),
        edit(LIGHT, "Make the photo lighter or darker", "Make the open photo a little lighter or darker", how(&["lighter", "darker"])),
    ]
}

/// What a message plainly asks for in the open photo: an action and its
/// arguments, in English or Chinese. None: it may mean something else.
pub fn heard(message: &str) -> Option<(&'static str, Vec<(&'static str, String)>)> {
    let low = message.trim().to_lowercase();
    if low.chars().count() > LONG || low.chars().any(char::is_control) { return None; }
    let said = low.trim_matches(|c: char| c.is_whitespace() || ".!?。！？，,~".contains(c));
    if said.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) { chinese(said) } else { english(said) }
}

fn just(id: &'static str) -> Option<(&'static str, Vec<(&'static str, String)>)> { Some((id, vec![])) }
fn with(id: &'static str, name: &'static str, v: &str) -> Option<(&'static str, Vec<(&'static str, String)>)> { Some((id, vec![(name, v.into())])) }

// `s` without those of `all` it begins with, one after another
fn after<'a>(mut s: &'a str, all: &[&str]) -> &'a str {
    while let Some(r) = all.iter().find_map(|a| s.strip_prefix(a)) { s = r.trim_start(); }
    s
}
fn before<'a>(mut s: &'a str, all: &[&str]) -> &'a str {
    while let Some(r) = all.iter().find_map(|a| s.strip_suffix(a)) { s = r.trim_end(); }
    s
}

const PHOTO: [&str; 8] = ["the photo", "this photo", "the picture", "this picture", "the image", "this image", "this", "it"];

fn english(said: &str) -> Option<(&'static str, Vec<(&'static str, String)>)> {
    let s = before(after(said, &["hey monty", "monty", ",", "please ", "can you ", "could you ", "would you ", "i want to ", "just "]), &[" please", ",", " for me", " a bit", " a little", " a little bit", " now"]);
    // "make it brighter" and "brighter" are one
    let bare = PHOTO.iter().find_map(|p| s.strip_prefix("make ")?.strip_prefix(p)?.strip_prefix(' ')).unwrap_or(s);
    let bare = after(bare, &["a bit ", "a little bit ", "a little ", "slightly ", "much "]);
    let bare = PHOTO.iter().find_map(|p| bare.strip_suffix(p)?.strip_suffix(' ')).unwrap_or(bare);
    match bare {
        "brighter" | "lighter" | "brighten" | "lighten" | "brighten up" => return with(LIGHT, "how", "lighter"),
        "darker" | "darken" => return with(LIGHT, "how", "darker"),
        "sharper" | "clearer" | "sharpen" | "less blurry" | "unblur" | "deblur" => return just(SHARPER),
        _ => {}
    }
    match s {
        "it is too dark" | "it's too dark" | "too dark" => return with(LIGHT, "how", "lighter"),
        "it is too bright" | "it's too bright" | "too bright" => return with(LIGHT, "how", "darker"),
        "blur the background" | "blur background" | "make the background blurry" | "blur what is behind" | "blur everything behind" => return with(BACKGROUND, "how", "blur"),
        "make the background white" | "white background" | "put a white background" | "a white background" => return with(BACKGROUND, "how", "white"),
        "make the background black" | "black background" | "put a black background" | "a black background" => return with(BACKGROUND, "how", "black"),
        "put the background back" | "bring the background back" | "own background" | "original background" => return with(BACKGROUND, "how", "own"),
        _ => {}
    }
    let (id, what) = if let Some(w) = ["take out ", "remove ", "get rid of ", "erase ", "edit out ", "delete "].iter().find_map(|v| s.strip_prefix(v)) {
        (TAKE_OUT, w)
    } else if let Some(w) = s.strip_prefix("take ").and_then(|w| w.strip_suffix(" out").or_else(|| PHOTO[..6].iter().find_map(|p| w.strip_suffix(p)?.strip_suffix(" out of ")))) {
        (TAKE_OUT, w)
    } else {
        (SELECT, s.strip_prefix("select ")?)
    };
    let what = PHOTO[..6].iter().find_map(|p| ["from ", "in ", "out of "].iter().find_map(|o| what.strip_suffix(p)?.strip_suffix(o))).unwrap_or(what).trim();
    let what = after(what, &["all of ", "all ", "the ", "that ", "those ", "a ", "an ", "any "]);
    // a whole photo, an album or a tool is not a thing in the photo, nor is a second request
    let of = |w: &str| what.split(|c: char| !c.is_alphanumeric()).any(|x| x == w);
    const NOT: [&str; 39] = ["photo", "photos", "picture", "pictures", "image", "images", "video", "videos", "album", "albums", "file", "files", "it", "them", "this", "these", "everything", "selected", "selection", "last", "filter", "filters", "crop", "edit",
        "edits", "blur", "then", "make", "blurry", "favourites", "favorites", "brighter", "darker", "sharper", "account", "password", "tag", "caption", "me"];
    if what.is_empty() || what == "background" || NOT.iter().any(|w| of(w)) || (of("trash") && !what.contains("trash can")) { return None; }
    with(id, "what", &what.replace(" and the ", ", ").replace(" and ", ", "))
}

// what the model of words is asked in English: the things people photograph most
const THINGS: [(&str, &str); 34] = [
    ("后面的人", "people behind"), ("背后的人", "people behind"), ("背景里的人", "people behind"), ("背景中的人", "people behind"), ("路人", "people behind"), ("人群", "people"), ("人", "people"), ("天空", "sky"),
    ("文字", "text"), ("字", "text"), ("汽车", "car"), ("车", "car"), ("自行车", "bicycle"), ("摩托车", "motorcycle"), ("公交车", "bus"), ("狗", "dog"), ("猫", "cat"), ("鸟", "bird"), ("树", "tree"), ("花", "flower"), ("电线杆", "utility pole"),
    ("电线", "power line"), ("垃圾桶", "trash can"), ("垃圾", "litter"), ("椅子", "chair"), ("桌子", "table"), ("包", "bag"), ("帽子", "hat"), ("眼镜", "glasses"), ("雨伞", "umbrella"), ("牌子", "sign"), ("招牌", "sign"), ("杯子", "cup"), ("瓶子", "bottle"),
];
const COLOURS: [(&str, &str); 9] = [("红", "red"), ("蓝", "blue"), ("绿", "green"), ("黄", "yellow"), ("白", "white"), ("黑", "black"), ("橙", "orange"), ("粉", "pink"), ("灰", "grey")];

fn chinese(said: &str) -> Option<(&'static str, Vec<(&'static str, String)>)> {
    let s = before(after(said, &["monty", "，", ",", "请", "帮我", "麻烦", "你", "能不能", "可以"]), &["吗", "吧", "一下", "谢谢", "，", "了"]);
    let s = after(s, &["让", "把", "将"]);
    let bare = after(s, &["这张照片", "照片", "图片", "它", "变得", "变", "调", "更", "再"]);
    match before(bare, &["一点", "一些", "点"]) {
        "亮" | "太暗" => return with(LIGHT, "how", "lighter"),
        "暗" | "太亮" => return with(LIGHT, "how", "darker"),
        "清晰" | "清楚" | "锐化" => return just(SHARPER),
        _ => {}
    }
    match s {
        "背景虚化" | "虚化背景" | "模糊背景" | "背景模糊" => return with(BACKGROUND, "how", "blur"),
        "背景换成白色" | "背景变成白色" | "白色背景" | "换成白底" => return with(BACKGROUND, "how", "white"),
        "背景换成黑色" | "背景变成黑色" | "黑色背景" => return with(BACKGROUND, "how", "black"),
        "恢复背景" | "恢复原来的背景" => return with(BACKGROUND, "how", "own"),
        _ => {}
    }
    const OUT: [&str; 7] = ["去掉", "去除", "删掉", "移除", "抹掉", "擦掉", "弄掉"];
    let (id, what) = if let Some(w) = OUT.iter().find_map(|v| s.strip_prefix(v).or_else(|| s.strip_suffix(v))) { (TAKE_OUT, w) } else { (SELECT, ["选中", "选择", "选出"].iter().find_map(|v| s.strip_prefix(v))?) };
    let what = after(what, &["照片里的", "照片里", "照片中的", "图片里的", "图里的", "那个", "那些", "这个", "这些", "所有的", "所有", "全部", "我们", "那辆", "这辆", "那只", "这只"]);
    let (colour, thing) = COLOURS.iter().find_map(|(c, e)| { let r = what.strip_prefix(c)?; Some((Some(e), r.strip_prefix('色').unwrap_or(r).trim_start_matches('的'))) }).unwrap_or((None, what));
    let (_, e) = THINGS.iter().find(|(c, _)| *c == thing)?;
    with(id, "what", &colour.map_or_else(|| e.to_string(), |c| format!("{c} {e}")))
}

pub(crate) fn phrasings() -> Vec<Phrasing> {
    vec![
        p("photos.select-in", "select the red car"), p("photos.select-in", "select the people"), p("photos.select-in", "select the sky in this photo"),
        p("photos.select-in", "can you select the dog?"), p("photos.select-in", "选中天空"), p("photos.select-in", "选择红色的车"),
        p("photos.take-out", "take out the people behind us"), p("photos.take-out", "remove the trash can"), p("photos.take-out", "get rid of the power lines"),
        p("photos.take-out", "please take the red car out"), p("photos.take-out", "去掉后面的人"), p("photos.take-out", "把垃圾桶去掉"), p("photos.take-out", "请帮我把路人去掉"),
        p("photos.background", "blur the background"), p("photos.background", "make the background white"), p("photos.background", "black background please"),
        p("photos.background", "put the background back"), p("photos.background", "背景虚化"), p("photos.background", "把背景换成白色"),
        p("photos.sharper", "make it sharper"), p("photos.sharper", "sharpen this photo"), p("photos.sharper", "make this picture clearer please"),
        p("photos.sharper", "让照片更清晰"), p("photos.sharper", "清晰一点"),
        p("photos.light", "make it a bit brighter"), p("photos.light", "darken the photo"), p("photos.light", "it's too dark"),
        p("photos.light", "亮一点"), p("photos.light", "把照片调暗一点"), p("photos.light", "太亮了"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(m: &str) -> Option<String> { heard(m).map(|(id, a)| format!("{id} {}", a.first().map_or("", |a| &a.1)).trim().to_string()) }

    #[test]
    fn every_phrasing_is_heard_without_a_model() {
        for p in phrasings() { assert_eq!(heard(p.text).map(|h| h.0), Some(p.target), "{}", p.text); }
        for id in ALL { assert!(actions().iter().any(|a| a.id == id), "{id}"); }
        assert_eq!(ALL.len(), actions().len());
    }

    #[test]
    fn what_is_meant_is_what_is_asked() {
        for (m, to) in [
            ("Take out the people behind us.", "photos.take-out people behind us"), ("remove the dog and the cat from the photo", "photos.take-out dog, cat"),
            ("take the red car out of the picture", "photos.take-out red car"), ("去掉后面的人", "photos.take-out people behind"), ("把红色的车去掉", "photos.take-out red car"),
            ("选中所有的人", "photos.select-in people"), ("Make it brighter", "photos.light lighter"), ("太暗了", "photos.light lighter"), ("make the picture a little darker", "photos.light darker"),
            ("blur the background", "photos.background blur"), ("sharpen", "photos.sharper"),
        ] { assert_eq!(of(m).as_deref(), Some(to), "{m}"); }
    }

    // a wrong guess is worse than none: these are for a model, or for no one
    #[test]
    fn what_may_mean_something_else_is_left_alone() {
        for m in ["delete this photo", "remove these from the album", "get rid of it", "delete the last three photos", "删掉这张照片", "remove the background", "remove the filter", "remove the dog then make it brighter", "select all photos",
            "how do I remove a person?", "what is brighter than the sun", "remove", "take out", "删掉", "去掉那个东西", "", "   ", "delete my account", "don't remove the dog", "a brighter future\nremove the dog", &"remove the dog ".repeat(20)] {
            assert_eq!(of(m), None, "{m}");
        }
    }
}
