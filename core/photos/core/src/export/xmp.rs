//! What is known of a photo, in an XMP file beside it: the standard fields
//! that Lightroom, digiKam, darktable and Immich read, and under `commonty:`
//! what no standard has a field for.
use super::Photo;

// a text in XML: what XML cannot hold at all is left out
fn text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push_str(&format!("&#{};", c as u32)),
            c if c.is_control() && c < ' ' || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}
fn list(tag: &str, kind: &str, items: &[String]) -> String {
    if items.is_empty() { return String::new(); }
    format!("   <{tag}><rdf:{kind}>{}</rdf:{kind}></{tag}>\n", items.iter().map(|i| format!("<rdf:li>{}</rdf:li>", text(i))).collect::<String>())
}
// degrees and minutes, as XMP writes a place: "42,21.600000N"
fn degrees(v: f64, ahead: char, behind: char) -> String {
    // whole millionths of a minute, so 59.9999999 never shows as 60
    let all = (v.abs() * 60e6).round() as u64;
    format!("{},{}.{:06}{}", all / 60_000_000, all / 1_000_000 % 60, all % 1_000_000, if v < 0.0 { behind } else { ahead })
}

pub fn of(p: &Photo) -> Vec<u8> {
    let mut one = String::new();
    let mut set = |k: &str, v: &str| one.push_str(&format!("\n    {k}=\"{}\"", text(v)));
    // the clock of where it was, and its zone in a field of its own: digiKam
    // takes a clock with the zone on it over to the zone of the computer
    let (clock, zone) = p.taken.split_at_checked(p.taken.len().saturating_sub(6)).unwrap_or((&p.taken, ""));
    for k in ["xmp:CreateDate", "exif:DateTimeOriginal"] { set(k, clock); }
    set("exif:OffsetTimeOriginal", zone);
    set("photoshop:DateCreated", &p.taken);
    // the standard fields have no word for a date known by its year
    if !matches!(p.sure.as_str(), "" | "minute") { set("commonty:DateSure", &p.sure); }
    if let Some(f) = &p.file_taken { set("commonty:FileDate", f); }
    if let Some(at) = p.place.as_ref().filter(|x| x.lat.abs() <= 90.0 && x.lon.abs() <= 180.0) {
        set("exif:GPSVersionID", "2.3.0.0");
        set("exif:GPSMapDatum", "WGS-84");
        set("exif:GPSLatitude", &degrees(at.lat, 'N', 'S'));
        set("exif:GPSLongitude", &degrees(at.lon, 'E', 'W'));
    }
    // no standard has a favourite: five stars, which the others show, and our own
    if p.favourite { set("xmp:Rating", "5"); set("commonty:Favourite", "True"); }
    if p.hidden { set("commonty:Hidden", "True"); }
    if p.archived { set("commonty:Archived", "True"); }
    if let Some(r) = p.edits.as_ref().and_then(|r| serde_json::to_string(r).ok()) { set("commonty:Edits", &r); }
    // an album's own "/" or "|" would read as a folder in it
    let flat = |sep: char| -> Vec<String> { p.albums.iter().map(|a| format!("Albums{sep}{}", a.replace(sep, "-"))).collect() };
    let caption = p.caption.as_ref().map_or(String::new(), |c| format!("   <dc:description><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:description>\n", text(c)));
    format!("<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"Commonty Photos\">\n \
<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n  \
<rdf:Description rdf:about=\"\"\n    \
xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"\n    xmlns:dc=\"http://purl.org/dc/elements/1.1/\"\n    xmlns:photoshop=\"http://ns.adobe.com/photoshop/1.0/\"\n    \
xmlns:exif=\"http://ns.adobe.com/exif/1.0/\"\n    xmlns:lr=\"http://ns.adobe.com/lightroom/1.0/\"\n    xmlns:digiKam=\"http://www.digikam.org/ns/1.0/\"\n    \
xmlns:Iptc4xmpExt=\"http://iptc.org/std/Iptc4xmpExt/2008-02-29/\"\n    xmlns:commonty=\"https://commonty.org/ns/photos/1.0/\"{one}>\n\
{caption}{}{}{}{}  </rdf:Description>\n </rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>\n",
        list("dc:subject", "Bag", &p.albums), list("lr:hierarchicalSubject", "Bag", &flat('|')), list("digiKam:TagsList", "Seq", &flat('/')),
        list("Iptc4xmpExt:PersonInImage", "Bag", &p.people)).into_bytes()
}
