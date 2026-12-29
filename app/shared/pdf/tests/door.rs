use commonty_pdf::{Cancel, Limits};
use commonty_shared_pdf::{asked, placed, Failure, Sessions, Viewer, Which, MAX_OPEN};
use serde_json::{json, Value};

fn file() -> Vec<u8> {
    file_with("")
}
// the same with more in its catalog
fn file_with(more: &str) -> Vec<u8> {
    let content = "BT /F1 12 Tf 72 700 Td (Hello) Tj ET";
    let objs = [
        format!("<< /Type /Catalog /Pages 2 0 R {more}>>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Rotate 90 /Contents 4 0 R >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offs = vec![];
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n").as_bytes());
    out
}

#[test]
fn an_app_opens_with_bytes_and_the_window_asks_for_the_info() {
    let s = Sessions::new();
    let id = s.open(file(), &Cancel::new()).unwrap();
    let r = s.handle(&json!({ "do": "info", "session": id })).unwrap();
    // 300x400 turned 90 degrees
    assert_eq!(r["pages"], json!([{ "w": 400.0, "h": 300.0 }]));
    s.handle(&json!({ "do": "close", "session": id })).unwrap();
    assert!(s.handle(&json!({ "do": "info", "session": id })).is_err());
}

#[test]
fn what_cannot_be_shown_says_why_and_never_panics() {
    let s = Sessions::new();
    assert_eq!(s.open(b"not a pdf".to_vec(), &Cancel::new()).err(), Some(Failure::NotPdf));
    let c = Cancel::new();
    c.stop();
    assert_eq!(s.open(file(), &c).err(), Some(Failure::Stopped));
    assert!(s.handle(&json!({ "do": "nope", "session": 1 })).is_err());
    assert!(s.handle(&json!({ "do": "info" })).is_err());
}

#[test]
fn the_window_holds_a_few_and_a_lock_drops_them() {
    let s = Sessions::new();
    for _ in 0..MAX_OPEN {
        s.open(file(), &Cancel::new()).unwrap();
    }
    assert_eq!(s.open(file(), &Cancel::new()).err(), Some(Failure::TooMany));
    s.close_all();
    assert!(s.open(file(), &Cancel::new()).is_ok());
}

fn text_file() -> Vec<u8> {
    let content = "BT /F1 12 Tf 72 700 Td (Quarterly report) Tj 0 -20 Td (Revenue grew) Tj ET";
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offs = vec![];
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n").as_bytes());
    out
}

#[test]
fn the_text_of_a_page_with_where_it_is_and_a_search() {
    let s = Sessions::new();
    let id = s.open(text_file(), &Cancel::new()).unwrap();
    let r = s.handle(&json!({ "do": "text", "session": id, "page": 0 })).unwrap();
    let lines = r["lines"].as_array().unwrap();
    assert_eq!(lines.iter().map(|l| l["text"].as_str().unwrap()).collect::<Vec<_>>(), ["Quarterly report", "Revenue grew"]);
    // the first line is nearer the top: 792 - 700 is 92 points down, less the height above the baseline
    let b = &lines[0]["box"];
    assert!(b[1].as_f64().unwrap() > 70.0 && b[1].as_f64().unwrap() < 92.0 && b[0].as_f64().unwrap() == 72.0, "{b}");
    assert!(lines[1]["box"][1].as_f64().unwrap() > b[1].as_f64().unwrap());
    let h = s.handle(&json!({ "do": "search", "session": id, "query": "REVENUE  grew" })).unwrap();
    assert_eq!(h["hits"], json!([{ "page": 0, "line": 1, "text": "Revenue grew", "box": lines[1]["box"] }]));
    assert_eq!(s.handle(&json!({ "do": "search", "session": id, "query": "nothing like it" })).unwrap()["hits"], json!([]));
    assert!(s.handle(&json!({ "do": "text", "session": id, "page": 9 })).is_err());
    // from another page on: none, past the last too
    for page in [1, 9] {
        assert_eq!(s.handle(&json!({ "do": "search", "session": id, "query": "revenue", "page": page })).unwrap(), json!({ "hits": [], "next": null, "mute": 0 }));
    }
}

#[test]
fn a_file_too_large_says_how_large_one_can_be() {
    let e = Sessions::new().open(vec![0; Limits::default().file_bytes + 1], &Cancel::new()).unwrap_err();
    assert_eq!(e.to_string(), "This PDF is larger than 256 MB, the most that can be shown.");
    assert_eq!(Limits::default().file_bytes, 256 << 20);
}

#[test]
fn a_file_with_a_password_waits_for_it_and_says_nothing_of_it() {
    // RC4 with 40 bits, made here: the key is the password's, the owner's entry any 32 bytes
    use commonty_pdf::crypt::{md5, rc4};
    let pad = [0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08, 0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7Au8];
    let filled = [&b"tulip-42"[..], &pad[..24]].concat();
    let key = &md5(&[&filled[..], &[0x55; 32], &(-4i32).to_le_bytes(), b"0123456789abcdef"].concat())[..5];
    let u: String = rc4(key, &pad).iter().map(|b| format!("{b:02X}")).collect();
    let id: String = b"0123456789abcdef".iter().map(|b| format!("{b:02X}")).collect();
    let file = format!("%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>\nendobj\n4 0 obj\n<< /Filter /Standard /V 1 /R 2 /O <{}> /U <{u}> /P -4 >>\nendobj\ntrailer\n<< /Root 1 0 R /Encrypt 4 0 R /ID [<{id}> <{id}>] /Size 5 >>\n%%EOF\n", "55".repeat(32)).into_bytes();
    let s = Sessions::new();
    let id = s.open(file.clone(), &Cancel::new()).unwrap();
    let ask = |a: Value| s.handle(&a);
    assert!(s.locked(id) && s.holds(id) && s.get(id).is_none());
    assert_eq!(ask(json!({ "do": "info", "session": id })), Ok(json!({ "locked": true })));
    // nothing else is answered, and nothing drawn
    for a in ["text", "search", "fields", "arrange", "marks"] {
        assert!(ask(json!({ "do": a, "session": id, "page": 0, "query": "x" })).is_err(), "{a}");
    }
    assert!(s.tile(id, 0, 1.0, &Cancel::new()).is_err());
    assert_eq!(ask(json!({ "do": "unlock", "session": id, "password": "tulip-43" })), Ok(json!({ "open": false })));
    assert!(s.locked(id));
    assert_eq!(ask(json!({ "do": "unlock", "session": id, "password": "tulip-42" })), Ok(json!({ "open": true })));
    assert_eq!(ask(json!({ "do": "info", "session": id })).unwrap()["pages"], json!([{ "w": 200.0, "h": 100.0 }]));
    // asked of one that is open: an error without the password
    assert!(!ask(json!({ "do": "unlock", "session": id, "password": "tulip-42" })).unwrap_err().contains("tulip"));
    // the bytes a copy is made of are the locked file's. This one has no cross-reference data, and that alone keeps it from being changed
    assert_eq!(s.get(id).unwrap().document().data(), &file[..]);
    assert!(ask(json!({ "do": "arrange", "session": id })).unwrap_err().contains("damaged"));
    // locked ones count to the most that are open, and a lock drops them
    let all: Vec<u64> = (1..MAX_OPEN).map(|_| s.open(file.clone(), &Cancel::new()).unwrap()).collect();
    assert_eq!(s.open(file, &Cancel::new()).err(), Some(Failure::TooMany));
    s.close(all[0]);
    assert!(!s.holds(all[0]));
    s.close_all();
    assert!(!s.holds(all[1]) && !s.holds(id));
}

#[test]
fn comments_are_told_page_by_page_and_answered() {
    let s = Sessions::new();
    let id = s.open(file(), &Cancel::new()).unwrap();
    let does = |marks: Value| s.get(id).unwrap().changed(&json!({ "marks": marks }), &Default::default(), &Cancel::new()).map(|v| s.replace(id, v).unwrap());
    let told = |id| s.handle(&json!({ "do": "comments", "session": id })).unwrap();
    assert_eq!(told(id), json!({ "comments": [], "next": null }));
    let highlight = |text: &str| json!({ "page": 0, "kind": "highlight", "color": "#ffe66d", "boxes": [[10, 10, 50, 20]], "text": text });
    // words on the page itself are no comment, nor is a mark that says nothing
    let words = json!({ "page": 0, "kind": "text", "color": "#1a1a1a", "spot": [10, 50], "size": 12, "wide": 80, "text": "On the page" });
    let id = does(json!({ "gone": [], "new": [highlight(""), highlight("Why?"), words] })).unwrap();
    let there = told(id);
    assert_eq!((there["comments"].as_array().unwrap().len(), &there["comments"][0]["text"], &there["comments"][0]["page"]), (1, &json!("Why?"), &json!(0)));
    let at = there["comments"][0]["at"].clone();
    // answered, and a mark that says nothing is a comment once it is answered
    let v = s.get(id).unwrap().changed(&json!({ "marks": { "gone": [], "new": [], "answers": [[0, at, "So"], [0, 0, "Good"]] } }), &Default::default(), &Cancel::new()).unwrap();
    let id = s.replace(id, v).unwrap();
    let said: Vec<Value> = told(id)["comments"].as_array().unwrap().iter().map(|c| c["answers"][0]["text"].clone()).collect();
    assert_eq!(said, [json!("Good"), json!("So")]);
    // by a place that is none, or with nothing said: refused
    for a in [json!([[0, 99, "x"]]), json!([[0, 0, ""]]), json!([[0, 0]]), json!([[9, 0, "x"]])] {
        assert!(s.get(id).unwrap().changed(&json!({ "marks": { "gone": [], "new": [], "answers": a } }), &Default::default(), &Cancel::new()).is_err());
    }
}

#[test]
fn a_search_of_many_pages_goes_on_where_it_stopped_and_misses_none() {
    // a page of 60 lines, 40 times: more matches than one go gives
    let row = "(the rent) Tj 0 -10 Td ".repeat(60);
    let text = format!("BT /F1 8 Tf 20 700 Td {row}ET");
    let kids: String = (0..40).map(|i| format!("{} 0 R ", i + 5)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [{kids}] /Count 40 /MediaBox [0 0 595 842] /Resources << /Font << /F1 4 0 R >> >> >>"),
        format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ];
    objects.extend((0..40).map(|_| "<< /Type /Page /Parent 2 0 R /Contents 3 0 R >>".to_string()));
    let mut f = b"%PDF-1.4\n".to_vec();
    let mut rows = String::new();
    for (i, o) in objects.iter().enumerate() {
        rows += &format!("{:010} 00000 n \n", f.len());
        f.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let (at, n) = (f.len(), objects.len() + 1);
    f.extend(format!("xref\n0 {n}\n0000000000 65535 f \n{rows}trailer\n<< /Size {n} /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n").bytes());
    let s = Sessions::new();
    let id = s.open(f, &Cancel::new()).unwrap();
    let (mut page, mut found, mut goes) = (json!(3), vec![], 0);
    while !page.is_null() {
        let r = s.handle(&json!({ "do": "search", "session": id, "query": "RENT", "page": page })).unwrap();
        assert!(r["hits"].as_array().unwrap().len() < 560);
        found.extend(r["hits"].as_array().unwrap().iter().map(|h| (h["page"].as_u64().unwrap(), h["line"].as_u64().unwrap())));
        assert!(r["next"].is_null() || r["next"].as_u64() > page.as_u64());
        (page, goes) = (r["next"].clone(), goes + 1);
    }
    let all: Vec<(u64, u64)> = (3..40).flat_map(|p| (0..60).map(move |l| (p, l))).collect();
    assert_eq!(found, all);
    assert!(goes > 1);
}

#[test]
fn links_and_contents_lead_where_they_say_and_the_shell_gets_the_address() {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 200 100] >>",
        "<< /Type /Page /Parent 2 0 R /Annots [<< /Subtype /Link /Rect [10 80 60 90] /Dest [4 0 R /XYZ 0 70 0] >> << /Subtype /Link /Rect [10 60 60 70] /A << /S /URI /URI (https://example.org/a) >> >>] >>",
        "<< /Type /Page /Parent 2 0 R >>",
        "<< /First 6 0 R >>",
        "<< /Title (Two) /Dest [4 0 R /Fit] >>",
    ];
    let mut f = b"%PDF-1.4\n".to_vec();
    let mut rows = String::new();
    for (i, o) in objects.iter().enumerate() {
        rows += &format!("{:010} 00000 n \n", f.len());
        f.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let at = f.len();
    f.extend(format!("xref\n0 7\n0000000000 65535 f \n{rows}trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n").bytes());
    let s = Sessions::new();
    let id = s.open(f, &Cancel::new()).unwrap();
    assert_eq!(s.handle(&json!({ "do": "info", "session": id })).unwrap()["contents"], json!(true));
    let links = s.handle(&json!({ "do": "links", "session": id, "page": 0 })).unwrap();
    assert_eq!(links["links"], json!([{ "box": [10.0, 10.0, 60.0, 20.0], "page": 1, "down": 30.0 }, { "box": [10.0, 30.0, 60.0, 40.0], "address": "https://example.org/a" }]));
    let list = s.handle(&json!({ "do": "contents", "session": id })).unwrap();
    assert_eq!(list["contents"], json!([{ "title": "Two", "depth": 0, "page": 1, "down": null }]));
    // by its place alone, and only an address
    let v = s.get(id).unwrap();
    assert_eq!(v.address(0, 1).as_deref(), Some("https://example.org/a"));
    assert_eq!((v.address(0, 0), v.address(0, 2), v.address(1, 0), v.address(9, 0)), (None, None, None, None));
}

#[test]
fn a_page_as_a_png_stoppable_and_bounded_in_time() {
    let s = Sessions::new();
    let id = s.open(text_file(), &Cancel::new()).unwrap();
    let png = s.tile(id, 0, 0.5, &Cancel::new()).unwrap();
    assert_eq!(&png[1..4], b"PNG");
    assert!(s.tile(id, 5, 1.0, &Cancel::new()).is_err());
    // asked to stop beforehand
    let stop = Cancel::new();
    stop.stop();
    assert!(matches!(s.tile(id, 0, 1.0, &stop), Err(Failure::Stopped)));
    // a page that takes too long is cut off
    let content = "0 g 1 1 1 1 re f ".repeat(400_000);
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
    ];
    let mut f = b"%PDF-1.4\n".to_vec();
    for (i, o) in objs.iter().enumerate() {
        f.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    f.extend_from_slice(b"trailer\n<< /Root 1 0 R /Size 5 >>\n%%EOF\n");
    let id = s.open(f, &Cancel::new()).unwrap();
    let v = s.get(id).unwrap();
    assert!(matches!(v.tile_within(0, 1.0, 20, &Cancel::new()), Err(Failure::TooSlow)));
}

#[test]
fn a_pdf_arranged_is_another_one_in_its_place() {
    let s = Sessions::new();
    let id = s.open(file(), &Cancel::new()).unwrap();
    s.handle(&json!({ "do": "arrange", "session": id })).unwrap();
    assert_eq!(s.handle(&json!({ "do": "delete", "session": id })), Ok(json!({ "signed": false })));
    let v = s.get(id).unwrap();
    let new = v.arranged(placed(&json!([{ "page": 0, "turn": 1 }])).unwrap(), &Cancel::new()).unwrap();
    assert!(new.document().data().starts_with(&file()));
    assert_eq!(new.info().sizes(), json!([{ "w": 300.0, "h": 400.0 }]));
    let other = s.replace(id, new).unwrap();
    assert_ne!(other, id, "no picture of the old one is taken for the new");
    assert!(s.get(id).is_none() && s.get(other).is_some());
}

#[test]
fn marks_the_window_draws_are_put_on_and_read_again() {
    let s = Sessions::new();
    let id = s.open(text_file(), &Cancel::new()).unwrap();
    let ask = |id: u64, what: &str| s.handle(&json!({ "do": what, "session": id, "page": 0 })).unwrap()[what].clone();
    assert_eq!(ask(id, "marks"), json!([]));
    let words = ask(id, "words");
    assert_eq!(words.as_array().unwrap().iter().map(|w| w[4].clone()).collect::<Vec<_>>(), [json!(0), json!(0), json!(1), json!(1)]);
    let mark = json!({ "page": 0, "kind": "highlight", "color": "#ffe66d", "text": "", "boxes": [[10.0, 20.0, 30.0, 40.0]] });
    let v = s.get(id).unwrap();
    let put = |marks: serde_json::Value| v.changed(&json!({ "marks": marks }), &Default::default(), &Cancel::new());
    let bare = v.tile(0, 1.0, &Cancel::new()).unwrap();
    let whole = |v: &Viewer| v.document().render_page(&v.document().pages(&Cancel::new()).unwrap()[0], 1.0, &Cancel::new()).unwrap().to_png().unwrap();
    let new = put(json!({ "gone": [], "new": [mark] })).unwrap();
    assert_eq!(new.marks(0).unwrap(), json!([{ "at": 0, "kind": "highlight", "color": "#ffe66d", "text": "", "by": "", "answers": [], "boxes": [[10.0, 20.0, 30.0, 40.0]] }]));
    let note = json!({ "page": 0, "kind": "note", "color": "#ffe66d", "text": "Ask\nAnna", "spot": [10, 20] });
    let noted = put(json!({ "gone": [], "new": [note] })).unwrap().marks(0).unwrap();
    assert_eq!((&noted[0]["kind"], &noted[0]["text"], &noted[0]["spot"]), (&json!("note"), &json!("Ask\nAnna"), &json!([10.0, 20.0])));
    let noted = put(json!({ "gone": [], "new": [note] })).unwrap();
    assert!(noted.tile(0, 1.0, &Cancel::new()).unwrap() == bare && whole(&noted) != bare);
    let drawn = json!({ "page": 0, "kind": "draw", "color": "#1d4ed8", "text": "", "width": 2.0, "lines": [[[10.0, 20.0], [30.0, 40.0]], [[5.0, 5.0]]] });
    let got = put(json!({ "gone": [], "new": [drawn] })).unwrap().marks(0).unwrap();
    assert_eq!((&got[0]["kind"], &got[0]["lines"], &got[0]["width"]), (&drawn["kind"], &drawn["lines"], &drawn["width"]));
    for (k, bad) in [("lines", json!([[1, 2]])), ("lines", json!([[[1, "2"]]])), ("lines", json!([])), ("width", json!(-1)), ("width", json!("2"))] {
        let mut m = drawn.clone();
        m[k] = bad;
        assert!(put(json!({ "gone": [], "new": [m] })).is_err(), "{k}");
    }
    let drew = put(json!({ "gone": [], "new": [drawn] })).unwrap();
    assert!(drew.tile(0, 1.0, &Cancel::new()).unwrap() == bare && whole(&drew) != bare);
    let shape = json!({ "page": 0, "kind": "shape", "figure": "arrow", "color": "#c81e1e", "text": "", "width": 2.0, "from": [10.0, 20.0], "to": [60.0, 40.0] });
    for figure in ["line", "arrow", "rect", "ellipse"] {
        let mut m = shape.clone();
        m["figure"] = json!(figure);
        let shaped = put(json!({ "gone": [], "new": [m] })).unwrap();
        let got = shaped.marks(0).unwrap();
        for k in ["kind", "figure", "from", "to", "width", "color"] {
            assert_eq!(got[0][k], m[k], "{figure} {k}");
        }
        assert!(shaped.tile(0, 1.0, &Cancel::new()).unwrap() == bare && whole(&shaped) != bare);
    }
    for (k, bad) in [("figure", json!("star")), ("from", json!([1])), ("to", json!([1, "2"])), ("to", json!([10, 20])), ("width", json!(0)), ("width", json!("2"))] {
        let mut m = shape.clone();
        m[k] = bad;
        assert!(put(json!({ "gone": [], "new": [m] })).is_err(), "{k}");
    }
    let typed = json!({ "page": 0, "kind": "text", "color": "#1a1a1a", "text": "Paid\n850", "spot": [10, 20], "size": 12, "wide": 40 });
    let got = put(json!({ "gone": [], "new": [typed] })).unwrap().marks(0).unwrap();
    assert_eq!((&got[0]["kind"], &got[0]["text"], got[0]["rows"].as_array().unwrap().len(), &got[0]["rows"][1][0]), (&json!("text"), &typed["text"], 2, &json!("850")));
    for k in ["spot", "size", "wide"] {
        let mut m = typed.clone();
        m[k] = json!("x");
        assert!(put(json!({ "gone": [], "new": [m] })).is_err(), "{k}");
    }
    let wrote = put(json!({ "gone": [], "new": [typed] })).unwrap();
    assert!(wrote.tile(0, 1.0, &Cancel::new()).unwrap() == bare && whole(&wrote) != bare);
    let s = Sessions::new();
    let id = s.open(text_file(), &Cancel::new()).unwrap();
    let lay = |text: &str| s.handle(&json!({ "session": id, "do": "lay", "page": 0, "text": text, "size": 12, "x": 10 }));
    assert_eq!(lay("Paid\n850").unwrap()["rows"][1], json!(["850", 20.016]));
    assert!(lay("да").unwrap_err().contains('д'));
    // a picture chosen, put on the page, saved, and shown from the file
    let mut dots = commonty_pdf::raster::Bitmap::new(30, 20, 1000).unwrap();
    dots.data.chunks_exact_mut(4).for_each(|d| d[1] = 0);
    let held = v.hold(&dots.to_png().unwrap(), &Cancel::new()).unwrap();
    assert_eq!(held, json!({ "picture": 0, "w": 30, "h": 20 }));
    assert!(v.hold(b"GIF89a", &Cancel::new()).unwrap_err().to_string().contains("Only JPEG and PNG"));
    let shown = v.picture(Which::Photo(0), &Cancel::new()).unwrap();
    assert!(shown.starts_with(b"\x89PNG") && v.picture(Which::Photo(1), &Cancel::new()).is_err());
    let pictured = json!({ "page": 0, "kind": "picture", "color": "#000000", "text": "", "picture": 0, "from": [10.0, 20.0], "to": [40.0, 40.0] });
    let with = put(json!({ "gone": [], "new": [pictured] })).unwrap();
    let got = with.marks(0).unwrap();
    assert_eq!((&got[0]["kind"], &got[0]["from"], &got[0]["to"]), (&json!("picture"), &pictured["from"], &pictured["to"]));
    assert!(with.tile(0, 1.0, &Cancel::new()).unwrap() == bare && whole(&with) != bare);
    assert!(with.picture(Which::Mark(0, 0), &Cancel::new()).unwrap() == shown);
    assert!(with.picture(Which::Mark(0, 1), &Cancel::new()).is_err() && with.picture(Which::Mark(9, 0), &Cancel::new()).is_err());
    let elsewhere = json!({ "page": 0, "kind": "picture", "color": "#000000", "text": "", "was": 0, "from": [20.0, 20.0], "to": [80.0, 60.0] });
    let moved = with.changed(&json!({ "marks": { "gone": [], "new": [elsewhere] } }), &Default::default(), &Cancel::new()).unwrap();
    assert_eq!(moved.marks(0).unwrap()[0]["to"], json!([80.0, 60.0]));
    for (k, bad) in [("picture", json!(1)), ("picture", json!("0")), ("picture", json!(null)), ("from", json!([1])), ("to", json!(null))] {
        let mut m = pictured.clone();
        m[k] = bad;
        assert!(put(json!({ "gone": [], "new": [m] })).is_err(), "{k}");
    }
    let mut nowhere = note.clone();
    nowhere["spot"] = json!([10]);
    assert!(put(json!({ "gone": [], "new": [nowhere] })).is_err());
    assert_eq!(new.changed(&json!({ "marks": { "gone": [[0, 0]], "new": [] } }), &Default::default(), &Cancel::new()).unwrap().marks(0).unwrap(), json!([]));
    // the window draws it: the picture is without it, though the library would draw it
    assert!(new.tile(0, 1.0, &Cancel::new()).unwrap() == bare && whole(&new) != bare);
    // paper has no window over it
    assert!(new.picture(Which::Whole(0, 1.0), &Cancel::new()).unwrap() == whole(&new));
    let mut other = mark.clone();
    (other["was"], other["color"]) = (json!(0), json!("#a9d2ff"));
    assert_eq!(new.changed(&json!({ "marks": { "gone": [], "new": [other] } }), &Default::default(), &Cancel::new()).unwrap().marks(0).unwrap()[0]["color"], "#a9d2ff");
    for (k, bad) in [("was", json!("0")), ("was", json!(0)), ("page", json!(-1)), ("page", json!(7)), ("kind", json!("stamp")), ("color", json!("red")), ("text", json!(null)), ("color", json!("#+12345")), ("boxes", json!([[1, 2, 3]])), ("boxes", json!([["a", 2, 3, 4]])), ("boxes", json!([]))] {
        let mut m = mark.clone();
        m[k] = bad;
        assert!(matches!(put(json!({ "gone": [], "new": [m] })), Err(Failure::Fixed(_))), "{m}");
    }
    assert!(put(json!({ "new": [mark] })).is_err() && put(json!({ "gone": [[0]], "new": [] })).is_err());
}

#[test]
fn the_white_edges_are_found_part_by_part_or_on_one_page() {
    let s = Sessions::new();
    // the same page with a box on it in place of its word, which lies off the page
    let (word, drawn) = ("BT /F1 12 Tf 72 700 Td (Hello) Tj ET", format!("{:36}", "0 g 60 260 80 40 re f"));
    let id = s.open(String::from_utf8(file()).unwrap().replace(word, &drawn).into_bytes(), &Cancel::new()).unwrap();
    let ask = |id: u64, from: usize, one: bool| s.handle(&json!({ "do": "edges", "session": id, "from": from, "one": one })).unwrap();
    // turned by a quarter: 10 points are left around it
    let all = json!({ "pages": [[0, [250.0, 50.0, 310.0, 150.0]]], "next": null });
    assert_eq!((ask(id, 0, false), ask(id, 0, true)), (all.clone(), all));
    assert_eq!(ask(id, 99, false), json!({ "pages": [], "next": null }));
    let bare = s.open(file(), &Cancel::new()).unwrap();
    assert_eq!(ask(bare, 0, false), json!({ "pages": [[0, null]], "next": null }));
}

#[test]
fn links_are_put_on_changed_and_taken_off_as_the_window_says() {
    let s = Sessions::new();
    let v = Viewer::open(file(), &Cancel::new()).unwrap();
    let change = |v: &Viewer, to: Value| v.changed(&json!({ "links": to }), &Default::default(), &Cancel::new());
    let told = |v: &Viewer| {
        let id = s.open(v.document().data().to_vec(), &Cancel::new()).unwrap();
        s.handle(&json!({ "do": "links", "session": id, "page": 0 })).unwrap()["links"].clone()
    };
    let one = change(&v, json!([{ "page": 0, "box": [10, 20, 60, 40], "to": { "address": "https://example.org/a" } }])).unwrap();
    assert_eq!(told(&one), json!([{ "box": [10.0, 20.0, 60.0, 40.0], "address": "https://example.org/a" }]));
    let to = change(&one, json!([{ "page": 0, "at": 0, "to": { "page": 0, "down": 30 } }])).unwrap();
    assert_eq!(told(&to), json!([{ "box": [10.0, 20.0, 60.0, 40.0], "page": 0, "down": 30.0 }]));
    let moved = change(&to, json!([{ "page": 0, "at": 0, "box": [20, 20, 70, 40] }])).unwrap();
    assert_eq!(told(&moved), json!([{ "box": [20.0, 20.0, 70.0, 40.0], "page": 0, "down": 30.0 }]));
    assert_eq!(told(&change(&moved, json!([{ "page": 0, "at": 0, "off": true }])).unwrap()), json!([]));
    for bad in [
        json!({}), json!([]), json!([{}]), json!([{ "page": 0 }]), json!([{ "page": 0, "off": true }]), json!([{ "page": 0, "at": 7, "off": true }]),
        json!([{ "page": 0, "box": [10, 20, 60, 40] }]), json!([{ "page": 0, "box": [10, 20, 60], "to": { "page": 0 } }]),
        json!([{ "page": 0, "box": [10, 20, 60, 40], "to": { "page": 99 } }]), json!([{ "page": 99, "box": [10, 20, 60, 40], "to": { "page": 0 } }]),
        json!([{ "page": 0, "box": [10, 20, 60, 40], "to": { "address": "javascript:alert(1)" } }]), json!([{ "page": 0, "box": [10, 20, 60, 40], "to": { "address": 5 } }]),
    ] {
        assert!(change(&v, bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn a_page_says_what_it_makes_of_its_points() {
    let size = |unit: &str| {
        let text = String::from_utf8_lossy(&file()).replacen("/Type /Page ", &format!("/Type /Page {unit} "), 1);
        Viewer::open(text.into_bytes(), &Cancel::new()).unwrap().info().sizes()[0]["unit"].clone()
    };
    assert_eq!(size("/UserUnit 10"), json!(10.0));
    for none in ["", "/UserUnit 1", "/UserUnit 0", "/UserUnit -2", "/UserUnit (a)", "/UserUnit 1000000"] {
        assert_eq!(size(none), Value::Null, "{none}");
    }
}

#[test]
fn a_cropped_page_says_that_there_is_more_of_it() {
    let v = Viewer::open(file(), &Cancel::new()).unwrap();
    let crop = |v: &Viewer, to: Value| v.changed(&json!({ "crop": to }), &Default::default(), &Cancel::new());
    let all = v.info().sizes();
    let new = crop(&v, json!([[0, [10, 20, 110, 80]]])).unwrap();
    assert_eq!(new.info().sizes()[0], json!({ "w": 100.0, "h": 60.0, "cut": true }));
    assert_eq!(crop(&new, json!([[0, null]])).unwrap().info().sizes(), all);
    assert!(crop(&v, json!([[0, [10, 20, 12, 80]]])).err().unwrap().to_string().contains("too small"));
    for bad in [json!([[0]]), json!([["0", null]]), json!({}), json!([[0, [1, 2, 3]]]), json!([[7, null]]), json!([])] {
        assert!(crop(&v, bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn a_form_is_made_and_adds_up() {
    let v = Viewer::open(file(), &Cancel::new()).unwrap();
    let save = |v: &Viewer, action: Value| v.changed(&action, &Default::default(), &Cancel::new());
    let one = |name: &str, top: i64, more: Value| {
        let mut f = json!({ "page": 0, "box": [20, top, 120, top + 20], "name": name, "required": false, "kind": "text" });
        f.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        f
    };
    let make = json!([one("A", 20, json!({})), one("B", 50, json!({})), one("C", 80, json!({ "kind": "total", "sum": [{ "new": 0 }, { "new": 1 }] })), one("D", 110, json!({ "kind": "choice", "options": ["x"] }))]);
    let new = save(&v, json!({ "make": make, "off": [] })).unwrap();
    let read = new.fields().unwrap();
    let list = read["pages"][0].as_array().unwrap();
    assert_eq!((list.len(), &read["sums"], &list[2]["total"], &list[0]["total"]), (4, &json!(false), &json!(true), &json!(false)));
    let of = |i: usize| list[i]["of"].clone();
    assert_eq!(new.totals(&json!({ "fields": [[of(0), "2"], [of(1), "3.5"]] })).unwrap(), json!([[of(2), "5.5"]]));
    let dressed = |l: Value| save(&new, json!({ "make": [one("E", 140, json!({ "letters": l }))], "off": [] }));
    let e = dressed(json!({ "face": "serif-bold", "size": 14, "color": "#1d4ed8" })).unwrap().fields().unwrap()["pages"][0][4].clone();
    assert_eq!([&e["face"], &e["size"], &e["color"]], [&json!("serif-bold"), &json!(14.0), &json!("#1d4ed8")]);
    for bad in [json!({ "face": "comic", "size": 14, "color": "#1d4ed8" }), json!({ "face": "sans", "size": 1e9, "color": "#1d4ed8" }), json!({ "face": "sans", "size": 14, "color": "blue" }), json!(7)] {
        assert!(dressed(bad.clone()).is_err(), "{bad}");
    }
    // and of a field that is there
    let again = |of: Value, l: Value| save(&new, json!({ "make": [], "off": [], "letters": [[of, l]] }));
    let b = again(of(1), json!({ "face": "serif", "size": 9, "color": "#c81e1e" })).unwrap().fields().unwrap()["pages"][0].clone();
    assert_eq!([&b[1]["face"], &b[1]["size"], &b[1]["color"]], [&json!("serif"), &json!(9.0), &json!("#c81e1e")]);
    assert_eq!((&b[0], &b[2]), (&list[0], &list[2]));
    for (at, l) in [(json!(999_999), json!({ "face": "sans", "size": 9, "color": "#000000" })), (of(1), json!(null)), (json!("x"), json!({ "face": "sans", "size": 9, "color": "#000000" })), (of(1), json!({ "face": "comic", "size": 9, "color": "#000000" }))] {
        assert!(again(at.clone(), l.clone()).is_err(), "{at} {l}");
    }
    assert!(save(&new, json!({ "make": [], "off": [], "letters": 5 })).is_err());
    let less = save(&new, json!({ "make": [], "off": [of(0), of(2)] })).unwrap();
    assert_eq!(less.fields().unwrap()["pages"][0].as_array().unwrap().len(), 2);
    for bad in [json!({ "make": 1, "off": [] }), json!({ "make": [], "off": [] }), json!({ "make": [] }), json!({ "make": [one("A", 20, json!({ "kind": "script" }))], "off": [] }),
        json!({ "make": [one("A", 20, json!({ "kind": "total", "sum": [{}] }))], "off": [] }), json!({ "make": [one("A", 20, json!({ "box": [1] }))], "off": [] }), json!({ "make": [], "off": [999] })] {
        assert!(save(&new, bad.clone()).is_err(), "{bad}");
    }
    assert!(new.totals(&json!({})).is_err());
}

#[test]
fn pages_that_are_not_the_files_are_refused() {
    let v = commonty_shared_pdf::Viewer::open(file(), &Cancel::new()).unwrap();
    for pages in [json!([]), json!([{ "page": 1, "turn": 0 }]), json!([{ "page": 0, "turn": 4 }]), json!([{ "page": 0, "turn": 0 }, { "page": 0, "turn": 1 }])] {
        assert!(matches!(v.arranged(placed(&pages).unwrap(), &Cancel::new()), Err(Failure::Fixed(_))), "{pages}");
    }
    for bad in [json!(null), json!([{ "page": -1, "turn": 0 }]), json!([{ "page": 0 }]), json!([{ "page": 0, "turn": 256 }])] {
        assert!(placed(&bad).is_none(), "{bad}");
    }
    // a file whose cross-reference had to be guessed is said to stay as it is before anyone begins
    let broken = String::from_utf8(file()).unwrap().replace("startxref", "startxxxx").into_bytes();
    let v = commonty_shared_pdf::Viewer::open(broken, &Cancel::new()).unwrap();
    assert!(matches!(v.may_arrange(&Cancel::new()), Err(Failure::Fixed(_))));
    assert!(matches!(v.may_delete(&Cancel::new()), Err(Failure::Fixed(_))));
}

#[test]
fn the_first_page_is_begun_as_the_file_is_opened_and_given_once() {
    assert_eq!(asked("/3/begun"), Some((3, Which::Begun)));
    assert_eq!(asked("/3/0/1.5"), Some((3, Which::Page(0, 1.5))));
    assert_eq!((asked("/3/2/mark5"), asked("/3/photo/1")), (Some((3, Which::Mark(2, 5))), Some((3, Which::Photo(1)))));
    assert_eq!(asked("/3/0/1.5/whole"), Some((3, Which::Whole(0, 1.5))));
    assert_eq!(asked("/3/0/1.5/bare/4-7"), Some((3, Which::Bare(0, 1.5, vec![4, 7]))));
    assert_eq!((asked("/3/0/1.5/bare/"), asked("/3/0/1.5/bare/4-x")), (None, None));
    for bad in ["", "/", "/3", "/x/begun", "/3/begun/1", "/3/-1/1", "/3/0/x", "/3/0/whole", "/3/0/1/2", "/3/0/1/whole/whole", "/3/0/mark", "/3/0/mark-1", "/3/photo/x", "/3/photo"] {
        assert_eq!(asked(bad), None, "{bad}");
    }
    let s = Sessions::new();
    let id = s.open(file(), &Cancel::new()).unwrap();
    let v = s.get(id).unwrap();
    // the window has not said how wide it is, or nothing that can be: it asks for the page as for any other
    for room in [None, Some((0.0, 1.0)), Some((20.0, 1.0)), Some((f64::NAN, 1.0)), Some((900.0, 0.0)), Some((900.0, f64::INFINITY))] {
        assert!(v.begin(room).is_none(), "{room:?}");
    }
    assert!(v.picture(Which::Begun, &Cancel::new()).is_err());
    // 400 points across at one and a half dots each: what the window works out for this room
    let draw = v.begin(Some((900.0, 1.0))).unwrap();
    let there = std::thread::spawn(draw);
    let png = v.picture(Which::Begun, &Cancel::new()).unwrap();
    there.join().unwrap();
    assert_eq!(png, v.picture(Which::Page(0, 1.5), &Cancel::new()).unwrap());
    assert!(v.picture(Which::Begun, &Cancel::new()).is_err(), "given once");
    // work that was never done, as when the device was locked, keeps nobody waiting
    drop(v.begin(Some((900.0, 1.0))));
    assert!(v.picture(Which::Begun, &Cancel::new()).is_err());
}

// pages of 300 by 400 with this content each
fn pages(content: &[&str]) -> Vec<u8> {
    let n = content.len();
    let mut objs = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [{}] /Count {n} /MediaBox [0 0 300 400] /Resources << /Font << /F1 3 0 R >> >> >>", (0..n).map(|i| format!("{} 0 R", 4 + 2 * i)).collect::<Vec<_>>().join(" ")),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    for (i, c) in content.iter().enumerate() {
        objs.push(format!("<< /Type /Page /Parent 2 0 R /Contents {} 0 R >>", 5 + 2 * i));
        objs.push(format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()));
    }
    let (mut out, mut rows) = (b"%PDF-1.4\n".to_vec(), String::new());
    for (i, o) in objs.iter().enumerate() {
        rows += &format!("{:010} 00000 n \n", out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let (at, size) = (out.len(), objs.len() + 1);
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n{rows}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n").as_bytes());
    out
}

fn compared(was: &[&str], now: &[&str]) -> (Value, Vec<Value>) {
    let s = Sessions::new();
    let (a, b) = (s.open(pages(was), &Cancel::new()).unwrap(), s.open(pages(now), &Cancel::new()).unwrap());
    let r = s.handle(&json!({ "do": "compare", "session": b, "with": a })).unwrap();
    let looks = r["pages"].as_array().unwrap().iter().map(|p| s.handle(&json!({ "do": "compareLook", "session": b, "with": a, "was": p[0], "now": p[1] })).unwrap()["boxes"].clone()).collect();
    (r, looks)
}

#[test]
fn two_versions_are_told_apart_by_their_words_and_their_looks() {
    let one = "BT /F1 12 Tf 40 340 Td (The rent is 850 euros a month) Tj ET";
    let two = "BT /F1 12 Tf 40 340 Td (The house has three rooms and a garden) Tj ET";
    let box_ = "100 100 40 30 re f";
    // the same twice, however it is written
    let (r, looks) = compared(&[one, two, box_], &["BT /F1 12 Tf 40 340 Td (The rent) Tj ( is 850 euros a month) Tj ET", two, box_]);
    assert_eq!((&r["changes"], &r["pages"], &looks), (&json!([]), &json!([[0, 0], [1, 1], [2, 2]]), &vec![json!([]); 3]));
    // a word is another, a page came in before, and a drawing moved on a page that stayed
    let now = [two, &one.replace("850", "900"), &format!("{} 200 200 40 30 re f", two.replace("house", "flat")), box_];
    let was = [one, &format!("{} 60 200 40 30 re f", two.replace("house", "flat")), box_];
    let (r, looks) = compared(&was, &now);
    let said: Vec<_> = r["changes"].as_array().unwrap().iter().map(|c| (c["was"]["text"].as_str().unwrap(), c["now"]["text"].as_str().unwrap(), c["now"]["page"].as_u64().unwrap())).collect();
    assert_eq!(said, [("", "The house has three rooms and a garden", 0), ("850", "900", 1)]);
    assert_eq!(r["pages"], json!([[0, 1], [1, 2], [2, 3]]));
    // the word that changed is no other look; the drawing is, where it was and where it is
    assert_eq!((&looks[0], &looks[2]), (&json!([]), &json!([])));
    assert_eq!(looks[1], json!([[56.0, 168.0, 104.0, 200.0], [200.0, 168.0, 240.0, 200.0]]));
    // a page without words that only one has, and nothing at all against something
    let (r, _) = compared(&[one], &[one, box_]);
    assert_eq!((&r["changes"], &r["alone"]), (&json!([]), &json!({ "was": [], "now": [1] })));
    let (r, _) = compared(&[""], &[one]);
    assert_eq!(r["changes"][0]["was"], json!({ "page": 0, "down": 0.0, "boxes": [], "text": "" }));
}

#[test]
fn every_place_of_a_name_is_found_however_it_is_set() {
    let s = Sessions::new();
    let first = "BT /F1 12 Tf 14 TL 40 340 Td (Between Ann Smith, owner, and ANN) Tj T* (SMITH\\'s blacksmith Annsmithson.) Tj ET";
    // letters set apart one by one, and a line up the page
    let second = "BT /F1 12 Tf 40 340 Td 6 Tc (Ann Smith) Tj ET BT /F1 12 Tf 0 1 -1 0 200 100 Tm (for Ann Smith) Tj ET";
    let id = s.open(pages(&[first, "", second]), &Cancel::new()).unwrap();
    let ask = |text: &str, inside: bool| s.handle(&json!({ "do": "places", "session": id, "text": text, "inside": inside })).unwrap();
    let r = ask(" ann  smith", false);
    let boxes: Vec<(usize, [f64; 4])> = serde_json::from_value(r["boxes"].clone()).unwrap();
    // on the first page one of them ends a line, and is two boxes
    assert_eq!((boxes.iter().filter(|b| b.0 == 0).count(), &r["next"]), (3, &json!(null)), "{r}");
    let up = boxes.last().unwrap().1;
    assert!(boxes.last().unwrap().0 == 2 && up[3] - up[1] > 40.0 && up[2] - up[0] < 14.0, "{r}");
    let level: Vec<_> = boxes.iter().filter(|b| b.0 == 2 && b.1[2] < 180.0).collect();
    assert!(level.iter().map(|b| b.1[2] - b.1[0]).sum::<f64>() > 80.0, "{r}");
    assert_eq!(ask("smith", false)["boxes"].as_array().unwrap().iter().filter(|b| b[0] == 0).count(), 2);
    assert_eq!(ask("smith", true)["boxes"].as_array().unwrap().iter().filter(|b| b[0] == 0).count(), 4);
    for none in ["", "  ", "Jones"] {
        assert_eq!(ask(none, true), json!({ "boxes": [], "next": null }));
    }
}

#[test]
fn a_layer_is_switched_for_reading_and_saved_only_when_asked() {
    let s = Sessions::new();
    // its page as the layer: any object that has a dictionary will do
    let id = s.open(file_with("/OCProperties << /OCGs [3 0 R] /D << /OFF [3 0 R] >> >> "), &Cancel::new()).unwrap();
    let ask = |a: Value| { let mut a = a; a["session"] = json!(id); s.handle(&a) };
    assert_eq!(ask(json!({ "do": "info" })).unwrap()["layers"], true);
    let is = |on: bool| json!({ "layers": [{ "name": "", "depth": 0, "id": 3, "on": on, "locked": false }], "other": on });
    assert_eq!(ask(json!({ "do": "layers" })).unwrap(), is(false));
    let v = s.get(id).unwrap();
    assert!(v.changed(&json!({ "layers": true }), &Default::default(), &Cancel::new()).is_err());
    assert_eq!(ask(json!({ "do": "layer", "layer": 3, "on": true })).unwrap(), is(true));
    let new = v.changed(&json!({ "layers": true }), &Default::default(), &Cancel::new()).unwrap();
    assert_eq!(new.layers().unwrap()["other"], false);
    assert_eq!(ask(json!({ "do": "layer", "layer": null })).unwrap(), is(false));
    for bad in [json!(9), json!("4"), json!(-1), json!(1e20)] {
        assert!(ask(json!({ "do": "layer", "layer": bad, "on": true })).is_err(), "{bad}");
    }
    let plain = s.open(file(), &Cancel::new()).unwrap();
    assert_eq!(s.handle(&json!({ "do": "info", "session": plain })).unwrap()["layers"], false);
}
