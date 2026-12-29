// The star (labels.rs): on a message it shows on its whole conversation, it is
// under Starred and nowhere among the labels, and it moves nothing.
use super::*;
use crate::lists::tests::take;

#[test]
fn a_star_is_listed_and_is_no_label_to_pick() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let ids = ann.with_client_mut(|c| Ok([take(c, 1).id, take(c, 2).id])).unwrap();
    let list = |f: MailFilter| ann.mail(&Mail::List { filter: f }).unwrap();
    let stars = || list(MailFilter { label: Some(" starred".into()), ..MailFilter::default() })["entries"].clone();
    let star = |ids: &[String], on| ann.mail(&Mail::Star { ids: ids.to_vec(), on });
    let before = list(MailFilter::default());
    assert_eq!((stars(), before["entries"][0]["starred"].clone()), (json!([]), json!(false)));

    // one that is gone meanwhile is passed over; one alone that is, is said
    star(&[ids[0].clone(), "gone".into()], true).unwrap();
    star(&ids[..1], true).unwrap();
    assert!(star(&["gone".into()], true).is_err());
    // so with marks and labels
    let label = |ids: &[String], on| ann.mail(&Mail::Label { ids: ids.to_vec(), label: "house".into(), on });
    let read = |ids: &[String], on| ann.mail(&Mail::MarkAll { ids: ids.to_vec(), read: Some(on), spam: None, archived: None, trashed: None });
    let with_gone = ["gone".to_string(), ids[0].clone(), ids[0].clone()];
    let is_read = || list(MailFilter::default())["entries"].as_array().unwrap().iter().find(|e| e["id"] == json!(ids[0])).unwrap()["read"].clone();
    let was = is_read() == json!(true);
    read(&with_gone, !was).unwrap();
    assert_eq!(is_read(), json!(!was));
    read(&with_gone, was).unwrap();
    label(&with_gone, true).unwrap();
    assert_eq!(list(MailFilter { label: Some("house".into()), ..MailFilter::default() })["entries"].as_array().unwrap().len(), 1);
    label(&with_gone, false).unwrap();
    assert!(read(&["gone".into()], true).is_err() && label(&["gone".into()], true).is_err());
    let one = stars();
    assert_eq!((one.as_array().unwrap().len(), &one[0]["id"], &one[0]["starred"]), (1, &json!(ids[0]), &json!(true)));
    assert_eq!(ann.mail(&Mail::Open { id: ids[0].clone(), quietly: true }).unwrap()["entry"]["starred"], true);
    let now = list(MailFilter::default());
    assert_eq!((&now["labels"], &now["unread"], now["entries"].as_array().unwrap().len()), (&before["labels"], &before["unread"], before["entries"].as_array().unwrap().len()));
    assert_eq!(list(MailFilter { text: Some("is:starred".into()), ..MailFilter::default() })["entries"].as_array().unwrap().len(), 1);

    // archived it keeps its star, in the Trash it is under Trash alone
    let put = |archived, trashed| ann.mail(&Mail::MarkAll { ids: ids[..1].to_vec(), read: None, spam: None, archived, trashed }).unwrap();
    put(Some(true), None);
    assert_eq!(stars().as_array().unwrap().len(), 1);
    put(None, Some(true));
    assert_eq!(stars(), json!([]));
    put(None, Some(false));
    star(&ids, false).unwrap();
    assert_eq!(stars(), json!([]));
}
