//! Word's and OpenDocument's documents: a paragraph to a line
use crate::zip::{attr, Piece, Zip};
use crate::Out;

pub(crate) fn word(b: &[u8], out: &mut Out) -> Option<()> {
    let mut zip = Zip::open(b)?;
    for (n, file) in ["word/document.xml", "word/footnotes.xml", "word/endnotes.xml"].into_iter().enumerate() {
        if n > 0 && !zip.has(file) {
            continue;
        }
        // within what is not shown: text taken out in tracked changes, and a
        // shape said a second time for old programs
        let (mut skip, mut run, mut text) = (0, 0, false);
        zip.xml(file, &mut |p| {
            match p {
                Piece::Open("moveFrom" | "del" | "Fallback", _) => skip += 1,
                Piece::Close("moveFrom" | "del" | "Fallback") => skip -= 1,
                _ if skip > 0 => {}
                Piece::Open("t", _) => text = true,
                Piece::Close("t") => text = false,
                Piece::Text(s) if text => out.push(s),
                Piece::Open("r", _) => run += 1,
                Piece::Close("r") => run -= 1,
                // (a paragraph's own list of tab stops is no text)
                Piece::Open("tab", _) if run > 0 => out.push("\t"),
                Piece::Open("noBreakHyphen", _) if run > 0 => out.push("-"),
                Piece::Open("br" | "cr", _) if run > 0 => out.push("\n"),
                Piece::Close("p") => out.end_line(),
                _ => {}
            }
            out.more()
        })?;
    }
    Some(())
}

pub(crate) fn open(b: &[u8], out: &mut Out) -> Option<()> {
    let (mut skip, mut lines) = (0, 0);
    Zip::open(b)?.xml("content.xml", &mut |p| {
        match p {
            Piece::Open("tracked-changes" | "annotation" | "forms" | "scripts", _) => skip += 1,
            Piece::Close("tracked-changes" | "annotation" | "forms" | "scripts") => skip -= 1,
            _ if skip > 0 => {}
            Piece::Open("p" | "h", _) => lines += 1,
            Piece::Close("p" | "h") => {
                lines -= 1;
                out.end_line();
            }
            Piece::Text(s) if lines > 0 => out.push(s),
            Piece::Open("s", t) if lines > 0 => out.push(&" ".repeat(attr(t, "c").and_then(|n| n.parse().ok()).unwrap_or(1).min(80))),
            Piece::Open("tab", _) if lines > 0 => out.push("\t"),
            Piece::Open("line-break", _) if lines > 0 => out.push("\n"),
            _ => {}
        }
        out.more()
    })
}
