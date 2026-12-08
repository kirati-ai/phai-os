# Fonts

| File | Font | Licence |
|---|---|---|
| NotoSansThai-Regular.ttf, NotoSansThai-Bold.ttf | Noto Sans Thai 2.002 | SIL Open Font License 1.1 |

Copyright 2022 The Noto Project Authors (https://github.com/notofonts/thai). Copied on 2026-12-02
from Alpine's package `font-noto-thai` 2026.06.01-r0 (`/usr/share/fonts/noto/`) on the test VM.
The font says of itself (name ID 13): "This Font Software is licensed under the SIL Open Font
License, Version 1.1. This license is available with a FAQ at: https://scripts.sil.org/OFL".
The OFL allows the fonts to be bundled with software and redistributed; they are not sold alone,
and their Reserved Font Names are kept.

Used by `phai-font`'s tests (shaping checked against the font) and by Phai Desktop's display.

| IBMPlexSansThai-Latin-Regular.ttf, IBMPlexSansThai-Latin-SemiBold.ttf | IBM Plex Sans Thai, its Latin part (248 glyphs) | SIL Open Font License 1.1, full text in IBMPlexSansThai-LICENSE.txt |

Copyright 2019 IBM Corp. The Latin part of the font Phai ERP and Phai Desk already ship
(`phai-desk/PHP_Server/assets/fonts/ibm-plex-sans-thai/*-latin-400|600-normal.woff2`), unpacked
from WOFF2 to plain TrueType on 2026-12-02 with fontTools (no glyph changed), because Noto Sans Thai
has no Latin letters. Phai Desktop draws Thai with Noto Sans Thai and falls back to Plex for Latin
letters and digits. The OFL text in IBMPlexSansThai-LICENSE.txt is the same licence Noto's fonts use.

| office/carlito, office/caladea, office/liberation | Carlito 1.104, Caladea 1.001, Liberation Sans/Serif/Mono 2.1.5 | SIL Open Font License 1.1, each family's text beside it (OFL.txt, LICENSE) |

Fonts as wide as Microsoft's, letter by letter (Calibri, Arial, Times New Roman, Courier New), so a
document that names one keeps its lines where Word broke them (phai-font's `substitute`). Downloaded
on 2026-12-09 at the owner's word: Carlito and Caladea from github.com/google/fonts (ofl/carlito,
ofl/caladea), Liberation from github.com/liberationfonts/liberation-fonts' release 2.1.5
(liberation-fonts-ttf-2.1.5.tar.gz); unchanged, their sums in office/SHA256SUMS.
