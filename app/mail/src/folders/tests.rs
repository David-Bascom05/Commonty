use super::*;

fn folders(of: &[(&str, &str)]) -> Folders {
    Folders { folders: of.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect() }
}

#[test]
fn what_two_devices_did_to_the_folders_is_joined() {
    let base = folders(&[("Work", "Work"), ("Trips", "Trips"), ("Old", "")]);
    // one renames Work and makes Home; the other deletes Trips and makes Old anew
    let a = folders(&[("Work", "Job"), ("Job", "Job"), ("Trips", "Trips"), ("Old", ""), ("Home", "Home")]);
    let b = folders(&[("Work", "Work"), ("Trips", ""), ("Old", "Old")]);
    let both = Folders::merge(Some(&base), &a, &b);
    assert_eq!(both, Folders::merge(Some(&base), &b, &a));
    assert_eq!(both.names().into_iter().collect::<Vec<_>>(), ["Home", "Job", "Old"]);
    assert_eq!(both.became("Work", &both.names()).as_deref(), Some("Job"));
    // one deletes what the other renames: it stays, renamed
    let gone = folders(&[("Work", ""), ("Trips", "Trips"), ("Old", "")]);
    for m in [Folders::merge(Some(&base), &a, &gone), Folders::merge(Some(&base), &gone, &a), Folders::merge(None, &a, &gone)] {
        assert_eq!(m.became("Work", &m.names()).as_deref(), Some("Job"));
    }
    assert_eq!(Folders::merge(Some(&base), &a, &a), a);
    // one within a folder that is gone keeps it there; names in a circle are no answer
    assert_eq!(folders(&[("A", ""), ("A/B", "A/B")]).names().len(), 2);
    let circle = folders(&[("A", "B"), ("B", "A")]);
    assert_eq!(circle.became("A", &circle.names()), None);
    assert!(inside("Work/A", "Work") && inside("Work", "Work") && !inside("Workshop", "Work"));
}
