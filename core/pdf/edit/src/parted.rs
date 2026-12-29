//! A file split by size: how many of its pages go together so that each part is no larger than asked.
use crate::arrange::{save, Arrangement, Placed};
use crate::Refused;
use commonty_pdf::{Cancel, Document};

/// The pages from `from` up to `to` as a file of their own, and how large that is
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub from: usize,
    pub to: usize,
    pub bytes: usize,
}

/// `doc` in parts of `most` bytes at most, each with as many pages as fit. A page that is larger alone is a part of
/// its own. Each is measured as it would be saved, as pages share fonts and pictures. No more than `parts` are looked
/// for: that many mean there are more
pub fn parted(doc: &Document, most: usize, parts: usize, cancel: &Cancel) -> Result<Vec<Part>, Refused> {
    let count = doc.pages(cancel)?.len();
    let weighs = |from: usize, to: usize| -> Result<usize, Refused> {
        if to - from == count {
            return Ok(doc.data().len());
        }
        let pages = (from..to).map(|page| Placed { page, quarters: 0 }).collect();
        let some = Arrangement::placed(count, pages).ok_or(Refused::OtherFile)?;
        Ok(save(doc, &some, cancel)?.data().len())
    };
    let mut out: Vec<Part> = vec![];
    let mut from = 0;
    while from < count && out.len() < parts {
        cancel.check()?;
        let left = count - from;
        // what is known to fit, and the least that is known not to; a page alone is taken whatever it weighs
        let (mut fits, mut over) = ((1, None), left + 1);
        let mut next = out.last().map_or(1, |p| p.to - p.from).min(left);
        while fits.0 + 1 < over || fits.1.is_none() {
            let bytes = weighs(from, from + next)?;
            if bytes <= most || next == 1 {
                fits = (next, Some(bytes));
                if bytes > most { over = 2; }
            } else {
                over = next;
            }
            // twice as many until some are too many, and then the middle
            next = if over > left { (fits.0 * 2).min(left) } else { ((fits.0 + over) / 2).max(1) };
        }
        let (pages, bytes) = fits;
        out.push(Part { from, to: from + pages, bytes: bytes.unwrap_or(0) });
        from += pages;
    }
    Ok(out)
}
