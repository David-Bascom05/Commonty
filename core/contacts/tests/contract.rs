//! What Contacts promises about files (docs/design/contacts.md)
use commonty_contacts::*;

fn way(kind: Kind, label: &str, value: &str) -> Way {
    Way { kind, label: label.into(), value: value.into() }
}

fn one(file: &str) -> Person {
    let r = read(file.as_bytes());
    assert_eq!((r.people.len(), &r.left_out), (1, &vec![]), "{r:?}");
    r.people[0].clone()
}

#[test]
fn what_google_apple_and_an_old_phone_write_is_read() {
    let google = one("BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Dr. Ann Mary Miller\r\nN:Miller;Ann;Mary;Dr.;\r\nEMAIL;TYPE=INTERNET;TYPE=HOME:ann@example.org\r\nitem1.EMAIL;TYPE=INTERNET:a.miller@example.com\r\nitem1.X-ABLabel:Choir\r\nTEL;TYPE=CELL:+49 170 1234567\r\nADR;TYPE=HOME:;;Long Street 1\\, back;Berlin;;10115;Germany\r\nitem2.URL:https\\://example.org/ann\r\nitem2.X-ABLabel:_$!<HomePage>!$_\r\nBDAY:1990-03-09\r\nCATEGORIES:myContacts,Choir\r\nNOTE:Likes tea\\nand rain\r\nEND:VCARD\r\n");
    assert_eq!((google.name.as_str(), google.given.as_str(), google.family.as_str()), ("Dr. Ann Mary Miller", "Ann Mary", "Miller"));
    assert_eq!((google.birthday.as_str(), google.note.as_str(), google.groups.len()), ("1990-03-09", "Likes tea\nand rain", 2));
    assert_eq!(
        google.ways,
        [
            way(Kind::Email, "home", "ann@example.org"),
            way(Kind::Email, "Choir", "a.miller@example.com"),
            way(Kind::Phone, "mobile", "+49 170 1234567"),
            way(Kind::Postal, "home", "\n\nLong Street 1, back\nBerlin\n\n10115\nGermany"),
            way(Kind::Link, "homepage", "https://example.org/ann"),
        ]
    );
    assert_eq!(google.more, "");

    let apple = one("BEGIN:VCARD\nVERSION:3.0\nN:Bauer;Bob;;;\nFN:Bob Bauer\nORG:Bauer & Sons;Office;\nTEL;type=WORK;type=VOICE;type=pref:030 1234567\nBDAY;X-APPLE-OMIT-YEAR=1604:1604-02-29\nitem1.X-ABDATE;type=pref:2015-06-01\nitem1.X-ABLabel:_$!<Anniversary>!$_\nEND:VCARD\n");
    assert_eq!((apple.org.as_str(), apple.birthday.as_str()), ("Bauer & Sons, Office", "--02-29"));
    assert_eq!(apple.more, "item1.X-ABDATE;TYPE=pref:2015-06-01\nitem1.X-ABLABEL:_$!<Anniversary>!$_", "what is shown nowhere is kept with its label");

    let old = one("BEGIN:VCARD\r\nVERSION:2.1\r\nN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:M=C3=BCller;J=C3=B6rg;;;\r\nFN;CHARSET=ISO-8859-1;ENCODING=QUOTED-PRINTABLE:J=F6rg =\r\nM=FCller\r\nTEL;CELL;PREF:0170111\r\nTEL;HOME;VOICE:030222333\r\nPHOTO;ENCODING=BASE64;JPEG:/9j/\r\n4AAQ\r\n SkZJ\r\n\r\nEND:VCARD\r\n");
    assert_eq!((old.name.as_str(), old.family.as_str(), old.given.as_str()), ("Jörg Müller", "Müller", "Jörg"));
    assert_eq!(old.ways, [way(Kind::Phone, "mobile", "0170111"), way(Kind::Phone, "home", "030222333")]);
    assert_eq!(old.picture, [0xff, 0xd8, 0xff, 0xe0, 0, 0x10, 0x4a, 0x46, 0x49]);

    let four = one("BEGIN:VCARD\nVERSION:4.0\nFN:Cem\nTEL;VALUE=uri;TYPE=\"voice,home\":tel:+90-212-555\nEMAIL;PREF=2:x@example.org\nEMAIL;PREF=1:y@example.org\nBDAY:--0309\nPHOTO:data:image/jpeg;base64,/9j/\nPHOTO:https://example.org/me.jpg\nEND:VCARD\n");
    assert_eq!(four.ways[0], way(Kind::Email, "", "y@example.org"), "the one to be reached by stands first");
    assert_eq!((four.ways[1].value.as_str(), four.ways[1].label.as_str()), ("+90-212-555", "home"));
    assert_eq!((four.birthday.as_str(), four.picture.len()), ("--03-09", 3));

    let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain("BEGIN:VCARD\r\nFN:Žofie\r\nEND:VCARD\r\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
    assert_eq!(read(&utf16).people[0].name, "Žofie");
}

#[test]
fn what_is_written_reads_the_same_again() {
    let ann = Person {
        name: "Ann; \"Mary\", Müller\\n 日本 語".repeat(9),
        given: "Ann, Mary".into(),
        family: "Mül;ler".into(),
        org: "A, B; C".into(),
        role: "Boss".into(),
        note: "one\ntwo\\nthree;\n\nfour".into(),
        birthday: "--03-09".into(),
        groups: vec!["Choir, old".into(), "Family".into()],
        ways: vec![
            way(Kind::Email, "", "ann@example.org"),
            way(Kind::Email, "Summer; house", "b@example.org"),
            way(Kind::Phone, "mobile", "+49 170 1"),
            way(Kind::Phone, "main", "030 1"),
            way(Kind::Postal, "work", "\n\nStreet 1, back; left\nTown\n\n1\nLand"),
            way(Kind::Link, "home", "https://example.org/?a=1,2;3"),
        ],
        uid: "urn:uuid:1".into(),
        picture: vec![7; 500],
        more: "NICKNAME:Annie\nitem1.X-ABDATE;TYPE=pref:2015-06-01\nitem1.X-ABLABEL:Moved in".into(),
    };
    let bare = Person { name: "Bo".into(), ..Person::default() };
    let file = write(&[ann.clone(), bare.clone()]);
    assert!(file.split("\r\n").all(|l| l.len() <= 75), "lines are folded");
    let r = read(file.as_bytes());
    assert_eq!(r.left_out, []);
    assert_eq!(r.people, [ann, bare]);
}

#[test]
fn what_does_not_come_in_is_named() {
    let many: String = (0..MOST_WAYS + 1).map(|i| format!("TEL:{i}\n")).collect();
    let file = format!(
        "BEGIN:VCARD\nFN:Ann\n{many}END:VCARD\nBEGIN:VCARD\nVERSION:3.0\nEND:VCARD\nBEGIN:VCARD\nFN:Bob\nNOTE:{}\nEND:VCARD\nBEGIN:VCARD\nFN:Cut off\nTEL:1\n",
        "ü".repeat(MOST_VALUE)
    );
    let r = read(file.as_bytes());
    let said: Vec<(&str, What)> = r.left_out.iter().map(|l| (l.who.as_str(), l.what)).collect();
    assert_eq!(said, [("Ann", What::Ways), ("", What::Card), ("Bob", What::Text), ("Cut off", What::Card)]);
    assert_eq!((r.people.len(), r.people[0].ways.len(), r.people[1].note.len()), (2, MOST_WAYS, MOST_VALUE));
}

#[test]
fn a_list_is_in_the_order_people_look_for() {
    let p = |given: &str, family: &str, name: &str| Person { given: given.into(), family: family.into(), name: name.into(), ..Person::default() };
    let all = [p("", "", "4 You"), p("Émile", "Zola", ""), p("ann", "Öztürk", ""), p("Ann", "Adams", ""), p("", "", ""), p("", "", "Łukasz"), p("Eva", "O’Hara", "")];
    let names = |by| sorted(&all, by).into_iter().map(|i| [&all[i].given, &all[i].family, &all[i].name].into_iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>();
    assert_eq!(names(By::Given), ["Ann Adams", "ann Öztürk", "Émile Zola", "Eva O’Hara", "Łukasz", "4 You", ""]);
    assert_eq!(names(By::Family), ["Ann Adams", "Łukasz", "Eva O’Hara", "ann Öztürk", "Émile Zola", "4 You", ""]);
}

#[test]
fn likely_doubles_are_found_and_a_family_is_not_one_person() {
    let p = |name: &str, birthday: &str, ways: &[Way]| Person { name: name.into(), birthday: birthday.into(), ways: ways.to_vec(), ..Person::default() };
    let all = [
        p("Ann Miller", "1990-03-09", &[way(Kind::Phone, "home", "030 1234567"), way(Kind::Email, "", "Ann@Example.org")]),
        p("Bob Miller", "", &[way(Kind::Phone, "home", "+49 30 1234567")]),
        p("Miller, Ann", "--03-09", &[]),
        p("A. Miller", "", &[way(Kind::Phone, "", "+49 (30) 123-4567")]),
        p("", "", &[way(Kind::Email, "", "ann@example.org")]),
        p("Ann Miller", "1961-12-01", &[]),
        p("Mum", "", &[]),
        p("Mum", "", &[]),
    ];
    let d = |a, b, why| Double { a, b, why };
    assert_eq!(doubles(&all), [d(0, 2, Why::Name), d(0, 3, Why::Phone), d(0, 4, Why::Email)]);
}

#[test]
fn twenty_thousand_people_are_read_sorted_and_compared_at_once() {
    let all: Vec<Person> = (0..MOST_PEOPLE)
        .map(|i| Person { name: format!("Name{} Family{}", i % 700, i), family: format!("Family{i}"), ways: vec![way(Kind::Phone, "", &format!("+49 30 {i:07}")), way(Kind::Email, "", "info@example.org")], ..Person::default() })
        .collect();
    let file = write(&all);
    assert_eq!(read(file.as_bytes()).people.len(), MOST_PEOPLE);
    assert_eq!(sorted(&all, By::Family).len(), MOST_PEOPLE);
    assert_eq!(doubles(&all), [], "an address that everybody has says nothing");
    let r = read(format!("{file}BEGIN:VCARD\nFN:One more\nEND:VCARD\n").as_bytes());
    assert_eq!((r.people.len(), r.left_out[0].what), (MOST_PEOPLE, What::Rest));
}
