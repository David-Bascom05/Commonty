// `Catalog::news`: absorbing what is new, on a catalog changed since it was
// worked out, is absorbing the whole of the other's.
use commonty_storage::boxes::MemStore;
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use std::sync::Arc;

#[test]
fn absorbing_the_news_is_absorbing_the_whole() {
    let tmp = tempfile::tempdir().unwrap();
    let keys = Keys::generate().unwrap();
    let device = |name: &str| Client::create(&tmp.path().join(name), name, keys.clone()).unwrap();
    let (mut a, mut b) = (device("a"), device("b"));
    for i in 0..300 {
        a.put(&format!("shared/{i}"), format!("first {i}").as_bytes()).unwrap();
    }
    b.cat.absorb(&a.cat);
    // the other device: files changed, deleted, new, one the same bytes as
    // one here, and its settings
    for i in 0..20 {
        b.put(&format!("shared/{i}"), format!("theirs {i}").as_bytes()).unwrap();
        b.delete(&format!("shared/{}", 100 + i)).unwrap();
        b.put(&format!("new/{i}"), format!("first {}", 200 + i).as_bytes()).unwrap();
    }
    // stored on a box, one of them condemned
    b.attach(1, "r", "h", "box", Arc::new(MemStore::new(1 << 30)));
    b.sync().unwrap();
    for i in 0..10 {
        b.delete(&format!("new/{i}")).unwrap();
    }
    b.save().unwrap();
    assert!(b.cat.bundles.iter().any(|(_, x)| x.stripe.is_some()), "nothing was stored");
    let condemned = *b.cat.bundles.iter().next().unwrap().0;
    b.cat.condemned.entry(condemned).or_default().insert(7);
    let snapshot = a.cat.clone();
    let news = snapshot.news(&b.cat);
    assert!(news.index.versions.len() <= 80, "{} versions in the news", news.index.versions.len());
    assert!(news.manifests.iter().count() <= 80, "{} manifests in the news of {}", news.manifests.iter().count(), b.cat.manifests.iter().count());
    // and here, after the snapshot
    for i in 10..30 {
        a.put(&format!("shared/{i}"), format!("mine {i}").as_bytes()).unwrap();
        a.delete(&format!("shared/{}", 200 + i)).unwrap();
    }
    let mut whole = a.cat.clone();
    whole.absorb(&b.cat);
    let mut part = a.cat.clone();
    part.absorb(&news);
    assert!(whole.encode(true) == part.encode(true), "not the same catalog");
    // gone for good there: gone here by the news too
    b.cat.gone.insert(condemned, ());
    let news = part.news(&b.cat);
    whole.absorb(&b.cat);
    part.absorb(&news);
    assert!(whole.encode(true) == part.encode(true), "not the same catalog after a clean-up");
    assert!(part.news(&b.cat).index.versions.is_empty(), "nothing is left to take");
    assert_eq!(part.news(&b.cat).chunks.iter().count(), 0);
}
