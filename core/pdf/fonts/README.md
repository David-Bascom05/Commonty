# Tinos for PDFs

The stand-in for Times (the standard 14 fonts a PDF may name and not embed): Times-Roman, Times-Bold,
Times-Italic and Times-BoldItalic. David allowed it ("yes we can add times"). Loaded only when a PDF
names one of these (`include_bytes!` in one module, parsed on first use), not with the app.

- Source: Google Fonts' own files, version 26 (font Version 1.340), at the fixed URLs of that
  version on fonts.gstatic.com/s/tinos/v26/ (the four are in SHA256SUMS, each with its hash)
- Licence: the SIL Open Font License 1.1, as the files themselves say (name table: copyright
  "Copyright 2026 The Tinos Project Authors (https://github.com/googlefonts/tinos)", licence URL
  https://openfontlicense.org; no Reserved Font Name is declared in them). Its text is
  app/web/licences/OFL-1.1.txt, and the notice is in app/web/licences/NOTICES.txt.
- Changed: cut to the letters a standard encoding needs (Basic Latin, Latin-1, Latin Extended-A, the
  punctuation, symbols and the fi/fl ligatures of WinAnsi, Standard and MacRoman), without hinting,
  layout tables or names of glyphs' use. The name is kept (no Reserved Font Name). Command, with
  fonttools 4.55.3:

      pyftsubset Tinos-X.ttf --unicodes=<UNICODES> --no-hinting --layout-features= --glyph-names \
        --notdef-outline --drop-tables+=DSIG,GPOS,GSUB,GDEF,kern,STAT,gasp,prep,fpgm,cvt,meta \
        --output-file=Tinos-<Style>.ttf

  UNICODES: U+0020-007E,U+00A0-00FF,U+0100-017F,U+0192,U+02C6-02DD,U+2013-2022,U+2026,U+2030,
  U+2039-203A,U+20AC,U+2122,U+2202,U+2206,U+220F,U+2211-2212,U+221A,U+221E,U+222B,U+2248,U+2260,
  U+2264-2265,U+25CA,U+FB01-FB02
- SHA256SUMS: the downloaded files and the cut ones; the test `the_fonts_are_the_ones_pinned` holds the
  cut ones.
