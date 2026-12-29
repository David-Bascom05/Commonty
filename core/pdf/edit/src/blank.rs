//! Blank pages: made, to be put between others (`join`), and found; and the white edges of the others.
use crate::crop::LEAST_PAGE;
use crate::forms::fields;
use crate::marks::Bounds;
use crate::Refused;
use commonty_pdf::{Cancel, Document, Limits, Page};
use std::fmt::Write;

/// Blank pages put in by one save, at most
pub const MOST_BLANK: usize = 1000;
// a page's sides in points, as large as readers take (Annex C)
const SIDE: std::ops::RangeInclusive<f64> = 3.0..=14_400.0;
// how large a page is drawn to be looked at, the side of a square of it in pixels, and how much darker than most one
// may be, of 255: a dust speck of a scan stays under it, a stroke of a pen does not
const SCALE: f64 = 0.5;
const SQUARE: usize = 8;
const DARKER: i32 = 6;
// how light paper is at least
const PAPER: i32 = 160;
// a page without a scan is blank only if nothing at all is seen
const SEEN: u8 = 4;
// what is left white around what a page shows, in points, and how large it is drawn to find that, its longer side at most
const LEFT: f64 = 10.0;
const LONGEST: f64 = 2000.0;
// a picture over this much of a page is a scan of it
const SCAN: f64 = 0.8;

/// A PDF of nothing but blank pages of these sizes
pub fn blanks(sizes: &[(f64, f64)], cancel: &Cancel) -> Result<Document, Refused> {
    if sizes.is_empty() || sizes.len() > MOST_BLANK || sizes.iter().any(|(w, h)| !SIDE.contains(w) || !SIDE.contains(h)) {
        return Err(Refused::TooMuch);
    }
    let kids = (0..sizes.len()).map(|i| format!("{} 0 R", i + 3)).collect::<Vec<_>>().join(" ");
    let mut all = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string(), format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", sizes.len())];
    all.extend(sizes.iter().map(|(w, h)| format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.3} {h:.3}] /Resources << >> >>")));
    let (mut out, mut rows) = ("%PDF-1.4\n".to_string(), String::new());
    for (i, o) in all.iter().enumerate() {
        let _ = writeln!(rows, "{:010} 00000 n ", out.len());
        let _ = write!(out, "{} 0 obj\n{o}\nendobj\n", i + 1);
    }
    let (at, size) = (out.len(), all.len() + 1);
    let _ = write!(out, "xref\n0 {size}\n0000000000 65535 f \n{rows}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n");
    Ok(Document::open(out.into_bytes(), Limits::default(), cancel)?)
}

/// Whether nothing is seen on a page. On a scan of an empty sheet dust, and paper that is not white, are nothing; a page
/// with a word on it is never blank
pub fn is_blank(doc: &Document, page: &Page, cancel: &Cancel) -> Result<bool, Refused> {
    let map = doc.render_page(page, SCALE, cancel)?;
    if map.data.chunks_exact(4).all(|p| p[..3].iter().all(|v| *v >= 255 - SEEN)) {
        return Ok(true);
    }
    let words = doc.page_text(page, cancel)?.lines().iter().any(|l| !l.text.trim().is_empty());
    if words || doc.picture_sizes(page, cancel)?.is_empty() {
        return Ok(false);
    }
    // a dark sheet is a picture
    let (squares, paper) = paper(&map.data, map.width, map.height);
    Ok(paper >= PAPER && squares.iter().all(|s| (paper - s).abs() <= DARKER))
}

/// The part of a page that something is seen on, with a little white around it: what is left without its white edges,
/// on the page as it is shown now. None where nothing is seen. A field of a form counts, also an empty one
pub fn seen_part(doc: &Document, page: &Page, cancel: &Cancel) -> Result<Option<Bounds>, Refused> {
    let (w, h) = page.size();
    let scale = (LONGEST / w.max(h)).min(1.0);
    let map = doc.render_page(page, scale, cancel)?;
    let mut part = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    let mut put = |b: Bounds| part = [part[0].min(b[0]), part[1].min(b[1]), part[2].max(b[2]), part[3].max(b[3])];
    let scan = doc.picture_sizes(page, cancel)?.values().any(|(a, b)| a * b >= w * h * SCAN);
    if scan {
        // dust and the colour of the paper are nothing; what stands over the scan is, however small
        let (squares, paper) = paper(&map.data, map.width, map.height);
        if paper < PAPER {
            return Ok(Some([0.0, 0.0, w, h]));
        }
        let (row, side) = (map.width.div_ceil(SQUARE), SQUARE as f64 / scale);
        for i in squares.iter().enumerate().filter(|(_, s)| (paper - **s).abs() > DARKER).map(|(i, _)| i) {
            let (x, y) = ((i % row) as f64 * side, (i / row) as f64 * side);
            put([x, y, x + side, y + side]);
        }
        doc.page_text(page, cancel)?.lines().iter().filter(|l| !l.text.trim().is_empty()).for_each(|l| put(l.view_box(page)));
    } else {
        for (i, _) in map.data.chunks_exact(4).enumerate().filter(|(_, p)| p[..3].iter().any(|v| *v < 255 - SEEN)) {
            let (x, y) = ((i % map.width) as f64, (i / map.width) as f64);
            put([x / scale, y / scale, (x + 1.0) / scale, (y + 1.0) / scale]);
        }
    }
    fields(doc, page).iter().for_each(|f| put(f.bounds));
    if part[0] > part[2] {
        return Ok(None);
    }
    // no smaller than a page may be, and on the page
    let side = |from: f64, to: f64, all: f64| {
        let more = LEFT.max((LEAST_PAGE - (to - from)) / 2.0);
        let (from, to) = ((from - more).max(0.0), (to + more).min(all));
        let least = LEAST_PAGE.min(all);
        if to - from >= least { (from, to) } else if from <= 0.0 { (0.0, least) } else { (all - least, all) }
    };
    let ((l, r), (t, b)) = (side(part[0], part[2], w), side(part[1], part[3], h));
    Ok(Some([l, t, r, b]))
}

// how light a page is, square by square and row by row, and its paper: what most of it is like
fn paper(data: &[u8], width: usize, height: usize) -> (Vec<i32>, i32) {
    let light = |p: &[u8]| (i32::from(p[0]) * 3 + i32::from(p[1]) * 6 + i32::from(p[2])) / 10;
    let mut squares = vec![];
    for y in (0..height).step_by(SQUARE) {
        for x in (0..width).step_by(SQUARE) {
            let (mut sum, mut n) = (0, 0);
            for row in y..(y + SQUARE).min(height) {
                for p in data[(row * width + x) * 4..(row * width + (x + SQUARE).min(width)) * 4].chunks_exact(4) {
                    sum += light(p);
                    n += 1;
                }
            }
            squares.push(sum / n.max(1));
        }
    }
    let mut sorted = squares.clone();
    sorted.sort_unstable();
    let paper = sorted[sorted.len() / 2];
    (squares, paper)
}
