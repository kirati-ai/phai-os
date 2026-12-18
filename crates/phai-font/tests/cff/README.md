# CFF and CFF2 test fonts

Copied unchanged on 2026-12-18 from web-platform-tests in phai-browser's Servo checkout
(`servo/tests/wpt/tests/...`), for phai-font's CFF tests (`tests/cff.rs`). `harfrust-shape.txt` is HarfRust 0.15's shaping of five of them across and down the line. Each `*.skrifa.txt` is
skrifa 0.49's outline of every glyph (unhinted, font units) as a hash, written by a comparison program
kept outside the repository.

| Font | From | Copyright (its `name` table) | Licence |
|---|---|---|---|
| Rochester.otf | css/css-font-loading/resources | Copyright (c) 2010 by Font Diner, Inc DBA Sideshow | Apache License 2.0 (Apache-2.0.txt) |
| NotoSansJP-cjk-kerning-test-subset.otf | css/css-fonts/resources | (c) 2014-2021 Adobe | SIL Open Font License 1.1 (OFL-1.1.txt) |
| Exo2-SemiBoldCondensed.otf | css/css-fonts/support/fonts | Copyright (c) 2014, Natanael Gama | SIL Open Font License 1.1 (OFL-1.1.txt) |
| ahem-ex-250.otf | css/css-fonts/resources | The Ahem font belongs to the public domain | public domain |
| CSSFWOrientationTest.otf | fonts/adobe-fonts | Copyright © 2013 Adobe Systems Incorporated | SIL Open Font License 1.1 (CSSOrientationTest-OFL.txt, with its Reserved Font Names) |
| FontWithFeatures2.otf | css/css-fonts/support/fonts | web-platform-tests contributors | 3-Clause BSD (WPT-BSD-3-Clause.md) |
