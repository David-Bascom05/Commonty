//! What a reader of a hostile file will spend, and no more. Every one is
//! checked where the thing is made, not after: a file that is past one
//! reads as far as it can and says which.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// the whole file
    pub file_bytes: usize,
    /// indirect objects in the cross-reference data
    pub objects: usize,
    /// arrays and dictionaries inside one another
    pub nesting: usize,
    /// the page tree, from its root
    pub page_tree_depth: usize,
    /// form XObjects, patterns and Type 3 glyphs drawing one another
    pub form_depth: usize,
    /// what one stream may be once decoded
    pub stream_bytes: usize,
    /// decoded bytes against encoded: past this it is a bomb
    pub stream_ratio: usize,
    /// all the stream bytes decoded for one page
    pub page_bytes: usize,
    /// a picture's width times its height, decoded
    pub picture_pixels: u64,
    /// the bitmap a page is drawn into
    pub raster_pixels: u64,
    /// content-stream operators run for one page
    pub operators: u64,
    /// the time one page may take to draw, in milliseconds
    pub page_ms: u64,
    /// revisions (incremental updates) followed through `Prev`
    pub revisions: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            file_bytes: 256 << 20,
            objects: 5_000_000,
            nesting: 64,
            page_tree_depth: 32,
            form_depth: 12,
            stream_bytes: 256 << 20,
            stream_ratio: 1_000,
            page_bytes: 512 << 20,
            picture_pixels: 100_000_000,
            raster_pixels: 64_000_000,
            operators: 20_000_000,
            page_ms: 5_000,
            revisions: 4_096,
        }
    }
}
