# The fonts every app shares

What they are for and how they are used: docs/design/app.md, Fonts. This crate holds the list, the small
fonts themselves, the reading of a font somebody adds, and words laid out and drawn.

- **Source**: Google Fonts' repository (https://github.com/google/fonts, folders `ofl/` and `apache/`),
  taken 2027-01-01 by `fetch.py`, which makes `files/` and `SHA256SUMS` anew. Each download's hash is there
  beside that of the file made from it.
- **Licences**: the SIL Open Font License 1.1 (app/web/licences/OFL-1.1.txt), and the Apache License 2.0
  for Roboto Slab (app/web/licences/Apache-2.0.txt). Both let a program carry, change and pass on the font;
  the OFL asks that a font it covers is not sold alone and that a changed one does not keep a *reserved* name.
- **Changed**: those marked *cut* keep the letters of Latin, Greek and Cyrillic (and Hebrew or Arabic where the
  font is there for them), without hinting, other axes than weight, or features that are not for reading. Those
  whose licence reserves the name are as they came.
- **Large ones** are not in the repository: the app fetches each when first used from our own release
  (`RELEASE`, list.rs) and holds it to its size and hash. `fetch.py` writes them to `<folder>/release`, to be put
  up there with OFL.txt beside them.

| File | Version | Licence | Here | Copyright |
| --- | --- | --- | --- | --- |
| PublicSans | 2.001 | OFL 1.1 | whole, unpacked from app/web/fonts/PublicSans.woff2 | Copyright 2015 The Public Sans Project Authors (https://github.com/uswds/public-sans) |
| Inter | 4.001 | OFL 1.1 | cut | Copyright 2016 The Inter Project Authors (https://github.com/rsms/inter) |
| Montserrat | 9.000 | OFL 1.1 | cut | Copyright 2011 The Montserrat Project Authors (https://github.com/JulietaUla/Montserrat) |
| Nunito | 3.602 | OFL 1.1 | cut | Copyright 2014 The Nunito Project Authors (https://github.com/googlefonts/nunito) |
| Fredoka | 2.001 | OFL 1.1 | cut | Copyright 2016 The Fredoka Project Authors (https://github.com/hafontia/Fredoka-One) |
| JosefinSans | 2.001 | OFL 1.1 | whole: its name is reserved | Copyright 2010 The Josefin Sans Project Authors (https://github.com/ThomasJockin/JosefinSansFont-master), with Reserved Font Name "Josefin Sans". |
| Oswald | 4.103 | OFL 1.1 | cut | Copyright 2016 The Oswald Project Authors (https://github.com/googlefonts/OswaldFont) |
| BebasNeue | 2.000 | OFL 1.1 | cut | Copyright 2019 The Bebas Neue Project Authors (https://github.com/dharmatype/Bebas-Neue) |
| Anton | 2.116 | OFL 1.1 | cut | Copyright 2020 The Anton Project Authors (https://github.com/googlefonts/AntonFont.git) |
| Lora | 3.008 | OFL 1.1 | whole: its name is reserved | Copyright 2011 The Lora Project Authors (https://github.com/cyrealtype/Lora-Cyrillic), with Reserved Font Name "Lora". |
| PlayfairDisplay | 1.203 | OFL 1.1 | whole: its name is reserved | Copyright 2017 The Playfair Display Project Authors (https://github.com/clauseggers/Playfair-Display), with Reserved Font Name "Playfair Display". |
| EBGaramond | 1.003 | OFL 1.1 | cut | Copyright 2017 The EB Garamond Project Authors (https://github.com/octaviopardo/EBGaramond12) |
| AbrilFatface | 1.001 | OFL 1.1 | whole: its name is reserved | Copyright (c) 2011, Copyright (c) 2011, TypeTogether (www.type-together.com), with Reserved Font Names "Abril" and "Abril Fatface" |
| Cinzel | 2.000 | OFL 1.1 | cut | Copyright 2020 The Cinzel Project Authors (https://github.com/NDISCOVER/Cinzel) |
| RobotoSlab | 2.002 | Apache 2.0 | cut | Copyright 2018 The Roboto Slab Project Authors (https://github.com/googlefonts/robotoslab) |
| CourierPrime | 3.018 | OFL 1.1 | cut | Copyright 2015 The Courier Prime Project Authors (https://github.com/quoteunquoteapps/CourierPrime). |
| CourierPrime-Bold | 3.018 | OFL 1.1 | cut | Copyright 2015 The Courier Prime Project Authors (https://github.com/quoteunquoteapps/CourierPrime). |
| Caveat | 2.000 | OFL 1.1 | cut | Copyright 2014 The Caveat Project Authors (https://github.com/googlefonts/caveat) |
| PatrickHand | 1.003 | OFL 1.1 | cut | Copyright (c) 2012 Patrick Wagesreiter (mail@patrickwagesreiter.at) |
| AmaticSC | 2.505 | OFL 1.1 | cut | Copyright 2015 The Amatic SC Project Authors (https://github.com/googlefonts/AmaticSC) |
| AmaticSC-Bold | 2.505 | OFL 1.1 | cut | Copyright 2015 The Amatic SC Project Authors (https://github.com/googlefonts/AmaticSC) |
| DancingScript | 2.001 | OFL 1.1 | whole: its name is reserved | Copyright 2016 The Dancing Script Project Authors (https://github.com/googlefonts/DancingScript), with Reserved Font Name "Dancing Script". |
| GreatVibes | 1.103 | OFL 1.1 | cut | Copyright 2010 The Great Vibes Pro Project Authors (https://github.com/googlefonts/great-vibes) |
| Pacifico | 3.001 | OFL 1.1 | cut | Copyright 2018 The Pacifico Project Authors (https://github.com/googlefonts/Pacifico) |
| KaushanScript | 1.002 | OFL 1.1 | whole: its name is reserved | Copyright (c) 2011, Pablo Impallari (www.impallari.com, impallari@gmail.com), Copyright (c) 2011, Igino Marini. (www.ikern.com, mail@iginomarini.com), with Reserved Font Name Kaushan Script. |
| CaveatBrush | 1.096 | OFL 1.1 | cut | Copyright 2015 Google Inc. All Rights Reserved. |
| Lobster | 2.100 | OFL 1.1 | whole: its name is reserved | Copyright 2010 The Lobster Project Authors (https://github.com/impallari/The-Lobster-Font), with Reserved Font Name "Lobster". |
| Righteous | 1.000 | OFL 1.1 | whole: its name is reserved | Copyright (c) 2011 by Brian J. Bonislawsky DBA Astigmatic (AOETI) (astigma@astigmatic.com), with Reserved Font Name "Righteous" |
| Bangers | 2.100 | OFL 1.1 | cut | Copyright 2010 The Bangers Project Authors (https://github.com/googlefonts/bangers) |
| ComicNeue | 2.003 | OFL 1.1 | cut | Copyright 2014 The Comic Neue Project Authors (https://github.com/crozynski/comicneue) |
| ComicNeue-Bold | 2.003 | OFL 1.1 | cut | Copyright 2014 The Comic Neue Project Authors (https://github.com/crozynski/comicneue) |
| Cairo | 3.130 | OFL 1.1 | cut | Copyright 2009 The Cairo Project Authors (https://github.com/Gue3bara/Cairo) |
| Heebo | 3.100 | OFL 1.1 | cut | Copyright 2014 The Heebo Project Authors (https://github.com/OdedEzer/heebo) |
| NotoSansSC | 2.004 | OFL 1.1 | whole, a release file | (c) 2014-2021 Adobe (http://www.adobe.com/), with Reserved Font Name 'Source'. |
| NotoSerifSC | 2.003 | OFL 1.1 | whole, a release file | (c) 2017-2024 Adobe (http://www.adobe.com/). |
| MaShanZheng | 2.003 | OFL 1.1 | whole, a release file | Copyright 2018 The MaShanZheng Project Authors (https://github.com/googlefonts/mashanzheng) |
| ZCOOLKuaiLe | 2.001 | OFL 1.1 | whole, a release file | Copyright 2018 The ZCOOL KuaiLe Project Authors (https://github.com/googlefonts/zcool-kuaile) |
| ZCOOLQingKeHuangYou | 1.000 | OFL 1.1 | whole, a release file | Copyright 2018 The ZCOOL QingKe HuangYou Project Authors (https://www.github.com/googlefonts/zcool-qingke-huangyou) |
| NotoSansJP | 2.004 | OFL 1.1 | whole, a release file | (c) 2014-2021 Adobe (http://www.adobe.com/), with Reserved Font Name 'Source'. |
| NotoSansKR | 2.004 | OFL 1.1 | whole, a release file | (c) 2014-2021 Adobe (http://www.adobe.com/), with Reserved Font Name 'Source'. |
