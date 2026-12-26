//! Immutable ciphertext admission. A Merkle sum root binds opaque paths,
//! exact lengths and hashes. A repair peer needs no content-decryption key.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Blob { pub path: String, pub bytes: u64, pub hash: String }
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Root { pub hash: String, pub bytes: u64, pub count: u64 }
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Step { pub left: bool, pub root: Root }
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Proof { pub blob: Blob, pub siblings: Vec<Step> }

fn hash(s: &str) -> Result<[u8;32], String> {
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) { return Err("invalid blob digest".into()); }
    hex::decode(s).map_err(|e| e.to_string())?.try_into().map_err(|_| "invalid blob digest".into())
}
impl Blob {
    pub fn of(path: String, bytes: &[u8]) -> Self {
        Self { path, bytes: bytes.len() as u64, hash: blake3::hash(bytes).to_hex().to_string() }
    }
    fn leaf(&self) -> Result<Root, String> {
        if self.path.is_empty() || self.path.len() > 4096 || self.path.contains(['\\', '\0'])
            || self.path.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
            return Err("invalid admitted blob path".into());
        }
        let mut bytes = b"commonty admitted blob v1\0".to_vec();
        bytes.extend((self.path.len() as u64).to_be_bytes());
        bytes.extend(self.path.as_bytes());
        bytes.extend(self.bytes.to_be_bytes());
        bytes.extend(hash(&self.hash)?);
        Ok(Root { hash: blake3::hash(&bytes).to_hex().to_string(), bytes: self.bytes, count: 1 })
    }
}
fn join(left: &Root, right: &Root) -> Result<Root, String> {
    if left.count == 0 || right.count == 0 { return Err("empty admission subtree".into()); }
    let bytes = left.bytes.checked_add(right.bytes).ok_or("admitted bytes overflow")?;
    let count = left.count.checked_add(right.count).ok_or("admitted blob count overflow")?;
    let mut encoded = b"commonty admitted branch v1\0".to_vec();
    for node in [left, right] {
        encoded.extend(hash(&node.hash)?);
        encoded.extend(node.bytes.to_be_bytes());
        encoded.extend(node.count.to_be_bytes());
    }
    Ok(Root { hash: blake3::hash(&encoded).to_hex().to_string(), bytes, count })
}
/// Build once, then obtain witnesses without retaining ciphertext. Paths are
/// unique; a duplicated leaf cannot silently reduce accounted storage.
pub struct Tree { blobs: Vec<Blob>, levels: Vec<Vec<Root>> }
impl Tree {
    pub fn new(mut blobs: Vec<Blob>) -> Result<Self, String> {
        if blobs.is_empty() { return Err("an admission needs a blob".into()); }
        blobs.sort_by(|a, b| a.path.cmp(&b.path));
        if blobs.windows(2).any(|pair| pair[0].path == pair[1].path) { return Err("duplicate admitted path".into()); }
        let mut levels = vec![blobs.iter().map(Blob::leaf).collect::<Result<Vec<_>, _>>()?];
        while levels.last().expect("leaf level").len() > 1 {
            let next = levels.last().expect("leaf level").chunks(2).map(|pair| {
                if pair.len() == 2 { join(&pair[0], &pair[1]) } else { Ok(pair[0].clone()) }
            }).collect::<Result<Vec<_>, _>>()?;
            levels.push(next);
        }
        Ok(Self { blobs, levels })
    }
    pub fn root(&self) -> Root { self.levels.last().expect("root level")[0].clone() }
    pub fn proof(&self, path: &str) -> Result<Proof, String> {
        let mut index = self.blobs.binary_search_by(|blob| blob.path.as_str().cmp(path)).map_err(|_| "blob not admitted")?;
        let blob = self.blobs[index].clone();
        let mut siblings = Vec::new();
        for level in &self.levels[..self.levels.len() - 1] {
            let sibling = if index % 2 == 0 { index + 1 } else { index - 1 };
            if let Some(root) = level.get(sibling) { siblings.push(Step { left: sibling < index, root: root.clone() }); }
            index /= 2;
        }
        Ok(Proof { blob, siblings })
    }
}
impl Proof {
    pub fn verify(&self, root: &Root, path: &str, bytes: &[u8]) -> Result<(), String> {
        if self.blob.path != path || self.blob.bytes != bytes.len() as u64 || self.blob.hash != blake3::hash(bytes).to_hex().as_str() {
            return Err("repair bytes are not the admitted blob".into());
        }
        self.verify_membership(root)
    }
    pub fn verify_membership(&self, root: &Root) -> Result<(), String> {
        if self.siblings.len() > 64 { return Err("admission witness too long".into()); }
        let mut got = self.blob.leaf()?;
        for sibling in &self.siblings {
            got = if sibling.left { join(&sibling.root, &got)? } else { join(&got, &sibling.root)? };
        }
        if &got != root { return Err("blob is not in the admitted root".into()); }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn odd_trees_bind_every_byte_path_and_sum() {
        for count in 1..=17 {
            let tree = Tree::new((0..count).map(|i| Blob::of(format!("pieces/{i}"), &[i;13])).collect()).unwrap();
            assert_eq!(tree.root().bytes, u64::from(count) * 13);
            assert_eq!(tree.root().count, u64::from(count));
            for i in 0..count {
                let path = format!("pieces/{i}");
                let proof = tree.proof(&path).unwrap();
                proof.verify(&tree.root(), &path, &[i;13]).unwrap();
                assert!(proof.verify(&tree.root(), "pieces/other", &[i;13]).is_err());
                assert!(proof.verify(&tree.root(), &path, &[99;13]).is_err());
                let mut cheaper = tree.root(); cheaper.bytes -= 1;
                assert!(proof.verify_membership(&cheaper).is_err());
            }
        }
    }
    #[test]
    fn duplicate_paths_and_overflow_cannot_hide_charges() {
        let blob = Blob::of("x".into(), b"x");
        assert!(Tree::new(vec![blob.clone(), blob.clone()]).is_err());
        let mut huge = blob.clone(); huge.bytes = u64::MAX;
        let mut other = blob; other.path = "y".into();
        assert!(Tree::new(vec![huge, other]).is_err());
    }

    #[test]
    fn only_a_plain_relative_path_and_a_real_hash_are_admitted() {
        let admitted = |path: String| Tree::new(vec![Blob::of(path, b"x")]).is_ok();
        assert!(admitted("a/b.c".into()) && admitted("a".repeat(4096)));
        for bad in ["".into(), "a".repeat(4097), "a\\b".into(), "a\0".into(), "/a".into(), "a//b".into(),
            "a/./b".into(), "a/../b".into()] {
            assert!(!admitted(bad.clone()), "{bad:?}");
        }
        let mut blob = Blob::of("x".into(), b"x");
        blob.hash = "no hash".into();
        assert!(Tree::new(vec![blob]).is_err());
        // the root binds the content, not only the name and size
        let root = |bytes: &[u8]| Tree::new(vec![Blob::of("x".into(), bytes)]).unwrap().root();
        assert_ne!(root(b"a"), root(b"b"));
    }

    #[test]
    fn a_witness_is_bounded_and_joins_no_empty_subtree() {
        let tree = Tree::new(vec![Blob::of("x".into(), b"x")]).unwrap();
        let mut proof = tree.proof("x").unwrap();
        let empty = Root { hash: tree.root().hash, bytes: 0, count: 0 };
        for left in [true, false] {
            proof.siblings = vec![Step { left, root: empty.clone() }];
            assert_eq!(proof.verify_membership(&tree.root()), Err("empty admission subtree".into()));
        }
        let one = Step { left: true, root: tree.root() };
        proof.siblings = vec![one.clone(); 64];
        assert_eq!(proof.verify_membership(&tree.root()), Err("blob is not in the admitted root".into()));
        proof.siblings.push(one);
        assert_eq!(proof.verify_membership(&tree.root()), Err("admission witness too long".into()));
    }
}
