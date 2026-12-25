use crate::support::objects;
pub fn form(more: &str) -> Vec<(usize, String)> {
    let mut o = objects(3);
    let page = o.iter().position(|(_, b)| b.contains("/Type /Page /")).unwrap();
    assert_eq!(o.len(), 11);
    let at = o.len() + 1;
    let n = |i: usize| at + i;
    let kids: Vec<String> = [0, 1, 2, 4, 5, 6, 7, 8, 9, 10].iter().map(|i| format!("{} 0 R", n(*i))).collect();
    o[page].1 = o[page].1.replace(" >>", &format!(" /Annots [{}] >>", kids.join(" ")));
    let tops: Vec<String> = [0, 1, 2, 3, 6, 7, 8, 9, 10].iter().map(|i| format!("{} 0 R", n(*i))).collect();
    o[0].1 = format!("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{}] /DA (/F1 0 Tf 0 0 1 rg) {more} >> >>", tops.join(" "));
    let look = "<< /Type /XObject /Subtype /Form /BBox [0 0 12 12] /Length 0 >>\nstream\n\nendstream";
    let (on, off) = (n(11), n(12));
    let w = |rect: &str, rest: &str| format!("<< /Type /Annot /Subtype /Widget /F 4 /Rect [{rect}] {rest} >>");
    let states = |s: &str| format!("/AP << /N << /{s} {on} 0 R /Off {off} 0 R >> >> /AS /Off");
    for b in [
        w("40 200 200 220", "/FT /Tx /T (name) /TU (Full name) /V (Old Person) /Ff 2 /MK << /BG [0.9] /BC [0 0 1] >>"),
        w("40 140 200 190", "/FT /Tx /T (remark) /Ff 4096 /DA (/F1 10 Tf 0 g)"),
        w("210 200 222 212", &format!("/FT /Btn /T (read) {}", states("J#e9"))),
        format!("<< /FT /Btn /Ff 49152 /T (pay) /Kids [{} 0 R {} 0 R] >>", n(4), n(5)),
        w("210 180 222 192", &format!("/Parent {} 0 R {}", n(3), states("bank"))),
        w("230 180 242 192", &format!("/Parent {} 0 R {}", n(3), states("card"))),
        w("40 110 200 130", "/FT /Ch /Ff 393216 /T (work) /Opt [[(e) (Employed)] [(s) (Self-employed)]] /V (e)"),
        w("40 60 200 100", "/FT /Ch /T (list) /Opt [(one) (two) (three) (four) (five) (six)] /DA (/F1 12 Tf 0 g)"),
        w("40 30 200 50", "/FT /Tx /Ff 16777216 /MaxLen 8 /T (code)"),
        w("210 30 260 50", "/FT /Tx /Ff 1 /T (fixed) /V (Kept)"),
        w("210 160 222 172", "/FT /Btn /T (bare)"),
        look.into(),
        look.into(),
    ] {
        o.push((o.len() + 1, b));
    }
    o
}
