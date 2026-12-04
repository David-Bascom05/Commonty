use crate::Error;
use commonty_storage_core::ratio::{piece_len, valid_ratio};

// Splits a bundle into k data pieces (the bundle itself, padded) and m parity
// pieces, any k of which rebuild it. Returns the piece length and the pieces.
pub fn split(bundle: &[u8], k: usize, m: usize) -> Result<(usize, Vec<Vec<u8>>), Error> {
    if !valid_ratio(k as u64, m as u64) {
        return Err(Error::BadRatio);
    }
    let len = piece_len(bundle.len() as u64, k as u64).ok_or(Error::BadRatio)? as usize;
    let mut pieces: Vec<Vec<u8>> = (0..k)
        .map(|i| {
            let start = (i * len).min(bundle.len());
            let end = ((i + 1) * len).min(bundle.len());
            let mut p = Vec::with_capacity(len);
            p.extend_from_slice(&bundle[start..end]);
            p.resize(len, 0);
            p
        })
        .collect();
    if m > 0 {
        let parity = reed_solomon_simd::encode(k, m, &pieces).map_err(|_| Error::BadRatio)?;
        pieces.extend(parity);
    }
    Ok((len, pieces))
}

// Every piece from any k of them. `pieces[i]` is piece i if it is at hand.
pub fn restore(
    pieces: &[Option<Vec<u8>>],
    k: usize,
    m: usize,
    len: usize,
) -> Result<Vec<Vec<u8>>, Error> {
    let data = restore_data(pieces, k, m, len)?;
    let mut all = data.clone();
    if m > 0 {
        if pieces[k..].iter().all(|p| p.is_some()) {
            all.extend(pieces[k..].iter().map(|p| p.clone().unwrap_or_default()));
        } else {
            all.extend(reed_solomon_simd::encode(k, m, &data).map_err(|_| Error::BadRatio)?);
        }
    }
    Ok(all)
}

// The k data pieces from any k pieces. The code works on each 64-byte block
// of the pieces on its own, so this also rebuilds a range of the data pieces
// from the same range of any k pieces, when the range starts on a multiple of
// 64 and is a multiple of 64 long (pieces are, see ratio::piece_len).
pub fn restore_data(
    pieces: &[Option<Vec<u8>>],
    k: usize,
    m: usize,
    len: usize,
) -> Result<Vec<Vec<u8>>, Error> {
    if pieces.len() != k + m || !valid_ratio(k as u64, m as u64) {
        return Err(Error::BadRatio);
    }
    let have = pieces.iter().filter(|p| p.is_some()).count();
    if have < k {
        return Err(Error::NotEnoughPieces { have, need: k });
    }
    if pieces.iter().flatten().any(|p| p.len() != len) {
        return Err(Error::Tampered("piece of the wrong length"));
    }
    let mut data: Vec<Option<Vec<u8>>> = pieces[..k].to_vec();
    if data.iter().any(|p| p.is_none()) {
        let original = data
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.as_ref().map(|p| (i, p)));
        let recovery = pieces[k..]
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.as_ref().map(|p| (i, p)));
        let restored = reed_solomon_simd::decode(k, m, original, recovery)
            .map_err(|_| Error::Tampered("decode failed"))?;
        for (i, p) in restored {
            data[i] = Some(p);
        }
    }
    Ok(data.into_iter().map(|p| p.unwrap_or_default()).collect())
}

// the bundle from its data pieces
pub fn join(data: &[Vec<u8>], k: usize, bundle_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(bundle_len);
    for p in data.iter().take(k) {
        out.extend_from_slice(p);
    }
    out.truncate(bundle_len);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn any_k_pieces_rebuild_the_bundle(len in 0usize..5000, k in 1usize..6, m in 0usize..4, drop_mask in any::<u16>(), seed in any::<u8>()) {
            let bundle: Vec<u8> = (0..len).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect();
            let (plen, pieces) = split(&bundle, k, m).unwrap();
            let mut held: Vec<Option<Vec<u8>>> = pieces.iter().cloned().map(Some).collect();
            let mut dropped = 0;
            for (i, slot) in held.iter_mut().enumerate() {
                if dropped < m && drop_mask & (1 << i) != 0 {
                    *slot = None;
                    dropped += 1;
                }
            }
            let all = restore(&held, k, m, plen).unwrap();
            prop_assert_eq!(&all, &pieces);
            prop_assert_eq!(join(&all, k, len), bundle);
        }

        // a 64-byte-aligned range of the data pieces from the same range of
        // any k pieces: what a range read decodes from near parity
        #[test]
        fn a_range_rebuilds_from_the_same_range(len in 1usize..20_000, k in 1usize..6, m in 1usize..4, drop_mask in any::<u16>(), a in 0usize..400, b in 0usize..400, seed in any::<u8>()) {
            let bundle: Vec<u8> = (0..len).map(|i| (i as u8).wrapping_mul(37).wrapping_add(seed)).collect();
            let (plen, pieces) = split(&bundle, k, m).unwrap();
            let blocks = plen / 64;
            let from = (a % blocks) * 64;
            let to = (from + 64 * (1 + b % blocks)).min(plen);
            let mut held: Vec<Option<Vec<u8>>> = pieces.iter().map(|p| Some(p[from..to].to_vec())).collect();
            let mut dropped = 0;
            for (i, slot) in held.iter_mut().enumerate() {
                if dropped < m && drop_mask & (1 << i) != 0 {
                    *slot = None;
                    dropped += 1;
                }
            }
            let data = restore_data(&held, k, m, to - from).unwrap();
            for i in 0..k {
                prop_assert_eq!(&data[i][..], &pieces[i][from..to]);
            }
        }
    }
}
