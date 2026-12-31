"""Makes gnu-long.tar and pax-long.tar beside this file: names too long for ustar, as other tars write them."""
import io
import tarfile
from pathlib import Path

NAME = "dir/" + "\u0e01" * 150 + "/x"
for name, form in ("gnu-long", tarfile.GNU_FORMAT), ("pax-long", tarfile.PAX_FORMAT):
    with tarfile.open(Path(__file__).with_name(name + ".tar"), "w", format=form, encoding="utf-8") as t:
        a = tarfile.TarInfo(NAME)
        a.size = 6
        t.addfile(a, io.BytesIO(b"hello\n"))
        b = tarfile.TarInfo("link")
        b.type, b.linkname = tarfile.SYMTYPE, NAME
        t.addfile(b)
        t.addfile(tarfile.TarInfo("short"))
