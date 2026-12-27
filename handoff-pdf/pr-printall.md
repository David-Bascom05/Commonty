A PDF of any length can be printed. Before, it was 50 pages at a time.

**For the person:** Print offers all pages from the start. A very long PDF goes to the printer in parts of up to 200 pages: after the first, the button says "Print pages 201 to 400".

**Why in parts:** WebKit holds every page of a print open as a picture. 300 A4 pages took 3.3 GB here, so a part is kept to about 1.8 GB. Pages have at least 150 dots to the inch, 200 for up to about 25. A part has an even number of pages, so both sides of a sheet stay together.

**Checked in WebKit itself:** taking a part's pages away while they print does not harm the print under way.

**Limits:** not on Android, whose web view has no printing. No real printer tried.

