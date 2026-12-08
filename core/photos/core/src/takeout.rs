//! Google Takeout (photos.md, Import): each photo comes with a JSON file of
//! its own holding the date, place and description Google kept, named after
//! the photo in ways that vary (`IMG_1.JPG.json`,
//! `IMG_1.JPG.supplemental-metadata.json`, cut short at 46 characters, the
//! copy number moved: `IMG_1(1).JPG` has `IMG_1.JPG(1).json`).
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sidecar {
    pub taken: Option<i64>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub description: Option<String>,
    pub title: Option<String>,
    pub favourite: bool,
    pub album: Option<String>,
}

#[derive(Deserialize)]
struct Raw {
    title: Option<String>,
    description: Option<String>,
    #[serde(rename = "photoTakenTime")]
    taken: Option<Time>,
    #[serde(rename = "geoData")]
    geo: Option<Geo>,
    #[serde(rename = "geoDataExif")]
    geo_exif: Option<Geo>,
    #[serde(default)]
    favorited: bool,
}
#[derive(Deserialize)]
struct Time { timestamp: String }
#[derive(Deserialize)]
struct Geo { latitude: f64, longitude: f64 }

pub fn parse(json: &[u8]) -> Option<Sidecar> {
    let r: Raw = serde_json::from_slice(json).ok()?;
    let place = [r.geo, r.geo_exif].into_iter().flatten()
        .find(|g| (g.latitude != 0.0 || g.longitude != 0.0) && g.latitude.abs() <= 90.0 && g.longitude.abs() <= 180.0);
    Some(Sidecar {
        taken: r.taken.and_then(|t| t.timestamp.parse().ok()),
        lat: place.as_ref().map(|g| g.latitude),
        lon: place.as_ref().map(|g| g.longitude),
        description: r.description.filter(|d| !d.trim().is_empty()),
        title: r.title,
        favourite: r.favorited,
        album: None,
    })
}

/// The sidecar for each media file, by path: the JSON beside it under any
/// of the names Takeout gives it.
pub fn pair<'a>(paths: &'a [String]) -> BTreeMap<&'a str, &'a str> {
    let jsons: BTreeMap<&str, &str> = paths.iter().filter(|p| p.ends_with(".json")).map(|p| (p.as_str(), p.as_str())).collect();
    let mut out = BTreeMap::new();
    for media in paths.iter().filter(|p| !p.ends_with(".json")) {
        if let Some(j) = candidates(media).iter().find_map(|c| jsons.get(c.as_str())) { out.insert(media.as_str(), *j); }
    }
    out
}

fn candidates(media: &str) -> Vec<String> {
    let (dir, name) = media.rsplit_once('/').map_or(("", media), |(d, n)| (d, n));
    let at = |n: &str| if dir.is_empty() { n.to_string() } else { format!("{dir}/{n}") };
    let mut names = vec![name.to_string()];
    // "IMG_1(1).JPG" -> "IMG_1.JPG(1)"
    if let Some((stem, ext)) = name.rsplit_once('.') {
        if let Some(open) = stem.rfind('(').filter(|_| stem.ends_with(')')) {
            names.push(format!("{}.{ext}{}", &stem[..open], &stem[open..]));
        }
        // an edited copy shares its original's sidecar
        if let Some(orig) = stem.strip_suffix("-edited") { names.push(format!("{orig}.{ext}")); }
    }
    let mut out = Vec::new();
    for n in names {
        for suffix in [".json", ".supplemental-metadata.json", ".suppl.json"] {
            out.push(at(&format!("{n}{suffix}")));
        }
        // Takeout cuts a sidecar's name to 51 characters, ".json" included
        let cut: String = n.chars().take(46).collect();
        out.push(at(&format!("{cut}.json")));
        let full = format!("{n}.supplemental-metadata");
        let cut: String = full.chars().take(46).collect();
        out.push(at(&format!("{cut}.json")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidecars_found_under_every_name_takeout_uses() {
        let long = "PXL_20230704_201512345.NIGHT.PORTRAIT-01.COVER.jpg";
        let cut: String = format!("{long}.supplemental-metadata").chars().take(46).collect();
        let paths: Vec<String> = [
            "Photos from 2023/IMG_1.JPG", "Photos from 2023/IMG_1.JPG.json",
            "Photos from 2023/IMG_2(1).JPG", "Photos from 2023/IMG_2.JPG(1).json",
            "Photos from 2023/IMG_3.HEIC", "Photos from 2023/IMG_3.HEIC.supplemental-metadata.json",
            "Photos from 2023/IMG_4-edited.jpg", "Photos from 2023/IMG_4.jpg.json",
            &format!("Photos from 2023/{long}"), &format!("Photos from 2023/{cut}.json"),
            "Photos from 2023/lonely.png",
        ].iter().map(|s| s.to_string()).collect();
        let p = pair(&paths);
        assert_eq!(p["Photos from 2023/IMG_1.JPG"], "Photos from 2023/IMG_1.JPG.json");
        assert_eq!(p["Photos from 2023/IMG_2(1).JPG"], "Photos from 2023/IMG_2.JPG(1).json");
        assert_eq!(p["Photos from 2023/IMG_3.HEIC"], "Photos from 2023/IMG_3.HEIC.supplemental-metadata.json");
        assert_eq!(p["Photos from 2023/IMG_4-edited.jpg"], "Photos from 2023/IMG_4.jpg.json");
        assert!(p.contains_key(format!("Photos from 2023/{long}").as_str()));
        assert!(!p.contains_key("Photos from 2023/lonely.png"));
    }

    #[test]
    fn a_sidecar_gives_date_place_and_description() {
        let s = parse(br#"{"title":"IMG_1.JPG","description":"Grandma's 90th","photoTakenTime":{"timestamp":"1688501712","formatted":"x"},
            "geoData":{"latitude":0.0,"longitude":0.0,"altitude":0.0},"geoDataExif":{"latitude":42.36,"longitude":-71.06,"altitude":3.0},"favorited":true}"#).unwrap();
        assert_eq!(s.taken, Some(1_688_501_712));
        assert_eq!((s.lat, s.lon), (Some(42.36), Some(-71.06)));
        assert_eq!(s.description.as_deref(), Some("Grandma's 90th"));
        assert!(s.favourite);
        assert_eq!(parse(b"not json"), None);
        assert_eq!(parse(br#"{"description":" "}"#).unwrap().description, None);
    }
}
