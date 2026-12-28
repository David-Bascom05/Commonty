//! Renditions made at upload, packed per month (photos.md, Browsing): a few
//! files a month, never one object a picture, each sealed like any stored
//! file. A pack is its table (each picture's entry id, place and length) and
//! then the pictures.

const MAGIC: &[u8; 4] = b"CPP1";
const ROW: usize = 32 + 8 + 4;

/// The renditions made at upload, each the real picture at the size it is
/// shown: the grid's tile and its 2x for hi-dpi screens (kept on every
/// device), and the screen's, which is what opening a photo shows, whole
/// and at half (what a viewer up to 1280 pixels fits from, a quarter of
/// the decoding).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Grid,
    Grid2x,
    Screen,
    Half,
}
impl Size {
    pub fn name(self) -> &'static str { match self { Size::Grid => "g", Size::Grid2x => "g2", Size::Screen => "s", Size::Half => "h" } }
    // the short side for grid tiles (they are cropped square in the grid),
    // the long side for the screen's
    pub fn pixels(self) -> u32 { match self { Size::Grid => 256, Size::Grid2x => 512, Size::Screen => 2560, Size::Half => 1280 } }
    // the most bytes of pictures one pack holds
    fn budget(self) -> usize { match self { Size::Grid => 4 << 20, Size::Grid2x => 12 << 20, Size::Screen | Size::Half => 64 << 20 } }
}

pub fn build(thumbs: &[([u8; 32], &[u8])]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + thumbs.len() * ROW + thumbs.iter().map(|t| t.1.len()).sum::<usize>());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(thumbs.len() as u32).to_be_bytes());
    let mut at = 0u64;
    for (id, b) in thumbs {
        out.extend_from_slice(id);
        out.extend_from_slice(&at.to_be_bytes());
        out.extend_from_slice(&(b.len() as u32).to_be_bytes());
        at += b.len() as u64;
    }
    for (_, b) in thumbs { out.extend_from_slice(b); }
    out
}

/// A pack's table: each thumbnail's entry id and its bytes' place in the pack.
/// Each thumbnail's entry id and where its bytes are in the pack.
pub type Table = Vec<([u8; 32], std::ops::Range<usize>)>;

pub fn table(pack: &[u8]) -> Result<Table, String> {
    if pack.get(..4) != Some(MAGIC) { return Err("not a thumbnail pack".into()); }
    let n = u32::from_be_bytes(pack.get(4..8).ok_or("short")?.try_into().map_err(|_| "short")?) as usize;
    let body = 8usize.checked_add(n.checked_mul(ROW).ok_or("too many")?).ok_or("too many")?;
    if pack.len() < body { return Err("a damaged thumbnail pack".into()); }
    (0..n).map(|i| {
        let r = &pack[8 + i * ROW..8 + (i + 1) * ROW];
        let at = body + usize::try_from(u64::from_be_bytes(r[32..40].try_into().unwrap_or_default())).map_err(|_| "far")?;
        let len = u32::from_be_bytes(r[40..44].try_into().unwrap_or_default()) as usize;
        let end = at.checked_add(len).filter(|e| *e <= pack.len()).ok_or("a damaged thumbnail pack")?;
        Ok((r[..32].try_into().unwrap_or_default(), at..end))
    }).collect()
}

/// Pictures, each with its entry id.
pub type Tiles = Vec<([u8; 32], Vec<u8>)>;

/// The pictures a pack holds.
pub fn tiles(pack: &[u8]) -> Result<Tiles, String> {
    Ok(table(pack)?.into_iter().map(|(id, r)| (id, pack[r].to_vec())).collect())
}

/// How many of `new` go into a pack that holds `have`, from the first on:
/// up to the size's budget, and always one into an empty pack.
pub fn room(size: Size, have: &[([u8; 32], Vec<u8>)], new: &[([u8; 32], Vec<u8>)]) -> usize {
    let mut used: usize = have.iter().map(|t| t.1.len()).sum();
    let fit = new.iter().take_while(|t| { used = used.saturating_add(t.1.len()); used <= size.budget() }).count();
    if have.is_empty() { fit.max(new.len().min(1)) } else { fit }
}

/// How many bytes a pack's table takes, from its first 8: what is read of
/// a pack to know which pictures it holds, without its pictures.
pub fn table_len(first: &[u8]) -> Result<usize, String> {
    if first.get(..4) != Some(MAGIC) { return Err("not a thumbnail pack".into()); }
    let n = u32::from_be_bytes(first.get(4..8).ok_or("short")?.try_into().map_err(|_| "short")?) as usize;
    8usize.checked_add(n.checked_mul(ROW).ok_or("too many")?).ok_or_else(|| "too many".into())
}

/// The entry ids a pack holds, from its table alone (`table_len` bytes).
pub fn ids(head: &[u8]) -> Result<Vec<[u8; 32]>, String> {
    let body = table_len(head)?;
    if head.len() < body { return Err("a damaged thumbnail pack".into()); }
    Ok(head[8..body].chunks_exact(ROW).map(|r| r[..32].try_into().unwrap_or_default()).collect())
}

/// Which packs a month's thumbnails go in, newest first as the timeline is:
/// a new pack whenever the size's budget would be passed. Each is named
/// "photos/packs/<size>/<month>-<n>".
pub fn plan(month: u32, size: Size, thumbs: &[([u8; 32], usize)]) -> Vec<(String, Vec<[u8; 32]>)> {
    let mut packs: Vec<(String, Vec<[u8; 32]>)> = Vec::new();
    let mut used = usize::MAX;
    for (id, len) in thumbs {
        if used.saturating_add(*len) > size.budget() {
            packs.push((format!("photos/packs/{}/{month}-{}", size.name(), packs.len()), Vec::new()));
            used = 0;
        }
        used += len;
        if let Some(p) = packs.last_mut() { p.1.push(*id); }
    }
    packs
}

#[cfg(test)]
mod tests_ids {
    use super::*;

    #[test]
    fn a_tables_ids_read_from_its_head_alone() {
        let p = build(&[([1; 32], b"abc"), ([2; 32], b"de")]);
        let n = table_len(&p[..8]).unwrap();
        assert_eq!(ids(&p[..n]).unwrap(), vec![[1; 32], [2; 32]]);
        assert!(ids(&p[..n - 1]).is_err());
        assert!(table_len(b"nope0000").is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pack_gives_back_each_thumbnail() {
        let a = vec![1u8; 300];
        let b = vec![2u8; 5];
        let pack = build(&[([1; 32], &a), ([2; 32], &b), ([3; 32], &[])]);
        let t = table(&pack).unwrap();
        assert_eq!(t.len(), 3);
        assert_eq!(&pack[t[0].1.clone()], &a[..]);
        assert_eq!(&pack[t[1].1.clone()], &b[..]);
        assert!(t[2].1.is_empty());
        assert!(table(&pack[..pack.len() - 1]).is_err());
        assert!(table(b"CPP1\xff\xff\xff\xff").is_err());
    }

    #[test]
    fn a_month_is_a_few_packs() {
        // 3,000 grid tiles of 14 KB: about 42 MB, in 4 MB packs
        let thumbs: Vec<([u8; 32], usize)> = (0..3000u32).map(|i| (*blake3::hash(&i.to_be_bytes()).as_bytes(), 14_000)).collect();
        let packs = plan(202510, Size::Grid, &thumbs);
        assert_eq!(packs.len(), 11);
        assert_eq!(packs[0].0, "photos/packs/g/202510-0");
        assert_eq!(packs.iter().map(|p| p.1.len()).sum::<usize>(), 3000);
        assert!(plan(202510, Size::Screen, &[]).is_empty());
        // one thumbnail over the budget is a pack of its own, never dropped
        assert_eq!(plan(1, Size::Grid, &[([1; 32], 9 << 20), ([2; 32], 10)]).len(), 2);
    }
}
