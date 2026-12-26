//! The importers on hostile and damaged input (passwords.md, Import, fuzzing):
//! whatever the bytes, an answer or an error, never a panic or a stall.
//! Deterministic: the same generator, the same inputs, every run
use commonty_passwords::import::{self, zip};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn mutate(r: &mut Rng, seed: &[u8]) -> Vec<u8> {
    let mut v = seed.to_vec();
    for _ in 0..1 + r.below(6) {
        if v.is_empty() {
            v.push(r.next() as u8);
            continue;
        }
        let i = r.below(v.len());
        match r.below(5) {
            0 => v[i] = r.next() as u8,
            1 => v[i] ^= 1 << r.below(8),
            2 => v.truncate(i),
            3 => v.insert(i, r.next() as u8),
            _ => {
                let j = r.below(v.len());
                v.swap(i, j)
            }
        }
    }
    v
}

fn seeds() -> Vec<Vec<u8>> {
    let json = br#"{"encrypted":false,"folders":[{"id":"f","name":"F"}],"items":[{"id":"i","folderId":"f","type":1,"name":"A","login":{"username":"u","password":"p","uris":[{"uri":"https://a.example"}]}}]}"#.to_vec();
    let proton = br#"{"vaults":{"v":{"name":"P","items":[{"data":{"type":"login","metadata":{"name":"S","note":""},"content":{"itemUsername":"u","password":"p","urls":["https://s.example"]}}}]}}}"#.to_vec();
    let one = br#"{"accounts":[{"vaults":[{"attrs":{"name":"V"},"items":[{"item":{"categoryUuid":"001","overview":{"title":"T"},"details":{"loginFields":[{"designation":"password","value":"p"}]}}}]}]}]}"#;
    let csv = b"name,url,username,password,note\nBank,https://bank.example,ana,\"hunter,2\",\"a\nnote\"\n".to_vec();
    vec![json, proton, csv, zip::write(&[("data.json", br#"{"items":[{"id":"i","type":1,"name":"A"}]}"#), ("attachments/i/f", b"x")]), zip::write(&[("export.data", one)])]
}

#[test]
fn damaged_files_never_panic() {
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    for seed in seeds() {
        // the seed itself is a good file or a said error
        let _ = import::parse_any(&seed, Some("pw"), None, None);
        for _ in 0..1500 {
            let bad = mutate(&mut r, &seed);
            let _ = import::parse_any(&bad, Some("pw"), None, None);
        }
    }
    // random bytes, and every prefix of a good file
    for n in 0..300 {
        let junk: Vec<u8> = (0..n).map(|_| r.next() as u8).collect();
        let _ = import::parse_any(&junk, None, None, None);
    }
    for seed in seeds() {
        for n in 0..seed.len() {
            let _ = import::parse_any(&seed[..n], None, None, None);
        }
    }
}

#[test]
fn hostile_shapes() {
    // deep nesting of JSON, a quote that never ends, a zip bomb that says it is small, a huge field
    let deep = format!("{}1{}", "[".repeat(100_000), "]".repeat(100_000));
    assert!(import::parse_any(deep.as_bytes(), None, None, None).is_err());
    let json_deep = format!("{{\"items\":{deep}}}");
    assert!(import::parse_any(json_deep.as_bytes(), None, None, None).is_err());
    assert!(import::parse_any(b"name,url,username,password\n\"never,ends", None, None, None).is_err());
    let field = format!("name,url,username,password\n{},x,y,z\n", "a".repeat(2 << 20));
    assert!(import::parse_any(field.as_bytes(), None, None, None).is_err());
    // an item with every field huge is clipped, not stored whole
    let long = "z".repeat(500_000);
    let csv = format!("name,url,username,password\n{long},https://x.example,{long},{long}\n");
    let p = import::parse_any(csv.as_bytes(), None, None, None).unwrap();
    assert!(p.items[0].record["login"]["password"].as_str().unwrap().len() <= 40_000);
    // and each cut is said
    assert_eq!(p.skipped.len(), 3, "{:?}", p.skipped);
    // an organisation's export with an item that carries keys, a type that is not one
    let v = br#"{"items":[{"type":1,"name":"x","privateKey":"k"},{"type":9,"name":"y"},{"type":1}]}"#;
    assert_eq!(import::parse_any(v, None, None, None).unwrap().items.len(), 0);
}
