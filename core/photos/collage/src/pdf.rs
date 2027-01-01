//! A collage's pages as a PDF for a printer: each page one picture at its
//! full size, its trimmed edge and its bleed said as a print shop reads them.
use crate::Size;

/// `pages` are the pages' JPEGs in order, each `(width, height, bytes)` in
/// pixels, drawn with their bleed.
pub fn pdf(title: &str, size: &Size, pages: &[(u32, u32, Vec<u8>)]) -> Result<Vec<u8>, String> {
    size.check()?;
    if pages.is_empty() { return Err("a PDF without a page".into()); }
    let pt = f64::from(size.points());
    let (w, h, b) = (f64::from(size.w) * pt, f64::from(size.h) * pt, f64::from(size.bleed) * pt);
    let mut out: Vec<u8> = b"%PDF-1.6\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut at = Vec::new();
    let mut add = |out: &mut Vec<u8>, body: &[u8]| { at.push(out.len()); out.extend_from_slice(format!("{} 0 obj\n", at.len()).as_bytes()); out.extend_from_slice(body); out.extend_from_slice(b"\nendobj\n"); };
    add(&mut out, b"<< /Type /Catalog /Pages 2 0 R /ViewerPreferences << /DisplayDocTitle true /PrintScaling /None >> >>");
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 4 + i * 3)).collect();
    add(&mut out, format!("<< /Type /Pages /Count {} /Kids [{}] >>", pages.len(), kids.join(" ")).as_bytes());
    // the title as UTF-16, in hex: nothing of it can end the text it is in
    let name: String = std::iter::once(0xFEFFu16).chain(title.encode_utf16().take(600)).map(|u| format!("{u:04X}")).collect();
    add(&mut out, format!("<< /Title <{name}> /Producer (Commonty) >>").as_bytes());
    let (tw, th) = (w + 2.0 * b, h + 2.0 * b);
    for (i, (pw, ph, jpeg)) in pages.iter().enumerate() {
        let n = 4 + i * 3;
        add(&mut out, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {tw:.3} {th:.3}] /BleedBox [0 0 {tw:.3} {th:.3}] /TrimBox [{b:.3} {b:.3} {:.3} {:.3}] /Resources << /XObject << /Im {} 0 R >> >> /Contents {} 0 R >>", b + w, b + h, n + 2, n + 1).as_bytes());
        let draw = format!("q {tw:.3} 0 0 {th:.3} 0 0 cm /Im Do Q");
        add(&mut out, format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()).as_bytes());
        let mut picture = format!("<< /Type /XObject /Subtype /Image /Width {pw} /Height {ph} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n", jpeg.len()).into_bytes();
        picture.extend_from_slice(jpeg);
        picture.extend_from_slice(b"\nendstream");
        add(&mut out, &picture);
    }
    let from = out.len();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1);
    for a in &at { table.push_str(&format!("{a:010} 00000 n \n")); }
    table.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{from}\n%%EOF\n", at.len() + 1));
    out.extend_from_slice(table.as_bytes());
    Ok(out)
}
