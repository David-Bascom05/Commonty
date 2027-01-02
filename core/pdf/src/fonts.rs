//! The fonts that come with the library, for a PDF that names a standard font
//! and does not carry it. Tinos stands in for Times (the file is cut to the
//! letters the standard encodings need; core/pdf/fonts/README.md says how and
//! under which licence). Held in the binary, read only when a PDF asks: the
//! bytes are not parsed or copied before then.

pub const TINOS_REGULAR: &[u8] = include_bytes!("../fonts/Tinos-Regular.ttf");
pub const TINOS_BOLD: &[u8] = include_bytes!("../fonts/Tinos-Bold.ttf");
pub const TINOS_ITALIC: &[u8] = include_bytes!("../fonts/Tinos-Italic.ttf");
pub const TINOS_BOLD_ITALIC: &[u8] = include_bytes!("../fonts/Tinos-BoldItalic.ttf");

/// The stand-in for a Times font, by whether it is bold and italic
pub fn times(bold: bool, italic: bool) -> &'static [u8] {
    match (bold, italic) {
        (false, false) => TINOS_REGULAR,
        (true, false) => TINOS_BOLD,
        (false, true) => TINOS_ITALIC,
        (true, true) => TINOS_BOLD_ITALIC,
    }
}

/// Public Sans, the stand-in for Helvetica and Arial and, until a mono font is in the tree, for Courier. It is the
/// file the photo renderer carries (same licence, OFL, listed in the notices); one copy in the repository.
pub const PUBLIC_SANS: &[u8] = include_bytes!("../../photos/render/fonts/PublicSans.ttf");
