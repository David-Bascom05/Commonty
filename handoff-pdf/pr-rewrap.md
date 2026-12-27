Edit text now changes a whole paragraph: its lines are broken anew, as wide as they were.

**For the person:** click a paragraph and change its words. Lines before the change stay, justified text stays justified, and a bold or coloured word keeps its look on whichever line it lands. A line that stands alone is changed as before.

**A longer paragraph needs free room below it.** Nothing else on the page moves, so where there is no room the change is refused with the reason.

**Tried on PDFs from Chromium and LibreOffice:** of 1,260 random changes in 7 PDFs, poppler read 1,236 back exactly as typed. 24 were refused (no room, or nothing had changed), and none was wrong. A later small tidy-up was checked by the crate's own tests.

**Limits**
- Centred text, text set to the right and table rows are still changed line by line.
- Underlines, highlights and links stay where they were.
- Words are not hyphenated.

