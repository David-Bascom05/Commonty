//! Lightroom's presets, `.xmp` (photos.md, Filters: the spec): what has a
//! counterpart here becomes a look, and what has none is named. A preset is a
//! file from nobody knows where: its size, its depth, how many tags it has and
//! every number are bounded, and nothing in it is followed or fetched. The
//! names are those in the files that Lightroom writes; no code of it was read.
use crate::adjust::{COLOURS, MOST_POINTS};
use crate::looks::{along, Look, Tools, CURVES, LONGEST_NAME, MIXER};
use crate::over::{GRAIN, VIGNETTE};
use crate::tools::{spec, Tool};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The largest preset read, in bytes.
pub const LARGEST: usize = 1 << 20;
const TAGS: usize = 20_000;
const DEEPEST: usize = 32;
// a curve of more points than this is no person's
const POINTS: usize = 64;
// how many of those without a counterpart are named
const NAMED: usize = 30;

#[derive(Debug, PartialEq)]
pub struct Preset {
    pub look: Look,
    /// what it sets that has no counterpart here, in words
    pub missing: Vec<String>,
}

// what the file says: each setting with its words, and each list
#[derive(Default)]
struct Said { one: BTreeMap<String, String>, lists: BTreeMap<String, Vec<String>> }

// the five names XML has of its own, and a letter by its number
fn plain(s: &str) -> Result<String, String> {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let end = rest[i..].find(';').filter(|e| *e <= 10).ok_or(BROKEN)? + i;
        let name = &rest[i + 1..end];
        out.push(match name {
            "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"', "apos" => '\'',
            n => {
                let n = n.strip_prefix('#').ok_or(BROKEN)?;
                n.strip_prefix('x').map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32).ok_or(BROKEN)?
            }
        });
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}
const BROKEN: &str = "this preset can't be read";

// where a tag ends: a `>` in quotes is none
fn tag_end(s: &str) -> Option<usize> {
    let mut quote = None;
    s.bytes().position(|c| {
        match quote { Some(q) if c == q => quote = None, None if c == b'"' || c == b'\'' => quote = Some(c), _ => {} }
        quote.is_none() && c == b'>'
    })
}

// what stands under `crs:`, Lightroom's own settings. What is further in, in a
// group of masks or a look of its own, is not the photo's: only its name is kept
fn read(s: &str) -> Result<Said, String> {
    let (mut said, mut open, mut tags): (Said, Vec<String>, usize) = (Said::default(), Vec::new(), 0);
    let mut rest = s;
    // settings stand in the one description, and their lists in it
    let inside = |open: &[String]| open.iter().filter(|n| n.starts_with("crs:")).count();
    while let Some(i) = rest.find('<') {
        let (text, after) = (&rest[..i], &rest[i + 1..]);
        if let Some(at) = open.iter().position(|n| n.starts_with("crs:")) {
            let (name, t) = (open[at].trim_start_matches("crs:").to_string(), text.trim());
            if inside(&open) == 1 && !t.is_empty() {
                let t = plain(t)?;
                let item = open.len() > at + 1;
                if item && open.last().is_some_and(|n| n == "rdf:li") { said.lists.entry(name).or_default().push(t); } else if !item { said.one.insert(name, t); }
            }
        }
        if let Some(c) = after.strip_prefix("!--") { rest = &c[c.find("-->").ok_or(BROKEN)? + 3..]; continue; }
        if let Some(c) = after.strip_prefix('?') { rest = &c[c.find("?>").ok_or(BROKEN)? + 2..]; continue; }
        // a list of names of its own, or raw text: no preset has one
        if after.starts_with('!') { return Err(BROKEN.into()); }
        tags += 1;
        let end = tag_end(after).ok_or(BROKEN)?;
        let (tag, next) = (&after[..end], &after[end + 1..]);
        rest = next;
        if tags > TAGS { return Err("this preset is too large".into()); }
        if let Some(name) = tag.strip_prefix('/') {
            if open.pop().as_deref() != Some(name.trim()) { return Err(BROKEN.into()); }
            continue;
        }
        let (tag, alone) = tag.strip_suffix('/').map_or((tag, false), |t| (t, true));
        let (name, mut more) = tag.split_once(|c: char| c.is_ascii_whitespace()).unwrap_or((tag, ""));
        if name.is_empty() { return Err(BROKEN.into()); }
        let nested = inside(&open) > 0;
        if let Some(n) = name.strip_prefix("crs:").filter(|_| !nested) { said.lists.entry(n.into()).or_default(); }
        loop {
            more = more.trim_start();
            if more.is_empty() { break; }
            let (key, v) = more.split_once('=').ok_or(BROKEN)?;
            let v = v.trim_start();
            let q = v.chars().next().filter(|c| *c == '"' || *c == '\'').ok_or(BROKEN)?;
            let (v, after) = v[1..].split_once(q).ok_or(BROKEN)?;
            if let Some(k) = key.trim().strip_prefix("crs:").filter(|_| !nested && !name.starts_with("crs:") && name == "rdf:Description") { said.one.insert(k.into(), plain(v)?); }
            more = after;
        }
        if !alone { open.push(name.into()); }
        if open.len() > DEEPEST { return Err("this preset is too deep".into()); }
    }
    if open.is_empty() { Ok(said) } else { Err(BROKEN.into()) }
}

// theirs, ours, and what one of theirs is in ours
const SLIDERS: [(&[&str], &str, f32); 14] = [
    (&["Exposure2012"], "exposure", 1.0), (&["Contrast2012"], "contrast", 1.0), (&["Highlights2012"], "highlights", 1.0), (&["Shadows2012"], "shadows", 1.0),
    (&["Whites2012"], "whites", 1.0), (&["Blacks2012"], "blacks", 1.0), (&["IncrementalTemperature"], "temperature", 1.0), (&["IncrementalTint"], "tint", 1.0),
    (&["Vibrance"], "vibrance", 1.0), (&["Saturation"], "saturation", 1.0), (&["Sharpness"], "sharpen", 100.0 / 150.0), (&["LuminanceSmoothing"], "noise", 1.0),
    (&["Clarity2012"], "clarity", 1.0), (&["Dehaze"], "dehaze", 1.0),
];
const LINES: [(&str, &str); 4] = [("ToneCurvePV2012", "light"), ("ToneCurvePV2012Red", "red"), ("ToneCurvePV2012Green", "green"), ("ToneCurvePV2012Blue", "blue")];
// what goes with a tool that is set, or says nothing of how a photo looks
const QUIET: [&str; 40] = ["Version", "ProcessVersion", "PresetType", "Cluster", "UUID", "Name", "ShortName", "SortName", "Group", "Description", "Copyright", "ContactInfo", "CameraModelRestriction",
    "HasSettings", "HasCrop", "AlreadyApplied", "RawFileName", "WhiteBalance", "ToneCurveName", "ToneCurveName2012", "ConvertToGrayscale", "Treatment", "SharpenRadius", "SharpenDetail", "SharpenEdgeMasking",
    "LuminanceNoiseReductionDetail", "LuminanceNoiseReductionContrast", "ColorNoiseReduction", "ColorNoiseReductionDetail", "ColorNoiseReductionSmoothness", "GrainSeed", "GrainFrequency", "PostCropVignetteStyle",
    "PostCropVignetteHighlightContrast", "PostCropVignetteRoundness", "OverrideLookVignette", "AutoLateralCA", "CompatibleVersion", "RequiresRGBTables", "ParametricMidtoneSplit"];
// the beginnings of names that are one thing to a person
const WORDS: [(&str, &str); 24] = [("SplitToning", "Colour grading"), ("ColorGrade", "Colour grading"), ("Parametric", "Parametric curve"), ("Texture", "Texture"), ("Lens", "Lens corrections"), ("Defringe", "Lens corrections"),
    ("Chromatic", "Lens corrections"), ("Vignette", "Lens corrections"), ("Perspective", "Transform"), ("Upright", "Transform"), ("RedHue", "Calibration"), ("RedSat", "Calibration"), ("GreenHue", "Calibration"), ("GreenSat", "Calibration"),
    ("BlueHue", "Calibration"), ("BlueSat", "Calibration"), ("ShadowTint", "Calibration"), ("CameraProfile", "Camera profile"), ("Look", "Profile"), ("Mask", "Masks"), ("GradientBased", "Masks"), ("CircularGradient", "Masks"),
    ("PaintBased", "Masks"), ("Crop", "Crop")];

/// What a preset's file sets.
pub fn preset(file: &[u8]) -> Result<Preset, String> {
    if file.len() > LARGEST { return Err("this preset is too large".into()); }
    let s = std::str::from_utf8(file).map_err(|_| BROKEN)?.trim_start_matches('\u{feff}');
    let Said { mut one, mut lists } = read(s)?;
    if one.is_empty() && lists.is_empty() { return Err("this is no Lightroom preset".into()); }
    let mut tools = Tools::new();
    let mut set = |n: &str, v: Value| { tools.insert(n.into(), Tool::new(1, v)); };
    let num = |s: &String| s.trim().trim_start_matches('+').parse::<f32>().ok().filter(|v| v.is_finite());
    let held = |v: f32, most: f32| ((v.clamp(-most, most) * 100.0).round() / 100.0) as f64;
    let mut take = |k: &str| one.remove(k).as_ref().and_then(num).filter(|v| *v != 0.0);

    for (theirs, ours, k) in SLIDERS {
        if let Some(v) = theirs.iter().find_map(|t| take(t)) { set(ours, json!({ "amount": held(v * k, if ours == "exposure" { 5.0 } else { 100.0 }) })); }
    }
    if let Some(v) = take("PostCropVignetteAmount") {
        let more = |v: Option<f32>, or: f32| held(v.unwrap_or(or).max(0.0), 100.0);
        set(VIGNETTE, json!({ "amount": held(v, 100.0), "size": more(take("PostCropVignetteMidpoint"), 50.0), "soft": more(take("PostCropVignetteFeather"), 50.0) }));
    }
    if let Some(v) = take("GrainAmount").filter(|v| *v > 0.0) { set(GRAIN, json!({ "amount": held(v, 100.0), "size": held(take("GrainSize").unwrap_or(25.0).max(0.0), 100.0) })); }
    let mut mixer = Map::new();
    for c in COLOURS {
        let name = format!("{}{}", c[..1].to_uppercase(), &c[1..]);
        let [hue, strong, light, grey] = ["HueAdjustment", "SaturationAdjustment", "LuminanceAdjustment", "GrayMixer"].map(|t| take(&format!("{t}{name}")).map(|v| held(v, 100.0)));
        let hsl = [hue, strong, light.or(grey)];
        if hsl.iter().any(Option::is_some) { mixer.insert(c.into(), json!(hsl.map(|v| v.unwrap_or(0.0)))); }
    }
    if !mixer.is_empty() { set(MIXER, mixer.into()); }
    let grey = one.get("ConvertToGrayscale").is_some_and(|v| v.eq_ignore_ascii_case("true")) || one.get("Treatment").is_some_and(|v| v.to_lowercase().contains("black"));
    if grey { set("saturation", json!({ "amount": -100 })); }
    let mut curves = Map::new();
    for (theirs, ours) in LINES {
        let Some(l) = lists.remove(theirs).filter(|l| !l.is_empty()) else { continue };
        if l.len() > POINTS { return Err("this preset is too large".into()); }
        let mut last = (-1.0, 0.0);
        let mut line = Vec::new();
        for p in &l {
            let (x, y) = p.split_once(',').and_then(|(x, y)| Some((num(&x.to_string())?, num(&y.to_string())?))).ok_or(BROKEN)?;
            let p = (f64::from(x.clamp(0.0, 255.0)) / 255.0, f64::from(y.clamp(0.0, 255.0)) / 255.0);
            if p.0 <= last.0 { return Err(BROKEN.into()); }
            last = p;
            line.push(p);
        }
        // no more points than a curve has here, and none too near another
        if line.len() > MOST_POINTS - 2 || line.windows(2).any(|w| w[1].0 - w[0].0 < 0.01) {
            let (a, b) = (line[0].0, line[line.len() - 1].0);
            let n = (((b - a) / 0.01) as usize).clamp(1, MOST_POINTS - 3);
            let all = line.clone();
            line = (0..=n).map(|i| { let x = a + (b - a) * i as f64 / n as f64; (x, along(&all, x)) }).collect();
        }
        // the ends go on as they are
        if let (Some(a), Some(b)) = (line.first().copied(), line.last().copied()) {
            if a.0 > 0.005 { line.insert(0, (0.0, a.1)); } else { line[0].0 = 0.0; }
            if b.0 < 0.995 { line.push((1.0, b.1)); } else if let Some(l) = line.last_mut() { l.0 = 1.0; }
        }
        if line.len() > 1 && line.iter().any(|(x, y)| (x - y).abs() > 1e-6) { curves.insert(ours.into(), json!(line)); }
    }
    if !curves.is_empty() { set(CURVES, curves.into()); }

    // an older Lightroom's are other sums under near names
    let old = ["Exposure", "Contrast", "Brightness", "FillLight", "HighlightRecovery", "Shadows", "Clarity"];
    let idle = |v: &str| num(&v.to_string()).map_or(v.is_empty() || v.eq_ignore_ascii_case("false"), |n| n == 0.0);
    let others = one.iter().filter(|(_, v)| !idle(v)).map(|(k, _)| k).chain(lists.iter().filter(|(k, l)| !l.is_empty() || WORDS.iter().any(|(b, w)| *w == "Masks" && k.starts_with(b))).map(|(k, _)| k));
    let mut missing: BTreeSet<String> = others.filter(|k| !QUIET.contains(&k.as_str()) && !k.starts_with("Supports") && !k.ends_with("Midpoint") && !k.ends_with("Feather") && *k != "GrainSize")
        .map(|k| WORDS.iter().find(|(b, _)| k.starts_with(b)).map_or_else(|| if old.contains(&k.as_str()) { format!("{k} (an older Lightroom's)") } else { k.chars().filter(|c| c.is_alphanumeric()).take(LONGEST_NAME).collect() }, |(_, w)| w.to_string())).collect();
    // what this version can't draw yet is named too, and not kept undrawn
    for (n, said) in [("sharpen", "Sharpening"), ("noise", "Noise reduction")] {
        if spec(n).is_none() && tools.remove(n).is_some() { missing.insert(said.into()); }
    }
    let name: String = lists.get("Name").and_then(|l| l.first()).or_else(|| one.get("Name")).map(|n| n.chars().filter(|c| !c.is_control()).take(LONGEST_NAME).collect()).unwrap_or_default();
    let name = name.trim();
    Ok(Preset { look: Look::new(if name.is_empty() { "Preset" } else { name }, tools), missing: missing.into_iter().take(NAMED).collect() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn file(attributes: &str, inside: &str) -> String {
        format!("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n  <rdf:Description rdf:about=\"\"\n    xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\"\n   crs:PresetType=\"Normal\" crs:SupportsColor=\"True\" {attributes}>\n{inside}\n  </rdf:Description>\n </rdf:RDF>\n</x:xmpmeta>")
    }

    #[test]
    fn what_has_a_counterpart_is_set_and_the_rest_is_named() {
        let p = preset(file(r#"crs:Exposure2012="+0.35" crs:Contrast2012="-12" crs:Blacks2012="0" crs:IncrementalTemperature='+8' crs:Sharpness="75" crs:SharpenRadius="+1.0"
            crs:HueAdjustmentRed="-5" crs:LuminanceAdjustmentBlue="+20" crs:PostCropVignetteAmount="-15" crs:PostCropVignetteMidpoint="40" crs:GrainAmount="20" crs:GrainSize="30"
            crs:Texture="+10" crs:SplitToningShadowHue="220" crs:ColorGradeGlobalSat="5" crs:LensProfileEnable="1" crs:Odd="7" crs:ParametricDarks="0""#,
            r#"<crs:Name><rdf:Alt><rdf:li xml:lang="x-default">Evening &amp; sea</rdf:li></rdf:Alt></crs:Name>
            <!-- <crs:Dehaze>50</crs:Dehaze> --><crs:Dehaze>+7</crs:Dehaze>
            <crs:ToneCurvePV2012><rdf:Seq><rdf:li>0, 10</rdf:li><rdf:li>128, 140</rdf:li><rdf:li>255, 255</rdf:li></rdf:Seq></crs:ToneCurvePV2012>
            <crs:ToneCurvePV2012Red><rdf:Seq><rdf:li>0, 0</rdf:li><rdf:li>255, 255</rdf:li></rdf:Seq></crs:ToneCurvePV2012Red>
            <crs:MaskGroupBasedCorrections><rdf:Seq><rdf:li><rdf:Description crs:Exposure2012="4" crs:What="Correction"/></rdf:li></rdf:Seq></crs:MaskGroupBasedCorrections>"#).as_bytes()).unwrap();
        let t = &p.look.tools;
        assert_eq!(p.look.name, "Evening & sea");
        assert_eq!(t.keys().collect::<Vec<_>>(), ["contrast", "curves", "dehaze", "exposure", "grain", "mixer", "temperature", "vignette"]);
        assert_eq!((t["exposure"].amount(), t["contrast"].amount(), t["temperature"].amount(), t["dehaze"].amount()), (0.35, -12.0, 8.0, 7.0));
        assert_eq!(json!(t["mixer"].set), json!({ "red": [-5, 0, 0], "blue": [0, 0, 20] }));
        assert!(t["curves"].set.len() == 1 && t["curves"].set["light"][2] == json!([1, 1]) && t["vignette"].set["size"] == 40 && t["grain"].set["size"] == 30);
        assert_eq!(p.missing, ["Colour grading", "Lens corrections", "Masks", "Odd", "Sharpening", "Texture"]);
        crate::looks::check(&p.look.tool()).unwrap();
    }

    #[test]
    fn black_and_white_is_no_colour() {
        let p = preset(file(r#"crs:ConvertToGrayscale="True" crs:GrayMixerRed="-9" crs:Saturation="20""#, "").as_bytes()).unwrap();
        assert!(p.look.tools["saturation"].amount() == -100.0 && p.look.tools["mixer"].set["red"][2] == -9 && p.look.name == "Preset" && p.missing.is_empty(), "{p:?}");
    }

    // each would be read but for its one bound
    #[test]
    fn a_preset_has_bounds() {
        let one = r#"crs:Exposure2012="1""#;
        let curve = |n: usize| format!("<crs:ToneCurvePV2012><rdf:Seq>{}</rdf:Seq></crs:ToneCurvePV2012>", (0..n).map(|i| format!("<rdf:li>{i},{i}</rdf:li>")).collect::<String>());
        let nested = |n: usize| format!("{}{}", "<a>".repeat(n), "</a>".repeat(n));
        for (fits, over) in [(nested(DEEPEST - 3), nested(DEEPEST - 2)), (curve(POINTS), curve(POINTS + 1)), ("<a/>".repeat(TAGS - 6), "<a/>".repeat(TAGS - 5)), (" ".repeat(LARGEST / 2), " ".repeat(LARGEST))] {
            crate::looks::check(&preset(file(one, &fits).as_bytes()).unwrap().look.tool()).unwrap();
            assert!(preset(file(one, &over).as_bytes()).is_err(), "{}", over.chars().take(60).collect::<String>());
        }
        // names of its own, which a reader could be made to fetch or to multiply
        assert!(preset(format!("<!DOCTYPE a [<!ENTITY b SYSTEM 'file:///etc/passwd'>]>{}", file(one, "")).as_bytes()).is_err());
        assert!(preset(format!("<!DOCTYPE SYSTEM='http://example.com/a.dtd'/>{}", file(one, "")).as_bytes()).is_err());
        assert!(preset(format!("<!DOCTYPE a SYSTEM 'http://example.com/a.dtd'>{}", file(one, "")).as_bytes()).is_err());
    }

    #[test]
    fn a_hostile_preset_is_refused_or_held() {
        let all = [
            vec![b'<'; LARGEST + 1],
            file("", &"<a>".repeat(40)).into_bytes(),
            file("", &"<a/>".repeat(TAGS)).into_bytes(),
            file("", &format!("<crs:ToneCurvePV2012><rdf:Seq>{}</rdf:Seq></crs:ToneCurvePV2012>", "<rdf:li>1,1</rdf:li>".repeat(POINTS + 1))).into_bytes(),
            file("", "<crs:ToneCurvePV2012><rdf:Seq><rdf:li>9,1</rdf:li><rdf:li>3,1</rdf:li></rdf:Seq></crs:ToneCurvePV2012>").into_bytes(),
            b"<!DOCTYPE a [<!ENTITY b SYSTEM \"file:///etc/passwd\">]><a>&b;</a>".to_vec(),
            file("", "<crs:Name>&b;</crs:Name>").into_bytes(),
            b"\xff\xfe<".to_vec(), b"".to_vec(), b"hello".to_vec(), b"<a b=\"".to_vec(), b"<a></b>".to_vec(), b"<html></html>".to_vec(),
        ];
        for f in all { assert!(preset(&f).is_err(), "{}", String::from_utf8_lossy(&f[..f.len().min(80)])); }
        let p = preset(file(r#"crs:Exposure2012="1e30" crs:Contrast2012="NaN" crs:Saturation="-inf" crs:Vibrance="-9999" crs:GrainAmount="5" crs:GrainSize="-4""#, "").as_bytes()).unwrap();
        assert!(p.look.tools["exposure"].amount() == 5.0 && p.look.tools["vibrance"].amount() == -100.0 && !p.look.tools.contains_key("contrast") && !p.look.tools.contains_key("saturation"));
        crate::looks::check(&p.look.tool()).unwrap();
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(bytes in proptest::collection::vec(any::<u8>(), 0..400), cut in 0usize..900, at in 0usize..900, with in "[<>\"'=&;/!?a-z:é ]{0,6}") {
            let _ = preset(&bytes);
            let mut s = file(r#"crs:Exposure2012="1" crs:Odd="é""#, "<crs:ToneCurvePV2012><rdf:Seq><rdf:li>0, 10</rdf:li><rdf:li>255, 255</rdf:li></rdf:Seq></crs:ToneCurvePV2012><crs:Name>a&#233;</crs:Name>");
            let to = |s: &str, i: usize| (0..=i.min(s.len())).rev().find(|i| s.is_char_boundary(*i)).unwrap_or(0);
            s.insert_str(to(&s, at), &with);
            if let Ok(p) = preset(s.as_bytes()) { crate::looks::check(&p.look.tool()).unwrap(); }
            if let Ok(p) = preset(&s.as_bytes()[..to(&s, cut)]) { crate::looks::check(&p.look.tool()).unwrap(); }
        }
    }
}
