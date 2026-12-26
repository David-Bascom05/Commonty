// Linux swap: only its header page is kept; the rest comes back empty.

use super::{be32, cstr, le32, FsKind, UsedMap};
use crate::bytes::{RangeSet, ReadAt};
use crate::{corrupt, Result};

pub fn page_size(dev: &dyn ReadAt) -> Result<Option<u64>> {
    for p in [4096u64, 8192, 16384, 65536] {
        if dev.size() < p {
            break;
        }
        let m = dev.read_vec(p - 10, 10)?;
        if m == b"SWAPSPACE2" || m == b"SWAP-SPACE" {
            return Ok(Some(p));
        }
    }
    Ok(None)
}

pub fn used(dev: &dyn ReadAt) -> Result<UsedMap> {
    let Some(p) = page_size(dev)? else { return corrupt("swap header") };
    let h = dev.read_vec(1024, 52)?;
    // its last page, in the byte order of the machine that made it
    let (le, be) = (le32(&h, 4) as u64, be32(&h, 4) as u64);
    let last = if le.max(1) < be.max(1) { le } else { be };
    Ok(UsedMap {
        fs: FsKind::Swap,
        block: p as u32,
        size: dev.size(),
        used: RangeSet::from_ranges([(0, p)]),
        label: cstr(&h[28..44]),
        uuid: h[12..28].to_vec(),
        end: if last == 0 { dev.size() } else { (last + 1) * p },
        zeros: RangeSet::new(),
        note: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swap_keeps_its_header_only() {
        let mut d = vec![0xaau8; 1 << 20];
        d[4086..4096].copy_from_slice(b"SWAPSPACE2");
        d[1052..1056].copy_from_slice(b"swap");
        d[1052 + 4] = 0;
        let m = crate::usedmap::used_map(&d).unwrap();
        assert_eq!(m.fs, FsKind::Swap);
        assert_eq!(m.used, RangeSet::from_ranges([(0, 4096)]));
        assert_eq!(m.label, "swap");
    }
}
