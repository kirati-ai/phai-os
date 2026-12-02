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
