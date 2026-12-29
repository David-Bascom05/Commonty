//! Leaked passwords (docs/design/passwords.md, Leaked passwords), asked only
//! where the person turned it on. The service is given the first five
//! characters of a password's SHA-1, and answers with every hash it knows that
//! begins so; the device looks for its own among them. Neither a password nor a
//! whole hash leaves the device, and what was found is kept in memory until
//! Passwords closes
use sha1::Digest;
use std::collections::{BTreeMap, HashMap};

pub type Hash = [u8; 20];

/// Prefixes asked in one go: the window asks again while there are `more`
pub const AT_ONCE: usize = 32;
const TOGETHER: usize = 8;

pub fn hash(password: &str) -> Hash {
    sha1::Sha1::digest(password.as_bytes()).into()
}

fn hex(h: &Hash) -> String {
    h.iter().map(|b| format!("{b:02X}")).collect()
}

/// What the service is given: 20 bits, which hundreds of known passwords share
pub fn prefix(h: &Hash) -> String {
    hex(h)[..5].to_string()
}

/// Whether the answer to `prefix(h)` lists `h`: lines of `REST:COUNT`; those
/// with a count of 0 only pad the answer out
pub fn lists(answer: &str, h: &Hash) -> bool {
    let whole = hex(h);
    answer.lines().filter_map(|l| l.trim().split_once(':')).any(|(rest, n)| rest.eq_ignore_ascii_case(&whole[5..]) && n.trim().parse::<u64>() != Ok(0))
}

/// Asks for the hashes `known` does not have, `AT_ONCE` prefixes at most.
/// Gives what was learned, whether some are left, and why one failed
pub fn look(wanted: &[Hash], known: &HashMap<Hash, bool>, ask: &(dyn Fn(&str) -> Result<String, String> + Sync)) -> (Vec<(Hash, bool)>, bool, Option<String>) {
    let mut by: BTreeMap<String, Vec<Hash>> = BTreeMap::new();
    for h in wanted.iter().filter(|h| !known.contains_key(*h)) {
        by.entry(prefix(h)).or_default().push(*h);
    }
    let all: Vec<_> = by.into_iter().collect();
    let (now, later) = all.split_at(all.len().min(AT_ONCE));
    let answers: Vec<_> = now
        .chunks(TOGETHER)
        .flat_map(|some| {
            std::thread::scope(|s| {
                let asked: Vec<_> = some.iter().map(|(p, hs)| (hs, s.spawn(move || ask(p)))).collect();
                asked.into_iter().map(|(hs, t)| (hs, t.join().unwrap_or_else(|_| Err("no answer".into())))).collect::<Vec<_>>()
            })
        })
        .collect();
    let mut learned = Vec::new();
    let mut failed = None;
    for (hs, answer) in answers {
        match answer {
            Ok(a) => learned.extend(hs.iter().map(|h| (*h, lists(&a, h)))),
            Err(e) => failed = Some(e),
        }
    }
    (learned, !later.is_empty(), failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn five_characters_leave_the_device_and_no_more() {
        let asked = Mutex::new(Vec::new());
        // "password" is 5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8 (RFC 3174's hash)
        let leaked = hash("password");
        let ours = [leaked, hash("made-up-quartz-lantern")];
        let service = |p: &str| {
            asked.lock().unwrap().push(p.to_string());
            Ok(format!("0000000000000000000000000000000000A:3\r\n{}:9\r\n", if p == "5BAA6" { "1E4C9B93F3F0682250B6CF8331B7EE68FD8" } else { "0000000000000000000000000000000000B" }))
        };
        let (learned, more, failed) = look(&ours, &HashMap::new(), &service);
        let known: HashMap<Hash, bool> = learned.into_iter().collect();
        assert_eq!((known[&leaked], known[&ours[1]], more, failed), (true, false, false, None));
        let mut a = asked.lock().unwrap().clone();
        a.sort();
        assert_eq!(a.len(), 2);
        assert!(a.iter().all(|p| p.len() == 5) && a.contains(&"5BAA6".to_string()));
        // known already: nobody is asked again
        asked.lock().unwrap().clear();
        assert_eq!(look(&ours, &known, &service).0, vec![]);
        assert!(asked.lock().unwrap().is_empty());
    }

    #[test]
    fn padding_is_no_leak_and_a_failure_is_said() {
        let h = hash("password");
        assert!(!lists("1E4C9B93F3F0682250B6CF8331B7EE68FD8:0", &h));
        assert!(!lists("", &h));
        let (learned, _, failed) = look(&[h], &HashMap::new(), &|_| Err("away".into()));
        assert_eq!((learned, failed), (vec![], Some("away".into())), "never taken for a clean one");
        let many: Vec<Hash> = (0..100).map(|n| hash(&format!("made-up-{n}"))).collect();
        let (learned, more, _) = look(&many, &HashMap::new(), &|_| Ok(String::new()));
        assert!(more && learned.len() >= AT_ONCE && learned.len() < 100);
    }
}
