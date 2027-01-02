# The PDF drawing check

`core/pdf/tools/run.sh <folder>` draws the first ten pages of every PDF in a folder with our own crate (the
`render` example) and with poppler's `pdftoppm` at 72 dpi, and says how many pages come out right: both pictures
are cut to 4 x 4 pixel cells and a page is right when fewer than 2 in 100 cells differ by more than 40 grey levels.
`pdftoppm` is the reference for this check only; nothing of it is in the product.

The folder is kept outside the repository: no file of it is committed, because each has its own licence. What was
used on 25 December 2026, 30 files, so that the number can be made again (US government forms are public domain; the
rest are only drawn, never kept or sent anywhere):

- IRS: f1040, fw4, f1099msc, p15 (irs.gov/pub/irs-pdf)
- W3C WAI: WCAG21/working-examples/pdf-table/table.pdf
- arXiv 1706.03762 (LaTeX)
- the Mozilla pdf.js sample files test/pdfs: tracemonkey, alphatrans, TAMReview, rotation, arial_unicode_ab_cidfont,
  cmykjpeg, complex_ttf_font, franz, glyph_accent, mixedfonts, simpletype3font, sizes, smaskdim, ThuluthFeatures,
  openoffice, zerowidthline, basicapi, bigboundingbox, blendmode, extgstate, font_ascent_descent, noembed-identity,
  noembed-eucjp, german-umlaut-r, issue1155r, tiling-pattern-box, shading_extend

Results: 64 of 87 pages right before the fixes of the PDF drawing PRs, 79 of 87 after them. What is left, by cause:
the stand-in fonts' glyph shapes (Helvetica and Courier are not shipped: 5 pages), CMYK JPEG samples (needs the raw
CMYK of a JPEG, which `image` does not give: 1 page), Arabic shaping (1 page), and thin differences of the
stand-in's strokes on the IRS forms (the rest).
