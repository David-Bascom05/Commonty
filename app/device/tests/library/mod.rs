// Files of one chunk each, half of them saved twice, as records only
use commonty_app_device::device::Device;
use commonty_storage::catalog::{BundleRec, BundleState, ChunkLoc, Entry};

pub fn fill(d: &Device, files: u32) {
    d.with_client_mut(|c| {
        c.put("photos/o/like", b"one of them").map_err(|e| e.to_string())?;
        let like = c.heads_of("photos/o/like").pop().ok_or("not there")?;
        for i in 0..files {
            let id = *blake3::hash(&i.to_le_bytes()).as_bytes();
            let bundle = *blake3::hash(&(i / 256).to_be_bytes()).as_bytes();
            if i % 256 == 0 {
                c.cat.apply(Entry::Bundle(Box::new(BundleRec { id: bundle, len: 0, state: BundleState::Open, chunks: vec![], stripe: None, old: None, gen: 0 })));
            }
            c.cat.apply(Entry::Chunk(id, ChunkLoc { bundle, offset: (i % 256) as u64 * 1000, sealed: 1000, plain: 900, key: Some(id) }));
            c.cat.apply(Entry::Manifest(id, vec![commonty_storage::catalog::ChunkRef { id, len: 900 }]));
            let mut parent = None;
            for _ in 0..1 + i % 2 {
                let mut v = like.clone();
                (v.id, v.path, v.parent, v.content) = (c.cat.next_id(), format!("photos/p/{i:06}").into_bytes(), parent, id);
                parent = Some(v.id);
                c.cat.apply(Entry::Version(v));
            }
        }
        // sent, so that none is looked for or closed later
        c.cat.close_open();
        c.save().map_err(|e| e.to_string())
    })
    .unwrap();
}
