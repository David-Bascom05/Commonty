use commonty_music_core::podcast::*;
use commonty_music_core::radio::*;
use serde_json::json;

const FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
<channel>
  <title>Field Notes &amp; Other Things</title>
  <description><![CDATA[Walks, <b>tides</b> & weather]]></description>
  <itunes:author>Anna Lind</itunes:author>
  <itunes:image href="https://example.test/art.jpg"/>
  <item>
    <title>The fog rolls in</title>
    <guid isPermaLink="false">ep-2</guid>
    <pubDate>Tue, 10 Jun 2025 04:00:00 +0200</pubDate>
    <enclosure url="https://example.test/2.mp3" length="12345678" type="audio/mpeg"/>
    <itunes:duration>1:02:03</itunes:duration>
    <description>Second.</description>
  </item>
  <item>
    <title>Low water</title>
    <pubDate>Mon, 02 Jun 2025 12:00:00 GMT</pubDate>
    <enclosure url="http://example.test/1.m4a" type="audio/mp4"/>
    <itunes:duration>754</itunes:duration>
  </item>
  <item><title>Video one</title><enclosure url="file:///etc/passwd" type="audio/mpeg"/></item>
  <item><title>No audio at all</title></item>
</channel></rss>"#;

#[test]
fn a_feed_gives_its_show_and_the_episodes_that_have_audio_at_a_web_address() {
    let mut s = read_feed(FEED).unwrap();
    assert_eq!((s.title.as_str(), s.author.as_str(), s.image.as_deref()), ("Field Notes & Other Things", "Anna Lind", Some("https://example.test/art.jpg")));
    assert_eq!(s.description, "Walks, <b>tides</b> & weather");
    // the file: address and the item with no audio are left out
    assert_eq!(s.episodes.len(), 2);
    let e = &s.episodes[0];
    assert_eq!((e.id.as_str(), e.title.as_str(), e.bytes, e.mime.as_deref(), e.seconds), ("ep-2", "The fog rolls in", Some(12_345_678), Some("audio/mpeg"), Some(3723)));
    // 2025-06-10 04:00 +0200 is 02:00 UTC
    assert_eq!(e.published, Some(1_749_520_800));
    // no guid: the audio's address stands in; no length: none
    let f = &s.episodes[1];
    assert_eq!((f.id.as_str(), f.bytes, f.seconds, f.published), ("http://example.test/1.m4a", None, Some(754), Some(1_748_865_600)));
    newest_first(&mut s);
    assert_eq!(s.episodes[0].id, "ep-2");
}

#[test]
fn what_is_not_a_feed_or_is_hostile_is_refused_or_cut() {
    assert!(read_feed("<html><body>hello</body></html>").is_err());
    assert!(read_feed("").is_err());
    assert!(read_feed(&" ".repeat(MOST_FEED + 1)).is_err());
    // an entity that is not one stays as it was; a control character goes; nothing is fetched or expanded
    let s = read_feed("<rss><channel><title>A &bogus; B\u{7} &#x41;&#66;</title><item><enclosure url=\"https://e.test/a.mp3\"/></item></channel></rss>").unwrap();
    assert_eq!(s.title, "A &bogus; B AB");
    let evil = "<?xml version=\"1.0\"?><!DOCTYPE x [<!ENTITY a SYSTEM \"file:///etc/passwd\">]><rss><channel><title>&a;</title></channel></rss>";
    assert_eq!(read_feed(evil).unwrap().title, "&a;");
    // only so many episodes are kept
    let many: String = (0..MOST_EPISODES + 50).map(|i| format!("<item><enclosure url=\"https://e.test/{i}.mp3\"/></item>")).collect();
    assert_eq!(read_feed(&format!("<rss><channel><title>T</title>{many}</channel></rss>")).unwrap().episodes.len(), MOST_EPISODES);
    // itunes tags that begin like an item are not items
    let s = read_feed("<rss><channel><title>T</title><itunes:image href=\"https://e.test/i.jpg\"/><item><enclosure url=\"https://e.test/1.mp3\"/></item></channel></rss>").unwrap();
    assert_eq!(s.episodes.len(), 1);
}

#[test]
fn opml_gives_feed_addresses_once_and_only_web_ones() {
    let o = r#"<?xml version="1.0"?><opml version="2.0"><body>
        <outline text="Field Notes" type="rss" xmlUrl="https://example.test/a.xml"/>
        <outline text="Group"><outline title="Tides" xmlUrl="https://example.test/b.xml" /></outline>
        <outline text="Again" xmlUrl="https://example.test/a.xml"/>
        <outline text="Local" xmlUrl="file:///etc/passwd"/>
    </body></opml>"#;
    let l = read_opml(o).unwrap();
    assert_eq!(l, vec![("https://example.test/a.xml".to_string(), "Field Notes".to_string()), ("https://example.test/b.xml".to_string(), "Tides".to_string())]);
    assert!(read_opml("<rss/>").is_err());
    assert!(read_opml("<opml><body><outline text=\"x\"/></body></opml>").is_err());
}

#[test]
fn a_radio_search_names_only_what_the_person_typed() {
    let u = search_url("https://de1.api.radio-browser.info/", "Harbour FM", Some("folk"), 500);
    assert_eq!(u, "https://de1.api.radio-browser.info/json/stations/search?hidebroken=true&order=clickcount&reverse=true&limit=100&name=Harbour%20FM&tag=folk");
    assert!(!search_url("https://x.test", "", None, 0).contains("name="));
    assert!(search_url("https://x.test", "a&limit=9999", None, 5).contains("name=a%26limit%3D9999"));
}

#[test]
fn stations_are_those_working_with_a_web_stream_and_a_name() {
    let a = json!([
        { "stationuuid": "u1", "name": "Harbour FM", "url": "http://old.test/s", "url_resolved": "https://s.test/live.mp3", "codec": "MP3", "bitrate": 128, "country": "Norway", "tags": "folk, acoustic,,news", "favicon": "https://s.test/i.png", "lastcheckok": 1, "clickcount": 9000 },
        { "stationuuid": "u2", "name": "Dead", "url_resolved": "https://d.test/x", "lastcheckok": 0 },
        { "stationuuid": "u3", "name": "Local file", "url_resolved": "file:///x", "url": "javascript:alert(1)" },
        { "stationuuid": "u4", "name": "  ", "url_resolved": "https://n.test/x" },
        { "stationuuid": "u1", "name": "Duplicate", "url_resolved": "https://dup.test/x" },
        { "stationuuid": "u5", "name": "Falls back", "url": "http://f.test/s", "url_resolved": "", "bitrate": 64, "codec": "AAC+" },
        { "name": "No id", "url_resolved": "https://x.test/1" }
    ]);
    let s = take_stations(&a);
    assert_eq!(s.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Harbour FM", "Falls back"]);
    assert_eq!((s[0].codec.as_str(), s[0].kbps, s[0].tags.clone(), s[0].favicon.as_deref()), ("mp3", 128, vec!["folk".to_string(), "acoustic".into(), "news".into()], Some("https://s.test/i.png")));
    assert_eq!(s[1].stream, "http://f.test/s");
    assert!(take_stations(&json!({ "error": "busy" })).is_empty());
    assert!(take_stations(&json!(null)).is_empty());
}

#[test]
fn a_directory_search_is_asked_for_by_the_words_alone_and_read_as_web_feeds_only() {
    use commonty_music_core::podcast::{directory_url, read_search, MOST_FOUND};
    let u = directory_url("  field notes & tides\u{7} ");
    assert_eq!(u, "https://itunes.apple.com/search?media=podcast&entity=podcast&limit=25&term=field%20notes%20%26%20tides");
    assert!(directory_url(&"x".repeat(1000)).len() < 200);
    let ans = r#"{"resultCount":4,"results":[
        {"collectionName":"Field Notes","artistName":"Anna","feedUrl":"https://f.example/a.xml"},
        {"collectionName":"No feed","artistName":"X"},
        {"collectionName":"Local file","feedUrl":"file:///etc/passwd"},
        {"collectionName":"","feedUrl":"https://f.example/b.xml"}]}"#;
    let f = read_search(ans).unwrap();
    assert_eq!(f.len(), 1);
    assert_eq!((f[0].title.as_str(), f[0].author.as_str(), f[0].feed.as_str()), ("Field Notes", "Anna", "https://f.example/a.xml"));
    assert!(read_search("<html/>").is_err() && read_search("{}").is_err());
    let many = format!(r#"{{"results":[{}]}}"#, (0..200).map(|i| format!(r#"{{"collectionName":"S{i}","feedUrl":"https://f.example/{i}.xml"}}"#)).collect::<Vec<_>>().join(","));
    assert_eq!(read_search(&many).unwrap().len(), MOST_FOUND);
}
